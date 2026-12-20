//! Physically informed electric-guitar string synthesizer for tests: stiff-string partials
//! f_n = n f0 √(1+Bn²), B scaling with fretted length, plucked-string amplitudes with pick- and
//! pickup-position combs, frequency-dependent damping σ_n = b1 + b3 f_n² (wound strings lose highs
//! faster), two polarisations, pick noise, pickup resonance.

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    pub fn gauss(&mut self) -> f32 {
        (0..4).map(|_| self.next()).sum::<f32>() * 1.732 - 3.464
    }
}

#[derive(Clone, Copy)]
pub struct StringPhys {
    pub open: u8,
    pub b_open: f32,
    pub b1: f32,
    pub b3: f32,
}

#[derive(Clone)]
pub struct Guitar {
    pub strings: [StringPhys; 6],
    pub scale: f32,
    pub pick: f32,
    pub pickup: f32,
    pub pickup_fc: f32,
    pub detune_cents: f32,
    /// Per-partial frequency scatter (cents, σ) from string non-uniformity and bridge coupling.
    pub jitter_cents: f32,
    /// Pitch glide at the attack from tension modulation, cents at full velocity.
    pub glide_cents: f32,
}

impl Guitar {
    pub fn nominal() -> Self {
        let s = |open, b_open, wound: bool| StringPhys { open, b_open, b1: 0.5, b3: if wound { 7.5e-7 } else { 2.0e-7 } };
        Self {
            strings: [
                s(40, 1.6e-4, true),
                s(45, 8.0e-5, true),
                s(50, 3.5e-5, true),
                s(55, 1.1e-4, false),
                s(59, 4.0e-5, false),
                s(64, 1.3e-5, false),
            ],
            scale: 0.648,
            pick: 0.10,
            pickup: 0.10,
            pickup_fc: 4500.0,
            detune_cents: 0.0,
            jitter_cents: 0.0,
            glide_cents: 0.0,
        }
    }

    /// A different guitar/string set: B ±30%, damping ±40%, random pick/pickup position, pickup tone,
    /// tuning, 1.5 cent partial scatter and an attack pitch glide.
    pub fn random(seed: u64) -> Self {
        let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        let mut g = Self::nominal();
        g.jitter_cents = 1.5;
        g.glide_cents = r.range(3.0, 10.0);
        for s in g.strings.iter_mut() {
            s.b_open *= r.range(0.7, 1.3);
            s.b3 *= r.range(0.6, 1.4);
            s.b1 *= r.range(0.6, 1.6);
        }
        g.pick = r.range(0.05, 0.16);
        g.pickup = r.range(0.04, 0.17);
        g.pickup_fc = r.range(3000.0, 6500.0);
        g.detune_cents = r.range(-8.0, 8.0);
        g
    }

    pub fn freq(&self, string: usize, fret: i32) -> f32 {
        let m = self.strings[string].open as f32 + fret as f32 + self.detune_cents / 100.0;
        440.0 * ((m - 69.0) / 12.0).exp2()
    }

    pub fn note(&self, sr: f32, string: usize, fret: i32, secs: f32, vel: f32, seed: u64) -> Vec<f32> {
        self.note_with(sr, string, fret, secs, vel, seed, |_| 0.0)
    }

