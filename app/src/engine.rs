//! Audio engine: device I/O, the real-time chain, synth, metronome, recorder and the control API
//! shared by the UI and the MCP server.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use prozess_core::dsp::{db_to_gain, enable_ftz, Smoother};
use prozess_core::{Effect, EffectInfo, ParamSpec, MAX_BLOCK};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub static EFFECTS: &[&EffectInfo] = &[
    &prozess_distortion::INFO,
    &prozess_fuzz::INFO,
    &prozess_octave::INFO,
    &prozess_bass::INFO,
    &prozess_phaser::INFO,
    &prozess_reverb::INFO,
    &prozess_amp::INFO,
];

pub fn effect_info(id: &str) -> Option<&'static EffectInfo> {
    EFFECTS.iter().copied().find(|i| i.id.eq_ignore_ascii_case(id) || i.name.eq_ignore_ascii_case(id))
}

pub struct AtomicF32(AtomicU32);
impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed)
    }
    #[inline]
    fn max(&self, v: f32) {
        if v > self.get() {
            self.set(v)
        }
    }
}

pub struct Params {
    pub specs: &'static [ParamSpec],
    pub values: Box<[AtomicF32]>,
}
impl Params {
    fn new(specs: &'static [ParamSpec]) -> Self {
        Self { specs, values: specs.iter().map(|p| AtomicF32::new(p.default)).collect() }
    }
    pub fn get(&self, i: usize) -> f32 {
        self.values[i].get()
    }
    pub fn set(&self, i: usize, v: f32) {
        self.values[i].set(self.specs[i].clamp(v))
    }
    pub fn index(&self, id: &str) -> Option<usize> {
        self.specs.iter().position(|p| p.id.eq_ignore_ascii_case(id) || p.name.eq_ignore_ascii_case(id))
    }
    fn snapshot(&self, out: &mut [f32; 32]) -> usize {
        let n = self.values.len().min(32);
        for i in 0..n {
            out[i] = self.values[i].get();
        }
        n
    }
}

pub struct Slot {
    pub id: u32,
    pub info: &'static EffectInfo,
    pub params: Params,
    pub bypass: AtomicBool,
    pub preset: Mutex<Option<String>>,
}

struct RtSlot {
    slot: Arc<Slot>,
    fx: Box<dyn Effect>,
    wet: f32,
}

enum Cmd {
    Insert(usize, Box<RtSlot>),
    Remove(u32),
    Move(u32, usize),
    Arrange(Arc<Arrangement>),
    Transport { play: bool, record: bool, pos: u64 },
}

enum Garbage {
    Slot(#[allow(dead_code)] Box<RtSlot>),
    Arr(#[allow(dead_code)] Arc<Arrangement>),
}

pub enum SynthEvent {
    On(u8, f32),
    Off(u8),
    Bend(f32),
    Expr(f32),
    AllOff,
}

#[derive(Clone, Default)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub hardware: bool,
    pub channels: u16,
}

#[derive(Clone, Default)]
pub struct IoStatus {
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
    pub input: Option<DeviceInfo>,
    pub output: Option<DeviceInfo>,
    pub sample_rate: u32,
    pub buffer: u32,
    pub error: Option<String>,
}

#[derive(Clone, Default)]
pub struct StringsUi {
    pub state: prozess_strings::State,
    pub last_note: Option<(u8, u8)>,
    pub history: Vec<(u8, u8, f32)>,
    pub calibrating: Option<u8>,
    pub midi_ok: bool,
}

pub const PEAK_HOP: usize = 512;
pub const MAX_TRACKS: usize = 64;
pub const MIN_CLIP: u64 = 256;

/// One recorded take: interleaved stereo audio plus its waveform peaks (one per PEAK_HOP frames).
pub struct Source {
    pub name: String,
    pub path: String,
    pub audio: Vec<f32>,
    pub peaks: Vec<f32>,
}
impl Source {
    pub fn frames(&self) -> u64 {
        (self.audio.len() / 2) as u64
    }
}

/// A window onto a source placed on the timeline. All positions in frames.
#[derive(Clone)]
pub struct Clip {
    pub id: u32,
    pub src: Arc<Source>,
    pub start: u64,
    pub offset: u64,
    pub len: u64,
}
impl Clip {
    pub fn end(&self) -> u64 {
        self.start + self.len
    }
    pub fn slide(&mut self, start: i64) {
        self.start = start.max(0) as u64;
    }
    /// Move the left edge to `at`, keeping the right edge fixed.
    pub fn trim_start(&mut self, at: i64) {
        let lo = (self.start as i64 - self.offset as i64).max(0);
        let hi = self.end().saturating_sub(MIN_CLIP) as i64;
        if lo > hi {
            return;
        }
        let at = at.clamp(lo, hi);
        let end = self.end();
        self.offset = (self.offset as i64 + at - self.start as i64) as u64;
        self.start = at as u64;
        self.len = end - self.start;
    }
    /// Move the right edge to `at`, keeping the left edge fixed.
    pub fn trim_end(&mut self, at: i64) {
        let lo = (self.start + MIN_CLIP) as i64;
        let hi = (self.start + self.src.frames().saturating_sub(self.offset)) as i64;
        if lo > hi {
            return;
        }
        self.len = (at.clamp(lo, hi) - self.start as i64) as u64;
    }
    /// Cut at timeline frame `at`; self keeps the left part, the right part is returned.
    pub fn split(&mut self, at: u64, id: u32) -> Option<Clip> {
        if at < self.start + MIN_CLIP || at + MIN_CLIP > self.end() {
            return None;
        }
        let right = Clip { id, src: self.src.clone(), start: at, offset: self.offset + (at - self.start), len: self.end() - at };
        self.len = at - self.start;
        Some(right)
    }
}

#[derive(Clone)]
pub struct Track {
    pub id: u32,
    pub name: String,
    pub pan: f32,
    pub gain_db: f32,
    pub mute: bool,
    pub solo: bool,
    pub clips: Vec<Clip>,
}

/// Equal-power pan, unity at centre: L²+R² = 2 for every position.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (std::f32::consts::SQRT_2 * a.cos(), std::f32::consts::SQRT_2 * a.sin())
}

/// Immutable snapshot of the timeline the audio thread plays.
#[derive(Default)]
pub struct Arrangement {
    tracks: Vec<RtTrack>,
    end: u64,
}
struct RtTrack {
    gl: f32,
    gr: f32,
    clips: Vec<Clip>,
}

#[derive(Default)]
pub struct Recorder {
    pub live_peaks: Vec<f32>,
    pub live_len: usize,
    pub tracks: Vec<Track>,
    /// Track new takes go to; None = a fresh track per take.
    pub armed: Option<u32>,
    /// Track the take in progress lands on.
    pub rec_track: Option<u32>,
    next_id: u32,
    takes: u32,
}

impl Recorder {
    fn next(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }
    pub fn add_track(&mut self) -> u32 {
        let id = self.next();
        let n = self.tracks.len() + 1;
        self.tracks.push(Track { id, name: format!("Track {n}"), pan: 0.0, gain_db: 0.0, mute: false, solo: false, clips: Vec::new() });
        id
    }
    pub fn track_mut(&mut self, id: u32) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }
    pub fn clip_mut(&mut self, id: u32) -> Option<&mut Clip> {
        self.tracks.iter_mut().flat_map(|t| t.clips.iter_mut()).find(|c| c.id == id)
    }
    pub fn delete_track(&mut self, id: u32) -> bool {
        let n = self.tracks.len();
        self.tracks.retain(|t| t.id != id);
        if self.armed == Some(id) {
            self.armed = None;
        }
        n != self.tracks.len()
    }
    pub fn delete_clip(&mut self, id: u32) -> bool {
        self.tracks.iter_mut().any(|t| {
            let n = t.clips.len();
            t.clips.retain(|c| c.id != id);
            n != t.clips.len()
        })
    }
    pub fn split_clip(&mut self, id: u32, at: u64) -> Option<u32> {
        let nid = self.next_id + 1;
        for t in &mut self.tracks {
            if let Some(i) = t.clips.iter().position(|c| c.id == id) {
                let right = t.clips[i].split(at, nid)?;
                t.clips.insert(i + 1, right);
                self.next_id = nid;
                return Some(nid);
            }
        }
        None
    }
    /// Place a finished take; `start` may be negative after latency compensation (the head is trimmed).
    pub fn add_take(&mut self, track: Option<u32>, src: Arc<Source>, start: i64) -> Option<u32> {
        let off = (-start).max(0) as u64;
        if off + MIN_CLIP > src.frames() {
            return None;
        }
        let tid = track.filter(|id| self.tracks.iter().any(|t| t.id == *id)).unwrap_or_else(|| self.add_track());
        let id = self.next();
        let len = src.frames() - off;
        let clip = Clip { id, src, start: start.max(0) as u64, offset: off, len };
        self.track_mut(tid)?.clips.push(clip);
        Some(id)
    }
    pub fn end(&self) -> u64 {
        self.tracks.iter().flat_map(|t| t.clips.iter()).map(Clip::end).max().unwrap_or(0)
    }
    fn arrangement(&self) -> Arrangement {
        let solo = self.tracks.iter().any(|t| t.solo);
        let tracks = self
            .tracks
            .iter()
            .take(MAX_TRACKS)
            .map(|t| {
                let g = if t.mute || (solo && !t.solo) { 0.0 } else { db_to_gain(t.gain_db) };
                let (l, r) = pan_gains(t.pan);
                RtTrack { gl: l * g, gr: r * g, clips: t.clips.clone() }
            })
            .collect();
        Arrangement { tracks, end: self.end() }
    }
}

