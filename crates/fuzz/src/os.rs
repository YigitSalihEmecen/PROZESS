//! 4x polyphase windowed-sinc oversampler with lane-split dot products so LLVM vectorizes them
//! (the core `Oversampler` accumulates serially, which costs ~4x more here).

use std::f32::consts::PI;

const F: usize = 4;
const TPP: usize = 16;
const N: usize = F * TPP;

pub struct Oversampler4 {
    phase: [[f32; TPP]; F],
    taps: [f32; N],
    up_hist: [f32; 2 * TPP],
    up_pos: usize,
    down_hist: [f32; 2 * N],
    down_pos: usize,
}

#[inline]
fn dot<const L: usize>(a: &[f32], b: &[f32; L]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            acc[k] += x[k] * y[k];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + (acc[2] + acc[6]) + (acc[3] + acc[7])
}

impl Oversampler4 {
    pub fn new() -> Self {
        let fc = 0.5 / F as f32 * 0.9;
        let mid = (N - 1) as f32 / 2.0;
        let mut taps = [0.0f32; N];
        for (i, t) in taps.iter_mut().enumerate() {
            let x = i as f32 - mid;
            let sinc = if x.abs() < 1e-6 { 2.0 * fc } else { (2.0 * PI * fc * x).sin() / (PI * x) };
            let w = 2.0 * PI * i as f32 / (N - 1) as f32;
            *t = sinc * (0.35875 - 0.48829 * w.cos() + 0.14128 * (2.0 * w).cos() - 0.01168 * (3.0 * w).cos());
        }
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let mut phase = [[0.0f32; TPP]; F];
        for (p, ph) in phase.iter_mut().enumerate() {
            for (k, c) in ph.iter_mut().enumerate() {
                *c = taps[k * F + p] * F as f32;
            }
        }
        Self { phase, taps, up_hist: [0.0; 2 * TPP], up_pos: 0, down_hist: [0.0; 2 * N], down_pos: 0 }
    }

    #[inline]
    pub fn up(&mut self, x: f32, out: &mut [f32; F]) {
        self.up_pos = if self.up_pos == 0 { TPP - 1 } else { self.up_pos - 1 };
        self.up_hist[self.up_pos] = x;
        self.up_hist[self.up_pos + TPP] = x;
        let hist = &self.up_hist[self.up_pos..self.up_pos + TPP];
        for (o, ph) in out.iter_mut().zip(&self.phase) {
            *o = dot(hist, ph);
        }
    }

    #[inline]
    pub fn down(&mut self, input: &[f32; F]) -> f32 {
        for &x in input {
            self.down_pos = if self.down_pos == 0 { N - 1 } else { self.down_pos - 1 };
            self.down_hist[self.down_pos] = x;
            self.down_hist[self.down_pos + N] = x;
        }
        dot(&self.down_hist[self.down_pos..self.down_pos + N], &self.taps)
    }

    pub fn reset(&mut self) {
        self.up_hist = [0.0; 2 * TPP];
        self.down_hist = [0.0; 2 * N];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_tone_rejects_images() {
        let sr = 48000.0;
        let mut os = Oversampler4::new();
        let mut hi = [0.0; F];
        let mut peak: f32 = 0.0;
        for i in 0..20000 {
            os.up((2.0 * PI * 1000.0 * i as f32 / sr).sin(), &mut hi);
            let y = os.down(&hi);
            if i > 1000 {
                peak = peak.max(y.abs());
            }
        }
        assert!((peak - 1.0).abs() < 0.02, "peak {peak}");
        let mut peak: f32 = 0.0;
        for i in 0..20000 {
            for (j, h) in hi.iter_mut().enumerate() {
                *h = (std::f64::consts::TAU * (((i * F + j) as f64 * 150_000.0 / (sr as f64 * F as f64)).fract())).sin() as f32;
            }
            let y = os.down(&hi);
            if i > 1000 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 0.003, "image {peak}");
    }
}