    /// `bend(t)` in semitones. Peak-normalised to 0.5·vel (DI level).
    pub fn note_with(
        &self,
        sr: f32,
        string: usize,
        fret: i32,
        secs: f32,
        vel: f32,
        seed: u64,
        bend: impl Fn(f32) -> f32,
    ) -> Vec<f32> {
        let st = self.strings[string];
        let mut rng = Rng(seed.wrapping_mul(0x2545F4914F6CDD1D) | 1);
        let n = (sr * secs) as usize;
        let len = self.scale * (-(fret as f32) / 12.0).exp2();
        let f0 = self.freq(string, fret) as f64;
        let b = (st.b_open * (fret as f32 / 6.0).exp2()) as f64;
        let beta = (self.pick / len).min(0.45) as f64;
        let gamma = (self.pickup / len).min(0.45) as f64;
        let b1 = st.b1 as f64 * if fret > 0 { 1.8 } else { 1.0 };
        let fmax = (0.45 * sr).min(11000.0) as f64;
        let pi = std::f64::consts::PI;
        let mut parts: Vec<(f64, f64, f64, f64)> = Vec::new();
        for k in 1..200 {
            let kf = k as f64;
            let fk = kf * f0 * (1.0 + b * kf * kf).sqrt();
            if fk > fmax {
                break;
            }
            let r = fk / self.pickup_fc as f64;
            let pu = 1.0 / ((1.0 - r * r).powi(2) + (r / 2.0).powi(2)).sqrt();
            let amp = (kf * pi * beta).sin() / kf * (kf * pi * gamma).sin() * pu;
            let sigma = b1 + st.b3 as f64 * fk * fk;
            let ph = rng.next() as f64 * 0.3;
            let fk = fk * (rng.gauss() as f64 * self.jitter_cents as f64 / 1200.0).exp2();
            parts.push((fk, amp, sigma, ph));
        }
        let mut out = vec![0.0f32; n];
        let glide = self.glide_cents * vel / 100.0;
        let bend = |t: f32| bend(t) + glide * (-t / 0.06).exp();
        let bent = glide != 0.0 || (0..n).any(|i| bend(i as f32 / sr) != 0.0);
        for &(fk, amp, sigma, ph) in &parts {
            for (pol, a, sg, det) in [(0, 1.0, 1.0, 1.0), (1, 0.3, 1.4, 1.0 + 0.4e-3 * rng.next() as f64)] {
                let _ = pol;
                let g = (-sigma * sg / sr as f64).exp();
                let mut env = amp * a;
                if !bent {
                    let w = 2.0 * pi * fk * det / sr as f64;
                    let (c, s) = (w.cos(), w.sin());
                    let (mut re, mut im) = (ph.cos(), ph.sin());
                    for o in out.iter_mut() {
                        *o += (env * im) as f32;
                        (re, im) = (re * c - im * s, re * s + im * c);
                        env *= g;
                        if env.abs() < 1e-7 {
                            break;
                        }
                    }
                } else {
                    let mut phase = ph;
                    for (i, o) in out.iter_mut().enumerate() {
                        *o += (env * phase.sin()) as f32;
                        let ratio = ((bend(i as f32 / sr) / 12.0) as f64).exp2();
                        phase += 2.0 * pi * fk * det * ratio / sr as f64;
                        env *= g;
                    }
                }
            }
        }
        let mut pk = out.iter().fold(0.0f32, |a, &x| a.max(x.abs())).max(1e-9);
        let nl = (0.004 * sr) as usize;
        let mut prev = 0.0;
        for i in 0..nl.min(n) {
            let w = rng.next() * 2.0 - 1.0;
            let e = (1.0 - i as f32 / nl as f32).powi(2);
            out[i] += (w - prev) * 0.12 * pk * e;
            prev = w;
        }
        pk = out.iter().fold(0.0f32, |a, &x| a.max(x.abs())).max(1e-9);
        let g = 0.5 * vel / pk;
        out.iter_mut().for_each(|x| *x *= g);
        out
    }
}

/// White noise at `noise_db` RMS plus mains hum (fundamental and harmonics) at `hum_db` peak.
pub fn noise_hum(sr: f32, secs: f32, noise_db: f32, hum_db: f32, mains: f32, seed: u64) -> Vec<f32> {
    let mut r = Rng(seed | 1);
    let na = 10f32.powf(noise_db / 20.0) * 1.732;
    let ha = 10f32.powf(hum_db / 20.0);
    (0..(sr * secs) as usize)
        .map(|i| {
            let t = i as f32 / sr;
            let hum: f32 = [(1.0, 1.0), (2.0, 0.5), (3.0, 0.35), (5.0, 0.2)]
                .iter()
                .map(|(h, a)| a * (2.0 * std::f32::consts::PI * mains * h * t).sin())
                .sum();
            (r.next() * 2.0 - 1.0) * na + hum * ha * 0.5
        })
        .collect()
}