/// Sum the clips overlapping [pos, pos + l.len()) into l/r with a short linear fade at clip edges.
fn mix_clips(clips: &[Clip], pos: u64, fade: u64, l: &mut [f32], r: &mut [f32]) -> bool {
    let n = l.len() as u64;
    let mut any = false;
    for c in clips {
        let (s, e) = (pos.max(c.start), (pos + n).min(c.end()));
        if s >= e {
            continue;
        }
        any = true;
        let a = &c.src.audio;
        for t in s..e {
            let k = t - c.start;
            let j = ((c.offset + k) * 2) as usize;
            if j + 1 >= a.len() {
                break;
            }
            let g = ((k.min(c.len - 1 - k) + 1) as f32 / fade as f32).min(1.0);
            let i = (t - pos) as usize;
            l[i] += a[j] * g;
            r[i] += a[j + 1] * g;
        }
    }
    any
}

/// Everything the real-time side reads lock-free.
pub struct Shared {
    pub input_gain_db: AtomicF32,
    pub master_db: AtomicF32,
    pub gate_db: AtomicF32,
    pub guitar_level: AtomicF32,
    pub monitor: AtomicBool,
    pub input_channel: AtomicI32,
    pub active_channel: AtomicU32,
    pub metro_on: AtomicBool,
    pub metro_bpm: AtomicF32,
    pub metro_beats: AtomicU32,
    pub metro_volume: AtomicF32,
    pub beat: AtomicU64,
    pub synth_on: AtomicBool,
    pub synth_level: AtomicF32,
    pub synth_through_fx: AtomicBool,
    pub synth_params: Params,
    pub midi_on: AtomicBool,
    pub midi_per_string: AtomicBool,
    pub detector_on: AtomicBool,
    pub sample_rate: AtomicU32,
    pub in_peak: AtomicF32,
    pub out_peak: AtomicF32,
    pub cpu: AtomicF32,
    pub xruns: AtomicU32,
    pub recording: AtomicBool,
    pub playing: AtomicBool,
    /// Timeline playhead in frames.
    pub play_pos: AtomicU64,
    pub rec_start: AtomicU64,
}

struct Ramp {
    slot: Option<u32>,
    index: usize,
    from: f32,
    to: f32,
    start: Instant,
    dur: Duration,
}

struct Ctl {
    slots: Vec<Arc<Slot>>,
    next_id: u32,
    cmds: rtrb::Producer<Cmd>,
    garbage: rtrb::Consumer<Garbage>,
    ramps: Vec<Ramp>,
    synth_preset: Option<String>,
    calibration: Vec<f32>,
}

#[derive(Default)]
pub struct ViewReq {
    pub screenshot: Option<String>,
    pub timeline: Option<bool>,
    pub drawer: Option<bool>,
    pub size: Option<[f32; 2]>,
}

pub struct Engine {
    pub view_req: Mutex<ViewReq>,
    pub shared: Arc<Shared>,
    ctl: Mutex<Ctl>,
    rt: Arc<Mutex<Rt>>,
    io_tx: Mutex<mpsc::Sender<IoReq>>,
    pub io: Mutex<IoStatus>,
    pub strings: Mutex<StringsUi>,
    pub recorder: Mutex<Recorder>,
    calib_tx: Mutex<mpsc::Sender<CalibReq>>,
    dirty: AtomicBool,
    wanted: Mutex<(Option<String>, Option<String>)>,
    pub repaint: Mutex<Option<Box<dyn Fn() + Send>>>,
}

enum IoReq {
    Set { input: Option<String>, output: Option<String> },
}

enum CalibReq {
    Start(u8),
    Load(Vec<f32>),
}

// ---------------------------------------------------------------- real-time side

struct Metronome {
    phase: f64,
    click_pos: usize,
    click_freq: f32,
    count: u64,
}

struct Rt {
    sr: f32,
    chain: Vec<Box<RtSlot>>,
    cmds: rtrb::Consumer<Cmd>,
    garbage: rtrb::Producer<Garbage>,
    input: Option<rtrb::Consumer<f32>>,
    analysis: rtrb::Producer<f32>,
    synth_events: rtrb::Consumer<SynthEvent>,
    rec: rtrb::Producer<f32>,
    synth: prozess_synth::Synth,
    metro: Metronome,
    arr: Arc<Arrangement>,
    playing: bool,
    stopping: bool,
    recording: bool,
    pos: u64,
    tg: f32,
    trk_g: [(f32, f32); MAX_TRACKS],
    gate_env: f32,
    gate_gain: f32,
    in_gain: Smoother,
    master: Smoother,
    guitar: Smoother,
    synth_gain: Smoother,
    l: Vec<f32>,
    r: Vec<f32>,
    dl: Vec<f32>,
    dr: Vec<f32>,
    sl: Vec<f32>,
    sr_buf: Vec<f32>,
    target_fill: usize,
    primed: bool,
}

impl Rt {
    fn handle_cmds(&mut self, sh: &Shared) {
        while let Ok(cmd) = self.cmds.pop() {
            match cmd {
                Cmd::Insert(i, s) => {
                    if self.chain.len() < self.chain.capacity() {
                        let i = i.min(self.chain.len());
                        self.chain.insert(i, s);
                    } else {
                        let _ = self.garbage.push(Garbage::Slot(s));
                    }
                }
                Cmd::Remove(id) => {
                    if let Some(i) = self.chain.iter().position(|s| s.slot.id == id) {
                        let s = self.chain.remove(i);
                        let _ = self.garbage.push(Garbage::Slot(s));
                    }
                }
                Cmd::Move(id, to) => {
                    if let Some(i) = self.chain.iter().position(|s| s.slot.id == id) {
                        let s = self.chain.remove(i);
                        let to = to.min(self.chain.len());
                        self.chain.insert(to, s);
                    }
                }
                Cmd::Arrange(a) => {
                    let old = std::mem::replace(&mut self.arr, a);
                    let _ = self.garbage.push(Garbage::Arr(old));
                }
                Cmd::Transport { play, record, pos } => {
                    if play {
                        self.playing = true;
                        self.stopping = false;
                        self.pos = pos;
                        self.tg = 0.0;
                    } else if self.playing {
                        self.stopping = true;
                    }
                    self.recording = play && record;
                    if self.recording {
                        sh.rec_start.store(pos, Relaxed);
                    }
                    sh.recording.store(self.recording, Relaxed);
                    sh.playing.store(play, Relaxed);
                }
            }
        }
        while let Ok(e) = self.synth_events.pop() {
            match e {
                SynthEvent::On(n, v) => self.synth.note_on(n, v),
                SynthEvent::Off(n) => self.synth.note_off(n),
                SynthEvent::Bend(s) => self.synth.pitch_bend(s),
                SynthEvent::Expr(x) => self.synth.set_expression(x),
                SynthEvent::AllOff => self.synth.all_notes_off(),
            }
        }
    }

