//! String identification from physics: inharmonicity, high-partial damping and timbre, fused with the
//! fretboard constraint into per-string probabilities that refine while the note rings.
//! String index convention everywhere: 0 = low E (6th string), 1 = A, 2 = D, 3 = G, 4 = B, 5 = high e.

use crate::fft::Fft;

pub const STRINGS: usize = 6;
pub const MAX_FRET: i32 = 24;
const MAX_LEN: usize = 4096;
const MAXP: usize = 40;
const CALIB_NOTES: usize = 5;
const SER_PER_STRING: usize = 7;
pub const SER_LEN: usize = 1 + STRINGS * SER_PER_STRING;

/// Per-string physical model. `b_open`: inharmonicity coefficient of the open string; `b3`: frequency
/// squared damping term (1/s/Hz²), much larger on wound strings; `tilt`: partial slope in dB/octave.
#[derive(Clone, Copy, Debug)]
pub struct StringModel {
    pub b_open: f32,
    pub b_lsd: f32,
    pub b3: f32,
    pub b3_lsd: f32,
    pub tilt: f32,
    pub tilt_sd: f32,
    pub calibrated: bool,
}

/// Defaults for a 10-46 nickel set on a 25.5" scale, index 0 = low E (6th string) .. 5 = high e.
/// B = π³ E d⁴ / (64 T L²) with core diameters for the wound strings: the plain G is the stiffest.
pub const DEFAULT_MODELS: [StringModel; STRINGS] = {
    const fn m(b_open: f32, wound: bool) -> StringModel {
        StringModel {
            b_open,
            b_lsd: 0.3,
            b3: if wound { 7.5e-7 } else { 2.0e-7 },
            b3_lsd: 0.9,
            tilt: 0.0,
            tilt_sd: 0.0,
            calibrated: false,
        }
    }
    [m(1.6e-4, true), m(8.0e-5, true), m(3.5e-5, true), m(1.1e-4, false), m(4.0e-5, false), m(1.3e-5, false)]
};

pub const STANDARD_TUNING: [u8; STRINGS] = [40, 45, 50, 55, 59, 64];

#[derive(Clone, Copy)]
struct Partials {
    n: usize,
    freq: [f32; MAXP],
    amp: [f32; MAXP],
}

impl Default for Partials {
    fn default() -> Self {
        Self { n: 0, freq: [0.0; MAXP], amp: [0.0; MAXP] }
    }
}

#[derive(Clone, Copy, Default)]
struct Meas {
    sum_w: f32,
    sum_wv: f32,
    min_se: f32,
}

impl Meas {
    fn add(&mut self, v: f32, se: f32) {
        let w = 1.0 / (se * se).max(1e-30);
        if self.sum_w == 0.0 || se < self.min_se {
            self.min_se = se;
        }
        self.sum_w += w;
        self.sum_wv += w * v;
    }
    fn get(&self) -> Option<(f32, f32)> {
        (self.sum_w > 0.0).then(|| (self.sum_wv / self.sum_w, (1.0 / self.sum_w.sqrt()).max(0.7 * self.min_se)))
    }
}

pub struct StringId {
    sr: f32,
    fft: Fft,
    re: Vec<f32>,
    im: Vec<f32>,
    mag: Vec<f32>,
    pub models: [StringModel; STRINGS],
    pub tuning: [u8; STRINGS],
    pub position_weight: f32,

    active: bool,
    note: i32,
    f0: f32,
    start: u64,
    target_len: usize,
    min_len: usize,
    next_at: u64,
    frames: u32,
    prior: [f32; STRINGS],
    b: Meas,
    tilt: Meas,
    decay: Option<(f32, f32)>,
    first: Option<(u64, Partials)>,
    last_pos: Option<(i32, u64)>,

    calib: Option<u8>,
    calib_samples: Vec<[f32; 3]>,

    pub probs: [f32; STRINGS],
    pub best: Option<u8>,
    pub b_est: f32,
    pub f1: Option<f32>,
    pub last_len: usize,
}

