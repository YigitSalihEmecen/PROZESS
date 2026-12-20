mod cab;
mod engine;
mod os;
mod tonestack;
mod tube;

#[cfg(test)]
mod tests;

use cab::CabSim;
use engine::{Engine, Knobs};
use os::Os;
use prozess_core::dsp::{db_to_gain, DcBlocker, Smoother};
use prozess_core::*;
use std::f32::consts::FRAC_PI_2;

const MODEL: usize = 0;
const GAIN: usize = 1;
const BASS: usize = 2;
const MID: usize = 3;
const TREBLE: usize = 4;
const PRESENCE: usize = 5;
const MASTER: usize = 6;
const LEVEL: usize = 7;
const CAB: usize = 8;
const MIC: usize = 9;
const BRIGHT: usize = 10;
const SAG: usize = 11;
const RESONANCE: usize = 12;

const MODELS: &[&str] = &["Blue", "Red", "Yellow", "Prism"];
const CABS: &[&str] = &["Off", "1x12 Open", "2x12 Open", "4x12 Closed", "4x10 Tweed"];
const CHUNK: usize = 16;
const ANTI_DENORMAL: f32 = 1e-15;
const SMOOTHED: [usize; 10] = [GAIN, BASS, MID, TREBLE, PRESENCE, MASTER, LEVEL, MIC, SAG, RESONANCE];