    fn render(&mut self, sh: &Shared, out: &mut [f32], channels: usize) {
        let frames = out.len() / channels;
        if let Some(input) = &mut self.input {
            let avail = input.slots();
            if !self.primed {
                if avail >= self.target_fill {
                    self.primed = true;
                }
            } else if avail > self.target_fill * 2 + 2 * MAX_BLOCK {
                // drift: input clock running ahead of output; drop the excess to keep latency tight
                let drop = avail - self.target_fill;
                if let Ok(c) = input.read_chunk(drop) {
                    c.commit_all();
                }
            }
        }
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(MAX_BLOCK);
            self.block(sh, n);
            for i in 0..n {
                let f = &mut out[(done + i) * channels..(done + i + 1) * channels];
                f[0] = self.l[i];
                if channels > 1 {
                    f[1] = self.r[i];
                    for x in &mut f[2..] {
                        *x = 0.0;
                    }
                }
            }
            done += n;
        }
    }

    fn block(&mut self, sh: &Shared, n: usize) {
        let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
        let mut got = 0;
        if self.primed {
            if let Some(input) = &mut self.input {
                let k = input.slots().min(n);
                if let Ok(c) = input.read_chunk(k) {
                    let (a, b) = c.as_slices();
                    l[..a.len()].copy_from_slice(a);
                    l[a.len()..a.len() + b.len()].copy_from_slice(b);
                    c.commit_all();
                    got = k;
                }
                if got < n {
                    sh.xruns.fetch_add(1, Relaxed);
                }
            }
        }
        l[got..].fill(0.0);

        let in_gain = db_to_gain(sh.input_gain_db.get());
        let gate_thr = db_to_gain(sh.gate_db.get());
        let gate_on = sh.gate_db.get() > -95.0;
        let mut pk = 0.0f32;
        for x in l.iter_mut() {
            *x *= self.in_gain.next(in_gain);
            pk = pk.max(x.abs());
            if gate_on {
                let a = x.abs();
                self.gate_env = if a > self.gate_env { a } else { self.gate_env * 0.9995 };
                let target = if self.gate_env > gate_thr { 1.0 } else { 0.0 };
                let coef = if target > self.gate_gain { 0.02 } else { 0.0008 };
                self.gate_gain += (target - self.gate_gain) * coef;
                *x *= self.gate_gain;
            }
        }
        sh.in_peak.max(pk);
        if sh.detector_on.load(Relaxed) {
            if let Ok(mut c) = self.analysis.write_chunk_uninit(n.min(self.analysis.slots())) {
                let len = c.len();
                let (a, b) = c.as_mut_slices();
                for (d, s) in a.iter_mut().chain(b.iter_mut()).zip(l.iter()) {
                    d.write(*s);
                }
                unsafe { c.commit(len) };
            }
        }
        r.copy_from_slice(l);

        let synth_on = sh.synth_on.load(Relaxed);
        if synth_on {
            let mut p = [0.0; 32];
            let k = sh.synth_params.snapshot(&mut p);
            self.synth.process(&p[..k], &mut self.sl[..n], &mut self.sr_buf[..n]);
        }
        let through = sh.synth_through_fx.load(Relaxed);
        let syn_target = if synth_on { sh.synth_level.get() } else { 0.0 };
        let guitar_target = sh.guitar_level.get();
        if through {
            for i in 0..n {
                let g = self.guitar.next(guitar_target);
                let s = self.synth_gain.next(syn_target);
                l[i] = l[i] * g + self.sl[i] * s;
                r[i] = r[i] * g + self.sr_buf[i] * s;
            }
        }

        let mut p = [0.0; 32];
        for s in self.chain.iter_mut() {
            let bypass = s.slot.bypass.load(Relaxed);
            if bypass && s.wet <= 0.0 {
                continue;
            }
            let k = s.slot.params.snapshot(&mut p);
            let (dl, dr) = (&mut self.dl[..n], &mut self.dr[..n]);
            dl.copy_from_slice(l);
            dr.copy_from_slice(r);
            s.fx.process(&p[..k], l, r);
            let target = if bypass { 0.0 } else { 1.0 };
            if s.wet != target || target < 1.0 {
                let step = 1.0 / (0.012 * self.sr);
                for i in 0..n {
                    s.wet = if target > s.wet { (s.wet + step).min(1.0) } else { (s.wet - step).max(0.0) };
                    l[i] = dl[i] + (l[i] - dl[i]) * s.wet;
                    r[i] = dr[i] + (r[i] - dr[i]) * s.wet;
                }
            }
        }

        if !through {
            for i in 0..n {
                let g = self.guitar.next(guitar_target);
                let s = self.synth_gain.next(syn_target);
                l[i] = l[i] * g + self.sl[i] * s;
                r[i] = r[i] * g + self.sr_buf[i] * s;
            }
        }

        let master = db_to_gain(sh.master_db.get());
        let monitor = sh.monitor.load(Relaxed);
        let mut opk = 0.0f32;
        for i in 0..n {
            let g = self.master.next(master);
            l[i] = soft_limit(l[i] * g);
            r[i] = soft_limit(r[i] * g);
            opk = opk.max(l[i].abs()).max(r[i].abs());
        }
        sh.out_peak.max(opk);

        if self.recording && self.rec.slots() >= n * 2 {
            for i in 0..n {
                let _ = self.rec.push(l[i]);
                let _ = self.rec.push(r[i]);
            }
        }

        if !monitor {
            l.fill(0.0);
            r.fill(0.0);
        }

        if self.playing {
            let fade = (self.sr * 0.004) as u64 + 1;
            let step = 1.0 / (self.sr * 0.005);
            let k = 1.0 - (-1.0 / (self.sr * 0.01)).exp();
            let target = if self.stopping { 0.0 } else { 1.0 };
            let (tl, tr) = (&mut self.dl[..n], &mut self.dr[..n]);
            for (t, g) in self.arr.tracks.iter().zip(self.trk_g.iter_mut()) {
                tl.fill(0.0);
                tr.fill(0.0);
                if !mix_clips(&t.clips, self.pos, fade, tl, tr) {
                    *g = (t.gl, t.gr);
                    continue;
                }
                let mut tg = self.tg;
                for i in 0..n {
                    tg = if target > tg { (tg + step).min(1.0) } else { (tg - step).max(0.0) };
                    g.0 += (t.gl - g.0) * k;
                    g.1 += (t.gr - g.1) * k;
                    l[i] += tl[i] * g.0 * tg;
                    r[i] += tr[i] * g.1 * tg;
                }
            }
            for i in 0..n {
                l[i] = soft_limit(l[i]);
                r[i] = soft_limit(r[i]);
            }
            let ramp = step * n as f32;
            self.tg = if self.stopping { (self.tg - ramp).max(0.0) } else { (self.tg + ramp).min(1.0) };
            self.pos += n as u64;
            if self.stopping && self.tg <= 0.0 {
                self.playing = false;
                self.stopping = false;
            } else if !self.recording && !self.stopping && self.pos >= self.arr.end {
                self.playing = false;
                sh.playing.store(false, Relaxed);
            }
            sh.play_pos.store(self.pos, Relaxed);
        }

        if sh.metro_on.load(Relaxed) {
            let spb = self.sr as f64 * 60.0 / sh.metro_bpm.get().clamp(20.0, 400.0) as f64;
            let beats = sh.metro_beats.load(Relaxed).max(1) as u64;
            let vol = sh.metro_volume.get();
            let click_len = (self.sr * 0.04) as usize;
            for i in 0..n {
                if self.metro.phase <= 0.0 {
                    self.metro.phase += spb;
                    self.metro.click_pos = 0;
                    self.metro.click_freq = if self.metro.count % beats == 0 { 1760.0 } else { 1175.0 };
                    sh.beat.store(self.metro.count, Relaxed);
                    self.metro.count += 1;
                }
                self.metro.phase -= 1.0;
                if self.metro.click_pos < click_len {
                    let t = self.metro.click_pos as f32 / self.sr;
                    let c = (std::f32::consts::TAU * self.metro.click_freq * t).sin() * (-t * 90.0).exp() * vol;
                    l[i] += c;
                    r[i] += c;
                    self.metro.click_pos += 1;
                }
            }
        } else {
            self.metro.phase = 0.0;
            self.metro.count = 0;
        }
    }
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.85 {
        x
    } else {
        x.signum() * (0.85 + 0.15 * prozess_core::dsp::fast_tanh((a - 0.85) / 0.15))
    }
}

// ---------------------------------------------------------------- persistence

