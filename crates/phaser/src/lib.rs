#![allow(clippy::needless_range_loop)]
use prozess_core::dsp::{db_to_gain, DcBlocker, Smoother};
use prozess_core::*;
use std::f32::consts::PI;

#[cfg(test)]
mod tests;

const LANES: usize = 8;
const VOICES: usize = 4;
const MAX_STAGES: usize = 12;
const TICK: usize = 16;
const STAGE_COUNTS: [usize; 5] = [4, 6, 8, 10, 12];

const RATE: usize = 0;
const DEPTH: usize = 1;
const CENTER: usize = 2;
const FEEDBACK: usize = 3;
const MIX: usize = 4;
const ENV: usize = 5;
const SPREAD: usize = 6;
const STEREO: usize = 7;
const DRIVE: usize = 8;
const LEVEL: usize = 9;
const STAGES: usize = 10;
const SHAPE: usize = 11;
const MODE: usize = 12;
const CONTINUOUS: usize = 10;

const SHAPE_VIBE: usize = 2;
const SHAPE_WALK: usize = 3;
const MODE_CLASSIC: usize = 0;
const MODE_BARBER_UP: usize = 1;

type V = [f32; LANES];

/// tan(x) for 0 <= x < 1.45 as num/den, [5/4] Padé (error < 0.1% across the range we use).
#[inline]
fn tan_parts(x: f32) -> (f32, f32) {
    let x2 = x * x;
    let x4 = x2 * x2;
    (x * (945.0 - 105.0 * x2 + x4), 945.0 - 420.0 * x2 + 15.0 * x4)
}

/// ZDF one-pole gain G = g / (1 + g), g = tan(pi f / fs).
#[inline]
fn zdf_gain(freq: f32, sr: f32) -> f32 {
    let w = PI * freq.clamp(20.0, 0.45 * sr) / sr;
    let (n, d) = tan_parts(w);
    n / (n + d)
}

#[inline]
fn frac(x: f32) -> f32 {
    x - x.floor()
}

