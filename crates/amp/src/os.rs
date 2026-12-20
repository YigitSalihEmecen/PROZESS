//! Polyphase oversampler laid out for SIMD dot products (same windowed-sinc design as the core one).

use crate::cab::dot;
use std::f32::consts::PI;

const TPP: usize = 16;

pub struct Os {
    factor: usize,
    phases: Vec<Vec<f32>>,
    taps: Vec<f32>,
    up_hist: Vec<f32>,
    up_pos: usize,
    down_hist: Vec<f32>,
    down_pos: usize,
}

impl Os {
    pub fn new(factor: usize) -> Self {
        let n = factor * TPP;
        let fc = 0.45 / factor as f32;
        let mid = (n - 1) as f32 / 2.0;
        let mut taps: Vec<f32> = (0..n)
            .map(|i| {
                let x = i as f32 - mid;
                let sinc = if x.abs() < 1e-6 { 2.0 * fc } else { (2.0 * PI * fc * x).sin() / (PI * x) };
                let t = 2.0 * PI * i as f32 / (n - 1) as f32;
                sinc * (0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos())
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let phases = (0..factor).map(|p| (0..TPP).map(|k| taps[k * factor + p] * factor as f32).collect()).collect();
        Self { factor, phases, taps, up_hist: vec![0.0; TPP * 2], up_pos: 0, down_hist: vec![0.0; n * 2], down_pos: 0 }
    }

    #[inline]
    pub fn up(&mut self, x: f32, out: &mut [f32]) {
        self.up_pos = if self.up_pos == 0 { TPP - 1 } else { self.up_pos - 1 };
        self.up_hist[self.up_pos] = x;
        self.up_hist[self.up_pos + TPP] = x;
        let h = &self.up_hist[self.up_pos..self.up_pos + TPP];
        for (o, ph) in out.iter_mut().zip(&self.phases) {
            *o = dot(ph, h);
        }
    }

    #[inline]
    pub fn down(&mut self, input: &[f32]) -> f32 {
        let n = self.taps.len();
        for &x in input.iter().take(self.factor) {
            self.down_pos = if self.down_pos == 0 { n - 1 } else { self.down_pos - 1 };
            self.down_hist[self.down_pos] = x;
            self.down_hist[self.down_pos + n] = x;
        }
        dot(&self.down_hist[self.down_pos..self.down_pos + n], &self.taps)
    }

    pub fn reset(&mut self) {
        self.up_hist.fill(0.0);
        self.down_hist.fill(0.0);
    }
}

/// 15-tap half-band decimator: two samples in, one out at half the rate.
pub struct HalfBand {
    taps: [f32; TPP],
    hist: [f32; TPP * 2],
    pos: usize,
}

impl HalfBand {
    pub fn new() -> Self {
        let mut taps = [0.0f32; TPP];
        for (i, t) in taps.iter_mut().enumerate().take(15) {
            let n = i as f32 - 7.0;
            let sinc = if n == 0.0 { 1.0 } else { (0.5 * PI * n).sin() / (0.5 * PI * n) };
            let w = 0.42 + 0.5 * (PI * n / 8.0).cos() + 0.08 * (2.0 * PI * n / 8.0).cos();
            *t = 0.5 * sinc * w;
        }
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self { taps, hist: [0.0; TPP * 2], pos: 0 }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.pos = if self.pos == 0 { TPP - 1 } else { self.pos - 1 };
        self.hist[self.pos] = x;
        self.hist[self.pos + TPP] = x;
    }

    #[inline]
    pub fn process(&mut self, a: f32, b: f32) -> f32 {
        self.push(a);
        self.push(b);
        dot(&self.taps, &self.hist[self.pos..self.pos + TPP])
    }

    pub fn reset(&mut self) {
        self.hist = [0.0; TPP * 2];
    }
}
