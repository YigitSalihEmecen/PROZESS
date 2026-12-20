//! Real-time guitar-to-MIDI: monophonic pitch tracking with onset detection, plus identification of the
//! string a note is played on, independent of pitch (inharmonicity, damping, timbre, fretboard).
//!
//! String index convention everywhere (`Event`, `State`, `calibrate`): 0 = low E (6th string), 1 = A,
//! 2 = D, 3 = G, 4 = B, 5 = high e.

mod fft;
mod mpm;
mod string_id;
#[cfg(test)]
mod synth;
#[cfg(test)]
mod tests;

use mpm::{Mpm, MAX_WINDOW};
use prozess_core::dsp::{Biquad, BiquadType};
use string_id::{StringId, MAX_FRET, STRINGS};
pub use string_id::{StringModel, DEFAULT_MODELS, STANDARD_TUNING};

/// `string`: 0 = low E (6th) .. 5 = high e. `velocity` and `Expression` are 0..1. `PitchBend` is the
/// current pitch relative to the sounding note, in semitones (unbounded; clip to your bend range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    NoteOn { note: u8, velocity: f32, string: u8, freq: f32 },
    NoteOff { note: u8, string: u8 },
    PitchBend { semitones: f32 },
    Expression(f32),
}

/// Snapshot for the UI. `string`/`string_probs` index: 0 = low E (6th) .. 5 = high e.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    /// Tracked fundamental in Hz (includes bends).
    pub freq: f32,
    /// Fractional MIDI note of the tracked pitch (includes bends).
    pub note: f32,
    pub string: Option<u8>,
    pub string_probs: [f32; 6],
    /// Pitch clarity 0..1 (normalised autocorrelation peak).
    pub confidence: f32,
    /// Linear RMS input level after the hum filter.
    pub level: f32,
    pub active: bool,
    pub velocity: f32,
    /// Fret of the sounding note on the most likely string.
    pub fret: Option<u8>,
    /// Measured inharmonicity coefficient B of the current note (0 until measured).
    pub inharmonicity: f32,
    /// String being calibrated, if any, and progress 0..1.
    pub calibrating: Option<u8>,
    pub calibration_progress: f32,
    /// MIDI note of the sounding NoteOn, if any.
    pub midi_note: Option<u8>,
}

struct Ring {
    buf: Vec<f32>,
    mask: usize,
    count: u64,
}

