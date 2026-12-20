//! Speaker cabinets: magnitude models turned into minimum-phase IRs at init, run as direct FIR.

use prozess_core::MAX_BLOCK;
use std::f64::consts::PI;

pub const MIC_POS: usize = 5;

struct Cab {
    hp_hz: f64,
    hp_q: f64,
    /// Open-back low cancellation (dB below ~150 Hz) and rear-wave comb delay.
    open: f64,
    lp_center: f64,
    lp_edge: f64,
    lp_order: i32,
    /// (Hz, dB, Q)
    peaks: &'static [(f64, f64, f64)],
    /// Cone-mode ripple depth (dB) and seed.
    ripple: f64,
    seed: u64,
    /// Multi-driver interference delay (ms), 0 = single speaker.
    spread_ms: f64,
}

const CABS: [Cab; 4] = [
    Cab {
        hp_hz: 80.0,
        hp_q: 0.9,
        open: 4.0,
        lp_center: 5400.0,
        lp_edge: 3400.0,
        lp_order: 4,
        peaks: &[(500.0, -1.5, 0.9), (1250.0, 2.0, 1.1), (3100.0, 4.0, 2.2), (4300.0, -3.0, 3.0)],
        ripple: 1.2,
        seed: 0x1a2b,
        spread_ms: 0.0,
    },
    Cab {
        hp_hz: 75.0,
        hp_q: 1.0,
        open: 3.0,
        lp_center: 5600.0,
        lp_edge: 3800.0,
        lp_order: 4,
        peaks: &[(320.0, -1.0, 1.0), (2200.0, 3.0, 1.6), (3400.0, -4.0, 3.0), (4800.0, 3.0, 3.0)],
        ripple: 1.0,
        seed: 0x77e1,
        spread_ms: 0.09,
    },
    Cab {
        hp_hz: 98.0,
        hp_q: 1.6,
        open: 0.0,
        lp_center: 5300.0,
        lp_edge: 3000.0,
        lp_order: 5,
        peaks: &[(450.0, -2.5, 0.8), (2400.0, 5.0, 1.6), (3600.0, -6.0, 4.0), (4600.0, 3.0, 3.0)],
        ripple: 1.5,
        seed: 0x4c12,
        spread_ms: 0.13,
    },
    Cab {
        hp_hz: 90.0,
        hp_q: 1.0,
        open: 3.5,
        lp_center: 6000.0,
        lp_edge: 4200.0,
        lp_order: 3,
        peaks: &[(800.0, 1.0, 1.0), (1500.0, 2.0, 1.4), (3000.0, 3.5, 2.0), (5200.0, 2.0, 2.5)],
        ripple: 1.3,
        seed: 0x9d03,
        spread_ms: 0.07,
    },
];
pub const CAB_COUNT: usize = 4;

fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
    if inverse {
        let s = 1.0 / n as f64;
        re.iter_mut().for_each(|x| *x *= s);
        im.iter_mut().for_each(|x| *x *= s);
    }
}

fn peak_db(f: f64, f0: f64, db: f64, q: f64) -> f64 {
    let x = (f / f0).ln() * q * 2.5;
    db / (1.0 + x * x)
}

fn magnitude_db(cab: &Cab, f: f64, mic: f64, ripples: &[(f64, f64, f64)]) -> f64 {
    let w = f / cab.hp_hz;
    let hp = w * w / ((1.0 - w * w).powi(2) + (w / cab.hp_q).powi(2)).sqrt();
    let mut db = 20.0 * hp.max(1e-6).log10();
    if cab.open > 0.0 {
        db -= cab.open / (1.0 + (f / 150.0).powi(2));
        let tau = 1.1e-3;
        let g = 0.22;
        let c = (1.0 + g * g + 2.0 * g * (2.0 * PI * f * tau).cos()).sqrt();
        db += 20.0 * c.log10() * (1.0 / (1.0 + (f / 1500.0).powi(2)));
    }
    if cab.spread_ms > 0.0 {
        let c = (0.5 + 0.5 * (PI * f * cab.spread_ms * 1e-3).cos().abs()).max(0.05);
        db += 20.0 * c.log10() * mic.mul_add(-0.5, 1.0);
    }
    let lp = cab.lp_center * (cab.lp_edge / cab.lp_center).powf(mic);
    db -= 10.0 * (1.0 + (f / lp).powi(2 * cab.lp_order)).log10();
    for &(f0, g, q) in cab.peaks {
        let g = if f0 > 2000.0 { g * (1.0 - 0.6 * mic) } else { g };
        db += peak_db(f, f0, g, q);
    }
    for &(f0, g, q) in ripples {
        db += peak_db(f, f0, g, q);
    }
    db += 1.5 * mic * peak_db(f, 180.0, 1.0, 0.6);
    db
}

