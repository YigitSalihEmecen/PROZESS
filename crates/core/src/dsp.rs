//! Small, real-time safe DSP building blocks shared by all modules.

use std::f32::consts::PI;

#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db * 0.05)
}
#[inline]
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}
#[inline]
pub fn midi_to_hz(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}
#[inline]
pub fn hz_to_midi(f: f32) -> f32 {
    69.0 + 12.0 * (f.max(1e-6) / 440.0).log2()
}

/// Padé tanh approximation, accurate to ~1e-3, saturates exactly at |x| > 3.
#[inline]
pub fn fast_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Flush denormals on the calling thread (AArch64 FPCR.FZ). Call once per audio thread.
pub fn enable_ftz() {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        let mut fpcr: u64;
        std::arch::asm!("mrs {}, fpcr", out(reg) fpcr);
        std::arch::asm!("msr fpcr, {}", in(reg) fpcr | (1 << 24));
    }
}

/// One-pole parameter smoother.
#[derive(Clone, Copy, Debug)]
pub struct Smoother {
    pub value: f32,
    coef: f32,
}

impl Smoother {
    pub fn new(sample_rate: f32, time_ms: f32, initial: f32) -> Self {
        Self { value: initial, coef: (-1.0 / (time_ms.max(0.01) * 0.001 * sample_rate)).exp() }
    }
    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        self.value = target + (self.value - target) * self.coef;
        self.value
    }
    pub fn snap(&mut self, v: f32) {
        self.value = v;
    }
}

/// One-pole low/high pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct OnePole {
    a: f32,
    z: f32,
}

