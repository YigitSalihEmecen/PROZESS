//! Re-synthesis sources: a waveguide bass string plucked at the tracked pitch, and a mono synth voice.

use prozess_core::dsp::{fast_tanh, DelayLine};
use std::f32::consts::PI;


pub struct Rng(pub u32);

impl Rng {
    #[inline]
    pub fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// One-period excitation that fills the loop with a plucked-string shape: a mean-free triangle with its
/// apex at the pluck position (harmonics fall as sin(n*pi*pos)/n^2), rounded by a one-pole whose time
/// constant is the finger/pick contact width, plus pick noise.
#[derive(Default)]
struct Exciter {
    k: f32,
    len: f32,
    apex: f32,
    end: f32,
    a: f32,
    z: f32,
    noise: f32,
    nlp: f32,
    amp: f32,
    active: bool,
}

impl Exciter {
    fn start(&mut self, len: f32, width: f32, pos: f32, noise: f32, amp: f32) {
        let tau = (len * width * 0.12).max(0.5);
        self.len = len;
        self.apex = (len * pos).clamp(1.0, len * 0.5);
        self.a = 1.0 - (-1.0 / tau).exp();
        self.end = len + 6.0 * tau;
        self.z = 0.0;
        self.noise = noise;
        self.nlp = 0.0;
        self.k = 0.0;
        self.active = true;
        self.amp = amp;
    }

    #[inline]
    fn next(&mut self, rng: &mut Rng) -> f32 {
        if !self.active {
            return 0.0;
        }
        let k = self.k;
        let x = if k < self.apex {
            k / self.apex - 0.5
        } else if k < self.len {
            (self.len - k) / (self.len - self.apex) - 0.5
        } else {
            0.0
        };
        self.z += self.a * (x - self.z);
        self.nlp += 0.6 * (rng.next() - self.nlp);
        let n = if k < self.len { self.noise * self.nlp * (1.0 - k / self.len) } else { 0.0 };
        self.k += 1.0;
        if self.k >= self.end {
            self.active = false;
        }
        (self.z + n) * self.amp
    }
}

/// Single-delay-loop string with a one-pole loss filter solved from two decay times
/// (fundamental and 1 kHz), phase-compensated tuning, fingerboard "buzz" nonlinearity and a pickup comb.
pub struct Str {
    line: DelayLine,
    len: f32,
    len_t: f32,
    pub glide: f32,
    lp: f32,
    a: f32,
    g: f32,
    comp: f32,
    buzz: f32,
    pickup: f32,
    depth: f32,
    exc: Exciter,
    pub damp: bool,
    env: f32,
}

impl Str {
    pub fn new(sr: f32) -> Self {
        Self {
            line: DelayLine::new((sr / 14.0) as usize),
            len: sr / 55.0,
            len_t: sr / 55.0,
            glide: 0.01,
            lp: 0.0,
            a: 0.5,
            g: 0.0,
            comp: 0.0,
            buzz: 0.0,
            pickup: 0.2,
            depth: 0.5,
            exc: Exciter::default(),
            damp: true,
            env: 0.0,
        }
    }

    fn max_len(&self) -> f32 {
        self.line.len() as f32 - 8.0
    }

    pub fn pluck(&mut self, len: f32, amp: f32, width: f32, pos: f32, noise: f32) {
        let len = len.clamp(8.0, self.max_len());
        self.line.clear();
        self.lp = 0.0;
        self.len = len;
        self.len_t = len;
        self.damp = false;
        self.exc.start(len, width, pos, noise, amp);
        self.env = amp;
    }

    pub fn retune(&mut self, len: f32) {
        self.len_t = len.clamp(8.0, self.max_len());
    }