impl StringId {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            fft: Fft::new(2 * MAX_LEN),
            re: vec![0.0; 2 * MAX_LEN],
            im: vec![0.0; 2 * MAX_LEN],
            mag: vec![0.0; MAX_LEN + 1],
            models: DEFAULT_MODELS,
            tuning: STANDARD_TUNING,
            position_weight: 0.5,
            active: false,
            note: 0,
            f0: 0.0,
            start: 0,
            target_len: 0,
            min_len: 0,
            next_at: 0,
            frames: 0,
            prior: [0.0; STRINGS],
            b: Meas::default(),
            tilt: Meas::default(),
            decay: None,
            first: None,
            last_pos: None,
            calib: None,
            calib_samples: Vec::with_capacity(16),
            probs: [0.0; STRINGS],
            best: None,
            b_est: 0.0,
            f1: None,
            last_len: 0,
        }
    }

    pub fn fret(&self, s: usize) -> i32 {
        self.note - self.tuning[s] as i32
    }

    fn feasible(&self, s: usize) -> bool {
        (0..=MAX_FRET).contains(&self.fret(s))
    }

    /// Start a note whose attack began at sample `start`; `now` is the current sample index.
    pub fn begin(&mut self, note: i32, f0: f32, start: u64, now: u64) {
        self.finish(now);
        self.active = true;
        self.note = note;
        self.f0 = f0;
        self.start = start;
        self.target_len = ((7.0 * self.sr / f0) as usize).clamp(256, MAX_LEN);
        self.min_len = ((3.2 * self.sr / f0) as usize).clamp(192, MAX_LEN);
        self.next_at = start + self.min_len as u64;
        self.frames = 0;
        self.b = Meas::default();
        self.tilt = Meas::default();
        self.decay = None;
        self.first = None;
        self.f1 = None;
        let recent = self.last_pos.filter(|&(_, t)| now.saturating_sub(t) < (self.sr * 3.0) as u64);
        for s in 0..STRINGS {
            let f = self.fret(s);
            self.prior[s] = if !self.feasible(s) {
                f32::NEG_INFINITY
            } else {
                let pos = recent.map_or(0.0, |(lf, _)| {
                    let d = if f == 0 { 2.0 } else { (f - lf) as f32 };
                    (0.3 + (-d * d / (2.0 * 4.5 * 4.5)).exp()).ln()
                });
                -0.02 * f as f32 + self.position_weight * pos
            };
        }
        self.fuse();
    }

    /// Whether a spectral frame is due at `now`.
    pub fn due(&self, now: u64) -> bool {
        self.active && now >= self.next_at
    }

    pub fn ambiguous(&self) -> bool {
        (0..STRINGS).filter(|&s| self.feasible(s)).count() > 1
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Analyse the most recent samples: `recent` ends at sample index `now`, oldest first.
    pub fn frame(&mut self, recent: &[f32], now: u64) {
        let len = ((now - self.start) as usize).min(self.target_len).min(recent.len());
        if len < self.min_len {
            return;
        }
        let x = &recent[recent.len() - len..];
        let nfft = (2 * len).next_power_of_two().min(2 * MAX_LEN);
        let ang = 2.0 * std::f64::consts::PI / len as f64;
        let (c, s) = (ang.cos(), ang.sin());
        let (mut wc, mut ws) = (1.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            self.re[i] = v * (0.5 - 0.5 * wc as f32);
            (wc, ws) = (wc * c - ws * s, wc * s + ws * c);
        }
        self.re[len..nfft].fill(0.0);
        self.im[..nfft].fill(0.0);
        self.fft.forward(&mut self.re, &mut self.im, nfft);
        let fmax = (self.sr * 0.45).min(9000.0);
        let kmax = ((fmax * nfft as f32 / self.sr) as usize).min(nfft / 2);
        let norm = 4.0 / len as f32;
        let mut top = -200.0f32;
        for k in 0..=kmax {
            let p = (self.re[k] * self.re[k] + self.im[k] * self.im[k]) * norm * norm;
            self.mag[k] = 10.0 * (p + 1e-20).log10();
            top = top.max(self.mag[k]);
        }
        self.frames += 1;
        self.last_len = len;
        let evidence = self.frames <= 10 && now - self.start < (self.sr * 0.8) as u64;
        self.next_at = now
            + if evidence { (len as u64 / 3).max((self.sr * 0.012) as u64) } else { (self.sr * 0.15) as u64 };
        self.f1 = None;
        let Some((p, (a, c_coef, se_c))) = self.partials(nfft, kmax, top - 75.0) else {
            return;
        };
        let b = c_coef / a;
        self.f1 = Some(a.sqrt());
        let se_b = (se_c / a).max(0.04 * b.abs()).max(1.5e-6);
        if !evidence {
            return;
        }
        self.b.add(b, se_b);

        let (mut sx, mut sy, mut sxx, mut sxy, mut k) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..p.n.min(16) {
            if p.freq[i] > 0.0 {
                let xx = ((i + 1) as f32).log2();
                sx += xx;
                sy += p.amp[i];
                sxx += xx * xx;
                sxy += xx * p.amp[i];
                k += 1.0;
            }
        }
        let den = k * sxx - sx * sx;
        if k >= 4.0 && den > 1e-6 {
            self.tilt.add((k * sxy - sx * sy) / den, 1.5);
        }

        match self.first {
            None => self.first = Some((now, p)),
            Some((t0, ref p0)) => {
                let dt = (now - t0) as f32 / self.sr;
                if dt > 0.05 {
                    self.decay = decay_fit(p0, &p, dt);
                }
            }
        }
        self.fuse();
    }

    /// Track partials n·f1·√(1+Bn²) iteratively and fit (f_n/n)² = a + aB·n² by weighted least squares.
    fn partials(&self, nfft: usize, kmax: usize, floor: f32) -> Option<(Partials, (f32, f32, f32))> {
        let bin = self.sr / nfft as f32;
        let mut p = Partials::default();
        let (mut sw, mut swx, mut swxx, mut swy, mut swxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut xs = [0.0f64; MAXP];
        let mut ys = [0.0f64; MAXP];
        let mut ws = [0.0f64; MAXP];
        let mut count = 0;
        let (mut f1, mut b) = (self.f0 as f64, 0.0f64);
        let mut misses = 0;
        for n in 1..=MAXP {
            let nf = n as f64;
            let pred = nf * f1 * (1.0 + b.max(0.0) * nf * nf).sqrt();
            let kp = pred / bin as f64;
            if kp + 4.0 >= kmax as f64 {
                break;
            }
            let hw = (0.17 * self.f0 as f64 / bin as f64).max(1.5);
            let lo = ((kp - hw).floor().max(1.0) as usize).max(1);
            let hi = ((kp + hw).ceil() as usize).min(kmax - 1);
            if hi <= lo + 1 {
                break;
            }
            let mut kb = lo;
            for k in lo..=hi {
                if self.mag[k] > self.mag[kb] {
                    kb = k;
                }
            }
            let valley = |off: f64| {
                let k = ((kp + off * self.f0 as f64 / bin as f64).round().max(1.0) as usize).min(kmax);
                self.mag[k]
            };
            let pk = self.mag[kb];
            let ok = kb > lo
                && kb < hi
                && pk > floor
                && pk > self.mag[kb - 1]
                && pk >= self.mag[kb + 1]
                && pk - valley(-0.5) > 8.0
                && pk - valley(0.5) > 8.0;
            if !ok {
                misses += 1;
                if misses > 6 {
                    break;
                }
                continue;
            }
            misses = 0;
            let (l, r) = (self.mag[kb - 1], self.mag[kb + 1]);
            let den = l - 2.0 * pk + r;
            let d = if den.abs() > 1e-9 { (0.5 * (l - r) / den).clamp(-0.5, 0.5) } else { 0.0 };
            let f = (kb as f32 + d) * bin;
            p.freq[n - 1] = f;
            p.amp[n - 1] = pk - 0.25 * (l - r) * d;
            p.n = n;
            let x = nf * nf;
            let y = (f as f64 / nf).powi(2);
            let w = x * (((p.amp[n - 1] - floor) / 10.0).clamp(0.5, 4.0)) as f64;
            sw += w;
            swx += w * x;
            swxx += w * x * x;
            swy += w * y;
            swxy += w * x * y;
            xs[count] = x;
            ys[count] = y;
            ws[count] = w;
            count += 1;
            if count == 1 {
                f1 = f as f64 / nf;
            } else if count >= 3 {
                let det = sw * swxx - swx * swx;
                if det > 1e-12 * sw * swxx {
                    let c = (sw * swxy - swx * swy) / det;
                    let a = (swy - c * swx) / sw;
                    if a > 0.0 {
                        f1 = a.sqrt();
                        b = (c / a).clamp(-1e-3, 5e-3);
                    }
                }
            }
        }
        if count < 5 {
            return None;
        }
        let det = sw * swxx - swx * swx;
        if det <= 1e-12 * sw * swxx {
            return None;
        }
        let c = (sw * swxy - swx * swy) / det;
        let a = (swy - c * swx) / sw;
        if a <= 0.0 {
            return None;
        }
        let mut rss = 0.0;
        for i in 0..count {
            let r = ys[i] - (a + c * xs[i]);
            rss += ws[i] * r * r;
        }
        let s2 = rss / (count - 2) as f64;
        let se_c = (s2 * sw / det).sqrt();
        Some((p, (a as f32, c as f32, se_c as f32)))
    }

    fn fuse(&mut self) {
        let mut ll = self.prior;
        let b = self.b.get();
        let tilt = self.tilt.get();
        let use_tilt = (0..STRINGS).all(|s| !self.feasible(s) || self.models[s].tilt_sd > 0.0);
        for s in 0..STRINGS {
            if !ll[s].is_finite() {
                continue;
            }
            let m = &self.models[s];
            let fret = self.fret(s) as f32;
            if let Some((bm, se)) = b {
                ll[s] += log_lik(bm, se, m.b_open * (fret / 6.0).exp2(), m.b_lsd);
            }
            if let Some((dm, se)) = self.decay {
                ll[s] += 0.7 * log_lik(dm, se, m.b3, m.b3_lsd);
            }
            if let (true, Some((t, se))) = (use_tilt, tilt) {
                let sd = (m.tilt_sd * m.tilt_sd + se * se).sqrt();
                let z = (t - m.tilt) / sd;
                ll[s] += -2.0 * (1.0 + z * z / 3.0).ln() - sd.ln();
            }
        }
        let mx = ll.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        if !mx.is_finite() {
            self.probs = [0.0; STRINGS];
            self.best = None;
            return;
        }
        let mut sum = 0.0;
        for s in 0..STRINGS {
            self.probs[s] = if ll[s].is_finite() { (ll[s] - mx).exp() } else { 0.0 };
            sum += self.probs[s];
        }
        let mut best = 0;
        for s in 0..STRINGS {
            self.probs[s] /= sum;
            if self.probs[s] > self.probs[best] {
                best = s;
            }
        }
        self.best = Some(best as u8);
        self.b_est = b.map_or(0.0, |v| v.0);
    }

    /// Close the current note: remember the hand position and feed calibration.
    pub fn finish(&mut self, now: u64) {
        if !self.active {
            return;
        }
        self.active = false;
        if let Some(best) = self.best {
            self.last_pos = Some((self.fret(best as usize), now));
        }
        let Some(target) = self.calib else { return };
        let s = target as usize;
        let Some((bm, se)) = self.b.get() else { return };
        if !self.feasible(s) || bm <= 0.0 || se / bm > 0.25 {
            return;
        }
        let b_open = bm / (self.fret(s) as f32 / 6.0).exp2();
        let b3 = self.decay.filter(|d| d.0 > 0.0 && d.1 < d.0).map_or(f32::NAN, |d| d.0);
        let tilt = self.tilt.get().map_or(f32::NAN, |t| t.0);
        if self.calib_samples.len() < self.calib_samples.capacity() {
            self.calib_samples.push([b_open, b3, tilt]);
        }
        if self.calib_samples.len() >= CALIB_NOTES {
            self.apply_calibration(s);
        }
    }

    fn apply_calibration(&mut self, s: usize) {
        let col = |i: usize, log: bool| -> Option<(f32, f32)> {
            let mut v: Vec<f32> = self
                .calib_samples
                .iter()
                .map(|r| r[i])
                .filter(|x| x.is_finite() && (!log || *x > 0.0))
                .map(|x| if log { x.ln() } else { x })
                .collect();
            if v.len() < 3 {
                return None;
            }
            v.sort_by(|a, b| a.total_cmp(b));
            let med = v[v.len() / 2];
            let mut d: Vec<f32> = v.iter().map(|x| (x - med).abs()).collect();
            d.sort_by(|a, b| a.total_cmp(b));
            Some((med, d[d.len() / 2] * 1.4826))
        };
        let (b, b3, tilt) = (col(0, true), col(1, true), col(2, false));
        let m = &mut self.models[s];
        if let Some((mu, sd)) = b {
            m.b_open = mu.exp();
            m.b_lsd = (sd * 1.3).clamp(0.1, 0.35);
        }
        if let Some((mu, sd)) = b3 {
            m.b3 = mu.exp();
            m.b3_lsd = (sd * 1.3).clamp(0.3, 1.0);
        }
        if let Some((mu, sd)) = tilt {
            m.tilt = mu;
            m.tilt_sd = (sd * 1.3).max(2.0);
        }
        m.calibrated = true;
        self.calib = None;
        self.calib_samples.clear();
    }

    pub fn calibrate(&mut self, string: u8) {
        self.calib = ((string as usize) < STRINGS).then_some(string);
        self.calib_samples.clear();
    }

    pub fn calibrating(&self) -> Option<(u8, f32)> {
        self.calib.map(|s| (s, self.calib_samples.len() as f32 / CALIB_NOTES as f32))
    }

    pub fn serialize(&self) -> Vec<f32> {
        let mut v = Vec::with_capacity(SER_LEN);
        v.push(1.0);
        for m in &self.models {
            v.extend_from_slice(&[m.b_open, m.b_lsd, m.b3, m.b3_lsd, m.tilt, m.tilt_sd, m.calibrated as u8 as f32]);
        }
        v
    }

    pub fn deserialize(&mut self, d: &[f32]) -> bool {
        if d.len() != SER_LEN || d[0] != 1.0 || d.iter().any(|x| !x.is_finite()) {
            return false;
        }
        let mut models = DEFAULT_MODELS;
        for (s, m) in models.iter_mut().enumerate() {
            let r = &d[1 + s * SER_PER_STRING..1 + (s + 1) * SER_PER_STRING];
            if !(1e-7..1e-2).contains(&r[0]) || !(1e-9..1e-4).contains(&r[2]) {
                return false;
            }
            *m = StringModel {
                b_open: r[0],
                b_lsd: r[1].clamp(0.05, 1.0),
                b3: r[2],
                b3_lsd: r[3].clamp(0.1, 2.0),
                tilt: r[4].clamp(-40.0, 20.0),
                tilt_sd: r[5].clamp(0.0, 20.0),
                calibrated: r[6] > 0.5,
            };
        }
        self.models = models;
        true
    }
}

/// Robust (Student-t, ν=3) log-likelihood of a positive quantity measured as `meas ± se` against a
/// model `pred` with log-normal spread `lsd`.
fn log_lik(meas: f32, se: f32, pred: f32, lsd: f32) -> f32 {
    let m = meas.max(0.5 * se).max(1e-8);
    let rel = (se / m).min(1.5);
    let sd = (lsd * lsd + rel * rel).sqrt();
    let z = (m.ln() - pred.max(1e-9).ln()) / sd;
    -2.0 * (1.0 + z * z / 3.0).ln() - sd.ln()
}

/// Fit per-partial decay σ_n = b1 + b3·f_n² between two frames; returns (b3, se).
fn decay_fit(a: &Partials, b: &Partials, dt: f32) -> Option<(f32, f32)> {
    let (mut s, mut sx, mut sxx, mut sy, mut sxy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut pts = [(0.0f64, 0.0f64); MAXP];
    let mut k = 0;
    for i in 0..a.n.min(b.n) {
        if a.freq[i] > 0.0 && b.freq[i] > 0.0 {
            let x = (a.freq[i] as f64).powi(2);
            let y = ((a.amp[i] - b.amp[i]) / (8.686 * dt)) as f64;
            s += 1.0;
            sx += x;
            sxx += x * x;
            sy += y;
            sxy += x * y;
            pts[k] = (x, y);
            k += 1;
        }
    }
    let det = s * sxx - sx * sx;
    if k < 5 || det <= 1e-9 * s * sxx {
        return None;
    }
    let c = (s * sxy - sx * sy) / det;
    let i0 = (sy - c * sx) / s;
    let rss: f64 = pts[..k].iter().map(|(x, y)| (y - i0 - c * x).powi(2)).sum();
    let se = (rss / (k - 2) as f64 * s / det).sqrt();
    Some((c as f32, (se as f32).max(0.15 * (c as f32).abs()).max(2e-8)))
}
