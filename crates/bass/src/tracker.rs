//! Low-latency monophonic pitch tracker: YIN on a 4x decimated signal, refined at full rate.

use prozess_core::dsp::{Biquad, BiquadType};

pub struct Tracker {
    dec: usize,
    phase: usize,
    aa: [Biquad; 2],
    dbuf: Vec<f32>,
    dn: usize,
    dpos: usize,
    fbuf: Vec<f32>,
    fnn: usize,
    fpos: usize,
    d: Vec<f32>,
    cum: Vec<f32>,
    zeros: Vec<f32>,
    w: usize,
    min_lag: usize,
    max_lag: usize,
    hop: usize,
    hop_count: usize,
    /// Period in input-rate samples.
    pub period: f32,
    /// Periodicity 0..1 (1 = perfectly periodic single note; chords and noise score lower).
    pub conf: f32,
}

#[inline]
fn sqdiff(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (ca, _) = a.as_chunks::<8>();
    let (cb, _) = b.as_chunks::<8>();
    for (ca, cb) in ca.iter().zip(cb) {
        for k in 0..8 {
            let d = ca[k] - cb[k];
            acc[k] += d * d;
        }
    }
    acc.iter().sum()
}

impl Tracker {
    pub fn new(sr: f32) -> Self {
        let dec = ((sr / 11025.0).round() as usize).max(1);
        let fs = sr / dec as f32;
        let min_lag = ((fs / 1500.0).floor() as usize).max(2);
        let max_lag = (fs / 60.0).ceil() as usize + 2;
        let w = (((fs * 0.0107) as usize) / 8).max(1) * 8;
        let dn = (w + max_lag + 4).next_power_of_two();
        let fnn = ((w + max_lag + 8) * dec).next_power_of_two();
        let fc = (0.4 * fs).min(1800.0);
        Self {
            dec,
            phase: 0,
            aa: [
                Biquad::new(BiquadType::LowPass, sr, fc, 0.5412),
                Biquad::new(BiquadType::LowPass, sr, fc, 1.3066),
            ],
            dbuf: vec![0.0; dn * 2],
            dn,
            dpos: 0,
            fbuf: vec![0.0; fnn * 2],
            fnn,
            fpos: 0,
            d: vec![0.0; max_lag + 2],
            cum: vec![0.0; max_lag + 2],
            zeros: vec![0.0; w],
            w,
            min_lag,
            max_lag,
            hop: 64,
            hop_count: 0,
            period: sr / 110.0,
            conf: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.aa.iter_mut().for_each(Biquad::reset);
        self.dbuf.fill(0.0);
        self.fbuf.fill(0.0);
        self.conf = 0.0;
    }

    /// Analysis window length in input samples.
    pub fn window(&self) -> usize {
        self.w * self.dec
    }

    /// Returns true when a new estimate is ready.
    #[inline]
    pub fn push(&mut self, x: f32) -> bool {
        let y = self.aa[0].process(x);
        let y = self.aa[1].process(y);
        self.fpos = (self.fpos + 1) & (self.fnn - 1);
        self.fbuf[self.fpos] = y;
        self.fbuf[self.fpos + self.fnn] = y;
        self.phase += 1;
        if self.phase < self.dec {
            return false;
        }
        self.phase = 0;
        self.dpos = (self.dpos + 1) & (self.dn - 1);
        self.dbuf[self.dpos] = y;
        self.dbuf[self.dpos + self.dn] = y;
        self.hop_count += 1;
        if self.hop_count < self.hop {
            return false;
        }
        self.hop_count = 0;
        self.analyze();
        true
    }

    fn analyze(&mut self) {
        let (w, maxl, minl) = (self.w, self.max_lag, self.min_lag);
        let n = w + maxl;
        let end = self.dpos + self.dn + 1;
        let s = &self.dbuf[end - n..end];
        let cur = &s[maxl..];
        let energy = sqdiff(cur, &self.zeros) / w as f32;
        if energy < 1.5e-6 {
            self.conf = 0.0;
            return;
        }
        let mut run = 0.0;
        let mut best = None;
        self.cum[0] = 0.0;
        for tau in 1..=maxl {
            let raw = sqdiff(cur, &s[maxl - tau..n - tau]);
            run += raw;
            self.d[tau] = raw;
            self.cum[tau] = run;
            // cmndf(t) = d(t) * t / cum(t); compared without dividing.
            let (pt, pr, pc) = ((tau - 1) as f32, self.d[tau - 1], self.cum[tau - 1]);
            if tau > minl && pr * pt < 0.18 * pc && raw * tau as f32 * pc >= pr * pt * run {
                best = Some(tau - 1);
                break;
            }
        }
        let cm = |t: usize| if self.cum[t] > 1e-12 { self.d[t] * t as f32 / self.cum[t] } else { 1.0 };
        let tau = best.unwrap_or_else(|| {
            let mut m = minl;
            let mut mv = cm(minl);
            for t in minl + 1..maxl {
                let v = cm(t);
                if v < mv {
                    m = t;
                    mv = v;
                }
            }
            m
        });
        let conf = (1.0 - cm(tau)).clamp(0.0, 1.0);
        let (a, b, c) = (cm(tau - 1), cm(tau), cm(tau + 1));
        let den = a - 2.0 * b + c;
        let off = if den > 1e-9 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let coarse = (tau as f32 + off) * self.dec as f32;
        self.conf = conf;
        self.period = self.refine(coarse);
    }

    /// Local search of the squared-difference minimum at full rate around the coarse lag.
    fn refine(&self, coarse: f32) -> f32 {
        if self.dec == 1 {
            return coarse;
        }
        let k0 = coarse.round() as usize;
        let lo = k0.saturating_sub(2).max(2);
        let hi = k0 + 2;
        let wf = self.w * self.dec;
        let nf = wf + hi;
        if nf > self.fnn {
            return coarse;
        }
        let end = self.fpos + self.fnn + 1;
        let s = &self.fbuf[end - nf..end];
        let cur = &s[nf - wf..];
        let mut dd = [0.0f32; 8];
        for (j, k) in (lo..=hi).enumerate() {
            dd[j] = sqdiff(cur, &s[nf - wf - k..nf - k]);
        }
        let cnt = hi - lo + 1;
        let mut m = 0;
        for j in 1..cnt {
            if dd[j] < dd[m] {
                m = j;
            }
        }
        if m == 0 || m + 1 >= cnt {
            return coarse;
        }
        let (a, b, c) = (dd[m - 1], dd[m], dd[m + 1]);
        let den = a - 2.0 * b + c;
        let off = if den > 1e-12 { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 };
        (lo + m) as f32 + off
    }
}
