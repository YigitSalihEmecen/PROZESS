//! Octave-up fuzz. A smooth full-wave rectifier doubles the frequency, the rectified wave is
//! re-centred on its running mean and clipped symmetrically, so heavy drive turns it into a square
//! wave an octave up instead of collapsing into DC. Runs 4x oversampled, one vector per input sample.

use crate::simd::F4;
use prozess_core::dsp::{DcBlocker, OnePole};
use std::f32::consts::PI;

const TPP: usize = 8;
const N: usize = 4 * TPP;
const GAIN: f32 = 1.4;

/// Polyphase 4x up/down sampler (Blackman-Harris windowed sinc), latency (N-1)/4 base samples.
struct Os4 {
    up: [F4; TPP],
    down: [F4; TPP],
    xh: [f32; 2 * TPP],
    xp: usize,
    yh: [F4; 2 * TPP],
    yp: usize,
}

impl Os4 {
    fn new() -> Self {
        let fc = 0.5 / 4.0 * 0.9;
        let mid = (N - 1) as f32 / 2.0;
        let mut taps = [0.0f32; N];
        for (i, t) in taps.iter_mut().enumerate() {
            let x = i as f32 - mid;
            let sinc = (2.0 * PI * fc * x).sin() / (PI * x);
            let a = 2.0 * PI * i as f32 / (N - 1) as f32;
            *t = sinc * (0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos());
        }
        let sum: f32 = taps.iter().sum();
        let mut o = Self { up: [F4::default(); TPP], down: [F4::default(); TPP], xh: [0.0; 2 * TPP], xp: 0, yh: [F4::default(); 2 * TPP], yp: 0 };
        for k in 0..TPP {
            for p in 0..4 {
                o.up[k].0[p] = taps[k * 4 + p] / sum * 4.0;
                o.down[k].0[p] = taps[k * 4 + p] / sum;
            }
        }
        o
    }

    fn reset(&mut self) {
        self.xh = [0.0; 2 * TPP];
        self.yh = [F4::default(); 2 * TPP];
    }

    #[inline(always)]
    fn up(&mut self, x: f32) -> F4 {
        self.xp = (self.xp + TPP - 1) % TPP;
        self.xh[self.xp] = x;
        self.xh[self.xp + TPP] = x;
        let h = &self.xh[self.xp..self.xp + TPP];
        self.up.iter().zip(h).fold(F4::default(), |acc, (&t, &x)| acc + t * x)
    }

    /// Taps are symmetric, so oldest-first history against taps in order is the same convolution.
    #[inline(always)]
    fn down(&mut self, y: F4) -> f32 {
        self.yp = (self.yp + 1) % TPP;
        self.yh[self.yp] = y;
        self.yh[self.yp + TPP] = y;
        let h = &self.yh[self.yp + 1..self.yp + 1 + TPP];
        self.down.iter().zip(h).fold(F4::default(), |acc, (&t, &y)| acc + t * y).sum()
    }
}

pub struct Rectifier {
    os: Os4,
    mean: OnePole,
    dc: DcBlocker,
    pub lp: OnePole,
}

impl Rectifier {
    pub fn new(sr: f32) -> Self {
        Self { os: Os4::new(), mean: OnePole::new(sr, 30.0), dc: DcBlocker::default(), lp: OnePole::new(sr, 4000.0) }
    }

    pub fn reset(&mut self) {
        self.os.reset();
        self.mean.reset();
        self.dc = DcBlocker::default();
        self.lp.reset();
    }

    #[inline]
    pub fn tick(&mut self, x: f32, drive: f32) -> f32 {
        const E: f32 = 1e-4;
        const SE: f32 = 0.01;
        let u = self.os.up(x);
        let v = (u * u + F4::splat(E)).fsqrt() - F4::splat(SE);
        let m = self.mean.lp(v.sum() * 0.25);
        let y = self.os.down(((v - F4::splat(m)) * drive).tanh());
        self.lp.lp(self.dc.process(y)) * GAIN / drive.sqrt()
    }
}