impl Ring {
    fn new(len: usize) -> Self {
        let len = len.next_power_of_two();
        Self { buf: vec![0.0; len], mask: len - 1, count: 0 }
    }
    fn push(&mut self, x: f32) {
        let i = self.count as usize & self.mask;
        self.buf[i] = x;
        self.count += 1;
    }
    /// Linearly interpolated read at absolute sample position `pos` (0 outside the stored history).
    fn read(&self, pos: f64) -> f32 {
        let i = pos.floor();
        let fr = (pos - i) as f32;
        let i = i as i64;
        let (count, len) = (self.count as i64, self.buf.len() as i64);
        if i < 0 || i + 1 >= count || count - i > len {
            return 0.0;
        }
        let a = self.buf[i as usize & self.mask];
        let b = self.buf[(i + 1) as usize & self.mask];
        a + (b - a) * fr
    }
    /// Copy the newest `n` samples, oldest first, into `out[..n]`.
    fn last(&self, n: usize, out: &mut [f32]) {
        let n = n.min(self.buf.len()).min(out.len());
        let start = self.count as usize - n.min(self.count as usize);
        let lead = n - (self.count as usize - start);
        out[..lead].fill(0.0);
        for (k, o) in out[lead..n].iter_mut().enumerate() {
            *o = self.buf[(start + k) & self.mask];
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Idle,
    Acquire,
    Active,
}

const HIST: usize = 6;
const CUR_HIST: usize = 64;
const RINGING: usize = 3;

pub struct Detector {
    sr: f32,
    dec: usize,
    rate: f32,
    hop: usize,
    hp: [Biquad; 2],
    lp: [Biquad; 2],
    hf: Biquad,
    raw: Ring,
    low: Ring,
    dcount: usize,
    phase: usize,
    e_bb: f32,
    e_hf: f32,
    peak: f32,
    hist_bb: [f32; HIST],
    hist_hf: [f32; HIST],
    nf_bb: f32,
    nf_hf: f32,
    env: f32,
    hop_idx: u64,
    last_onset: u64,
    mode: Mode,

    acq_low: u64,
    acq_raw: u64,
    acq_hop: u64,
    acq_prev: f32,
    acq_peak: f32,
    acq_old: f32,
    env_prev: f32,

    active: bool,
    on_sent: bool,
    pending_on: Option<u64>,
    note: u8,
    string: u8,
    freq: f32,
    velocity: f32,
    note_peak: f32,
    note_hop: u64,
    cur: f32,
    last_est: f32,
    last_bend: f32,
    last_expr: f32,
    lost: u32,
    jump: Option<(f32, u32)>,
    clarity: f32,
    corr: f32,
    corr_frames: u32,
    cur_hist: [f32; CUR_HIST],
    r_base: f32,
    r_count: u32,

    mpm: Mpm,
    sid: StringId,
    scratch_low: Vec<f32>,
    scratch_comb: Vec<f32>,
    scratch_tmp: Vec<f32>,
    ringing: [(f32, u64); RINGING],
    scratch_raw: Vec<f32>,

    gate_db: f32,
    clarity_thr: f32,
    bend_range: f32,
    a4: f32,
    string_wait: u64,
    f_lo: f32,
    f_hi: f32,
    state: State,
}

fn butter4(kind: BiquadType, sr: f32, f: f32) -> [Biquad; 2] {
    [Biquad::new(kind, sr, f, 0.5412), Biquad::new(kind, sr, f, 1.3066)]
}

impl Detector {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.clamp(8000.0, 384_000.0);
        let dec = ((sr / 22050.0).round() as usize).max(1);
        let mut d = Self {
            sr,
            dec,
            rate: sr / dec as f32,
            hop: 64 * dec,
            hp: butter4(BiquadType::HighPass, sr, 55.0),
            lp: butter4(BiquadType::LowPass, sr, 4000.0),
            hf: Biquad::new(BiquadType::HighPass, sr, 2000.0, 0.707),
            raw: Ring::new(8192 * dec.max(1)),
            low: Ring::new(2048),
            dcount: 0,
            phase: 0,
            e_bb: 0.0,
            e_hf: 0.0,
            peak: 0.0,
            hist_bb: [-140.0; HIST],
            hist_hf: [-140.0; HIST],
            nf_bb: -140.0,
            nf_hf: -140.0,
            env: 0.0,
            hop_idx: 1 << 20,
            last_onset: 0,
            mode: Mode::Idle,
            acq_low: 0,
            acq_raw: 0,
            acq_hop: 0,
            acq_prev: f32::NAN,
            acq_peak: 0.0,
            acq_old: 0.0,
            env_prev: 0.0,
            active: false,
            on_sent: false,
            pending_on: None,
            note: 0,
            string: 0,
            freq: 0.0,
            velocity: 0.0,
            note_peak: 1e-6,
            note_hop: 0,
            cur: 0.0,
            last_est: 0.0,
            last_bend: 0.0,
            last_expr: 1.0,
            lost: 0,
            jump: None,
            clarity: 0.0,
            corr: 0.0,
            corr_frames: 0,
            cur_hist: [0.0; CUR_HIST],
            r_base: 0.15,
            r_count: 0,
            mpm: Mpm::new(),
            sid: StringId::new(sr),
            scratch_low: vec![0.0; MAX_WINDOW],
            scratch_comb: vec![0.0; 2048],
            scratch_tmp: vec![0.0; 2048],
            ringing: [(0.0, 0); RINGING],
            scratch_raw: vec![0.0; 4096],
            gate_db: -62.0,
            clarity_thr: 0.82,
            bend_range: 3.5,
            a4: 440.0,
            string_wait: (0.03 * sr) as u64,
            f_lo: 0.0,
            f_hi: 0.0,
            state: State::default(),
        };
        d.update_range();
        d
    }

    fn update_range(&mut self) {
        let lo = *self.sid.tuning.iter().min().unwrap_or(&40) as f32;
        let hi = *self.sid.tuning.iter().max().unwrap_or(&64) as f32;
        self.f_lo = self.hz(lo - 2.5);
        self.f_hi = self.hz(hi + MAX_FRET as f32 + 1.0).min(self.rate * 0.2);
    }

    fn midi(&self, f: f32) -> f32 {
        69.0 + 12.0 * (f.max(1e-3) / self.a4).log2()
    }

    fn hz(&self, m: f32) -> f32 {
        self.a4 * ((m - 69.0) / 12.0).exp2()
    }

    /// Input sensitivity 0..1 (default 0.55): higher opens the gate for quieter playing.
    pub fn set_sensitivity(&mut self, s: f32) {
        self.gate_db = -80.0 + (1.0 - s.clamp(0.0, 1.0)) * 40.0;
    }

    /// Open-string MIDI notes, low E first (standard: 40, 45, 50, 55, 59, 64).
    pub fn set_tuning(&mut self, open: [u8; 6]) {
        self.sid.tuning = open;
        self.update_range();
    }

    /// Concert pitch reference (default 440 Hz).
    pub fn set_reference(&mut self, a4: f32) {
        self.a4 = a4.clamp(400.0, 480.0);
        self.update_range();
    }

    /// Continuous glides beyond this many semitones become a new note (default 3.5).
    pub fn set_bend_range(&mut self, semitones: f32) {
        self.bend_range = semitones.clamp(0.5, 24.0);
    }

    /// When a pitch is playable on several strings, hold NoteOn until the first spectral string
    /// measurement, at most `ms` (default 30; in practice it adds ~1 ms on average). 0 sends NoteOn at
    /// pitch lock with the string guessed from fretboard and hand position. `State` keeps refining.
    pub fn set_string_wait_ms(&mut self, ms: f32) {
        self.string_wait = (ms.clamp(0.0, 200.0) * 0.001 * self.sr) as u64;
    }

    /// How strongly the previous note's fret position biases string choice, 0..1 (default 0.5).
    pub fn set_position_prior(&mut self, w: f32) {
        self.sid.position_weight = w.clamp(0.0, 1.0);
    }

    pub fn process(&mut self, input: &[f32], emit: &mut dyn FnMut(Event)) {
        for &x in input {
            let x = if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
            let y0 = self.hp[0].process(x);
            let y = self.hp[1].process(y0);
            self.raw.push(y);
            let z0 = self.lp[0].process(y);
            let z = self.lp[1].process(z0);
            self.dcount += 1;
            if self.dcount >= self.dec {
                self.dcount = 0;
                self.low.push(z);
            }
            self.e_bb += y * y;
            let h = self.hf.process(y);
            self.e_hf += h * h;
            self.peak = self.peak.max(y.abs());
            self.phase += 1;
            if self.phase >= self.hop {
                self.phase = 0;
                self.analyze(emit);
            }
        }
    }

    fn analyze(&mut self, emit: &mut dyn FnMut(Event)) {
        self.hop_idx += 1;
        let n = self.hop as f32;
        let lb = 10.0 * (self.e_bb / n + 1e-14).log10();
        let lh = 10.0 * (self.e_hf / n + 1e-14).log10();
        let rms = (self.e_bb / n).sqrt();
        let peak = self.peak;
        self.e_bb = 0.0;
        self.e_hf = 0.0;
        self.peak = 0.0;
        if !lb.is_finite() || !lh.is_finite() {
            self.reset_filters();
            return;
        }

        let dt = n / self.sr;
        let rise = if self.mode == Mode::Idle { 3.0 * dt } else { 0.0 };
        self.nf_bb = if lb < self.nf_bb { lb } else { self.nf_bb + rise };
        self.nf_hf = if lh < self.nf_hf { lh } else { self.nf_hf + rise };
        let gate = self.gate_db.max(self.nf_bb + 9.0);
        let rel = (-dt / 0.03).exp();
        self.env_prev = self.env;
        self.env = if rms > self.env { rms } else { self.env * rel + rms * (1.0 - rel) };

        let ref_b = self.hist_bb.iter().cloned().fold(f32::MIN, f32::max);
        let ref_h = self.hist_hf.iter().cloned().fold(f32::MIN, f32::max);
        let refractory = (0.03 / dt) as u64;
        let settled = (self.hop_idx - self.note_hop) as f32 * (self.hop / self.dec) as f32
            > 3.0 * self.rate / self.hz(self.cur) + 64.0;
        let resid = if self.mode == Mode::Active && settled {
            self.periodicity_residual()
        } else {
            0.0
        };
        let repick = self.r_count >= 5 && resid > 0.4 && resid > 2.5 * self.r_base && lb >= ref_b - 2.0;
        let onset = self.hop_idx - self.last_onset >= refractory
            && lb > gate + 3.0
            && ((lh - ref_h > 9.0 && lh > self.nf_hf + 15.0) || lb - ref_b > 6.0 || repick);
        if self.mode == Mode::Active && !onset && resid > 0.0 {
            self.r_base = if self.r_count == 0 { resid } else { self.r_base + 0.15 * (resid - self.r_base) };
            self.r_count += 1;
        }
        self.hist_bb.rotate_right(1);
        self.hist_hf.rotate_right(1);
        self.hist_bb[0] = lb;
        self.hist_hf[0] = lh;
        if onset {
            self.last_onset = self.hop_idx;
        }

        match self.mode {
            Mode::Idle => {
                if onset {
                    self.start_acquire(peak);
                }
            }
            Mode::Acquire => {
                self.acq_peak = self.acq_peak.max(peak);
                if onset && self.hop_idx - self.acq_hop >= 4 {
                    self.start_acquire(peak);
                } else if let Some(f) = self.try_lock() {
                    self.lock(f, emit);
                } else if (self.hop_idx - self.acq_hop) as f32 * dt > 0.12 {
                    self.mode = if self.active { Mode::Active } else { Mode::Idle };
                }
            }
            Mode::Active => {
                if onset {
                    self.start_acquire(peak);
                } else {
                    self.track(gate, emit);
                }
            }
        }
        if self.active {
            self.cur_hist[self.hop_idx as usize % CUR_HIST] = self.cur;
        }
        if self.active && self.mode != Mode::Idle {
            if self.sid.due(self.raw.count) {
                let len = self.scratch_raw.len();
                self.raw.last(len, &mut self.scratch_raw);
                self.sid.frame(&self.scratch_raw, self.raw.count);
                let fresh = self.sid.frames() > self.corr_frames;
                self.corr_frames = self.sid.frames();
                if let (true, Some(f1)) = (fresh, self.sid.f1) {
                    // MPM reads stiff strings sharp (stretched partials); the partial fit gives the true
                    // fundamental. Compare it with the mean tracked pitch over the same window.
                    let hops = (self.sid.last_len / self.hop).clamp(1, CUR_HIST) as u64;
                    let hops = hops.min(self.hop_idx - self.note_hop + 1);
                    let mean = (0..hops).map(|k| self.cur_hist[((self.hop_idx - k) as usize) % CUR_HIST]).sum::<f32>()
                        / hops as f32;
                    let target = mean - self.midi(f1);
                    if target.abs() < 0.6 {
                        self.corr = if self.corr_frames <= 1 { target } else { 0.5 * self.corr + 0.5 * target };
                    }
                }
            }
            if let Some(deadline) = self.pending_on {
                if self.sid.frames() > 0 || self.raw.count >= deadline {
                    self.send_on(emit);
                }
            }
        }
        self.update_state();
    }

    fn reset_filters(&mut self) {
        for b in self.hp.iter_mut().chain(self.lp.iter_mut()) {
            b.reset();
        }
        self.hf.reset();
    }

    fn start_acquire(&mut self, peak: f32) {
        self.mode = Mode::Acquire;
        self.acq_low = self.low.count.saturating_sub((self.hop / self.dec) as u64);
        self.acq_raw = self.raw.count.saturating_sub(self.hop as u64);
        self.acq_hop = self.hop_idx;
        self.acq_prev = f32::NAN;
        self.acq_peak = peak;
        self.acq_old = if self.active { self.env_prev } else { 0.0 };
    }

    fn tau_range(&self, w: usize) -> (usize, usize) {
        let tmin = (self.rate / self.f_hi).floor().max(2.0) as usize;
        let tmax = ((self.rate / self.f_lo).ceil() as usize).min((w as f32 * 0.77) as usize);
        (tmin, tmax)
    }

    /// Energy of x[n] - x[n-T] relative to the signal, over the last hop, with T the current period:
    /// near 0 while a string rings, jumps when a new pick breaks the periodicity (same pitch or not).
    fn periodicity_residual(&self) -> f32 {
        let t = (self.rate / self.hz(self.cur)) as f64;
        let n = ((self.hop / self.dec) as u64).max(t.ceil() as u64);
        let end = self.low.count;
        let (mut er, mut ex) = (0.0f32, 0.0f32);
        for idx in end.saturating_sub(n)..end {
            let x = self.low.read(idx as f64);
            let d = self.low.read(idx as f64 - t);
            er += (x - d) * (x - d);
            ex += x * x + d * d;
        }
        er / (ex + 1e-12)
    }

    /// Notes still ringing when a new one is picked: cancel each with a comb at its period, so the
    /// acquisition window holds mostly the new note. A stage that removes most of the energy means the
    /// new note shares that pitch, so it is skipped. Returns the length of the result in `scratch_comb`
    /// (the window is its last `w` samples), or None if nothing was cancelled.
    fn cancel_ringing(&mut self, w: usize) -> Option<usize> {
        let mut periods = [0.0f64; 1 + RINGING];
        periods[0] = (self.rate / self.hz(self.cur)) as f64;
        let mut np = 1;
        let max_age = (2.5 * self.sr / self.hop as f32) as u64;
        for k in 0..RINGING {
            let t = self.ringing[k].0 as f64;
            let fresh = self.hop_idx - self.ringing[k].1 < max_age;
            if t > 0.0 && fresh && periods[..np].iter().all(|&q| (t / q - 1.0).abs() > 0.03) {
                periods[np] = t;
                np += 1;
            }
        }
        let margin: usize = periods[..np].iter().map(|t| t.ceil() as usize + 2).sum();
        let n = w + margin;
        if n > self.scratch_comb.len() || n as u64 > self.low.count || n > self.low.buf.len() {
            return None;
        }
        self.low.last(n, &mut self.scratch_comb);
        let energy = |b: &[f32]| b[n - w..n].iter().map(|v| v * v).sum::<f32>();
        let mut applied = false;
        for &t in &periods[..np] {
            let before = energy(&self.scratch_comb);
            for i in 0..n {
                let pos = i as f64 - t;
                let d = if pos < 0.0 {
                    0.0
                } else {
                    let k = pos as usize;
                    let fr = (pos - k as f64) as f32;
                    self.scratch_comb[k] + (self.scratch_comb[(k + 1).min(n - 1)] - self.scratch_comb[k]) * fr
                };
                self.scratch_tmp[i] = self.scratch_comb[i] - d;
            }
            if energy(&self.scratch_tmp) > 0.3 * before {
                std::mem::swap(&mut self.scratch_comb, &mut self.scratch_tmp);
                applied = true;
            }
        }
        applied.then_some(n)
    }

    fn try_lock(&mut self) -> Option<f32> {
        let avail = (self.low.count - self.acq_low) as usize;
        let w = avail.min(MAX_WINDOW);
        if w < 48 {
            return None;
        }
        self.low.last(w, &mut self.scratch_low);
        let (tmin, tmax) = self.tau_range(w);
        let mut p = self.mpm.analyze(&self.scratch_low[..w], tmin, tmax, 0.9);
        let mut thr = self.clarity_thr;
        if self.active && self.acq_old > 0.25 * self.env {
            if let Some(n) = self.cancel_ringing(w) {
                p = self.mpm.analyze(&self.scratch_comb[n - w..n], tmin, tmax, 0.9);
                thr -= 0.08;
            }
        }
        let Some(p) = p else {
            self.acq_prev = f32::NAN;
            return None;
        };
        let f = self.rate / p.period;
        let need = if f * 0.5 >= self.f_lo { 2.6 } else { 1.6 } * p.period;
        if p.clarity < thr || (w as f32) < need {
            if p.clarity < thr {
                self.acq_prev = f32::NAN;
            }
            return None;
        }
        self.clarity = p.clarity;
        let m = self.midi(f);
        if (m - self.acq_prev).abs() < 0.35 {
            return Some(f);
        }
        self.acq_prev = m;
        None
    }

    fn lock(&mut self, f: f32, emit: &mut dyn FnMut(Event)) {
        let m = self.midi(f);
        let db = 20.0 * self.acq_peak.max(1e-9).log10();
        let velocity = ((db + 46.0) / 40.0).clamp(0.05, 1.0);
        self.start_note(m, f, velocity, self.acq_raw, emit);
    }

    fn start_note(&mut self, m: f32, f: f32, velocity: f32, start: u64, emit: &mut dyn FnMut(Event)) {
        self.r_count = 0;
        if self.active {
            self.ringing.rotate_right(1);
            self.ringing[0] = (self.rate / self.hz(self.cur), self.hop_idx);
        }
        self.release(emit);
        self.note = m.round().clamp(0.0, 127.0) as u8;
        self.freq = f;
        self.velocity = velocity;
        self.sid.begin(self.note as i32, f, start, self.raw.count);
        self.active = true;
        self.on_sent = false;
        self.pending_on = None;
        self.note_peak = self.env.max(1e-6);
        self.note_hop = self.hop_idx;
        self.cur = m;
        self.corr = 0.0;
        self.corr_frames = 0;
        self.last_est = m;
        self.last_bend = 0.0;
        self.last_expr = 1.0;
        self.lost = 0;
        self.jump = None;
        self.mode = Mode::Active;
        if self.string_wait == 0 || !self.sid.ambiguous() {
            self.send_on(emit);
        } else {
            self.pending_on = Some(self.raw.count + self.string_wait);
        }
    }

    fn send_on(&mut self, emit: &mut dyn FnMut(Event)) {
        self.pending_on = None;
        self.string = self.sid.best.unwrap_or(0);
        self.on_sent = true;
        emit(Event::NoteOn { note: self.note, velocity: self.velocity, string: self.string, freq: self.freq });
        let bend = self.cur - self.corr - self.note as f32;
        if bend.abs() > 0.02 {
            self.last_bend = bend;
            emit(Event::PitchBend { semitones: bend });
        }
    }

    fn release(&mut self, emit: &mut dyn FnMut(Event)) {
        if self.active && self.on_sent {
            emit(Event::NoteOff { note: self.note, string: self.string });
            if self.last_bend != 0.0 {
                emit(Event::PitchBend { semitones: 0.0 });
            }
        }
        if self.active {
            self.sid.finish(self.raw.count);
        }
        self.active = false;
        self.on_sent = false;
        self.pending_on = None;
        self.last_bend = 0.0;
    }

    fn is_ringing(&self, m: f32) -> bool {
        let max_age = (2.5 * self.sr / self.hop as f32) as u64;
        self.ringing.iter().any(|&(t, h)| {
            t > 0.0 && self.hop_idx - h < max_age && (self.midi(self.rate / t) - m).abs() < 0.4
        })
    }

    fn end_note(&mut self, emit: &mut dyn FnMut(Event)) {
        self.release(emit);
        self.mode = Mode::Idle;
        self.ringing = [(0.0, 0); RINGING];
    }

    fn track(&mut self, gate: f32, emit: &mut dyn FnMut(Event)) {
        let dt = self.hop as f32 / self.sr;
        if self.hop_idx - self.note_hop < (0.03 / dt) as u64 {
            self.note_peak = self.note_peak.max(self.env);
        }
        let floor = (self.note_peak * 0.0056).max(10f32.powf(gate / 20.0) * 0.7);
        if self.env < floor {
            self.end_note(emit);
            return;
        }
        let expr = (self.env / self.note_peak).min(1.0);
        if (expr - self.last_expr).abs() > 0.01 {
            self.last_expr = expr;
            if self.on_sent {
                emit(Event::Expression(expr));
            }
        }

        let period = self.rate / self.hz(self.cur);
        let w = ((2.6 * period) as usize).clamp(128, MAX_WINDOW);
        self.low.last(w, &mut self.scratch_low);
        let (tmin, tmax) = self.tau_range(w);
        let res = self.mpm.analyze(&self.scratch_low[..w], tmin, tmax, 0.9);
        // Stay on the current pitch while it is still supported (robust to octave errors and to other
        // strings ringing); fall back to the global estimate when it disappears (hammer-on, slide).
        let local = self.mpm.local_peak(period, 0.035).filter(|p| p.clarity > 0.45);
        let Some(p) = local.or(res.filter(|p| p.clarity > 0.5)) else {
            self.lost += 1;
            self.clarity = res.map_or(0.0, |p| p.clarity);
            if self.lost as f32 * dt > 0.07 {
                self.end_note(emit);
            }
            return;
        };
        self.lost = 0;
        self.clarity = p.clarity;
        let m = self.midi(self.rate / p.period);
        if local.is_none() && self.is_ringing(m) {
            // An earlier string, still sounding, became dominant: not a newly played note.
            self.jump = None;
            return;
        }

        let clear = p.clarity >= self.clarity_thr;
        let jumped = match self.jump {
            Some((jm, cnt)) if (m - jm).abs() < 0.35 && clear => {
                if cnt + 1 >= 3 && (m - self.note as f32).abs() > 0.6 {
                    let f = self.hz(m);
                    let vel = (self.velocity * self.last_expr.sqrt()).clamp(0.05, 1.0);
                    let start = self.raw.count.saturating_sub(self.hop as u64 * 3);
                    self.start_note(m - self.corr, f, vel, start, emit);
                    return;
                }
                self.jump = Some((m, cnt + 1));
                true
            }
            Some(_) if (m - self.cur).abs() < 0.35 => {
                self.jump = None;
                false
            }
            Some(_) => {
                self.jump = clear.then_some((m, 1));
                true
            }
            None if (m - self.cur).abs() > 0.6 && (m - self.last_est).abs() > 0.45 && clear => {
                self.jump = Some((m, 1));
                true
            }
            None => false,
        };
        let stable = (m - self.last_est).abs() < 0.1;
        self.last_est = m;
        if jumped {
            return;
        }
        self.cur += 0.6 * (m - self.cur);
        let bend = self.cur - self.corr - self.note as f32;
        if bend.abs() > self.bend_range && stable {
            let f = self.hz(self.cur);
            let vel = (self.velocity * self.last_expr.sqrt()).clamp(0.05, 1.0);
            let start = self.raw.count.saturating_sub(self.hop as u64 * 3);
            self.start_note(self.cur - self.corr, f, vel, start, emit);
            return;
        }
        if (bend - self.last_bend).abs() > 0.02 && self.on_sent {
            self.last_bend = bend;
            emit(Event::PitchBend { semitones: bend });
        }
    }

    fn update_state(&mut self) {
        let freq = self.hz(self.cur - self.corr);
        let s = &mut self.state;
        s.level = self.env;
        s.active = self.active;
        s.confidence = self.clarity;
        if self.active {
            s.freq = freq;
            s.note = self.cur - self.corr;
            s.string = self.sid.best;
            s.string_probs = self.sid.probs;
            s.velocity = self.velocity;
            s.fret = self.sid.best.map(|b| self.sid.fret(b as usize).clamp(0, 127) as u8);
            s.inharmonicity = self.sid.b_est;
            s.midi_note = self.on_sent.then_some(self.note);
        } else {
            s.midi_note = None;
        }
        let c = self.sid.calibrating();
        s.calibrating = c.map(|c| c.0);
        s.calibration_progress = c.map_or(0.0, |c| c.1);
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Learn string `string` (0 = low E .. 5 = high e) from the next 5 clean notes played on it.
    pub fn calibrate(&mut self, string: u8) {
        self.sid.calibrate(string);
    }

    /// Current per-string model, for persistence (`load_calibration` restores it).
    pub fn calibration(&self) -> Vec<f32> {
        self.sid.serialize()
    }

    /// Restore a model saved by `calibration`; malformed data is ignored.
    pub fn load_calibration(&mut self, data: &[f32]) {
        self.sid.deserialize(data);
    }

    /// Per-string models (for inspection / UI).
    pub fn string_models(&self) -> [StringModel; STRINGS] {
        self.sid.models
    }
}
