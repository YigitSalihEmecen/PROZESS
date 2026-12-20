//! McLeod pitch method: FFT autocorrelation normalised to the NSDF, first key maximum above k·max.

use crate::fft::Fft;

pub const MAX_WINDOW: usize = 1024;

pub struct Mpm {
    fft: Fft,
    re: Vec<f32>,
    im: Vec<f32>,
    nsdf: Vec<f32>,
    valid: usize,
}

#[derive(Clone, Copy)]
pub struct Pitch {
    pub period: f32,
    pub clarity: f32,
}

impl Mpm {
    pub fn new() -> Self {
        let n = MAX_WINDOW * 2;
        Self { fft: Fft::new(n), re: vec![0.0; n], im: vec![0.0; n], nsdf: vec![0.0; MAX_WINDOW], valid: 0 }
    }

    /// Analyse `x` (≤ MAX_WINDOW samples) for periods in `tau_min..=tau_max` samples.
    pub fn analyze(&mut self, x: &[f32], tau_min: usize, tau_max: usize, k: f32) -> Option<Pitch> {
        let w = x.len().min(MAX_WINDOW);
        let tau_max = tau_max.min(w.saturating_sub(2));
        self.valid = 0;
        if w < 16 || tau_min + 2 >= tau_max {
            return None;
        }
        let n = (2 * w).next_power_of_two();
        self.re[..w].copy_from_slice(&x[..w]);
        self.re[w..n].fill(0.0);
        self.im[..n].fill(0.0);
        self.fft.forward(&mut self.re, &mut self.im, n);
        for i in 0..n {
            self.re[i] = self.re[i] * self.re[i] + self.im[i] * self.im[i];
            self.im[i] = 0.0;
        }
        self.fft.forward(&mut self.re, &mut self.im, n);
        let scale = 1.0 / n as f32;
        let mut m: f32 = 2.0 * x[..w].iter().map(|v| v * v).sum::<f32>();
        if m < 1e-12 {
            return None;
        }
        for tau in 0..=tau_max {
            if tau > 0 {
                m -= x[tau - 1] * x[tau - 1] + x[w - tau] * x[w - tau];
            }
            self.nsdf[tau] = if m > 1e-12 { (2.0 * self.re[tau] * scale / m).clamp(-1.0, 1.0) } else { 0.0 };
        }
        self.valid = tau_max + 1;
        let d = &self.nsdf[..=tau_max];

        let mut keys = [(0usize, 0.0f32); 48];
        let mut nk = 0;
        let mut i = 1;
        while i <= tau_max && d[i] > 0.0 {
            i += 1;
        }
        while i < tau_max && nk < keys.len() {
            while i < tau_max && d[i] <= 0.0 {
                i += 1;
            }
            let mut best = (0usize, f32::MIN);
            while i < tau_max && d[i] > 0.0 {
                if d[i] > best.1 && d[i] >= d[i - 1] && d[i] >= d[i + 1] {
                    best = (i, d[i]);
                }
                i += 1;
            }
            if best.0 > 0 {
                keys[nk] = best;
                nk += 1;
            }
        }
        let keys = &keys[..nk];
        let top = keys.iter().filter(|k| k.0 >= tau_min).fold(0.0f32, |a, k| a.max(k.1));
        let &(t, _) = keys.iter().find(|kk| kk.0 >= tau_min && kk.1 >= k * top)?;
        let (a, b, c) = (d[t - 1], d[t], d[t + 1]);
        let den = a - 2.0 * b + c;
        let delta = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        Some(Pitch { period: t as f32 + delta, clarity: b - 0.25 * (a - c) * delta })
    }

    /// Interpolated NSDF maximum within ±`frac` of `period` from the last analysis, if it is a true peak.
    pub fn local_peak(&self, period: f32, frac: f32) -> Option<Pitch> {
        let lo = (period * (1.0 - frac)).floor().max(1.0) as usize;
        let hi = ((period * (1.0 + frac)).ceil() as usize).min(self.valid.saturating_sub(2));
        if hi <= lo {
            return None;
        }
        let t = (lo..=hi).max_by(|&a, &b| self.nsdf[a].total_cmp(&self.nsdf[b]))?;
        let (a, b, c) = (self.nsdf[t - 1], self.nsdf[t], self.nsdf[t + 1]);
        if b < a || b < c {
            return None;
        }
        let den = a - 2.0 * b + c;
        let delta = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        Some(Pitch { period: t as f32 + delta, clarity: b - 0.25 * (a - c) * delta })
    }
}