#[derive(Serialize, Deserialize, Default)]
pub struct SavedSlot {
    pub kind: String,
    pub params: BTreeMap<String, f32>,
    pub bypass: bool,
    pub preset: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub chain: Vec<SavedSlot>,
    pub input_gain_db: f32,
    pub master_db: f32,
    pub gate_db: f32,
    pub input_channel: i32,
    pub input_device: Option<String>,
    pub output_device: Option<String>,
    pub bpm: f32,
    pub beats: u32,
    pub metro_volume: f32,
    pub synth_on: bool,
    pub synth_level: f32,
    pub synth_through_fx: bool,
    pub guitar_level: f32,
    pub synth_preset: Option<String>,
    pub synth_params: BTreeMap<String, f32>,
    pub midi_on: bool,
    pub midi_per_string: bool,
    pub calibration: Vec<f32>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            chain: ["distortion", "amp", "reverb"]
                .iter()
                .map(|k| SavedSlot { kind: k.to_string(), bypass: *k == "distortion", ..Default::default() })
                .collect(),
            input_gain_db: 0.0,
            master_db: -3.0,
            gate_db: -100.0,
            input_channel: -1,
            input_device: None,
            output_device: None,
            bpm: 100.0,
            beats: 4,
            metro_volume: 0.5,
            synth_on: false,
            synth_level: 0.7,
            synth_through_fx: false,
            guitar_level: 1.0,
            synth_preset: None,
            synth_params: BTreeMap::new(),
            midi_on: true,
            midi_per_string: false,
            calibration: Vec::new(),
        }
    }
}

pub fn data_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::PathBuf::from(home).join("Library/Application Support/Prozess")
}

fn takes_dir() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::PathBuf::from(home).join("Music/Prozess")
}

// ---------------------------------------------------------------- control API