const PARAMS: &[ParamSpec] = &[
    ParamSpec::choice("model", "Model", MODELS, 1),
    ParamSpec::new("gain", "Gain", 0.0, 1.0, 0.45, ""),
    ParamSpec::new("bass", "Bass", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("mid", "Mid", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("treble", "Treble", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("presence", "Presence", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("master", "Master", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("level", "Level", -24.0, 12.0, 0.0, "dB"),
    ParamSpec::choice("cab", "Cab", CABS, 3),
    ParamSpec::new("mic", "Mic", 0.0, 1.0, 0.3, ""),
    ParamSpec::toggle("bright", "Bright", false),
    ParamSpec::new("sag", "Sag", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("resonance", "Resonance", 0.0, 1.0, 0.5, ""),
];

const PRESETS: &[Preset] = &[
    Preset {
        name: "Glass Clean",
        values: &[
            ("model", 0.0),
            ("gain", 0.3),
            ("bass", 0.72),
            ("mid", 0.5),
            ("treble", 0.5),
            ("presence", 0.45),
            ("master", 0.4),
            ("cab", 2.0),
            ("mic", 0.3),
            ("level", -1.5),
            ("bright", 1.0),
            ("sag", 0.3),
            ("resonance", 0.4),
        ],
    },
    Preset {
        name: "Edge of Breakup",
        values: &[
            ("model", 0.0),
            ("gain", 0.85),
            ("bass", 0.55),
            ("mid", 0.55),
            ("treble", 0.5),
            ("presence", 0.45),
            ("master", 0.7),
            ("cab", 1.0),
            ("mic", 0.35),
            ("sag", 0.6),
        ],
    },
    Preset {
        name: "Plexi Crunch",
        values: &[
            ("model", 1.0),
            ("gain", 0.6),
            ("bass", 0.45),
            ("mid", 0.65),
            ("treble", 0.6),
            ("presence", 0.55),
            ("master", 0.7),
            ("cab", 3.0),
            ("mic", 0.3),
            ("bright", 1.0),
            ("sag", 0.6),
        ],
    },
    Preset {
        name: "Modern Lead",
        values: &[
            ("model", 2.0),
            ("gain", 0.75),
            ("bass", 0.55),
            ("mid", 0.6),
            ("treble", 0.55),
            ("presence", 0.55),
            ("master", 0.5),
            ("cab", 3.0),
            ("mic", 0.4),
            ("sag", 0.4),
            ("resonance", 0.6),
        ],
    },
    Preset {
        name: "Djent Tight",
        values: &[
            ("model", 2.0),
            ("gain", 0.62),
            ("bass", 0.4),
            ("mid", 0.45),
            ("treble", 0.65),
            ("presence", 0.65),
            ("master", 0.45),
            ("cab", 3.0),
            ("mic", 0.2),
            ("sag", 0.1),
            ("resonance", 0.35),
        ],
    },
    Preset {
        name: "Prism Bloom",
        values: &[
            ("model", 3.0),
            ("gain", 0.55),
            ("bass", 0.5),
            ("mid", 0.55),
            ("treble", 0.55),
            ("presence", 0.5),
            ("master", 0.55),
            ("cab", 4.0),
            ("mic", 0.3),
            ("sag", 0.7),
        ],
    },
    Preset {
        name: "Prism Shatter",
        values: &[
            ("model", 3.0),
            ("gain", 0.85),
            ("bass", 0.45),
            ("mid", 0.6),
            ("treble", 0.5),
            ("presence", 0.6),
            ("master", 0.6),
            ("cab", 2.0),
            ("mic", 0.45),
            ("sag", 0.5),
            ("resonance", 0.6),
        ],
    },
];

pub static INFO: EffectInfo = EffectInfo {
    id: "amp",
    name: "AMP",
    category: Category::Amp,
    tagline: "tube amp and cabinet",
    description: "Tube guitar amplifier and speaker cabinet. Every gain stage is a modeled 12AX7 triode with \
grid conduction and coupling-cap bias shift, so it compresses and blooms with picking dynamics; the power amp \
is a push-pull pair with supply sag and negative feedback. \
MODEL picks the voicing: Blue = sparkling American clean with lots of headroom (breaks up only near full gain); \
Red = British crunch, mid-forward and chewy; Yellow = modern tight high gain for riffs and leads; \
Prism = experimental: the preamp splits the guitar into low/mid/high bands, each driven through its own tubes \
(lows stay round and slow to bloom, highs sparkle and fuzz fast, heavy bass notes duck the highs), so chords \
stay clear even when saturated. \
GAIN = preamp drive: low is clean, high is distorted. BASS/MID/TREBLE = passive tone stack (they interact like \
a real amp; MID low = scooped, MID high = honky/forward). PRESENCE = upper treble bite and air from the power \
amp (lower it if fizzy or harsh). MASTER = power-amp drive: higher adds power-tube saturation, compression and \
some loudness. LEVEL = clean output volume in dB, use it to make the amp louder or quieter without changing tone. \
CAB = speaker cabinet (Off for an external IR; 1x12 Open = airy and bright, 2x12 Open = chimey, 4x12 Closed = \
big tight low end, 4x10 Tweed = bright and loose). MIC = microphone position: 0 = cone center (bright, \
present), 1 = cone edge (darker, rounder, less fizz). BRIGHT = treble boost on the gain control, strongest at \
low gain (sparkle for cleans). SAG = power-supply sag: high = spongy, compressed, blooming; low = tight and \
immediate. RESONANCE = low-end thump of the speaker interaction: higher = deeper, more chest; lower = tighter \
bass for fast riffs.",
    params: PARAMS,
    presets: PRESETS,
    create,
};

struct Amp {
    os: Os,
    os2: Os,
    factor: usize,
    engines: Vec<Engine>,
    cur: usize,
    prev: usize,
    fade: f32,
    fade_step: f32,
    cab: CabSim,
    smooth: [Smoother; 13],
    bright: Smoother,
    dc: DcBlocker,
    buf: [f32; MAX_BLOCK],
    level: [f32; MAX_BLOCK],
    started: bool,
}

fn create(sample_rate: f32) -> Box<dyn Effect> {
    let sr = sample_rate.max(8000.0);
    let factor = if sr > 60_000.0 { 2 } else { 4 };
    let fs = sr * factor as f32;
    let csr = sr / CHUNK as f32;
    let smooth = std::array::from_fn(|i| Smoother::new(csr, 25.0, PARAMS[i].default));
    Box::new(Amp {
        os: Os::new(factor),
        os2: Os::new(factor / 2),
        factor,
        engines: (0..MODELS.len()).map(|m| Engine::new(m, fs)).collect(),
        cur: PARAMS[MODEL].default as usize,
        prev: PARAMS[MODEL].default as usize,
        fade: 1.0,
        fade_step: 1.0 / (0.04 * sr),
        cab: CabSim::new(sr),
        smooth,
        bright: Smoother::new(csr, 20.0, 0.0),
        dc: DcBlocker::default(),
        buf: [0.0; MAX_BLOCK],
        level: [1.0; MAX_BLOCK],
        started: false,
    })
}

/// Smooth toward `t` and land exactly on it, so per-chunk coefficient updates stop once settled.
fn settle(s: &mut Smoother, t: f32) {
    s.next(t);
    if (s.value - t).abs() < 1e-5 * (1.0 + t.abs()) {
        s.snap(t);
    }
}

impl Amp {
    fn knobs(&self) -> Knobs {
        let v = |i: usize| self.smooth[i].value;
        Knobs {
            gain: v(GAIN),
            bass: v(BASS),
            mid: v(MID),
            treble: v(TREBLE),
            presence: v(PRESENCE),
            master: v(MASTER),
            sag: v(SAG),
            resonance: v(RESONANCE),
            bright: self.bright.value,
        }
    }
}

impl Effect for Amp {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len()).min(MAX_BLOCK);
        let p = |i: usize| PARAMS[i].clamp(params.get(i).copied().unwrap_or(PARAMS[i].default));
        if !self.started {
            self.started = true;
            for &i in &SMOOTHED {
                self.smooth[i].snap(p(i));
            }
            self.bright.snap(p(BRIGHT));
            self.cur = p(MODEL) as usize;
            self.prev = self.cur;
        }
        let model = (p(MODEL) as usize).min(self.engines.len() - 1);
        if model != self.cur && self.fade >= 1.0 {
            self.prev = self.cur;
            self.cur = model;
            if let Some(e) = self.engines.get_mut(model) {
                e.reset();
            }
            self.fade = 0.0;
        }
        let factor = self.factor;
        let mut hi = [0.0f32; 4];
        let mut mid = [0.0f32; 2];
        let half = factor / 2;
        let mut pos = 0;
        while pos < n {
            let m = CHUNK.min(n - pos);
            for &i in &SMOOTHED {
                settle(&mut self.smooth[i], p(i));
            }
            settle(&mut self.bright, p(BRIGHT));
            let k = self.knobs();
            self.level[pos..pos + m].fill(db_to_gain(self.smooth[LEVEL].value));
            let fading = self.fade < 1.0;
            for idx in [self.cur, self.prev] {
                if idx == self.cur || fading {
                    if let Some(e) = self.engines.get_mut(idx) {
                        e.set(&k);
                    }
                }
            }
            for j in pos..pos + m {
                let x = 0.5 * (l[j] + r[j]) + ANTI_DENORMAL;
                self.os.up(x, &mut hi[..factor]);
                if self.fade < 1.0 {
                    self.fade = (self.fade + self.fade_step).min(1.0);
                    let (wc, wp) = ((self.fade * FRAC_PI_2).sin(), (self.fade * FRAC_PI_2).cos());
                    let (a, b) = (self.cur.min(self.prev), self.cur.max(self.prev));
                    let (lo, hi_e) = self.engines.split_at_mut(b);
                    if let (Some(ea), Some(eb)) = (lo.get_mut(a), hi_e.first_mut()) {
                        let (ec, ep) = if a == self.cur { (ea, eb) } else { (eb, ea) };
                        let mut other = [0.0f32; 2];
                        ec.block(&hi[..factor], &mut mid[..half]);
                        ep.block(&hi[..factor], &mut other[..half]);
                        for k in 0..half {
                            mid[k] = wc * mid[k] + wp * other[k];
                        }
                    }
                } else if let Some(e) = self.engines.get_mut(self.cur) {
                    e.block(&hi[..factor], &mut mid[..half]);
                }
                self.buf[j] = self.os2.down(&mid[..half]);
            }
            pos += m;
        }
        let cab = p(CAB) as usize;
        self.cab.process(cab, self.smooth[MIC].value, &mut self.buf[..n]);
        let mut bad = false;
        for j in 0..n {
            let y = self.dc.process(self.buf[j] * self.level[j]);
            bad |= !y.is_finite();
            let y = if y.is_finite() { y.clamp(-3.9, 3.9) } else { 0.0 };
            l[j] = y;
            r[j] = y;
        }
        if bad {
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.os.reset();
        self.os2.reset();
        self.engines.iter_mut().for_each(Engine::reset);
        self.cab.reset();
        self.dc = DcBlocker::default();
        self.fade = 1.0;
        self.prev = self.cur;
    }
}
