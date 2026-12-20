//! Prozess synthesizer: played by the guitar pitch/string detector (guitar-to-MIDI).
//! Four engines (virtual analog, tonewheel organ, tape replay, FM) share a ZDF filter, envelopes,
//! glide, vibrato, drive, rotary speaker, ensemble and stereo width.

mod fx;
mod voice;

use fx::{Drive, Ensemble, Ramp, Rotary};
use prozess_core::dsp::DcBlocker;
use prozess_core::*;
use voice::{sin2pi, Ctx, Rates, Voice, CR};

pub const NUM_VOICES: usize = 10;

pub const P_ENGINE: usize = 0;
pub const P_MODE: usize = 1;
pub const P_GLIDE: usize = 2;
pub const P_SHAPE: usize = 3;
pub const P_SUB: usize = 4;
pub const P_NOISE: usize = 5;
pub const P_SYNC: usize = 6;
pub const P_DETUNE: usize = 7;
pub const P_REGISTRATION: usize = 8;
pub const P_PERCUSSION: usize = 9;
pub const P_CLICK: usize = 10;
pub const P_ROTARY: usize = 11;
pub const P_TAPE_VOICE: usize = 12;
pub const P_TAPE_AGE: usize = 13;
pub const P_FM_ALGO: usize = 14;
pub const P_FM_INDEX: usize = 15;
pub const P_FILTER: usize = 16;
pub const P_CUTOFF: usize = 17;
pub const P_RESONANCE: usize = 18;
pub const P_FILTER_ENV: usize = 19;
pub const P_FILTER_DECAY: usize = 20;
pub const P_ATTACK: usize = 21;
pub const P_DECAY: usize = 22;
pub const P_SUSTAIN: usize = 23;
pub const P_RELEASE: usize = 24;
pub const P_LFO_RATE: usize = 25;
pub const P_VIBRATO: usize = 26;
pub const P_EXPRESSION: usize = 27;
pub const P_CHORUS: usize = 28;
pub const P_WIDTH: usize = 29;
pub const P_DRIVE: usize = 30;
pub const P_LEVEL: usize = 31;

const REGISTRATIONS: [&str; 8] = ["Full", "Jazz", "Gospel", "Church", "Flute", "Mellow", "Reed", "Rock"];
const DRAWBARS: [[u8; 9]; 8] = [
    [8, 8, 8, 8, 8, 8, 8, 8, 8],
    [8, 8, 8, 0, 0, 0, 0, 0, 0],
    [8, 8, 8, 8, 0, 0, 0, 0, 0],
    [8, 6, 8, 8, 6, 6, 4, 5, 6],
    [0, 0, 8, 4, 0, 0, 0, 0, 0],
    [8, 3, 8, 0, 0, 0, 0, 0, 0],
    [0, 0, 8, 0, 7, 0, 5, 0, 0],
    [8, 8, 8, 0, 0, 0, 8, 8, 8],
];