impl Engine {
    pub fn start() -> Arc<Engine> {
        let saved: Saved = std::fs::read(data_dir().join("state.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();

        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(256);
        let (garbage_tx, garbage_rx) = rtrb::RingBuffer::new(256);
        let (analysis_tx, analysis_rx) = rtrb::RingBuffer::new(1 << 15);
        let (synth_tx, synth_rx) = rtrb::RingBuffer::new(1024);
        let (rec_tx, rec_rx) = rtrb::RingBuffer::new(1 << 19);

        let shared = Arc::new(Shared {
            input_gain_db: AtomicF32::new(saved.input_gain_db),
            master_db: AtomicF32::new(saved.master_db),
            gate_db: AtomicF32::new(saved.gate_db),
            guitar_level: AtomicF32::new(saved.guitar_level),
            monitor: AtomicBool::new(true),
            input_channel: AtomicI32::new(saved.input_channel),
            active_channel: AtomicU32::new(0),
            metro_on: AtomicBool::new(false),
            metro_bpm: AtomicF32::new(saved.bpm),
            metro_beats: AtomicU32::new(saved.beats),
            metro_volume: AtomicF32::new(saved.metro_volume),
            beat: AtomicU64::new(0),
            synth_on: AtomicBool::new(saved.synth_on),
            synth_level: AtomicF32::new(saved.synth_level),
            synth_through_fx: AtomicBool::new(saved.synth_through_fx),
            synth_params: Params::new(prozess_synth::PARAMS),
            midi_on: AtomicBool::new(saved.midi_on),
            midi_per_string: AtomicBool::new(saved.midi_per_string),
            detector_on: AtomicBool::new(true),
            sample_rate: AtomicU32::new(48000),
            in_peak: AtomicF32::new(0.0),
            out_peak: AtomicF32::new(0.0),
            cpu: AtomicF32::new(0.0),
            xruns: AtomicU32::new(0),
            recording: AtomicBool::new(false),
            playing: AtomicBool::new(false),
            play_pos: AtomicU64::new(0),
            rec_start: AtomicU64::new(0),
        });
        for (k, v) in &saved.synth_params {
            if let Some(i) = shared.synth_params.index(k) {
                shared.synth_params.set(i, *v);
            }
        }

        let sr = 48000.0;
        let rt = Rt {
            sr,
            chain: Vec::with_capacity(64),
            cmds: cmd_rx,
            garbage: garbage_tx,
            input: None,
            analysis: analysis_tx,
            synth_events: synth_rx,
            rec: rec_tx,
            synth: prozess_synth::Synth::new(sr),
            metro: Metronome { phase: 0.0, click_pos: usize::MAX, click_freq: 1000.0, count: 0 },
            arr: Arc::new(Arrangement::default()),
            playing: false,
            stopping: false,
            recording: false,
            pos: 0,
            tg: 0.0,
            trk_g: [(0.0, 0.0); MAX_TRACKS],
            gate_env: 0.0,
            gate_gain: 1.0,
            in_gain: Smoother::new(sr, 20.0, 1.0),
            master: Smoother::new(sr, 20.0, 0.0),
            guitar: Smoother::new(sr, 20.0, 1.0),
            synth_gain: Smoother::new(sr, 20.0, 0.0),
            l: vec![0.0; MAX_BLOCK],
            r: vec![0.0; MAX_BLOCK],
            dl: vec![0.0; MAX_BLOCK],
            dr: vec![0.0; MAX_BLOCK],
            sl: vec![0.0; MAX_BLOCK],
            sr_buf: vec![0.0; MAX_BLOCK],
            target_fill: 128,
            primed: false,
        };

        let (io_tx, io_rx) = mpsc::channel();
        let (calib_tx, calib_rx) = mpsc::channel();
        let engine = Arc::new(Engine {
            shared: shared.clone(),
            ctl: Mutex::new(Ctl {
                slots: Vec::new(),
                next_id: 1,
                cmds: cmd_tx,
                garbage: garbage_rx,
                ramps: Vec::new(),
                synth_preset: saved.synth_preset.clone(),
                calibration: saved.calibration.clone(),
            }),
            rt: Arc::new(Mutex::new(rt)),
            io_tx: Mutex::new(io_tx),
            io: Mutex::new(IoStatus::default()),
            strings: Mutex::new(StringsUi::default()),
            recorder: Mutex::new(Recorder::default()),
            calib_tx: Mutex::new(calib_tx),
            dirty: AtomicBool::new(false),
            wanted: Mutex::new((saved.input_device.clone(), saved.output_device.clone())),
            view_req: Mutex::new(ViewReq::default()),
            repaint: Mutex::new(None),
        });

        for s in &saved.chain {
            if let Ok(id) = engine.add_effect(&s.kind, None, s.preset.as_deref()) {
                for (k, v) in &s.params {
                    let _ = engine.set_param(Some(id), k, *v, 0.0);
                }
                let _ = engine.set_bypass(id, s.bypass);
                *engine.slot(id).unwrap().preset.lock().unwrap() = s.preset.clone();
            }
        }
        if !saved.calibration.is_empty() {
            let _ = engine.calib_tx.lock().unwrap().send(CalibReq::Load(saved.calibration.clone()));
        }

        {
            let e = engine.clone();
            let (inp, out) = (saved.input_device.clone(), saved.output_device.clone());
            std::thread::Builder::new().name("io".into()).spawn(move || io_thread(e, io_rx, inp, out)).unwrap();
        }
        {
            let e = engine.clone();
            std::thread::Builder::new()
                .name("analysis".into())
                .spawn(move || analysis_thread(e, analysis_rx, synth_tx, calib_rx))
                .unwrap();
        }
        {
            let e = engine.clone();
            std::thread::Builder::new().name("recorder".into()).spawn(move || recorder_thread(e, rec_rx)).unwrap();
        }
        {
            let e = engine.clone();
            std::thread::Builder::new().name("housekeeping".into()).spawn(move || housekeeping(e)).unwrap();
        }
        engine
    }

    pub fn view(&self, r: ViewReq) {
        *self.view_req.lock().unwrap() = r;
        self.mark();
    }

    fn mark(&self) {
        self.dirty.store(true, Relaxed);
        if let Some(f) = self.repaint.lock().unwrap().as_ref() {
            f();
        }
    }

    pub fn chain(&self) -> Vec<Arc<Slot>> {
        self.ctl.lock().unwrap().slots.clone()
    }

    pub fn slot(&self, id: u32) -> Option<Arc<Slot>> {
        self.ctl.lock().unwrap().slots.iter().find(|s| s.id == id).cloned()
    }

    /// Resolve a slot reference: numeric id, effect type/name (first match) or "#index".
    pub fn resolve(&self, r: &str) -> Result<u32, String> {
        let ctl = self.ctl.lock().unwrap();
        let r = r.trim();
        if let Some(ix) = r.strip_prefix('#') {
            let i: usize = ix.parse().map_err(|_| format!("bad index {r}"))?;
            return ctl.slots.get(i).map(|s| s.id).ok_or(format!("no slot at index {i}"));
        }
        if let Ok(id) = r.parse::<u32>() {
            if ctl.slots.iter().any(|s| s.id == id) {
                return Ok(id);
            }
        }
        ctl.slots
            .iter()
            .find(|s| s.info.id.eq_ignore_ascii_case(r) || s.info.name.eq_ignore_ascii_case(r))
            .map(|s| s.id)
            .ok_or_else(|| format!("no effect '{r}' in the chain"))
    }

    pub fn add_effect(&self, kind: &str, position: Option<usize>, preset: Option<&str>) -> Result<u32, String> {
        let info = effect_info(kind).ok_or_else(|| format!("unknown effect type '{kind}'"))?;
        let sr = self.shared.sample_rate.load(Relaxed) as f32;
        let mut ctl = self.ctl.lock().unwrap();
        let id = ctl.next_id;
        ctl.next_id += 1;
        let slot = Arc::new(Slot {
            id,
            info,
            params: Params::new(info.params),
            bypass: AtomicBool::new(false),
            preset: Mutex::new(None),
        });
        if let Some(p) = preset {
            let vals = info.preset_values(p).ok_or_else(|| format!("{} has no preset '{p}'", info.id))?;
            for (i, v) in vals.into_iter().enumerate() {
                slot.params.set(i, v);
            }
            *slot.preset.lock().unwrap() = Some(p.to_string());
        }
        // amps default to the end of the chain, pedals go before the first amp
        let pos = position.unwrap_or_else(|| match info.category {
            prozess_core::Category::Amp => ctl.slots.len(),
            prozess_core::Category::Pedal => {
                ctl.slots.iter().position(|s| s.info.category == prozess_core::Category::Amp || s.info.id == "reverb").unwrap_or(ctl.slots.len())
            }
        });
        let pos = if info.id == "reverb" && position.is_none() { ctl.slots.len() } else { pos.min(ctl.slots.len()) };
        let rt = Box::new(RtSlot { slot: slot.clone(), fx: (info.create)(sr), wet: 1.0 });
        ctl.cmds.push(Cmd::Insert(pos, rt)).map_err(|_| "engine busy".to_string())?;
        ctl.slots.insert(pos, slot);
        drop(ctl);
        self.mark();
        Ok(id)
    }

    pub fn remove_effect(&self, id: u32) -> Result<(), String> {
        let mut ctl = self.ctl.lock().unwrap();
        let i = ctl.slots.iter().position(|s| s.id == id).ok_or("no such slot")?;
        ctl.cmds.push(Cmd::Remove(id)).map_err(|_| "engine busy".to_string())?;
        ctl.slots.remove(i);
        drop(ctl);
        self.mark();
        Ok(())
    }

    pub fn move_effect(&self, id: u32, to: usize) -> Result<(), String> {
        let mut ctl = self.ctl.lock().unwrap();
        let i = ctl.slots.iter().position(|s| s.id == id).ok_or("no such slot")?;
        let to = to.min(ctl.slots.len() - 1);
        ctl.cmds.push(Cmd::Move(id, to)).map_err(|_| "engine busy".to_string())?;
        let s = ctl.slots.remove(i);
        ctl.slots.insert(to, s);
        drop(ctl);
        self.mark();
        Ok(())
    }

    pub fn set_bypass(&self, id: u32, bypass: bool) -> Result<(), String> {
        self.slot(id).ok_or("no such slot")?.bypass.store(bypass, Relaxed);
        self.mark();
        Ok(())
    }

    /// Set a parameter by id on a slot (or the synth when `slot` is None). `ramp_ms` > 0 glides.
    pub fn set_param(&self, slot: Option<u32>, param: &str, value: f32, ramp_ms: f32) -> Result<f32, String> {
        let s = match slot {
            Some(id) => Some(self.slot(id).ok_or("no such slot")?),
            None => None,
        };
        let params = s.as_ref().map(|s| &s.params).unwrap_or(&self.shared.synth_params);
        let i = params.index(param).ok_or_else(|| {
            let ids: Vec<_> = params.specs.iter().map(|p| p.id).collect();
            format!("no param '{param}'; available: {}", ids.join(", "))
        })?;
        let v = params.specs[i].clamp(value);
        let mut ctl = self.ctl.lock().unwrap();
        ctl.ramps.retain(|r| !(r.slot == slot && r.index == i));
        if ramp_ms > 1.0 {
            ctl.ramps.push(Ramp {
                slot,
                index: i,
                from: params.get(i),
                to: v,
                start: Instant::now(),
                dur: Duration::from_secs_f32(ramp_ms / 1000.0),
            });
        } else {
            params.set(i, v);
        }
        if let Some(s) = &s {
            *s.preset.lock().unwrap() = None;
        } else {
            ctl.synth_preset = None;
        }
        drop(ctl);
        self.mark();
        Ok(v)
    }

    pub fn load_preset(&self, slot: Option<u32>, name: &str, ramp_ms: f32) -> Result<(), String> {
        let vals = match slot {
            Some(id) => {
                let s = self.slot(id).ok_or("no such slot")?;
                s.info.preset_values(name).ok_or_else(|| format!("{} has no preset '{name}'", s.info.id))?
            }
            None => synth_preset_values(name).ok_or_else(|| format!("synth has no preset '{name}'"))?,
        };
        let specs = match slot {
            Some(id) => self.slot(id).unwrap().info.params,
            None => prozess_synth::PARAMS,
        };
        for (i, v) in vals.iter().enumerate() {
            self.set_param(slot, specs[i].id, *v, ramp_ms)?;
        }
        let canonical = match slot {
            Some(id) => self.slot(id).unwrap().info.presets.iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.name),
            None => prozess_synth::PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name)).map(|p| p.name),
        };
        match slot {
            Some(id) => *self.slot(id).unwrap().preset.lock().unwrap() = canonical.map(String::from),
            None => self.ctl.lock().unwrap().synth_preset = canonical.map(String::from),
        }
        self.mark();
        Ok(())
    }

    pub fn synth_preset(&self) -> Option<String> {
        self.ctl.lock().unwrap().synth_preset.clone()
    }

    pub fn set_devices(&self, input: Option<String>, output: Option<String>) {
        let _ = self.io_tx.lock().unwrap().send(IoReq::Set { input, output });
    }

    pub fn calibrate(&self, string: u8) {
        let _ = self.calib_tx.lock().unwrap().send(CalibReq::Start(string));
    }

    pub fn touch(&self) {
        self.mark();
    }

    /// Start overdubbing at the playhead onto the armed track (or a new one) while the timeline plays; false stops both.
    pub fn record(&self, on: bool) {
        if on {
            if self.shared.recording.load(Relaxed) {
                return;
            }
            let mut r = self.recorder.lock().unwrap();
            r.live_peaks.clear();
            r.live_len = 0;
            let t = match r.armed.filter(|id| r.tracks.iter().any(|t| t.id == *id)) {
                Some(id) => id,
                None => r.add_track(),
            };
            r.rec_track = Some(t);
            self.publish(&r);
            drop(r);
            self.transport(true, true);
        } else {
            self.transport(false, false);
        }
        self.mark();
    }

    /// Play the whole timeline from the playhead. Stopping also ends a recording.
    pub fn play(&self, on: bool) {
        if on {
            let end = self.recorder.lock().unwrap().tracks.iter().flat_map(|t| t.clips.iter().map(|c| c.end())).max().unwrap_or(0);
            if self.shared.play_pos.load(Relaxed) >= end {
                self.shared.play_pos.store(0, Relaxed);
            }
        }
        if !on || !self.shared.recording.load(Relaxed) {
            self.transport(on, false);
        }
        self.mark();
    }

    /// Move the playhead (frames). Ignored while recording.
    pub fn locate(&self, frames: u64) {
        let sh = &self.shared;
        if sh.recording.load(Relaxed) {
            return;
        }
        sh.play_pos.store(frames, Relaxed);
        if sh.playing.load(Relaxed) {
            let _ = self.ctl.lock().unwrap().cmds.push(Cmd::Transport { play: true, record: false, pos: frames });
        }
        self.mark();
    }

    /// Change the arrangement; the audio thread gets a fresh snapshot.
    pub fn edit<R>(&self, f: impl FnOnce(&mut Recorder) -> R) -> R {
        let mut r = self.recorder.lock().unwrap();
        let out = f(&mut r);
        self.publish(&r);
        drop(r);
        self.mark();
        out
    }

    /// Round-trip latency estimate in frames, used to line overdubs up with what the player heard.
    pub fn latency_frames(&self) -> u64 {
        let io = self.io.lock().unwrap();
        (io.buffer as u64) * 3 + 48
    }

    fn publish(&self, r: &Recorder) {
        let _ = self.ctl.lock().unwrap().cmds.push(Cmd::Arrange(Arc::new(r.arrangement())));
    }

    fn transport(&self, play: bool, record: bool) {
        let sh = &self.shared;
        let pos = sh.play_pos.load(Relaxed);
        sh.playing.store(play, Relaxed);
        sh.recording.store(play && record, Relaxed);
        let _ = self.ctl.lock().unwrap().cmds.push(Cmd::Transport { play, record, pos });
    }

    fn save(&self) {
        let ctl = self.ctl.lock().unwrap();
        let sh = &self.shared;
        let wanted = self.wanted.lock().unwrap().clone();
        let io = self.io.lock().unwrap();
        let s = Saved {
            chain: ctl
                .slots
                .iter()
                .map(|s| SavedSlot {
                    kind: s.info.id.into(),
                    params: s.info.params.iter().enumerate().map(|(i, p)| (p.id.to_string(), s.params.get(i))).collect(),
                    bypass: s.bypass.load(Relaxed),
                    preset: s.preset.lock().unwrap().clone(),
                })
                .collect(),
            input_gain_db: sh.input_gain_db.get(),
            master_db: sh.master_db.get(),
            gate_db: sh.gate_db.get(),
            input_channel: sh.input_channel.load(Relaxed),
            input_device: wanted.0.or_else(|| io.input.as_ref().map(|d| d.name.clone())),
            output_device: wanted.1.or_else(|| io.output.as_ref().map(|d| d.name.clone())),
            bpm: sh.metro_bpm.get(),
            beats: sh.metro_beats.load(Relaxed),
            metro_volume: sh.metro_volume.get(),
            synth_on: sh.synth_on.load(Relaxed),
            synth_level: sh.synth_level.get(),
            synth_through_fx: sh.synth_through_fx.load(Relaxed),
            guitar_level: sh.guitar_level.get(),
            synth_preset: ctl.synth_preset.clone(),
            synth_params: sh.synth_params.specs.iter().enumerate().map(|(i, p)| (p.id.to_string(), sh.synth_params.get(i))).collect(),
            midi_on: sh.midi_on.load(Relaxed),
            midi_per_string: sh.midi_per_string.load(Relaxed),
            calibration: ctl.calibration.clone(),
        };
        let dir = data_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(b) = serde_json::to_vec_pretty(&s) {
            let tmp = dir.join("state.json.tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(tmp, dir.join("state.json"));
            }
        }
    }
}