fn design(cab: &Cab, mic: f64, sr: f64, len: usize) -> Vec<f32> {
    let n = 8192;
    let mut rng = cab.seed;
    let mut rnd = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng >> 11) as f64 / (1u64 << 53) as f64
    };
    let ripples: Vec<(f64, f64, f64)> = (0..14)
        .map(|_| (300.0 * 20f64.powf(rnd()), cab.ripple * (2.0 * rnd() - 1.0), 3.0 + 6.0 * rnd()))
        .collect();
    let mut re = vec![0.0; n];
    let mut im = vec![0.0; n];
    for k in 0..=n / 2 {
        let f = (k as f64 * sr / n as f64).max(1.0);
        let db = magnitude_db(cab, f, mic, &ripples).max(-100.0);
        re[k] = db / 20.0 * std::f64::consts::LN_10;
        if k > 0 && k < n / 2 {
            re[n - k] = re[k];
        }
    }
    fft(&mut re, &mut im, true);
    for i in 1..n / 2 {
        re[i] *= 2.0;
    }
    for i in n / 2 + 1..n {
        re[i] = 0.0;
    }
    im.fill(0.0);
    fft(&mut re, &mut im, false);
    for k in 0..n {
        let m = re[k].exp();
        let (s, c) = im[k].sin_cos();
        re[k] = m * c;
        im[k] = m * s;
    }
    fft(&mut re, &mut im, true);
    let fade = len / 4;
    let mut h: Vec<f64> = (0..len)
        .map(|i| {
            let w = if i + fade >= len { 0.5 + 0.5 * (PI * (i + fade - len) as f64 / fade as f64).cos() } else { 1.0 };
            re[i] * w
        })
        .collect();
    // Normalize power over the guitar band so every cab and mic position sits at similar loudness.
    let mut hr = vec![0.0; n];
    let mut hi = vec![0.0; n];
    hr[..len].copy_from_slice(&h);
    fft(&mut hr, &mut hi, false);
    let (mut acc, mut cnt) = (0.0, 0.0);
    for k in 1..n / 2 {
        let f = k as f64 * sr / n as f64;
        if (100.0..4000.0).contains(&f) {
            acc += (hr[k] * hr[k] + hi[k] * hi[k]) / f;
            cnt += 1.0 / f;
        }
    }
    let g = 1.0 / (acc / cnt).sqrt().max(1e-9);
    h.iter_mut().for_each(|x| *x *= g);
    h.into_iter().map(|x| x as f32).collect()
}

/// Cab FIR with mic-position morphing and click-free cab switching.
pub struct CabSim {
    len: usize,
    /// irs[cab][mic position], each time-reversed.
    irs: Vec<Vec<Vec<f32>>>,
    work: [Vec<f32>; 2],
    work_cab: [usize; 2],
    work_mic: [f32; 2],
    hist: Vec<f32>,
    cur: usize,
    fade: f32,
    fade_step: f32,
    pub off_gain: f32,
}

#[inline]
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (ca, cb) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for k in 0..8 {
            acc[k] += ca[k] * cb[k];
        }
    }
    (acc[0] + acc[4]) + (acc[1] + acc[5]) + (acc[2] + acc[6]) + (acc[3] + acc[7])
}

impl CabSim {
    pub fn new(sr: f32) -> Self {
        let len = if sr > 50_000.0 { 1024 } else { 512 };
        let irs = CABS
            .iter()
            .map(|c| {
                (0..MIC_POS)
                    .map(|m| {
                        let mut h = design(c, m as f64 / (MIC_POS - 1) as f64, sr as f64, len);
                        h.reverse();
                        h
                    })
                    .collect()
            })
            .collect();
        Self {
            len,
            irs,
            work: [vec![0.0; len], vec![0.0; len]],
            work_cab: [usize::MAX; 2],
            work_mic: [-1.0; 2],
            hist: vec![0.0; len + MAX_BLOCK],
            cur: 0,
            fade: 1.0,
            fade_step: 1.0 / (0.03 * sr),
            off_gain: 0.6,
        }
    }

    fn build(&mut self, slot: usize, cab: usize, mic: f32) {
        if cab == 0 || (self.work_cab[slot] == cab && (self.work_mic[slot] - mic).abs() < 1e-4) {
            self.work_cab[slot] = cab;
            return;
        }
        let Some(set) = self.irs.get(cab - 1) else { return };
        let p = mic.clamp(0.0, 1.0) * (MIC_POS - 1) as f32;
        let j = (p as usize).min(MIC_POS - 2);
        let f = p - j as f32;
        let (a, b) = (&set[j], &set[j + 1]);
        for ((w, x), y) in self.work[slot].iter_mut().zip(a).zip(b) {
            *w = x + (y - x) * f;
        }
        self.work_cab[slot] = cab;
        self.work_mic[slot] = mic;
    }

    pub fn reset(&mut self) {
        self.hist.fill(0.0);
    }

    #[inline]
    fn out(&self, slot: usize, i: usize) -> f32 {
        if self.work_cab[slot] == 0 {
            return self.hist.get(i + self.len - 1).copied().unwrap_or(0.0) * self.off_gain;
        }
        match self.hist.get(i..i + self.len) {
            Some(h) => dot(&self.work[slot], h),
            None => 0.0,
        }
    }

    /// `cab`: 0 = off, 1.. = cabinet. `buf` in place, len <= MAX_BLOCK.
    pub fn process(&mut self, cab: usize, mic: f32, buf: &mut [f32]) {
        let n = buf.len().min(MAX_BLOCK);
        let cab = cab.min(CAB_COUNT);
        if self.fade >= 1.0 && cab != self.work_cab[self.cur] {
            if self.work_cab[self.cur] != usize::MAX {
                self.cur ^= 1;
                self.fade = 0.0;
            }
            self.work_cab[self.cur] = usize::MAX;
            self.build(self.cur, cab, mic);
        } else {
            let c = self.work_cab[self.cur];
            self.build(self.cur, c, mic);
        }
        let prev = self.cur ^ 1;
        if self.fade < 1.0 {
            let c = self.work_cab[prev];
            self.build(prev, c, mic);
        }
        let l1 = self.len - 1;
        self.hist[l1..l1 + n].copy_from_slice(&buf[..n]);
        for i in 0..n {
            let y = self.out(self.cur, i);
            buf[i] = if self.fade < 1.0 {
                self.fade = (self.fade + self.fade_step).min(1.0);
                y * self.fade + self.out(prev, i) * (1.0 - self.fade)
            } else {
                y
            };
        }
        self.hist.copy_within(n..n + l1, 0);
    }
}