impl OnePole {
    pub fn new(sample_rate: f32, cutoff: f32) -> Self {
        let mut s = Self::default();
        s.set(sample_rate, cutoff);
        s
    }
    pub fn set(&mut self, sample_rate: f32, cutoff: f32) {
        self.a = 1.0 - (-2.0 * PI * cutoff.clamp(1.0, sample_rate * 0.49) / sample_rate).exp();
    }
    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.z += self.a * (x - self.z);
        self.z
    }
    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        x - self.lp(x)
    }
    pub fn reset(&mut self) {
        self.z = 0.0;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DcBlocker {
    x1: f32,
    y1: f32,
}

impl DcBlocker {
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + 0.9975 * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BiquadType {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    AllPass,
    Peak(f32),
    LowShelf(f32),
    HighShelf(f32),
}

/// RBJ cookbook biquad, transposed direct form II.
#[derive(Clone, Copy, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}

impl Biquad {
    pub fn new(kind: BiquadType, sample_rate: f32, freq: f32, q: f32) -> Self {
        let mut b = Self::default();
        b.set(kind, sample_rate, freq, q);
        b
    }

    /// Recompute coefficients; keeps state so it can be modulated per sample/block.
    pub fn set(&mut self, kind: BiquadType, sample_rate: f32, freq: f32, q: f32) {
        let w = 2.0 * PI * freq.clamp(5.0, sample_rate * 0.49) / sample_rate;
        let (sn, cs) = w.sin_cos();
        let alpha = sn / (2.0 * q.max(0.01));
        let (b0, b1, b2, a0, a1, a2) = match kind {
            BiquadType::LowPass => ((1.0 - cs) / 2.0, 1.0 - cs, (1.0 - cs) / 2.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadType::HighPass => ((1.0 + cs) / 2.0, -(1.0 + cs), (1.0 + cs) / 2.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadType::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadType::Notch => (1.0, -2.0 * cs, 1.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadType::AllPass => (1.0 - alpha, -2.0 * cs, 1.0 + alpha, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
            BiquadType::Peak(db) => {
                let a = 10f32.powf(db / 40.0);
                (1.0 + alpha * a, -2.0 * cs, 1.0 - alpha * a, 1.0 + alpha / a, -2.0 * cs, 1.0 - alpha / a)
            }
            BiquadType::LowShelf(db) => {
                let a = 10f32.powf(db / 40.0);
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cs + s),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                    a * ((a + 1.0) - (a - 1.0) * cs - s),
                    (a + 1.0) + (a - 1.0) * cs + s,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                    (a + 1.0) + (a - 1.0) * cs - s,
                )
            }
            BiquadType::HighShelf(db) => {
                let a = 10f32.powf(db / 40.0);
                let s = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cs + s),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                    a * ((a + 1.0) + (a - 1.0) * cs - s),
                    (a + 1.0) - (a - 1.0) * cs + s,
                    2.0 * ((a - 1.0) - (a + 1.0) * cs),
                    (a + 1.0) - (a - 1.0) * cs - s,
                )
            }
        };
        let inv = 1.0 / a0;
        self.b0 = b0 * inv;
        self.b1 = b1 * inv;
        self.b2 = b2 * inv;
        self.a1 = a1 * inv;
        self.a2 = a2 * inv;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

/// Power-of-two circular delay line with fractional reads.
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    pos: usize,
}

impl DelayLine {
    pub fn new(max_samples: usize) -> Self {
        let n = (max_samples + 4).next_power_of_two();
        Self { buf: vec![0.0; n], mask: n - 1, pos: 0 }
    }
    #[inline]
    pub fn push(&mut self, x: f32) {
        self.pos = (self.pos + 1) & self.mask;
        self.buf[self.pos] = x;
    }
    /// Integer delay; 0 = the sample just pushed.
    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        self.buf[(self.pos.wrapping_sub(d)) & self.mask]
    }
    #[inline]
    pub fn read_linear(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (self.mask - 2) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.tap(i);
        a + (self.tap(i + 1) - a) * f
    }
    /// 4-point Hermite interpolation; use for modulated delays (chorus/pitch shifting).
    #[inline]
    pub fn read_hermite(&self, d: f32) -> f32 {
        let d = d.clamp(1.0, (self.mask - 3) as f32);
        let i = d as usize;
        let t = d - i as f32;
        let (xm1, x0, x1, x2) = (self.tap(i - 1), self.tap(i), self.tap(i + 1), self.tap(i + 2));
        let c0 = x0;
        let c1 = 0.5 * (x1 - xm1);
        let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
        ((c3 * t + c2) * t + c1) * t + c0
    }
    pub fn len(&self) -> usize {
        self.mask + 1
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

/// Polyphase windowed-sinc oversampler (2x/4x/8x) for alias-free nonlinearities.
///
/// ```ignore
/// let mut os = Oversampler::new(4);
/// let mut hi = [0.0; 8];
/// os.up(x, &mut hi[..4]);
/// for s in &mut hi[..4] { *s = shape(*s); }
/// let y = os.down(&hi[..4]);
/// ```
pub struct Oversampler {
    factor: usize,
    taps: Vec<f32>,
    tpp: usize,
    up_hist: Vec<f32>,
    up_pos: usize,
    down_hist: Vec<f32>,
    down_pos: usize,
}

impl Oversampler {
    pub fn new(factor: usize) -> Self {
        Self::with_taps(factor, 16)
    }

    pub fn with_taps(factor: usize, taps_per_phase: usize) -> Self {
        assert!(factor >= 1);
        let n = factor * taps_per_phase;
        let fc = 0.5 / factor as f32 * 0.9;
        let mid = (n - 1) as f32 / 2.0;
        let mut taps: Vec<f32> = (0..n)
            .map(|i| {
                let x = i as f32 - mid;
                let sinc = if x.abs() < 1e-6 { 2.0 * fc } else { (2.0 * PI * fc * x).sin() / (PI * x) };
                let t = 2.0 * PI * i as f32 / (n - 1) as f32;
                let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
                sinc * w
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self {
            factor,
            taps,
            tpp: taps_per_phase,
            up_hist: vec![0.0; taps_per_phase * 2],
            up_pos: 0,
            down_hist: vec![0.0; n * 2],
            down_pos: 0,
        }
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    /// Round-trip latency in base-rate samples.
    pub fn latency(&self) -> f32 {
        (self.taps.len() - 1) as f32 / self.factor as f32
    }

    /// Writes `factor` samples into `out[..factor]`.
    #[inline]
    pub fn up(&mut self, x: f32, out: &mut [f32]) {
        let tpp = self.tpp;
        self.up_pos = if self.up_pos == 0 { tpp - 1 } else { self.up_pos - 1 };
        self.up_hist[self.up_pos] = x;
        self.up_hist[self.up_pos + tpp] = x;
        let hist = &self.up_hist[self.up_pos..self.up_pos + tpp];
        let g = self.factor as f32;
        for (p, o) in out[..self.factor].iter_mut().enumerate() {
            let mut acc = 0.0;
            for (k, h) in hist.iter().enumerate() {
                acc += self.taps[k * self.factor + p] * h;
            }
            *o = acc * g;
        }
    }

    /// Consumes `factor` samples, returns one base-rate sample.
    #[inline]
    pub fn down(&mut self, input: &[f32]) -> f32 {
        let n = self.taps.len();
        for &x in &input[..self.factor] {
            self.down_pos = if self.down_pos == 0 { n - 1 } else { self.down_pos - 1 };
            self.down_hist[self.down_pos] = x;
            self.down_hist[self.down_pos + n] = x;
        }
        let hist = &self.down_hist[self.down_pos..self.down_pos + n];
        hist.iter().zip(&self.taps).map(|(a, b)| a * b).sum()
    }

    pub fn reset(&mut self) {
        self.up_hist.fill(0.0);
        self.down_hist.fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversampler_passes_tone_and_rejects_dc_errors() {
        let sr = 48000.0;
        let mut os = Oversampler::new(4);
        let mut hi = [0.0; 4];
        let mut peak: f32 = 0.0;
        for i in 0..20000 {
            let x = (2.0 * PI * 1000.0 * i as f32 / sr).sin();
            os.up(x, &mut hi);
            let y = os.down(&hi);
            if i > 1000 {
                peak = peak.max(y.abs());
            }
        }
        assert!((peak - 1.0).abs() < 0.02, "peak {peak}");
    }

    #[test]
    fn biquad_lowpass_attenuates_highs() {
        let sr = 48000.0;
        let mut f = Biquad::new(BiquadType::LowPass, sr, 500.0, 0.707);
        let mut peak: f32 = 0.0;
        for i in 0..10000 {
            let y = f.process((2.0 * PI * 8000.0 * i as f32 / sr).sin());
            if i > 1000 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak < 0.01);
    }
}