pub fn synth_preset_values(name: &str) -> Option<Vec<f32>> {
    let p = prozess_synth::PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name))?;
    let mut v: Vec<f32> = prozess_synth::PARAMS.iter().map(|p| p.default).collect();
    for (id, val) in p.values {
        if let Some(i) = prozess_synth::PARAMS.iter().position(|s| s.id == *id) {
            v[i] = prozess_synth::PARAMS[i].clamp(*val);
        }
    }
    Some(v)
}

// ---------------------------------------------------------------- threads

fn housekeeping(e: Arc<Engine>) {
    let mut last_save = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(10));
        let mut ctl = e.ctl.lock().unwrap();
        while let Ok(g) = ctl.garbage.pop() {
            drop(g);
        }
        if !ctl.ramps.is_empty() {
            let now = Instant::now();
            let slots = ctl.slots.clone();
            ctl.ramps.retain(|r| {
                let t = ((now - r.start).as_secs_f32() / r.dur.as_secs_f32()).min(1.0);
                let v = r.from + (r.to - r.from) * t;
                match r.slot {
                    Some(id) => {
                        if let Some(s) = slots.iter().find(|s| s.id == id) {
                            s.params.set(r.index, v);
                        } else {
                            return false;
                        }
                    }
                    None => e.shared.synth_params.set(r.index, v),
                }
                t < 1.0
            });
            e.dirty.store(true, Relaxed);
        }
        drop(ctl);
        if e.dirty.load(Relaxed) && last_save.elapsed() > Duration::from_secs(2) {
            e.dirty.store(false, Relaxed);
            e.save();
            last_save = Instant::now();
        }
    }
}

fn list_devices(host: &cpal::Host) -> (Vec<(cpal::Device, DeviceInfo)>, Vec<(cpal::Device, DeviceInfo)>) {
    let info = |d: &cpal::Device, input: bool| -> Option<DeviceInfo> {
        let desc = d.description().ok()?;
        let cfg = if input { d.default_input_config().ok()? } else { d.default_output_config().ok()? };
        Some(DeviceInfo {
            id: d.id().map(|i| i.to_string()).unwrap_or_default(),
            name: desc.name().to_string(),
            builtin: desc.interface_type() == cpal::InterfaceType::BuiltIn
                || desc.name().contains("MacBook")
                || desc.name().contains("iMac"),
            hardware: matches!(
                desc.interface_type(),
                cpal::InterfaceType::Usb | cpal::InterfaceType::Pci | cpal::InterfaceType::FireWire | cpal::InterfaceType::Thunderbolt
            ),
            channels: cfg.channels(),
        })
    };
    let ins = host.input_devices().map(|it| it.filter_map(|d| info(&d, true).map(|i| (d, i))).collect()).unwrap_or_default();
    let outs = host.output_devices().map(|it| it.filter_map(|d| info(&d, false).map(|i| (d, i))).collect()).unwrap_or_default();
    (ins, outs)
}

/// Prefer: explicit choice, then an external interface, then the system default.
fn pick(list: &[(cpal::Device, DeviceInfo)], want: &Option<String>, default: Option<cpal::Device>) -> Option<(cpal::Device, DeviceInfo)> {
    if let Some(w) = want {
        if let Some(x) = list.iter().find(|(_, i)| &i.name == w || &i.id == w) {
            return Some(x.clone());
        }
    }
    if let Some(x) = list.iter().find(|(_, i)| !i.builtin && i.hardware) {
        return Some(x.clone());
    }
    let d = default?;
    let id = d.id().map(|i| i.to_string()).unwrap_or_default();
    list.iter().find(|(_, i)| i.id == id).cloned().or_else(|| list.first().cloned())
}

struct Streams {
    _input: Option<cpal::Stream>,
    _output: cpal::Stream,
    in_id: Option<String>,
    out_id: String,
    failed: Arc<AtomicBool>,
}

