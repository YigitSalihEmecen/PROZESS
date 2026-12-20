//! 4x polyphase oversampler, Kaiser-windowed sinc, lane-parallel so it vectorizes.

use std::f64::consts::PI;

pub const OS: usize = 4;

pub const TPP: usize = 16;
const N: usize = OS * TPP;

pub struct Os4 {
    up_taps: [[f32; OS]; TPP],
    down_taps: [f32; N],
    up_hist: [f32; 2 * TPP],
    up_pos: usize,
    down_hist: [f32; 2 * N],
    down_pos: usize,
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn dot_phases(taps: &[[f32; OS]; TPP], hist: &[f32; TPP]) -> [f32; OS] {
    use std::arch::aarch64::*;
    // SAFETY: NEON is baseline on aarch64; every pointer comes from a fixed-size array of the read width.
    unsafe {
        let mut acc = [vdupq_n_f32(0.0); 4];
        for (t, h) in taps.as_chunks::<4>().0.iter().zip(hist.as_chunks::<4>().0) {
            for (l, a) in acc.iter_mut().enumerate() {
                *a = vfmaq_n_f32(*a, vld1q_f32(t[l].as_ptr()), h[l]);
            }
        }
        let mut out = [0.0; OS];
        vst1q_f32(out.as_mut_ptr(), vaddq_f32(vaddq_f32(acc[0], acc[1]), vaddq_f32(acc[2], acc[3])));
        out
    }
}

#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn dot_phases(taps: &[[f32; OS]; TPP], hist: &[f32; TPP]) -> [f32; OS] {
    let mut acc = [0.0f32; OS];
    for (t, &h) in taps.iter().zip(hist) {
        for p in 0..OS {
            acc[p] += t[p] * h;
        }
    }
    acc
}

#[cfg(target_arch = "aarch64")]
#[inline]
fn dot(a: &[f32; N], b: &[f32; N]) -> f32 {
    use std::arch::aarch64::*;
    // SAFETY: as above; N is a multiple of 16 so every 4-wide read stays inside the arrays.
    unsafe {
        let mut acc = [vdupq_n_f32(0.0); 4];
        for (x, y) in a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0) {
            for (l, a) in acc.iter_mut().enumerate() {
                *a = vfmaq_f32(*a, vld1q_f32(x.as_ptr().add(4 * l)), vld1q_f32(y.as_ptr().add(4 * l)));
            }
        }
        vaddvq_f32(vaddq_f32(vaddq_f32(acc[0], acc[1]), vaddq_f32(acc[2], acc[3])))
    }
}

#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn dot(a: &[f32; N], b: &[f32; N]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl Os4 {
    pub fn new() -> Self {
        let n = N;
        let fc = 0.5 / OS as f64 * 0.94;
        let beta = 8.0;
        let mid = (n - 1) as f64 / 2.0;
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 - mid;
                let sinc = if x.abs() < 1e-9 { 2.0 * fc } else { (2.0 * PI * fc * x).sin() / (PI * x) };
                let r = x / mid;
                sinc * bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / bessel_i0(beta)
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self {
            up_taps: std::array::from_fn(|k| std::array::from_fn(|p| (taps[k * OS + p] * OS as f64) as f32)),
            down_taps: std::array::from_fn(|i| taps[i] as f32),
            up_hist: [0.0; 2 * TPP],
            up_pos: 0,
            down_hist: [0.0; 2 * N],
            down_pos: 0,
        }
    }

    #[inline]
    pub fn up(&mut self, x: f32) -> [f32; OS] {
        self.up_pos = (self.up_pos + TPP - 1) % TPP;
        self.up_hist[self.up_pos] = x;
        self.up_hist[self.up_pos + TPP] = x;
        let hist: &[f32; TPP] = self.up_hist[self.up_pos..self.up_pos + TPP].try_into().unwrap_or(&[0.0; TPP]);
        dot_phases(&self.up_taps, hist)
    }

    #[inline]
    pub fn down(&mut self, input: &[f32; OS]) -> f32 {
        for &x in input {
            self.down_pos = (self.down_pos + N - 1) % N;
            self.down_hist[self.down_pos] = x;
            self.down_hist[self.down_pos + N] = x;
        }
        let hist: &[f32; N] = self.down_hist[self.down_pos..self.down_pos + N].try_into().unwrap_or(&[0.0; N]);
        dot(&self.down_taps, hist)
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
    fn os_speed_and_passband() {
        let mut os = Os4::new();
        let n = 2_000_000;
        let t = std::time::Instant::now();
        let mut acc = 0.0;
        for i in 0..n {
            let hi = os.up(if i & 64 == 0 { 0.5 } else { -0.5 });
            acc += os.down(&hi);
        }
        println!("os4 up+down: {:.1} ns/sample ({acc})", t.elapsed().as_nanos() as f64 / n as f64);

        let sr = 48000.0f64;
        for (f, min_db) in [(1000.0, -0.05), (10000.0, -0.1), (16000.0, -1.0), (19000.0, -3.0)] {
            let mut os = Os4::new();
            let mut e = 0.0f64;
            for i in 0..49000 {
                let hi = os.up((2.0 * PI * f * i as f64 / sr).sin() as f32);
                let y = os.down(&hi) as f64;
                if i >= 1000 {
                    e += y * y;
                }
            }
            let db = (10.0 * (e / 48000.0 * 2.0).log10()) as f32;
            println!("passband {f} Hz: {db:.2} dB");
            assert!(db > min_db && db < 0.05);
        }
    }
}
