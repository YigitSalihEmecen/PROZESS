//! Analytic filter bank and per-channel phase multiplication, laid out 4 channels per vector.

use std::f32::consts::TAU;
use crate::simd::{rsqrt, F4};

pub const NB: usize = 20;
const NC: usize = NB / 4;
/// The sub voices are weighted out above ~3.4 kHz (-1) and ~1.7 kHz (-2), so only the first chunks compute them.
const NC_SUB: usize = 4;
const NC_SUB2: usize = 3;
const MAX_CENTS: f32 = 14.0;

#[derive(Default, Clone, Copy)]
struct Rot {
    re: F4,
    im: F4,
}

impl Rot {
    #[inline(always)]
    fn advance(&mut self, s: &Rot) {
        let re = self.re * s.re - self.im * s.im;
        self.im = self.re * s.im + self.im * s.re;
        self.re = re;
    }
}

#[derive(Default, Clone, Copy)]
struct Chan {
    pr: F4,
    pi: F4,
    g: F4,
    ar: F4,
    ai: F4,
    br: F4,
    bi: F4,
    h1r: F4,
    h1i: F4,
    h2r: F4,
    h2i: F4,
    wu: F4,
    w1: F4,
    w2: F4,
    rot: [Rot; 3],
    step: [Rot; 3],
}

pub struct Bank {
    fc: [f32; NB],
    ch: [Chan; NC],
}

pub fn band_centers() -> [f32; NB] {
    let mut fc = [0.0; NB];
    let mut f = 60.0f32;
    for c in fc.iter_mut() {
        *c = f;
        f += (f * 0.26).max(50.0);
    }
    fc
}

impl Bank {
    pub fn new(sr: f32) -> Self {
        let mut b = Bank { fc: band_centers(), ch: [Chan::default(); NC] };
        for k in 0..NB {
            let fc = &b.fc;
            let lo = if k == 0 { fc[1] - fc[0] } else { fc[k] - fc[k - 1] };
            let hi = if k + 1 == NB { fc[k] - fc[k - 1] } else { fc[k + 1] - fc[k] };
            let rho = (-TAU * 0.25 * (lo + hi) / sr).exp();
            let w = TAU * fc[k] / sr;
            let c = &mut b.ch[k / 4];
            let j = k % 4;
            c.pr.0[j] = rho * w.cos();
            c.pi.0[j] = rho * w.sin();
            c.g.0[j] = 2.0 * (1.0 - rho) * (1.0 - rho);
        }
        for c in &mut b.ch {
            for v in 0..3 {
                c.rot[v] = Rot { re: F4::splat(1.0), im: F4::default() };
                c.step[v] = c.rot[v];
            }
        }
        b
    }

    pub fn reset(&mut self) {
        for c in &mut self.ch {
            for s in [&mut c.ar, &mut c.ai, &mut c.br, &mut c.bi, &mut c.h1r, &mut c.h1i, &mut c.h2r, &mut c.h2i] {
                *s = F4::default();
            }
        }
    }

    /// Per-voice channel weights: fixed voicing roll-offs times the TONE tilt (0.5 = neutral).
    pub fn set_tone(&mut self, tone: f32) {
        let lp_cut = if tone < 0.5 { 250.0 * 40f32.powf(2.0 * tone) } else { 1e9 };
        let hp_cut = if tone > 0.5 { 40.0 * 12f32.powf(2.0 * tone - 1.0) } else { 1.0 };
        for k in 0..NB {
            let f = self.fc[k];
            let t = 1.0 / ((1.0 + (f / lp_cut).powi(4)) * (1.0 + (hp_cut / f).powi(4))).sqrt();
            let c = &mut self.ch[k / 4];
            let j = k % 4;
            c.wu.0[j] = t / (1.0 + (f / 4500.0).powi(4));
            c.w1.0[j] = t / (1.0 + (f / 2400.0).powi(4));
            c.w2.0[j] = t / (1.0 + (f / 1100.0).powi(4));
        }
    }

    /// Detune per voice and channel, constant in cents, so the choir beats like real doubled players.
    pub fn set_spread(&mut self, spread: f32, sr: f32) {
        let detune = 2f32.powf(spread * MAX_CENTS / 1200.0) - 1.0;
        for (v, ratio) in [2.0f32, 0.5, 0.25].into_iter().enumerate() {
            for k in 0..NB {
                let (s, c) = (TAU * ratio * self.fc[k] * detune / sr).sin_cos();
                let st = &mut self.ch[k / 4].step[v];
                st.re.0[k % 4] = c;
                st.im.0[k % 4] = s;
            }
        }
    }