fn io_thread(e: Arc<Engine>, rx: mpsc::Receiver<IoReq>, mut want_in: Option<String>, mut want_out: Option<String>) {
    let host = cpal::default_host();
    let mut streams: Option<Streams> = None;
    let mut last_sig = String::new();
    let mut force = true;
    loop {
        let (ins, outs) = list_devices(&host);
        let sig: String = ins.iter().chain(outs.iter()).map(|(_, i)| i.id.as_str()).collect::<Vec<_>>().join("|");
        let changed = sig != last_sig;
        last_sig = sig;

        let input = pick(&ins, &want_in, host.default_input_device());
        let output = pick(&outs, &want_out, host.default_output_device());
        let failed = streams.as_ref().map(|s| s.failed.load(Relaxed)).unwrap_or(false);
        let differs = match (&streams, &output) {
            (Some(s), Some((_, o))) => s.out_id != o.id || s.in_id != input.as_ref().map(|(_, i)| i.id.clone()),
            (None, Some(_)) => true,
            _ => false,
        };

        if force || failed || differs {
            drop(streams.take());
            let mut status = IoStatus {
                inputs: ins.iter().map(|(_, i)| i.clone()).collect(),
                outputs: outs.iter().map(|(_, i)| i.clone()).collect(),
                ..Default::default()
            };
            if let Some(out) = output {
                match open_streams(&e, input.clone(), out.clone()) {
                    Ok((s, sr, buf)) => {
                        // built-in mic into built-in speakers howls; never monitor that pair
                        if input.as_ref().is_some_and(|(_, i)| i.builtin) && out.1.builtin {
                            e.shared.monitor.store(false, Relaxed);
                        }
                        status.input = input.map(|(_, i)| i);
                        status.output = Some(out.1);
                        status.sample_rate = sr;
                        status.buffer = buf;
                        streams = Some(s);
                    }
                    Err(err) => status.error = Some(err),
                }
            } else {
                status.error = Some("No output device found".into());
            }
            *e.io.lock().unwrap() = status;
            e.mark();
            force = false;
        } else if changed {
            let mut io = e.io.lock().unwrap();
            io.inputs = ins.iter().map(|(_, i)| i.clone()).collect();
            io.outputs = outs.iter().map(|(_, i)| i.clone()).collect();
            drop(io);
            e.mark();
        }

        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(IoReq::Set { input, output }) => {
                if input.is_some() {
                    want_in = input;
                }
                if output.is_some() {
                    want_out = output;
                }
                *e.wanted.lock().unwrap() = (want_in.clone(), want_out.clone());
                force = true;
                e.dirty.store(true, Relaxed);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
    }
}

fn open_streams(
    e: &Arc<Engine>,
    input: Option<(cpal::Device, DeviceInfo)>,
    output: (cpal::Device, DeviceInfo),
) -> Result<(Streams, u32, u32), String> {
    let out_cfg = output.0.default_output_config().map_err(|x| x.to_string())?;
    let sr = out_cfg.sample_rate();
    let buf = match out_cfg.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => 128u32.clamp(*min, *max),
        _ => 128,
    };
    let mut cfg: cpal::StreamConfig = out_cfg.config();
    cfg.buffer_size = cpal::BufferSize::Fixed(buf);
    let out_ch = cfg.channels as usize;
    let failed = Arc::new(AtomicBool::new(false));

    // rebuild the rt state for the new rate; streams are down so the lock is free
    {
        let mut rt = e.rt.lock().unwrap();
        let srf = sr as f32;
        if (rt.sr - srf).abs() > 0.5 {
            rt.sr = srf;
            for s in rt.chain.iter_mut() {
                s.fx = (s.slot.info.create)(srf);
            }
            rt.synth = prozess_synth::Synth::new(srf);
            rt.in_gain = Smoother::new(srf, 20.0, 1.0);
            rt.master = Smoother::new(srf, 20.0, 0.0);
            rt.guitar = Smoother::new(srf, 20.0, 1.0);
            rt.synth_gain = Smoother::new(srf, 20.0, 0.0);
        }
        rt.primed = input.is_none();
        rt.target_fill = buf as usize + 48;
        rt.input = None;
    }
    e.shared.sample_rate.store(sr, Relaxed);

    let mut in_stream = None;
    let mut in_id = None;
    if let Some((dev, info)) = input {
        let in_cfg = dev.default_input_config().map_err(|x| x.to_string())?;
        let mut icfg: cpal::StreamConfig = in_cfg.config();
        icfg.sample_rate = sr;
        icfg.buffer_size = cpal::BufferSize::Fixed(buf);
        let ch = (icfg.channels as usize).max(1);
        let (mut p, cons) = rtrb::RingBuffer::<f32>::new(8192);
        let sh = e.shared.clone();
        let mut env = vec![0.0f32; ch];
        let mut active = 0usize;
        let f2 = failed.clone();
        let res = dev.build_input_stream::<f32, _, _>(
            icfg,
            move |data: &[f32], _: &cpal::InputCallbackInfo| {
                let want = sh.input_channel.load(Relaxed);
                if want < 0 {
                    // auto: follow the loudest channel, with hysteresis
                    for frame in data.chunks_exact(ch) {
                        for (c, x) in frame.iter().enumerate() {
                            let a = x.abs();
                            env[c] = if a > env[c] { a } else { env[c] * 0.9999 };
                        }
                    }
                    let (best, lvl) = env.iter().enumerate().fold((0, 0.0f32), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
                    if best != active && lvl > 0.003 && lvl > env[active] * 2.5 {
                        active = best;
                    }
                } else {
                    active = (want as usize).min(ch - 1);
                }
                sh.active_channel.store(active as u32, Relaxed);
                let frames = data.len() / ch;
                if let Ok(mut c) = p.write_chunk_uninit(frames.min(p.slots())) {
                    let len = c.len();
                    let (a, b) = c.as_mut_slices();
                    for (i, d) in a.iter_mut().chain(b.iter_mut()).enumerate() {
                        d.write(data[i * ch + active]);
                    }
                    unsafe { c.commit(len) };
                }
            },
            move |err| {
                eprintln!("input stream error: {err}");
                f2.store(true, Relaxed);
            },
            None,
        );
        match res.and_then(|s| s.play().map(|_| s)) {
            Ok(s) => {
                e.rt.lock().unwrap().input = Some(cons);
                in_stream = Some(s);
                in_id = Some(info.id.clone());
            }
            Err(err) => {
                eprintln!("input open failed ({err}); running output only");
                e.rt.lock().unwrap().primed = true;
            }
        }
    }

    let rt = e.rt.clone();
    let sh = e.shared.clone();
    let f3 = failed.clone();
    let mut ftz = false;
    let out_stream = output
        .0
        .build_output_stream::<f32, _, _>(
            cfg,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                if !ftz {
                    enable_ftz();
                    ftz = true;
                }
                let t0 = Instant::now();
                match rt.try_lock() {
                    Ok(mut rt) => {
                        rt.handle_cmds(&sh);
                        rt.render(&sh, data, out_ch);
                        let budget = (data.len() / out_ch) as f32 / rt.sr;
                        let load = t0.elapsed().as_secs_f32() / budget;
                        let c = sh.cpu.get();
                        sh.cpu.set(c + (load - c) * 0.05);
                    }
                    Err(_) => data.fill(0.0),
                }
            },
            move |err| {
                eprintln!("output stream error: {err}");
                f3.store(true, Relaxed);
            },
            None,
        )
        .map_err(|x| x.to_string())?;
    out_stream.play().map_err(|x| x.to_string())?;
    Ok((Streams { _input: in_stream, _output: out_stream, in_id, out_id: output.1.id.clone(), failed }, sr, buf))
}