    pub fn configure(&mut self, sr: f32, t60: f32, t60_hf: f32, pickup: f32, depth: f32, buzz: f32) {
        let f = sr / self.len.max(8.0);
        let t60 = if self.damp { t60.min(0.07) } else { t60.max(0.05) };
        let t60_hf = t60_hf.clamp(0.01, t60);
        let g = 10f32.powf(-3.0 / (f * t60)).min(0.99995);
        let m1 = (10f32.powf(-3.0 / (f * t60_hf)) / g).clamp(0.01, 0.99995);
        let omc = 1.0 - (2.0 * PI * 1000.0 / sr).cos();
        let m = m1 * m1;
        let a = ((-m * omc + (m * m * omc * omc + 2.0 * m * (1.0 - m) * omc).sqrt()) / (1.0 - m)).clamp(0.002, 1.0);
        let w0 = 2.0 * PI * f / sr;
        let b = 1.0 - a;
        self.comp = (b * w0.sin()).atan2(1.0 - b * w0.cos()) / w0;
        self.g = g;
        self.a = a;
        self.pickup = pickup;
        self.depth = depth;
        self.buzz = buzz.clamp(0.0, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, rng: &mut Rng) -> f32 {
        if self.env < 1e-5 && !self.exc.active {
            return 0.0;
        }
        self.len += (self.len_t - self.len) * self.glide;
        let fb = self.line.read_hermite(self.len - 1.0 - self.comp);
        self.lp += self.a * (fb - self.lp);
        let mut v = self.g * self.lp;
        if self.buzz > 0.0 {
            v -= self.buzz * (v - fast_tanh(v * 2.0) * 0.5);
        }
        let y = v + self.exc.next(rng);
        self.line.push(y);
        self.env = y.abs().max(self.env * 0.9997);
        y - self.depth * self.line.read_linear(self.pickup * self.len)
    }

    pub fn reset(&mut self) {
        self.line.clear();
        self.lp = 0.0;
        self.env = 0.0;
        self.exc.active = false;
        self.damp = true;
    }
}

#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

/// PolyBLEP saw/square into a TPT state-variable low-pass with a per-note filter envelope.
pub struct Synth {
    phase: f32,
    f: f32,
    pub f_t: f32,
    pub glide: f32,
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    fenv: f32,
    fdec: f32,
    amp: f32,
    pub amp_t: f32,
    amp_k: f32,
    pub saw: f32,
    inv_sr: f32,
}

impl Synth {
    pub fn new(sr: f32) -> Self {
        let mut s = Self {
            phase: 0.0,
            f: 55.0,
            f_t: 55.0,
            glide: 0.01,
            ic1: 0.0,
            ic2: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            fenv: 0.0,
            fdec: (-1.0 / (0.18 * sr)).exp(),
            amp: 0.0,
            amp_t: 0.0,
            amp_k: 1.0 - (-1.0 / (0.006 * sr)).exp(),
            saw: 0.7,
            inv_sr: 1.0 / sr,
        };
        s.set_filter(sr, 800.0, 0.0, 0.5);
        s
    }

    pub fn trigger(&mut self, f: f32, snap: bool) {
        self.fenv = 1.0;
        self.f_t = f;
        if snap {
            self.f = f;
        }
    }

    pub fn set_filter(&mut self, sr: f32, base: f32, env_amt: f32, res: f32) {
        let fc = (base * (1.0 + env_amt * 6.0 * self.fenv)).clamp(20.0, 0.45 * sr);
        let g = (PI * fc / sr).tan();
        let k = 2.0 - 2.0 * res.clamp(0.0, 0.95);
        self.a1 = 1.0 / (1.0 + g * (g + k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        self.amp += (self.amp_t - self.amp) * self.amp_k;
        if self.amp < 1e-6 && self.amp_t == 0.0 {
            return 0.0;
        }
        self.f += (self.f_t - self.f) * self.glide;
        let dt = (self.f * self.inv_sr).clamp(1e-5, 0.45);
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let p = self.phase;
        let saw = 2.0 * p - 1.0 - blep(p, dt);
        let p2 = if p < 0.5 { p + 0.5 } else { p - 0.5 };
        let sq = (if p < 0.5 { 1.0 } else { -1.0 }) + blep(p, dt) - blep(p2, dt);
        let osc = saw * self.saw + sq * (1.0 - self.saw);
        self.fenv *= self.fdec;
        let v3 = osc - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2 * self.amp
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
        self.amp = 0.0;
        self.amp_t = 0.0;
        self.fenv = 0.0;
    }
}