pub static PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("engine", "Engine", &["Analog", "Organ", "Tape", "FM"], 0),
    ParamSpec::choice("mode", "Mode", &["Poly", "Mono", "Legato"], 0),
    ParamSpec::new("glide", "Glide", 0.0, 1000.0, 0.0, "ms"),
    ParamSpec::new("shape", "Shape", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("sub", "Sub", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("noise", "Noise", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("sync", "Sync", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("detune", "Detune", 0.0, 1.0, 0.2, ""),
    ParamSpec::choice("registration", "Drawbars", &REGISTRATIONS, 1),
    ParamSpec::choice("percussion", "Perc", &["Off", "2nd", "3rd"], 0),
    ParamSpec::new("click", "Click", 0.0, 1.0, 0.3, ""),
    ParamSpec::choice("rotary", "Rotary", &["Off", "Slow", "Fast"], 0),
    ParamSpec::choice("tape_voice", "Tape", &["Strings", "Flutes", "Choir", "Cello"], 0),
    ParamSpec::new("tape_age", "Age", 0.0, 1.0, 0.3, ""),
    ParamSpec::choice("fm_algo", "FM Type", &["E.Piano", "Bells", "Glass", "Bass", "Brass"], 0),
    ParamSpec::new("fm_index", "FM Index", 0.0, 1.0, 0.5, ""),
    ParamSpec::choice("filter", "Filter", &["Ladder", "LP 12", "Band", "High"], 0),
    ParamSpec::new("cutoff", "Cutoff", 30.0, 18000.0, 3000.0, "Hz").log(),
    ParamSpec::new("resonance", "Reso", 0.0, 1.0, 0.2, ""),
    ParamSpec::new("filter_env", "Flt Env", -1.0, 1.0, 0.3, ""),
    ParamSpec::new("filter_decay", "Flt Decay", 10.0, 5000.0, 400.0, "ms").log(),
    ParamSpec::new("attack", "Attack", 1.0, 5000.0, 5.0, "ms").log(),
    ParamSpec::new("decay", "Decay", 10.0, 8000.0, 400.0, "ms").log(),
    ParamSpec::new("sustain", "Sustain", 0.0, 1.0, 0.8, ""),
    ParamSpec::new("release", "Release", 5.0, 8000.0, 250.0, "ms").log(),
    ParamSpec::new("lfo_rate", "LFO Rate", 0.1, 12.0, 5.0, "Hz").log(),
    ParamSpec::new("vibrato", "Vibrato", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("expression", "Express", 0.0, 1.0, 0.3, ""),
    ParamSpec::new("chorus", "Chorus", 0.0, 1.0, 0.2, ""),
    ParamSpec::new("width", "Width", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("drive", "Drive", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("level", "Level", 0.0, 1.0, 0.7, ""),
];

/// Read by AI agents over MCP.
pub const DESCRIPTION: &str = "Guitar-driven synthesizer with four engines, played live by the string/pitch detector. \
ENGINE picks the sound source: Analog (band-limited saw/square/pulse oscillators), Organ (drawbar tonewheel organ), \
Tape (tape-replay strings, flutes, choir, cello with wow/flutter and an 8-second tape limit) or FM (electric piano, bells, glass, bass, brass). \
MODE: Poly plays chords; Mono is one voice that retriggers; Legato is one voice that slides between overlapping notes without retriggering (best for fast single-note lines). \
GLIDE is the portamento time between notes. \
SHAPE: on Analog morphs saw -> square -> thin pulse; on Tape it is brightness (strings/cello), breathiness (flutes) or vowel oo->ah->eh (choir). \
SUB adds a square one octave down (Analog), NOISE adds breath/noise (Analog), SYNC sweeps a hard-synced oscillator for a tearing lead (Analog), \
DETUNE thickens Analog with three detuned oscillators. \
DRAWBARS picks the organ registration (Full, Jazz, Gospel, Church, Flute, Mellow, Reed, Rock); PERC adds the organ's percussive 2nd or 3rd harmonic ping on the first note of a phrase; \
CLICK is the organ key-contact click. ROTARY runs a rotating speaker (Slow/Fast, with realistic spin-up) on any engine. \
TAPE picks the tape source; AGE is how worn the tape is: more wow, flutter, hiss, dropouts, saturation and a duller top. \
FM TYPE picks the FM algorithm and FM INDEX its brightness/bark (velocity also drives it). \
FILTER type and CUTOFF/RESO shape the tone (lower cutoff = darker, more reso = more whistle); FLT ENV is how much the filter opens (positive) or closes (negative) on each note and FLT DECAY how fast it closes back (also the FM brightness decay). \
ATTACK/DECAY/SUSTAIN/RELEASE shape the volume of each note (long attack = swell, short release = staccato). \
VIBRATO depth and LFO RATE add pitch vibrato that fades in after each note. \
EXPRESS makes the synth follow the guitar's picking dynamics: louder and brighter when picked hard, fading as the string decays. \
CHORUS is a lush three-phase ensemble, WIDTH the stereo spread, DRIVE a warm overdrive (the organ growl), LEVEL the output volume.";

pub static PRESETS: &[Preset] = &[
    Preset {
        name: "Church Organ",
        values: &[
            ("engine", 1.0), ("registration", 3.0), ("click", 0.1), ("attack", 8.0), ("decay", 1000.0), ("sustain", 1.0),
            ("release", 450.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0), ("chorus", 0.35), ("width", 0.8),
            ("expression", 0.0), ("level", 0.65),
        ],
    },
    Preset {
        name: "Jazz Organ",
        values: &[
            ("engine", 1.0), ("registration", 1.0), ("percussion", 2.0), ("click", 0.6), ("rotary", 1.0), ("attack", 1.0),
            ("sustain", 1.0), ("release", 15.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0), ("drive", 0.25),
            ("chorus", 0.1), ("expression", 0.2), ("level", 0.6),
        ],
    },
    Preset {
        name: "Gospel Organ",
        values: &[
            ("engine", 1.0), ("registration", 2.0), ("percussion", 1.0), ("click", 0.5), ("rotary", 2.0), ("attack", 1.0),
            ("sustain", 1.0), ("release", 20.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0), ("drive", 0.45),
            ("chorus", 0.0), ("expression", 0.2), ("level", 0.62),
        ],
    },
    Preset {
        name: "Tape Flutes",
        values: &[
            ("engine", 2.0), ("tape_voice", 1.0), ("tape_age", 0.4), ("shape", 0.5), ("attack", 2.0), ("decay", 1000.0),
            ("sustain", 1.0), ("release", 180.0), ("cutoff", 9000.0), ("resonance", 0.0), ("filter_env", 0.0), ("chorus", 0.1),
        ],
    },
    Preset {
        name: "Tape Strings",
        values: &[
            ("engine", 2.0), ("tape_voice", 0.0), ("tape_age", 0.45), ("shape", 0.4), ("attack", 2.0), ("sustain", 1.0),
            ("release", 300.0), ("cutoff", 8000.0), ("resonance", 0.0), ("filter_env", 0.0), ("chorus", 0.3), ("width", 0.7),
        ],
    },
    Preset {
        name: "Tape Choir",
        values: &[
            ("engine", 2.0), ("tape_voice", 2.0), ("tape_age", 0.4), ("shape", 0.5), ("attack", 2.0), ("sustain", 1.0),
            ("release", 420.0), ("cutoff", 9000.0), ("resonance", 0.0), ("filter_env", 0.0), ("chorus", 0.4), ("width", 0.8),
        ],
    },
    Preset {
        name: "Tape Cello",
        values: &[
            ("engine", 2.0), ("tape_voice", 3.0), ("tape_age", 0.35), ("shape", 0.45), ("attack", 2.0), ("sustain", 1.0),
            ("release", 260.0), ("cutoff", 7000.0), ("resonance", 0.0), ("filter_env", 0.0), ("chorus", 0.15),
        ],
    },
    Preset {
        name: "Warm Pad",
        values: &[
            ("shape", 0.15), ("detune", 0.45), ("sub", 0.2), ("cutoff", 1400.0), ("resonance", 0.15), ("filter_env", 0.25),
            ("filter_decay", 1500.0), ("attack", 600.0), ("decay", 1500.0), ("sustain", 0.85), ("release", 1200.0),
            ("chorus", 0.6), ("width", 0.8), ("expression", 0.5), ("vibrato", 0.05), ("lfo_rate", 4.5),
        ],
    },
    Preset {
        name: "Analog Brass",
        values: &[
            ("detune", 0.3), ("cutoff", 700.0), ("resonance", 0.15), ("filter_env", 0.55), ("filter_decay", 600.0),
            ("attack", 60.0), ("decay", 800.0), ("sustain", 0.75), ("release", 200.0), ("expression", 0.5), ("chorus", 0.25),
            ("vibrato", 0.08), ("lfo_rate", 5.5),
        ],
    },
    Preset {
        name: "Saw Lead",
        values: &[
            ("mode", 2.0), ("glide", 60.0), ("detune", 0.25), ("cutoff", 2500.0), ("resonance", 0.3), ("filter_env", 0.35),
            ("filter_decay", 500.0), ("attack", 3.0), ("sustain", 0.9), ("release", 120.0), ("vibrato", 0.15),
            ("lfo_rate", 5.5), ("drive", 0.2), ("chorus", 0.15), ("expression", 0.4),
        ],
    },
    Preset {
        name: "Square Lead",
        values: &[
            ("mode", 2.0), ("glide", 40.0), ("shape", 0.5), ("detune", 0.05), ("sub", 0.3), ("filter", 1.0), ("cutoff", 2000.0),
            ("resonance", 0.25), ("filter_env", 0.25), ("attack", 3.0), ("sustain", 1.0), ("release", 100.0),
            ("vibrato", 0.12), ("drive", 0.1), ("level", 0.55),
        ],
    },
    Preset {
        name: "Fat Bass",
        values: &[
            ("mode", 1.0), ("glide", 15.0), ("shape", 0.3), ("detune", 0.35), ("sub", 0.7), ("cutoff", 350.0),
            ("resonance", 0.35), ("filter_env", 0.5), ("filter_decay", 250.0), ("attack", 2.0), ("decay", 500.0),
            ("sustain", 0.7), ("release", 80.0), ("drive", 0.35), ("chorus", 0.0), ("width", 0.2),
        ],
    },
    Preset {
        name: "Sub Bass",
        values: &[
            ("mode", 1.0), ("shape", 0.5), ("sub", 1.0), ("detune", 0.0), ("cutoff", 160.0), ("resonance", 0.05),
            ("filter_env", 0.1), ("attack", 3.0), ("sustain", 1.0), ("release", 60.0), ("chorus", 0.0), ("width", 0.0),
            ("drive", 0.1), ("level", 0.85),
        ],
    },
    Preset {
        name: "Glass Bells",
        values: &[
            ("engine", 3.0), ("fm_algo", 2.0), ("fm_index", 0.6), ("attack", 1.0), ("decay", 3000.0), ("sustain", 0.0),
            ("release", 1500.0), ("filter_decay", 1500.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0),
            ("chorus", 0.35), ("width", 0.8), ("level", 0.64),
        ],
    },
    Preset {
        name: "Bell Tower",
        values: &[
            ("engine", 3.0), ("fm_algo", 1.0), ("fm_index", 0.55), ("attack", 1.0), ("decay", 5000.0), ("sustain", 0.0),
            ("release", 3000.0), ("filter_decay", 2500.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0),
            ("chorus", 0.2), ("width", 0.9), ("level", 0.64),
        ],
    },
    Preset {
        name: "Electric Piano",
        values: &[
            ("engine", 3.0), ("fm_algo", 0.0), ("fm_index", 0.45), ("attack", 1.0), ("decay", 2500.0), ("sustain", 0.25),
            ("release", 300.0), ("filter_decay", 700.0), ("cutoff", 18000.0), ("resonance", 0.0), ("filter_env", 0.0),
            ("chorus", 0.3), ("expression", 0.4),
        ],
    },
    Preset {
        name: "FM Bass",
        values: &[
            ("engine", 3.0), ("fm_algo", 3.0), ("mode", 1.0), ("fm_index", 0.55), ("attack", 1.0), ("decay", 800.0),
            ("sustain", 0.6), ("release", 80.0), ("filter_decay", 300.0), ("cutoff", 6000.0), ("resonance", 0.0),
            ("filter_env", 0.0), ("chorus", 0.0), ("width", 0.2), ("level", 0.9),
        ],
    },
    Preset {
        name: "String Ensemble",
        values: &[
            ("detune", 0.5), ("cutoff", 4500.0), ("resonance", 0.05), ("filter_env", 0.0), ("attack", 250.0), ("sustain", 1.0),
            ("release", 900.0), ("chorus", 0.95), ("width", 0.9), ("vibrato", 0.03), ("expression", 0.4), ("level", 0.6),
        ],
    },
    Preset {
        name: "Sync Lead",
        values: &[
            ("mode", 2.0), ("glide", 30.0), ("sync", 0.55), ("detune", 0.1), ("cutoff", 5000.0), ("resonance", 0.15),
            ("filter_env", 0.3), ("filter_decay", 700.0), ("release", 150.0), ("drive", 0.25), ("vibrato", 0.1),
        ],
    },
    Preset {
        name: "Pluck",
        values: &[
            ("shape", 0.1), ("detune", 0.2), ("cutoff", 400.0), ("resonance", 0.3), ("filter_env", 0.75), ("filter_decay", 300.0),
            ("attack", 1.0), ("decay", 900.0), ("sustain", 0.0), ("release", 350.0), ("chorus", 0.35), ("expression", 0.3),
            ("level", 0.9),
        ],
    },
];

const ENGINE_GAIN: [f32; 4] = [0.42, 0.32, 0.5, 0.36];
const PAN_POS: [f32; NUM_VOICES] = [0.0, -0.55, 0.55, -0.3, 0.3, -0.8, 0.8, -0.15, 0.15, -1.0];
const MAX_HELD: usize = 32;

pub struct Synth {
    sr: f32,
    voices: [Voice; NUM_VOICES],
    clock: u32,
    held: [u8; MAX_HELD],
    nheld: usize,
    last_pitch: f32,
    bend_t: f32,
    bend: f32,
    expr_t: f32,
    expr: f32,
    sm: [f32; MAX_PARAMS],
    sm_init: bool,
    cur: [u8; 4],
    gate: f32,
    gate_step: f32,
    closing: bool,
    mode: u8,
    lfo: f32,
    drawbars: [f32; 9],
    phase: usize,
    ctx: Ctx,
    rot: Rotary,
    ens: Ensemble,
    drv: [Drive; 2],
    dc: [DcBlocker; 2],
    out_gain: Ramp,
    drive_mix: Ramp,
    drive_pre: Ramp,
    drive_post: Ramp,
    chorus: Ramp,
    width: Ramp,
    rot_mix: Ramp,
    k_smooth: f32,
    k_bend: f32,
    k_expr: f32,
    k_draw: f32,
    env_key: [f32; 7],
    bar_key: [u8; 2],
    bar_target: [f32; 9],
    pan_w: f32,
    pans: [(f32, f32); NUM_VOICES],
    drive_key: f32,
    perc_lvl: f32,
    rot_s: f32,
}

fn one_pole_coef(seconds: f32, rate: f32) -> f32 {
    1.0 - (-1.0 / (seconds * rate)).exp()
}

impl Synth {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let mut voices = [Voice::default(); NUM_VOICES];
        for (i, v) in voices.iter_mut().enumerate() {
            v.rng.0 = 0x1234_5677 ^ (i as u32).wrapping_mul(0x9E37_79B9);
            v.pan_l = 1.0;
            v.pan_r = 1.0;
        }
        let mut s = Self {
            sr,
            voices,
            clock: 0,
            held: [0; MAX_HELD],
            nheld: 0,
            last_pitch: 60.0,
            bend_t: 0.0,
            bend: 0.0,
            expr_t: 1.0,
            expr: 1.0,
            sm: [0.0; MAX_PARAMS],
            sm_init: false,
            cur: [0; 4],
            gate: 1.0,
            gate_step: 1.0 / (0.008 * sr),
            closing: false,
            mode: 0,
            lfo: 0.0,
            drawbars: [0.0; 9],
            phase: 0,
            ctx: Ctx { sr, ..Ctx::default() },
            rot: Rotary::new(sr),
            ens: Ensemble::new(sr),
            drv: [Drive::default(); 2],
            dc: [DcBlocker::default(); 2],
            out_gain: Ramp::default(),
            drive_mix: Ramp::default(),
            drive_pre: Ramp::default(),
            drive_post: Ramp::default(),
            chorus: Ramp::default(),
            width: Ramp::default(),
            rot_mix: Ramp::default(),
            k_smooth: one_pole_coef(0.02, sr / CR as f32),
            k_bend: one_pole_coef(0.004, sr / CR as f32),
            k_expr: one_pole_coef(0.012, sr / CR as f32),
            k_draw: one_pole_coef(0.03, sr / CR as f32),
            env_key: [-1.0; 7],
            bar_key: [255; 2],
            bar_target: [0.0; 9],
            pan_w: -1.0,
            pans: [(1.0, 1.0); NUM_VOICES],
            drive_key: -1.0,
            perc_lvl: 0.0,
            rot_s: 0.0,
        };
        s.ctx.perc_coef = (-1.0 / (0.28 * sr)).exp();
        s.drive_pre.v = 1.0;
        s.drive_post.v = 1.0;
        s.cur = [PARAMS[P_ENGINE].default as u8, PARAMS[P_FILTER].default as u8, PARAMS[P_TAPE_VOICE].default as u8, PARAMS[P_FM_ALGO].default as u8];
        s
    }

    fn glide_on(&self) -> bool {
        self.sm_init && self.sm[P_GLIDE] > 0.5
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let note = note.min(127);
        if velocity <= 0.0 {
            self.note_off(note);
            return;
        }
        let first = self.nheld == 0;
        self.remove_held(note);
        if self.nheld < MAX_HELD {
            self.held[self.nheld] = note;
            self.nheld += 1;
        }
        self.clock = self.clock.wrapping_add(1);
        let clock = self.clock;
        let glide = self.glide_on();
        match self.mode {
            0 => {
                let from = if glide { Some(self.last_pitch) } else { None };
                let i = self.pick_voice(note);
                self.voices[i].start(note, velocity, from, first, clock);
            }
            m => {
                let v = &mut self.voices[0];
                let sounding = v.active();
                if m == 2 && !first && sounding && v.held {
                    v.legato(note);
                } else {
                    let from = if sounding && (m == 1 && glide || m == 2 && !first) { Some(v.pitch) } else { None };
                    v.start(note, velocity, from, first, clock);
                }
            }
        }
        self.last_pitch = note as f32;
        self.phase = 0;
    }

    pub fn note_off(&mut self, note: u8) {
        self.remove_held(note);
        match self.mode {
            0 => {
                for v in self.voices.iter_mut().filter(|v| v.held && v.note == note) {
                    v.release();
                }
            }
            _ => {
                let v = &mut self.voices[0];
                if v.held && v.note == note {
                    if self.nheld > 0 {
                        v.legato(self.held[self.nheld - 1]);
                        self.last_pitch = v.note as f32;
                    } else {
                        v.release();
                    }
                }
            }
        }
    }

    /// Absolute pitch offset in semitones applied to all voices (e.g. a string bend).
    pub fn pitch_bend(&mut self, semitones: f32) {
        if semitones.is_finite() {
            self.bend_t = semitones.clamp(-48.0, 48.0);
        }
    }

    /// The guitar's playing envelope (0..1), followed according to the `expression` param.
    pub fn set_expression(&mut self, level: f32) {
        if level.is_finite() {
            self.expr_t = level.clamp(0.0, 1.0);
        }
    }

    pub fn all_notes_off(&mut self) {
        self.nheld = 0;
        for v in self.voices.iter_mut() {
            v.release();
        }
    }

    /// Number of voices currently producing sound.
    pub fn active_voices(&self) -> usize {
        self.voices.iter().filter(|v| v.active()).count()
    }

    fn remove_held(&mut self, note: u8) {
        if let Some(i) = self.held[..self.nheld].iter().position(|&n| n == note) {
            self.held.copy_within(i + 1..self.nheld, i);
            self.nheld -= 1;
        }
    }

    fn pick_voice(&self, note: u8) -> usize {
        let v = &self.voices;
        if let Some(i) = (0..NUM_VOICES).find(|&i| v[i].active() && v[i].note == note) {
            return i;
        }
        if let Some(i) = (0..NUM_VOICES).filter(|&i| !v[i].active()).min_by_key(|&i| v[i].age) {
            return i;
        }
        if let Some(i) = (0..NUM_VOICES)
            .filter(|&i| !v[i].held)
            .min_by(|&a, &b| v[a].amp.level.partial_cmp(&v[b].amp.level).unwrap_or(std::cmp::Ordering::Equal))
        {
            return i;
        }
        (0..NUM_VOICES).min_by_key(|&i| v[i].age).unwrap_or(0)
    }

    fn control(&mut self, p: &[f32; MAX_PARAMS], want: [u8; 4]) {
        let sr = self.sr;
        let crate_hz = sr / CR as f32;
        let mut target = *p;
        target[P_CUTOFF] = p[P_CUTOFF].log2();
        if !self.sm_init {
            self.sm = target;
            self.sm_init = true;
            self.rot_s = (p[P_ROTARY] > 0.5) as u8 as f32;
            self.rot_mix.v = self.rot_s;
        }
        let a = self.k_smooth;
        for (s, t) in self.sm.iter_mut().zip(target.iter()) {
            *s += (t - *s) * a;
        }
        let s = &self.sm;

        if want != self.cur {
            if self.gate <= 0.0 {
                self.cur = want;
                for v in self.voices.iter_mut().filter(|v| v.active()) {
                    v.reengine();
                }
                self.closing = false;
            } else {
                self.closing = true;
            }
        } else {
            self.closing = false;
        }

        self.bend += (self.bend_t - self.bend) * self.k_bend;
        self.expr += (self.expr_t - self.expr) * self.k_expr;
        self.lfo = (self.lfo + s[P_LFO_RATE] / crate_hz).fract();

        let perc = p[P_PERCUSSION] as u8;
        let reg_i = (p[P_REGISTRATION] as usize).min(7);
        if self.bar_key != [reg_i as u8, perc] {
            self.bar_key = [reg_i as u8, perc];
            let reg = &DRAWBARS[reg_i];
            let mut sum = 0.0;
            for i in 0..9 {
                let d = reg[i];
                let mut lv = if d == 0 { 0.0 } else { 10f32.powf((d as f32 - 8.0) * 0.15) };
                if perc > 0 {
                    lv *= if i == 8 { 0.0 } else { 0.7 };
                }
                self.bar_target[i] = lv;
                sum += lv;
            }
            let norm = 1.0 / (0.6 + 0.4 * sum);
            self.bar_target.iter_mut().for_each(|x| *x *= norm);
        }
        for i in 0..9 {
            self.drawbars[i] += (self.bar_target[i] - self.drawbars[i]) * self.k_draw;
        }

        let algo_i = (self.cur[3] as usize).min(voice::FM_ALGOS.len() - 1);
        let key = [p[P_ATTACK], p[P_DECAY], p[P_SUSTAIN], p[P_RELEASE], p[P_FILTER_DECAY], algo_i as f32, p[P_GLIDE]];
        let c = &mut self.ctx;
        if key != self.env_key {
            self.env_key = key;
            let [att, dec, sus, rel, fdec, _, glide] = key;
            let algo = &voice::FM_ALGOS[algo_i];
            c.amp = Rates::new(sr, att, dec, sus, rel);
            c.fenv = Rates::new(crate_hz, att, fdec, 0.0, rel);
            c.menv = Rates::new(crate_hz, att * if algo_i == 4 { 1.5 } else { 1.0 }, fdec, algo.m_sus, rel);
            c.tenv = Rates::new(crate_hz, att, fdec * algo.t_dec, algo.t_sus, rel);
            c.glide = if glide < 0.5 { 1.0 } else { 1.0 - (-3.0 / (glide * 0.001 * crate_hz)).exp() };
        }
        let expr_amt = s[P_EXPRESSION];
        c.engine = self.cur[0];
        c.filter = self.cur[1];
        c.tsrc = self.cur[2];
        c.algo = self.cur[3];
        c.bend = self.bend;
        c.vib = s[P_VIBRATO] * s[P_VIBRATO] * 1.2;
        c.lfo = sin2pi(self.lfo);
        c.shape = s[P_SHAPE];
        c.sub = s[P_SUB];
        c.noise = s[P_NOISE] * 0.5;
        c.sync = s[P_SYNC];
        c.detune = s[P_DETUNE];
        c.drawbars = self.drawbars;
        c.perc_k = if perc == 2 { 6 } else { 4 };
        let perc_t = match perc {
            1 => 0.55,
            2 => 0.5,
            _ => 0.0,
        };
        self.perc_lvl += (perc_t - self.perc_lvl) * self.k_draw;
        c.perc_lvl = self.perc_lvl;
        c.click = s[P_CLICK];
        c.age = s[P_TAPE_AGE];
        c.index = s[P_FM_INDEX];
        c.cut_oct = s[P_CUTOFF];
        c.res = s[P_RESONANCE];
        c.env_amt = s[P_FILTER_ENV];
        c.expr_oct = expr_amt * 3.0 * (self.expr - 0.5);
        c.osc_k = (c.shape * 2.0).min(1.0);
        c.osc_pw = 0.5 - (c.shape - 0.5).max(0.0) * 0.8;
        c.sync_on = c.sync > 0.001;
        c.sub_norm = 1.0 / (1.0 + 0.5 * c.sub);
        c.hiss = c.age * c.age * 0.03;
        c.sat = 1.0 + 2.0 * c.age;

        let width = s[P_WIDTH];
        if (width - self.pan_w).abs() > 1e-4 {
            self.pan_w = width;
            for (i, pan) in self.pans.iter_mut().enumerate() {
                let th = (PAN_POS[i] * width * 0.9 + 1.0) * std::f32::consts::FRAC_PI_4;
                *pan = (th.cos() * std::f32::consts::SQRT_2, th.sin() * std::f32::consts::SQRT_2);
            }
        }
        for (v, pan) in self.voices.iter_mut().zip(self.pans.iter()) {
            if v.active() {
                (v.pan_l, v.pan_r) = *pan;
                v.control(&self.ctx);
            }
        }

        let level = s[P_LEVEL] / 0.7;
        let expr_gain = 1.0 - expr_amt + expr_amt * self.expr.sqrt();
        self.out_gain.set(level * level * expr_gain * ENGINE_GAIN[(self.cur[0] & 3) as usize]);
        let drive = s[P_DRIVE];
        if drive != self.drive_key {
            self.drive_key = drive;
            self.drive_mix.set((drive * 5.0).min(1.0));
            self.drive_pre.set(1.0 + drive * 7.0);
            self.drive_post.set((1.0 + drive * 7.0).powf(-0.6));
        } else {
            self.drive_mix.set(self.drive_mix.v);
            self.drive_pre.set(self.drive_pre.v);
            self.drive_post.set(self.drive_post.v);
        }
        self.chorus.set(s[P_CHORUS]);
        self.width.set(width * 2.0);
        let rot = p[P_ROTARY] as u8;
        self.rot_s += ((rot > 0) as u8 as f32 - self.rot_s) * self.k_smooth;
        self.rot_mix.set(self.rot_s);
        self.rot.control(rot == 2);
        self.ens.control(s[P_CHORUS].sqrt());
    }

    /// Overwrites `l`/`r` with the synth output.
    pub fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut p = [0.0f32; MAX_PARAMS];
        for (i, spec) in PARAMS.iter().enumerate() {
            p[i] = spec.clamp(params.get(i).copied().unwrap_or(spec.default));
        }
        let mode = p[P_MODE] as u8;
        let want = [p[P_ENGINE] as u8, p[P_FILTER] as u8, p[P_TAPE_VOICE] as u8, p[P_FM_ALGO] as u8];
        if !self.sm_init {
            self.mode = mode;
            self.cur = want;
        } else if mode != self.mode {
            self.mode = mode;
            self.all_notes_off();
        }

        let mut pos = 0;
        while pos < n {
            if self.phase == 0 {
                self.control(&p, want);
            }
            let m = (CR - self.phase).min(n - pos);
            let mut bl = [0.0f32; CR];
            let mut br = [0.0f32; CR];
            let mut act = [0usize; NUM_VOICES];
            let mut na = 0;
            for (j, v) in self.voices.iter().enumerate() {
                if v.active() {
                    act[na] = j;
                    na += 1;
                }
            }
            let act = &act[..na];
            for i in 0..m {
                let (mut sl, mut sr) = (0.0, 0.0);
                for &j in act {
                    let v = &mut self.voices[j];
                    let y = v.tick(&self.ctx);
                    sl += y * v.pan_l;
                    sr += y * v.pan_r;
                }
                bl[i] = sl;
                br[i] = sr;
            }
            for &j in act {
                self.voices[j].end_chunk();
            }
            for i in 0..m {
                let g = self.out_gain.next();
                let mut x = [bl[i] * g, br[i] * g];
                let dm = self.drive_mix.next();
                let pre = self.drive_pre.next();
                let post = self.drive_post.next();
                if dm > 1e-4 {
                    for (ch, xs) in x.iter_mut().enumerate() {
                        *xs += dm * (self.drv[ch].process(*xs * pre) * post * 1.3 - *xs);
                    }
                }
                let rm = self.rot_mix.next();
                if rm > 1e-4 {
                    let (rl, rr) = self.rot.process(0.5 * (x[0] + x[1]));
                    x[0] += rm * (rl - x[0]);
                    x[1] += rm * (rr - x[1]);
                } else {
                    self.rot.idle();
                }
                let (cl, cr) = self.ens.process(x[0], x[1], self.chorus.next());
                let w = self.width.next();
                let mid = 0.5 * (cl + cr);
                let side = 0.5 * (cl - cr) * w;
                if self.closing {
                    self.gate = (self.gate - self.gate_step).max(0.0);
                } else {
                    self.gate = (self.gate + self.gate_step).min(1.0);
                }
                let gg = self.gate * self.gate * (3.0 - 2.0 * self.gate);
                l[pos + i] = safety(self.dc[0].process(finite((mid + side) * gg)));
                r[pos + i] = safety(self.dc[1].process(finite((mid - side) * gg)));
            }
            pos += m;
            self.phase = (self.phase + m) % CR;
        }
    }
}

#[inline]
fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(-64.0, 64.0)
    } else {
        0.0
    }
}

/// Transparent below 1.0, soft-limits toward 2.0 above.
#[inline]
fn safety(x: f32) -> f32 {
    let a = x.abs();
    if a <= 1.0 {
        x
    } else {
        x.signum() * (1.0 + (a - 1.0) / a)
    }
}