struct Rng(u32);
impl Rng {
    fn bipolar(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

struct Phaser {
    sr: f32,
    dt: f32,
    sm: [Smoother; CONTINUOUS],
    first: bool,
    snap_coefs: bool,
    tick_left: usize,

    s: [V; MAX_STAGES],
    g: [V; MAX_STAGES],
    dg: [V; MAX_STAGES],
    y: V,
    w: V,
    dw: V,
    wd: f32,
    dwd: f32,
    fb: f32,
    dfb: f32,
    in_scale: f32,
    d_in_scale: f32,
    mix: f32,
    dmix: f32,
    gain: f32,
    dgain: f32,
    k: f32,

    stage_idx: usize,
    mode: usize,
    fade: f32,

    lfo_phase: f32,
    lfo_s: [f32; 2],
    vibe: [f32; 2],
    walk_phase: f32,
    walk_t: [f32; 2],
    walk_a: [f32; 2],
    walk_b: [f32; 2],
    rng: Rng,
    barber_phase: f32,

    env: f32,
    env_att: f32,
    env_rel: f32,
    dc: [DcBlocker; 2],
}

fn create(sample_rate: f32) -> Box<dyn Effect> {
    let sr = sample_rate.max(8000.0);
    let ctrl_sr = sr / TICK as f32;
    let sm = std::array::from_fn(|i| {
        let ms = if i == RATE { 120.0 } else { 30.0 };
        Smoother::new(ctrl_sr, ms, 0.0)
    });
    let mut p = Phaser {
        sr,
        dt: TICK as f32 / sr,
        sm,
        first: true,
        snap_coefs: true,
        tick_left: 0,
        s: [[0.0; LANES]; MAX_STAGES],
        g: [[0.0; LANES]; MAX_STAGES],
        dg: [[0.0; LANES]; MAX_STAGES],
        y: [0.0; LANES],
        w: [0.0; LANES],
        dw: [0.0; LANES],
        wd: 0.0,
        dwd: 0.0,
        fb: 0.0,
        dfb: 0.0,
        in_scale: 1.0,
        d_in_scale: 0.0,
        mix: 0.0,
        dmix: 0.0,
        gain: 1.0,
        dgain: 0.0,
        k: 1.0,
        stage_idx: INFO.params[STAGES].default as usize,
        mode: INFO.params[MODE].default as usize,
        fade: 1.0,
        lfo_phase: 0.0,
        lfo_s: [0.0; 2],
        vibe: [0.0; 2],
        walk_phase: 0.0,
        walk_t: [0.0; 2],
        walk_a: [0.0; 2],
        walk_b: [0.0; 2],
        rng: Rng(0x2545_F491),
        barber_phase: 0.0,
        env: 0.0,
        env_att: 1.0 - (-1.0 / (0.004 * sr)).exp(),
        env_rel: 1.0 - (-1.0 / (0.15 * sr)).exp(),
        dc: [DcBlocker::default(); 2],
    };
    p.reset();
    Box::new(p)
}

impl Phaser {
    fn control(&mut self, params: &[f32]) {
        let get = |i: usize| {
            let s = &INFO.params[i];
            s.clamp(params.get(i).copied().unwrap_or(s.default))
        };
        let mut target = [0.0f32; CONTINUOUS];
        for (i, t) in target.iter_mut().enumerate() {
            *t = get(i);
        }
        target[RATE] = target[RATE].ln();
        target[CENTER] = target[CENTER].log2();
        if self.first {
            for (s, &t) in self.sm.iter_mut().zip(&target) {
                s.snap(t);
            }
        }
        let mut v = [0.0f32; CONTINUOUS];
        for i in 0..CONTINUOUS {
            v[i] = self.sm[i].next(target[i]);
        }
        let rate = v[RATE].exp();
        let depth = v[DEPTH];
        let center_log2 = v[CENTER];
        let fb = v[FEEDBACK];
        let mix = v[MIX];
        let env_amt = v[ENV];
        let spread = v[SPREAD];
        let stereo = v[STEREO] / 180.0;
        let drive = v[DRIVE];
        let level = v[LEVEL];
        let shape = get(SHAPE) as usize;
        let want_stage = (get(STAGES) as usize).min(STAGE_COUNTS.len() - 1);
        let want_mode = (get(MODE) as usize).min(2);

        let fade_step = TICK as f32 / (0.008 * self.sr);
        if (want_stage, want_mode) != (self.stage_idx, self.mode) {
            if self.fade <= 0.0 || self.first {
                self.stage_idx = want_stage;
                self.mode = want_mode;
                self.clear_voices();
                self.snap_coefs = true;
            } else {
                self.fade = (self.fade - fade_step).max(0.0);
            }
        } else {
            self.fade = (self.fade + fade_step).min(1.0);
        }

        let dt = self.dt;
        let env_e = (self.env * 3.0).min(1.0);

        let mut base = [0.0f32; LANES];
        let mut wt = [0.0f32; LANES];
        if self.mode == MODE_CLASSIC {
            self.lfo_phase = frac(self.lfo_phase + rate * dt);
            let raw = self.lfo_raw(shape, rate, stereo);
            let a = 1.0 - (-dt / 0.005).exp();
            let env_oct = env_amt * env_e * 4.0;
            for ch in 0..2 {
                self.lfo_s[ch] += a * (raw[ch] - self.lfo_s[ch]);
                let f = center_log2 + self.lfo_s[ch] * depth * 2.5 + env_oct;
                for v in 0..VOICES {
                    base[ch * VOICES + v] = f;
                }
                wt[ch * VOICES] = 1.0;
            }
        } else {
            let dir = if self.mode == MODE_BARBER_UP { 1.0 } else { -1.0 };
            let rate_eff = rate * (1.0 + 6.0 * env_amt.abs() * env_e);
            self.barber_phase = frac(self.barber_phase + dir * rate_eff * dt);
            let range = 1.0 + depth * 6.0;
            for ch in 0..2 {
                let off = ch as f32 * stereo * 0.5 / VOICES as f32;
                for v in 0..VOICES {
                    let p = frac(self.barber_phase + v as f32 / VOICES as f32 + off);
                    base[ch * VOICES + v] = center_log2 + (p - 0.5) * range;
                    let s = (PI * p).sin();
                    wt[ch * VOICES + v] = s * s * 2.0 / VOICES as f32;
                }
            }
        }

        let k = 0.2 + drive * drive * 3.0;
        let rescale = k / self.k;
        self.k = k;
        for st in &mut self.s {
            for x in st.iter_mut() {
                *x = if x.abs() < 1e-20 { 0.0 } else { *x * rescale };
            }
        }
        let n = STAGE_COUNTS[self.stage_idx];
        let mut base_hz = [0.0f32; LANES];
        for j in 0..LANES {
            base_hz[j] = base[j].clamp(3.0, 15.0).exp2();
        }
        let inv_tick = 1.0 / TICK as f32;
        for st in 0..n {
            let mult = (spread * 3.0 * (st as f32 / (n - 1) as f32 - 0.5)).exp2();
            for j in 0..LANES {
                let gt = zdf_gain(base_hz[j] * mult, self.sr);
                if self.snap_coefs {
                    self.g[st][j] = gt;
                    self.dg[st][j] = 0.0;
                } else {
                    self.dg[st][j] = (gt - self.g[st][j]) * inv_tick;
                }
            }
        }
        self.snap_coefs = false;

        let fade = self.fade;
        for j in 0..LANES {
            let t = wt[j] * fade;
            if self.first {
                self.w[j] = t;
                self.dw[j] = 0.0;
            } else {
                self.dw[j] = (t - self.w[j]) * inv_tick;
            }
        }

        // Positive feedback boosts lows by 1/(1-fb); tame most of it. Negative feedback only scoops.
        let in_scale = (1.0 - fb.max(0.0)).powf(0.7);
        let comp = (1.0 + 0.4 * mix) * (1.0 + 0.6 * fb.abs());
        let gain = db_to_gain(level) * comp;
        let ramp = |cur: &mut f32, d: &mut f32, t: f32, first: bool| {
            if first {
                *cur = t;
                *d = 0.0;
            } else {
                *d = (t - *cur) * inv_tick;
            }
        };
        let first = self.first;
        ramp(&mut self.wd, &mut self.dwd, 1.0 - fade, first);
        ramp(&mut self.fb, &mut self.dfb, fb, first);
        ramp(&mut self.in_scale, &mut self.d_in_scale, in_scale, first);
        ramp(&mut self.mix, &mut self.dmix, mix, first);
        ramp(&mut self.gain, &mut self.dgain, gain, first);

        self.first = false;
    }

    fn lfo_raw(&mut self, shape: usize, rate: f32, stereo: f32) -> [f32; 2] {
        let ph = [self.lfo_phase, self.lfo_phase + stereo * 0.5];
        let dt = self.dt;
        match shape {
            SHAPE_WALK => {
                self.walk_phase += rate * dt;
                if self.walk_phase >= 1.0 {
                    self.walk_phase -= 1.0;
                    for ch in 0..2 {
                        let mut t = self.walk_t[ch] + self.rng.bipolar() * 0.9;
                        if t > 1.0 {
                            t = 2.0 - t;
                        } else if t < -1.0 {
                            t = -2.0 - t;
                        }
                        self.walk_t[ch] = t;
                    }
                }
                let a = 1.0 - (-2.0 * PI * rate * 1.2 * dt).exp();
                for ch in 0..2 {
                    self.walk_a[ch] += a * (self.walk_t[ch] - self.walk_a[ch]);
                    self.walk_b[ch] += a * (self.walk_a[ch] - self.walk_b[ch]);
                }
                let l = (self.walk_b[0] * 1.25).clamp(-1.0, 1.0);
                let r = (self.walk_b[1] * 1.25).clamp(-1.0, 1.0);
                [l, l + (r - l) * stereo]
            }
            SHAPE_VIBE => {
                let up = 1.0 - (-2.0 * PI * 40.0 * dt).exp();
                let down = 1.0 - (-2.0 * PI * 5.0 * dt).exp();
                let mut out = [0.0; 2];
                for ch in 0..2 {
                    let s = 0.5 + 0.5 * (2.0 * PI * ph[ch]).sin();
                    let lamp = s * s;
                    let c = if lamp > self.vibe[ch] { up } else { down };
                    self.vibe[ch] += c * (lamp - self.vibe[ch]);
                    out[ch] = self.vibe[ch] * 2.0 - 1.0;
                }
                out
            }
            1 => ph.map(|p| 1.0 - 4.0 * (frac(p) - 0.5).abs()),
            _ => ph.map(|p| (2.0 * PI * p).sin()),
        }
    }

    fn clear_voices(&mut self) {
        self.s = [[0.0; LANES]; MAX_STAGES];
        self.y = [0.0; LANES];
    }
}

impl Effect for Phaser {
    // min/max instead of clamp: NaN-safe and vectorizes.
    #[allow(clippy::manual_clamp)]
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        for i in 0..n {
            if self.tick_left == 0 {
                self.control(params);
                self.tick_left = TICK;
            }
            self.tick_left -= 1;

            let (xl, xr) = (l[i], r[i]);
            let a = xl.abs().max(xr.abs());
            self.env += if a > self.env { self.env_att } else { self.env_rel } * (a - self.env);

            self.fb += self.dfb;
            self.in_scale += self.d_in_scale;
            self.mix += self.dmix;
            self.gain += self.dgain;
            self.wd += self.dwd;

            let mut u = [0.0f32; LANES];
            for j in 0..LANES {
                let x = if j < VOICES { xl } else { xr };
                let t = (self.y[j] * (2.0 / 3.0)).max(-1.0).min(1.0);
                u[j] = self.in_scale * x + self.fb * t * (1.5 - 0.5 * t * t);
            }
            let u_in = u;
            // The chain runs in a domain scaled by the OTA drive k so the saturator input needs no multiply.
            let (k, ik) = (self.k, 1.0 / self.k);
            for x in u.iter_mut() {
                *x *= k;
            }
            let stages = STAGE_COUNTS[self.stage_idx];
            for st in 0..stages {
                let s = &mut self.s[st];
                let g = &mut self.g[st];
                let dg = &self.dg[st];
                for j in 0..LANES {
                    g[j] += dg[j];
                    let t = (u[j] - s[j]).max(-1.0).min(1.0);
                    let v = (g[j] * t) * (1.0 - t * t * (1.0 / 3.0));
                    let lp = v + s[j];
                    s[j] = lp + v;
                    u[j] = 2.0 * lp - u[j];
                }
            }
            for x in u.iter_mut() {
                *x *= ik;
            }
            self.y = u;

            // Mixing the post-feedback chain input with the chain output gives (1 + A) / (1 - fb A):
            // perfect nulls at any resonance setting.
            let mut wet = [self.wd * xl, self.wd * xr];
            for j in 0..LANES {
                self.w[j] += self.dw[j];
                wet[j / VOICES] += self.w[j] * 0.5 * (u_in[j] + u[j]);
            }
            let (m, gain) = (self.mix, self.gain);
            let ol = ((1.0 - m) * xl + m * wet[0]) * gain;
            let or = ((1.0 - m) * xr + m * wet[1]) * gain;
            l[i] = self.dc[0].process(ol).clamp(-3.9, 3.9);
            r[i] = self.dc[1].process(or).clamp(-3.9, 3.9);
        }
    }

    fn reset(&mut self) {
        self.clear_voices();
        self.dc = [DcBlocker::default(); 2];
        self.env = 0.0;
        self.lfo_phase = 0.0;
        self.barber_phase = 0.0;
        self.lfo_s = [0.0; 2];
        self.vibe = [0.0; 2];
        self.walk_t = [0.0; 2];
        self.walk_a = [0.0; 2];
        self.walk_b = [0.0; 2];
        self.fade = 1.0;
        self.first = true;
        self.snap_coefs = true;
        self.tick_left = 0;
    }
}

const STAGE_NAMES: &[&str] = &["4", "6", "8", "10", "12"];
const SHAPE_NAMES: &[&str] = &["SINE", "TRIANGLE", "VIBE", "WALK"];
const MODE_NAMES: &[&str] = &["CLASSIC", "BARBER UP", "BARBER DOWN"];

pub static INFO: EffectInfo = EffectInfo {
    id: "phaser",
    name: "PHASER",
    category: Category::Pedal,
    tagline: "endless spiral phase",
    description: "A deep analog-style phaser: a chain of 4 to 12 allpass stages with gentle OTA-style saturation, \
a resonance (feedback) loop with soft clipping, and a dry/wet mix that carves moving notches into the tone. \
RATE is the sweep speed in Hz (slow 0.1-0.5 = lush, 4+ = warble). DEPTH is how wide the sweep is (0 = static notch filter). \
CENTER moves the whole sweep: low = darker, throaty; high = brighter, airy. RESO (feedback) makes the notches sharper and \
the peaks ring, more vocal and 'jet'-like; negative values instead widen the notches into a hollow, scooped, nasal tone. MIX blends dry with the phased \
signal: 1 = full-depth notches (default), lower = subtler. ENV makes your picking push the sweep: positive sweeps up as you dig in, negative sweeps down \
(auto-wah-like 'quack'); set DEPTH to 0 for a pure envelope phaser. SPREAD staggers the stages so the notches are uneven \
and vowel-like (Uni-Vibe style) instead of evenly spaced. STEREO offsets the right channel's sweep (0 = mono, 180 = wide swirl). \
DRIVE adds grit and level-dependent 'breathing' from the saturating stages. LEVEL is output gain. \
STAGES: more stages = more notches, richer and more intense (4 = classic Phase 90, 12 = dense jet). \
SHAPE: SINE smooth, TRIANGLE even, VIBE a lopsided lamp/photocell sweep that throbs, WALK a tempo-free random meander. \
MODE: CLASSIC sweeps back and forth; BARBER UP / BARBER DOWN is an infinite Shepard-tone phaser whose notches seem to \
rise (or fall) forever, never resetting. In barber modes RATE sets spiral speed, DEPTH its height, SHAPE is ignored, \
and ENV instead makes the spiral spin faster as you pick harder.",
    params: &[
        ParamSpec::new("rate", "Rate", 0.02, 10.0, 0.5, "Hz").log(),
        ParamSpec::new("depth", "Depth", 0.0, 1.0, 0.7, ""),
        ParamSpec::new("center", "Center", 80.0, 4000.0, 700.0, "Hz").log(),
        ParamSpec::new("feedback", "Reso", -0.95, 0.95, 0.4, ""),
        ParamSpec::new("mix", "Mix", 0.0, 1.0, 1.0, ""),
        ParamSpec::new("env", "Env", -1.0, 1.0, 0.0, ""),
        ParamSpec::new("spread", "Spread", 0.0, 1.0, 0.0, ""),
        ParamSpec::new("stereo", "Stereo", 0.0, 180.0, 60.0, "deg"),
        ParamSpec::new("drive", "Drive", 0.0, 1.0, 0.25, ""),
        ParamSpec::new("level", "Level", -12.0, 12.0, 0.0, "dB"),
        ParamSpec::choice("stages", "Stages", STAGE_NAMES, 1),
        ParamSpec::choice("shape", "Shape", SHAPE_NAMES, 0),
        ParamSpec::choice("mode", "Mode", MODE_NAMES, 0),
    ],
    presets: &[
        Preset {
            name: "Classic Slow",
            values: &[("rate", 0.35), ("depth", 0.65), ("center", 600.0), ("feedback", 0.35), ("stages", 0.0), ("stereo", 40.0)],
        },
        Preset {
            name: "Vibe",
            values: &[
                ("rate", 1.4),
                ("depth", 0.6),
                ("center", 500.0),
                ("feedback", 0.1),
                ("spread", 0.7),
                ("shape", 2.0),
                ("stages", 0.0),
                ("drive", 0.4),
                ("stereo", 30.0),
            ],
        },
        Preset {
            name: "Jet",
            values: &[("rate", 0.12), ("depth", 0.9), ("center", 1200.0), ("feedback", 0.85), ("stages", 4.0), ("stereo", 90.0), ("drive", 0.2)],
        },
        Preset {
            name: "Barber Up",
            values: &[("mode", 1.0), ("rate", 0.07), ("depth", 0.8), ("center", 800.0), ("feedback", 0.55), ("stages", 2.0), ("stereo", 120.0)],
        },
        Preset {
            name: "Barber Down",
            values: &[("mode", 2.0), ("rate", 0.05), ("depth", 0.85), ("center", 900.0), ("feedback", -0.6), ("stages", 3.0), ("stereo", 150.0)],
        },
        Preset {
            name: "Envelope",
            values: &[("depth", 0.0), ("env", 0.85), ("center", 300.0), ("feedback", 0.7), ("stages", 2.0), ("stereo", 0.0), ("drive", 0.3)],
        },
        Preset {
            name: "Drunk Walk",
            values: &[("shape", 3.0), ("rate", 0.8), ("depth", 0.8), ("spread", 0.4), ("feedback", 0.6), ("stages", 3.0), ("stereo", 180.0)],
        },
        Preset {
            name: "Pick Spiral",
            values: &[("mode", 1.0), ("rate", 0.03), ("depth", 0.7), ("env", 0.9), ("feedback", 0.65), ("stages", 2.0), ("spread", 0.25), ("stereo", 90.0)],
        },
    ],
    create,
};