    pub fn renormalize(&mut self) {
        for c in &mut self.ch {
            for r in &mut c.rot {
                let n = F4::splat(1.5) - (r.re * r.re + r.im * r.im) * 0.5;
                r.re = r.re * n;
                r.im = r.im * n;
            }
        }
    }

    /// One sample through all channels. `g` = (up, sub1, sub2) voice gains, `c/d` are the
    /// dry and detuned weights of the spread. Returns (up mid, up side, sub mid, sub side);
    /// left = mid - side, right = mid + side. `SPREAD = false` skips the detune rotators (d must be 0);
    /// `on` = (up, sub1, sub2) skips silent voices.
    #[inline(always)]
    pub fn tick<const SPREAD: bool>(&mut self, x: f32, g: [f32; 3], c: f32, d: f32, on: [bool; 3]) -> (f32, f32, f32, f32) {
        let [up_on, s1_on, s2_on] = on;
        let [gu, g1, g2] = g;
        let (mut mu, mut du, mut ms, mut ds) = (F4::default(), F4::default(), F4::default(), F4::default());
        let (cs, ds_) = (F4::splat(c), F4::splat(d));
        for (n, ch) in self.ch.iter_mut().enumerate() {
            let xin = ch.g * x;
            let ar = xin + ch.pr * ch.ar - ch.pi * ch.ai;
            let ai = ch.pr * ch.ai + ch.pi * ch.ar;
            ch.ar = ar;
            ch.ai = ai;
            let zr = ar + ch.pr * ch.br - ch.pi * ch.bi;
            let zi = ai + ch.pr * ch.bi + ch.pi * ch.br;
            ch.br = zr;
            ch.bi = zi;

            let m2 = zr * zr + zi * zi + F4::splat(1e-30);
            let inv = rsqrt::<2>(m2);
            let m = m2 * inv;
            if up_on {
                let wu = ch.wu * gu;
                let ur = (zr * zr - zi * zi) * inv;
                if SPREAD {
                    ch.rot[0].advance(&ch.step[0]);
                    let ru = ch.rot[0];
                    mu = mu + wu * ur * (cs + ds_ * ru.re);
                    du = du + wu * (zr * zi * inv * 2.0) * ru.im;
                } else {
                    mu = mu + wu * ur * cs;
                }
            }

            if n < NC_SUB && (s1_on || s2_on) {
                let half = F4::splat(0.5);
                let a1 = ((m + zr) * half).fsqrt();
                let b1 = ((m - zr) * half).fsqrt().sign_of(zi);
                let dot = a1 * ch.h1r + b1 * ch.h1i;
                let (a1, b1) = (a1.flip(dot), b1.flip(dot));
                ch.h1r = a1;
                ch.h1i = b1;
                let s = m.fsqrt();
                let w1 = ch.w1 * s * g1;
                if SPREAD {
                    ch.rot[1].advance(&ch.step[1]);
                    let r1 = ch.rot[1];
                    ms = ms + w1 * a1 * (cs + ds_ * r1.re);
                    ds = ds + w1 * b1 * r1.im;
                } else {
                    ms = ms + w1 * a1 * cs;
                }

                if n < NC_SUB2 && s2_on {
                    let a2 = ((s + a1) * half).fsqrt();
                    let b2 = ((s - a1) * half).fsqrt().sign_of(b1);
                    let dot = a2 * ch.h2r + b2 * ch.h2i;
                    let (a2, b2) = (a2.flip(dot), b2.flip(dot));
                    ch.h2r = a2;
                    ch.h2i = b2;
                    let w2 = ch.w2 * s * s.fsqrt() * g2;
                    if SPREAD {
                        ch.rot[2].advance(&ch.step[2]);
                        let r2 = ch.rot[2];
                        ms = ms + w2 * a2 * (cs + ds_ * r2.re);
                        ds = ds + w2 * b2 * r2.im;
                    } else {
                        ms = ms + w2 * a2 * cs;
                    }
                }
            }
        }
        (mu.sum(), du.sum() * d, ms.sum(), ds.sum() * d)
    }
}