fn analysis_thread(
    e: Arc<Engine>,
    mut rx: rtrb::Consumer<f32>,
    mut synth: rtrb::Producer<SynthEvent>,
    calib: mpsc::Receiver<CalibReq>,
) {
    let mut sr = e.shared.sample_rate.load(Relaxed);
    let mut det = prozess_strings::Detector::new(sr as f32);
    let mut buf = vec![0.0f32; 4096];
    let midi = midir::MidiOutput::new("Prozess").ok().and_then(|m| {
        #[cfg(target_os = "macos")]
        {
            use midir::os::unix::VirtualOutput;
            m.create_virtual("Prozess Guitar").ok()
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = m;
            None
        }
    });
    let mut midi = midi;
    e.strings.lock().unwrap().midi_ok = midi.is_some();
    let mut sounding: Option<(u8, u8)> = None;
    let mut synth_was_on = false;
    let mut last_ui = Instant::now();
    loop {
        while let Ok(req) = calib.try_recv() {
            match req {
                CalibReq::Start(s) => {
                    det.calibrate(s);
                    e.strings.lock().unwrap().calibrating = Some(s);
                }
                CalibReq::Load(d) => det.load_calibration(&d),
            }
        }
        let now_sr = e.shared.sample_rate.load(Relaxed);
        if now_sr != sr {
            sr = now_sr;
            let cal = det.calibration();
            det = prozess_strings::Detector::new(sr as f32);
            det.load_calibration(&cal);
        }
        let n = rx.slots().min(buf.len());
        if n == 0 {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        if let Ok(c) = rx.read_chunk(n) {
            let (a, b) = c.as_slices();
            buf[..a.len()].copy_from_slice(a);
            buf[a.len()..a.len() + b.len()].copy_from_slice(b);
            c.commit_all();
        }
        let synth_on = e.shared.synth_on.load(Relaxed);
        let midi_on = e.shared.midi_on.load(Relaxed);
        let per_string = e.shared.midi_per_string.load(Relaxed);
        let mut events: [Option<prozess_strings::Event>; 16] = [None; 16];
        let mut ne = 0;
        det.process(&buf[..n], &mut |ev| {
            if ne < events.len() {
                events[ne] = Some(ev);
                ne += 1;
            }
        });
        for ev in events.iter().flatten() {
            use prozess_strings::Event::*;
            let ch = |s: u8| if per_string { s.min(15) } else { 0 };
            match *ev {
                NoteOn { note, velocity, string, .. } => {
                    if let Some((n0, s0)) = sounding.take() {
                        if synth_on {
                            let _ = synth.push(SynthEvent::Off(n0));
                        }
                        if let (true, Some(m)) = (midi_on, midi.as_mut()) {
                            let _ = m.send(&[0x80 | ch(s0), n0, 0]);
                        }
                    }
                    sounding = Some((note, string));
                    if synth_on {
                        let _ = synth.push(SynthEvent::On(note, velocity));
                    }
                    if let (true, Some(m)) = (midi_on, midi.as_mut()) {
                        let _ = m.send(&[0xE0 | ch(string), 0, 0x40]);
                        let _ = m.send(&[0x90 | ch(string), note, ((velocity * 127.0) as u8).clamp(1, 127)]);
                    }
                    let mut ui = e.strings.lock().unwrap();
                    ui.last_note = Some((note, string));
                    ui.history.push((note, string, velocity));
                    if ui.history.len() > 32 {
                        ui.history.remove(0);
                    }
                }
                NoteOff { note, string } => {
                    if sounding.map(|s| s.0) == Some(note) {
                        sounding = None;
                    }
                    if synth_on {
                        let _ = synth.push(SynthEvent::Off(note));
                    }
                    if let (true, Some(m)) = (midi_on, midi.as_mut()) {
                        let _ = m.send(&[0x80 | ch(string), note, 0]);
                    }
                }
                PitchBend { semitones } => {
                    if synth_on {
                        let _ = synth.push(SynthEvent::Bend(semitones));
                    }
                    if let (true, Some(m), Some((_, s))) = (midi_on, midi.as_mut(), sounding) {
                        let v = ((semitones / 2.0).clamp(-1.0, 1.0) * 8191.0 + 8192.0) as u16;
                        let _ = m.send(&[0xE0 | ch(s), (v & 0x7f) as u8, (v >> 7) as u8]);
                    }
                }
                Expression(x) => {
                    if synth_on {
                        let _ = synth.push(SynthEvent::Expr(x));
                    }
                }
            }
        }
        if synth_was_on && !synth_on {
            let _ = synth.push(SynthEvent::AllOff);
        }
        synth_was_on = synth_on;
        if last_ui.elapsed() > Duration::from_millis(16) {
            last_ui = Instant::now();
            let st = det.state();
            let mut ui = e.strings.lock().unwrap();
            ui.state = st;
            ui.calibrating = st.calibrating;
            if ui.calibrating.is_some() {
                let cal = det.calibration();
                drop(ui);
                let mut ctl = e.ctl.lock().unwrap();
                if ctl.calibration != cal {
                    ctl.calibration = cal;
                    e.dirty.store(true, Relaxed);
                }
            }
        }
    }
}

fn recorder_thread(e: Arc<Engine>, mut rx: rtrb::Consumer<f32>) {
    let mut cur: Vec<f32> = Vec::new();
    let mut was = false;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        let rec = e.shared.recording.load(Relaxed);
        let n = rx.slots();
        if let Ok(c) = rx.read_chunk(n) {
            let (a, b) = c.as_slices();
            cur.extend_from_slice(a);
            cur.extend_from_slice(b);
            c.commit_all();
        }
        if rec || !cur.is_empty() {
            let mut r = e.recorder.lock().unwrap();
            let mut i = r.live_peaks.len() * PEAK_HOP * 2;
            while i + PEAK_HOP * 2 <= cur.len() {
                let p = cur[i..i + PEAK_HOP * 2].iter().fold(0.0f32, |m, x| m.max(x.abs()));
                r.live_peaks.push(p);
                i += PEAK_HOP * 2;
            }
            r.live_len = cur.len() / 2;
        }
        if was && !rec && !cur.is_empty() {
            let audio = std::mem::take(&mut cur);
            let sr = e.shared.sample_rate.load(Relaxed);
            let start = e.shared.rec_start.load(Relaxed) as i64 - e.latency_frames() as i64;
            let dir = takes_dir();
            let path = dir.join(format!("prozess-{}.wav", file_stamp()));
            let mut r = e.recorder.lock().unwrap();
            let mut peaks = std::mem::take(&mut r.live_peaks);
            let done = peaks.len() * PEAK_HOP * 2;
            if done < audio.len() {
                peaks.push(audio[done..].iter().fold(0.0f32, |m, x| m.max(x.abs())));
            }
            r.takes += 1;
            let name = format!("Take {} · {}", r.takes, clock_string());
            let src = Arc::new(Source { name, path: path.display().to_string(), audio, peaks });
            let track = r.rec_track.take();
            r.add_take(track, src.clone(), start);
            r.live_len = 0;
            e.publish(&r);
            drop(r);
            e.mark();
            let _ = std::fs::create_dir_all(&dir);
            let spec = hound::WavSpec { channels: 2, sample_rate: sr, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
            if let Ok(mut w) = hound::WavWriter::create(&path, spec) {
                for s in &src.audio {
                    let _ = w.write_sample(*s);
                }
                let _ = w.finalize();
            }
        }
        if !rec && !was {
            cur.clear();
        }
        was = rec;
    }
}

fn civil(secs: u64) -> (i64, u32, u32, u32, u32, u32) {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y, m, d, (rem / 3600) as u32, (rem / 60 % 60) as u32, (rem % 60) as u32)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ponytail: UTC timestamps; add a tz lookup if local time in take names matters
fn clock_string() -> String {
    let (_, _, _, h, mi, s) = civil(now_secs());
    format!("{h:02}:{mi:02}:{s:02}")
}

fn file_stamp() -> String {
    let (y, m, d, h, mi, s) = civil(now_secs());
    format!("{y}{m:02}{d:02}-{h:02}{mi:02}{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(frames: usize) -> Arc<Source> {
        Arc::new(Source { name: "t".into(), path: String::new(), audio: vec![1.0; frames * 2], peaks: Vec::new() })
    }

    #[test]
    fn clip_edit_math() {
        let mut c = Clip { id: 1, src: src(10_000), start: 1000, offset: 0, len: 10_000 };
        c.trim_start(3000);
        assert_eq!((c.start, c.offset, c.len, c.end()), (3000, 2000, 8000, 11_000));
        c.trim_start(0); // can't reveal audio before the source start
        assert_eq!((c.start, c.offset, c.len), (1000, 0, 10_000));
        c.trim_end(50_000); // nor past its end
        assert_eq!(c.len, 10_000);
        c.trim_end(6000);
        assert_eq!(c.end(), 6000);
        let r = c.split(4000, 2).unwrap();
        assert_eq!((c.start, c.len), (1000, 3000));
        assert_eq!((r.start, r.offset, r.len, r.end()), (4000, 3000, 2000, 6000));
        assert!(c.split(1001, 3).is_none());
        c.slide(-50);
        assert_eq!(c.start, 0);
    }

    #[test]
    fn latency_shift_trims_head() {
        let mut r = Recorder::default();
        let id = r.add_take(None, src(5000), -300).unwrap();
        let c = r.clip_mut(id).unwrap().clone();
        assert_eq!((c.start, c.offset, c.len), (0, 300, 4700));
        assert_eq!(r.tracks.len(), 1);
    }

    #[test]
    fn pan_law() {
        let (l, r) = pan_gains(0.0);
        assert!((l - 1.0).abs() < 1e-6 && (r - 1.0).abs() < 1e-6);
        for p in [-1.0, -0.4, 0.3, 1.0] {
            let (l, r) = pan_gains(p);
            assert!((l * l + r * r - 2.0).abs() < 1e-5);
        }
        assert!(pan_gains(-1.0).1.abs() < 1e-6);
    }

    #[test]
    fn mix_offsets_and_fades() {
        let c = Clip { id: 1, src: src(1000), start: 100, offset: 0, len: 200 };
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        assert!(!mix_clips(&[c.clone()], 0, 10, &mut l, &mut r));
        assert!(mix_clips(&[c.clone()], 80, 10, &mut l, &mut r));
        assert_eq!(l[19], 0.0);
        assert!((l[20] - 0.1).abs() < 1e-6); // first sample of the clip fades in
        assert_eq!(l[40], 1.0);
        let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
        mix_clips(&[c], 260, 10, &mut l, &mut r);
        assert!((l[39] - 0.1).abs() < 1e-6); // last sample fades out
        assert_eq!(l[40], 0.0);
    }

    #[test]
    fn civil_date() {
        assert_eq!(super::civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(super::civil(1_766_232_000), (2025, 12, 20, 12, 0, 0));
    }
}
