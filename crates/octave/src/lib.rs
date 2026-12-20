//! Polyphonic analytic filter-bank octave shifter with an analog flip-flop sub and a rectifier up-fuzz.
//!
//! The guitar is split into 20 complex (analytic) band-pass channels. In each channel the phase is
//! doubled (z²/|z|) for +1 octave and halved (branch-tracked complex square root) for -1 and -2 octaves,
//! keeping the channel magnitude. Nothing is detected or windowed, so there is no grain flutter or
//! tracking warble, and every note of a chord gets its own channels. Two-pole channels crossing at
//! -6 dB put neighbours 180° apart there, so doubled phases line up (no notches in the octave-up)
//! and halved phases sit 90° apart (sub dips at most ~3 dB between channels).

use prozess_core::dsp::{db_to_gain, fast_tanh, Biquad, BiquadType, OnePole, Smoother};
use prozess_core::{Category, Effect, EffectInfo, ParamSpec, Preset};

mod bank;
mod rect;
mod simd;
use bank::Bank;
use rect::Rectifier;

const CTRL: usize = 16;
const NOISE: f32 = 1e-18;

const P_DRY: usize = 0;
const P_SUB2: usize = 1;
const P_SUB1: usize = 2;
const P_UP: usize = 3;
const P_TONE: usize = 4;
const P_SPREAD: usize = 5;
const P_ANALOG: usize = 6;
const P_GRIT: usize = 7;
const P_LEVEL: usize = 8;

static PARAMS: [ParamSpec; 9] = [
    ParamSpec::new("dry", "DRY", 0.0, 1.0, 1.0, ""),
    ParamSpec::new("sub2", "SUB 2", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("sub1", "SUB 1", 0.0, 1.0, 0.6, ""),
    ParamSpec::new("up", "UP", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("tone", "TONE", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("spread", "SPREAD", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("analog", "ANALOG", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("grit", "GRIT", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("level", "LEVEL", -24.0, 12.0, 0.0, "dB"),
];

static PRESETS: [Preset; 8] = [
    Preset { name: "Sub Floor", values: &[("dry", 1.0), ("sub1", 0.85), ("tone", 0.42), ("analog", 0.2)] },
    Preset { name: "Organ Stop", values: &[("dry", 0.8), ("sub1", 0.65), ("up", 0.55), ("tone", 0.5), ("spread", 0.15)] },
    Preset { name: "Glass Chime", values: &[("dry", 0.45), ("sub1", 0.0), ("up", 0.95), ("tone", 0.62), ("spread", 0.35)] },
    Preset { name: "Abyss", values: &[("dry", 0.8), ("sub2", 0.75), ("sub1", 0.45), ("tone", 0.35), ("analog", 0.25)] },
    Preset { name: "Twelve String", values: &[("dry", 1.0), ("sub1", 0.0), ("up", 0.5), ("tone", 0.56), ("spread", 0.3)] },
    Preset { name: "Square Root", values: &[("dry", 0.9), ("sub1", 0.7), ("sub2", 0.4), ("analog", 1.0), ("tone", 0.4)] },
    Preset { name: "Rectifier", values: &[("dry", 0.6), ("sub1", 0.0), ("up", 0.9), ("grit", 0.8), ("tone", 0.45)] },
    Preset { name: "Choir Loft", values: &[("dry", 0.6), ("sub2", 0.2), ("sub1", 0.5), ("up", 0.5), ("spread", 0.8), ("tone", 0.45)] },
];

pub static INFO: EffectInfo = EffectInfo {
    id: "octave",
    name: "OCTAVE",
    category: Category::Pedal,
    tagline: "polyphonic octave choir",
    description: "Polyphonic octave shifter that tracks single notes and chords with no warble and about 12 ms of \
latency on the lowest notes (much less on higher ones). Four independent voices are mixed: DRY is the untouched \
guitar, SUB 2 is two octaves down (huge, felt more than heard), SUB 1 is one octave down (bass-like body), UP is one \
octave up (bright, chimey, organ or twelve-string sparkle). Raising several voices is auto-balanced so the overall \
loudness stays roughly constant; use LEVEL (dB) for the final output volume. TONE shapes only the octave voices: below \
0.5 darkens and rounds them, above 0.5 thins out their lows and makes them brighter; 0.5 is neutral. SPREAD detunes the \
octave voices slightly up on one side and down on the other for a wide stereo choir; 0 is mono and focused, 1 is lush \
and wide. ANALOG crossfades the sub voices from the clean polyphonic sub to a vintage flip-flop square-wave sub that is \
fatter and grittier but only likes single notes. GRIT crossfades the UP voice from the clean octave to a rectifier \
octave-fuzz (ring-modulated, sputtering octave-up fuzz that blooms with picking strength). Organ sound: SUB 1 + UP with \
some DRY. Synth bass: SUB 1 high, DRY low, ANALOG up.",
    params: &PARAMS,
    presets: &PRESETS,
    create,
};

fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(Octave::new(sample_rate))
}

/// Vintage-style sub: Schmitt trigger on the low-passed signal drives /2 and /4 flip-flops,
/// band-limited with polyBLEP at the interpolated crossing instant, scaled by the input envelope.
struct FlipFlop {
    lp1: Biquad,
    lp2: Biquad,
    env_cmp: f32,
    env: f32,
    rel_cmp: f32,
    att: f32,
    rel: f32,
    high: bool,
    prev: f32,
    q1: f32,
    q2: f32,
    pend1: f32,
    pend2: f32,
    round1: OnePole,
    round2: OnePole,
}

impl FlipFlop {
    fn new(sr: f32) -> Self {
        Self {
            lp1: Biquad::new(BiquadType::LowPass, sr, 220.0, 0.6),
            lp2: Biquad::new(BiquadType::LowPass, sr, 220.0, 0.6),
            env_cmp: 0.0,
            env: 0.0,
            rel_cmp: (-1.0 / (0.05 * sr)).exp(),
            att: 1.0 - (-1.0 / (0.008 * sr)).exp(),
            rel: 1.0 - (-1.0 / (0.03 * sr)).exp(),
            high: false,
            prev: 0.0,
            q1: 1.0,
            q2: 1.0,
            pend1: 0.0,
            pend2: 0.0,
            round1: OnePole::new(sr, 1200.0),
            round2: OnePole::new(sr, 1200.0),
        }
    }

    fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.env_cmp = 0.0;
        self.env = 0.0;
        self.high = false;
        self.prev = 0.0;
        self.pend1 = 0.0;
        self.pend2 = 0.0;
        self.round1.reset();
        self.round2.reset();
    }

    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let y = self.lp2.process(self.lp1.process(x));
        self.env_cmp = y.abs().max(self.env_cmp * self.rel_cmp);
        let ax = x.abs();
        self.env += if ax > self.env { self.att } else { self.rel } * (ax - self.env);
        let th = 0.3 * self.env_cmp + 1e-4;
        let (o1, o2) = (self.q1, self.q2);
        let mut d = 0.0;
        if !self.high && y > th {
            self.high = true;
            let den = y - self.prev;
            let tau = if den > 1e-12 { ((th - self.prev) / den).clamp(0.0, 1.0) } else { 1.0 };
            d = 1.0 - tau;
            self.q1 = -self.q1;
            if self.q1 > 0.0 {
                self.q2 = -self.q2;
            }
        } else if self.high && y < -th {
            self.high = false;
        }
        self.prev = y;
        let (h1, h2) = (self.q1 - o1, self.q2 - o2);
        let before = 0.5 * d * d;
        let after = 0.5 * (1.0 - d) * (1.0 - d);
        let out1 = self.pend1 + h1 * before;
        let out2 = self.pend2 + h2 * before;
        self.pend1 = self.q1 - h1 * after;
        self.pend2 = self.q2 - h2 * after;
        let g = self.env;
        (self.round1.lp(out1 * g), self.round2.lp(out2 * g))
    }
}

struct Octave {
    sr: f32,
    bank: Bank,
    ff: FlipFlop,
    rect: Rectifier,
    in_hp: Biquad,
    up_hp: [Biquad; 2],
    sub_dc: [OnePole; 2],
    out_dc: [OnePole; 2],
    smooth: [Smoother; 9],
    ctrl_tone: Smoother,
    ctrl_spread: Smoother,
    last_tone: f32,
    last_spread: f32,
    c: f32,
    d: f32,
    ctrl: usize,
    fresh: bool,
}

impl Octave {
    fn new(sr: f32) -> Self {
        let smooth = std::array::from_fn(|i| Smoother::new(sr, 20.0, PARAMS[i].default));
        let ctrl_sr = sr / CTRL as f32;
        let mut o = Self {
            sr,
            bank: Bank::new(sr),
            ff: FlipFlop::new(sr),
            rect: Rectifier::new(sr),
            in_hp: Biquad::new(BiquadType::HighPass, sr, 35.0, 0.707),
            up_hp: [Biquad::new(BiquadType::HighPass, sr, 70.0, 0.707); 2],
            sub_dc: [OnePole::new(sr, 7.0); 2],
            out_dc: [OnePole::new(sr, 5.0); 2],
            smooth,
            ctrl_tone: Smoother::new(ctrl_sr, 40.0, PARAMS[P_TONE].default),
            ctrl_spread: Smoother::new(ctrl_sr, 60.0, PARAMS[P_SPREAD].default),
            last_tone: f32::NAN,
            last_spread: f32::NAN,
            c: 1.0,
            d: 0.0,
            ctrl: 0,
            fresh: true,
        };
        o.control(PARAMS[P_TONE].default, PARAMS[P_SPREAD].default);
        o
    }

    fn control(&mut self, tone_t: f32, spread_t: f32) {
        let tone = self.ctrl_tone.next(tone_t);
        let mut spread = self.ctrl_spread.next(spread_t);
        if spread_t <= 0.0 && spread < 0.02 {
            self.ctrl_spread.snap(0.0);
            spread = 0.0;
        }
        if self.last_tone.is_nan() || (tone - self.last_tone).abs() >= 1e-4 {
            self.last_tone = tone;
            self.bank.set_tone(tone);
            self.ff.round1.set(self.sr, 400.0 * 10f32.powf(tone));
            self.ff.round2.set(self.sr, 300.0 * 10f32.powf(tone));
            self.rect.lp.set(self.sr, 1500.0 * 8f32.powf(tone));
        }
        if self.last_spread.is_nan() || (spread - self.last_spread).abs() >= 1e-4 || (spread == 0.0 && self.d != 0.0) {
            self.last_spread = spread;
            self.bank.set_spread(spread, self.sr);
            let (c, d) = (1.0 - 0.4 * spread, 0.6 * spread);
            let n = 1.0 / (c * c + d * d).sqrt();
            self.c = c * n;
            self.d = d * n;
        }
        if self.d != 0.0 {
            self.bank.renormalize();
        }
    }
}

impl Effect for Octave {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let mut t = [0.0f32; 9];
        for (i, v) in t.iter_mut().enumerate() {
            *v = PARAMS[i].clamp(params.get(i).copied().unwrap_or(PARAMS[i].default));
        }
        t[P_LEVEL] = db_to_gain(t[P_LEVEL]);
        if self.fresh {
            self.fresh = false;
            for (sm, &v) in self.smooth.iter_mut().zip(&t) {
                sm.snap(v);
            }
            self.ctrl_tone.snap(t[P_TONE]);
            self.ctrl_spread.snap(t[P_SPREAD]);
        }
        let active = |i: usize, sm: &[Smoother; 9]| t[i] > 0.0 || sm[i].value > 1e-6;
        let grit_on = active(P_GRIT, &self.smooth);
        let on = [active(P_UP, &self.smooth), active(P_SUB1, &self.smooth), active(P_SUB2, &self.smooth)];
        let n = l.len().min(r.len());
        for i in 0..n {
            if self.ctrl == 0 {
                self.control(t[P_TONE], t[P_SPREAD]);
                self.ctrl = CTRL;
            }
            self.ctrl -= 1;
            let mut s = [0.0f32; 9];
            for (j, v) in s.iter_mut().enumerate() {
                *v = self.smooth[j].next(t[j]);
            }
            let (dry, g2, g1, gu, analog, grit) = (s[P_DRY], s[P_SUB2], s[P_SUB1], s[P_UP], s[P_ANALOG], s[P_GRIT]);

            let (il, ir) = (finite(l[i]), finite(r[i]));
            let x = self.in_hp.process(0.5 * (il + ir) + NOISE);
            let clean = 1.0 - analog;
            let g = [gu * (1.0 - grit), g1 * clean, g2 * clean];
            let (mu, du, ms, ds) = if self.d == 0.0 {
                self.bank.tick::<false>(x, g, self.c, 0.0, on)
            } else {
                self.bank.tick::<true>(x, g, self.c, self.d, on)
            };
            let (f1, f2) = self.ff.tick(x);
            let fuzz = if grit_on { self.rect.tick(x, 2.0 + 30.0 * grit) * grit * gu } else { 0.0 };
            let ffsub = (f1 * g1 + f2 * g2) * analog;

            let up_l = self.up_hp[0].process(mu - du + fuzz);
            let up_r = self.up_hp[1].process(mu + du + fuzz);
            let sub_l = self.sub_dc[0].hp(ms - ds + ffsub);
            let sub_r = self.sub_dc[1].hp(ms + ds + ffsub);

            let norm = s[P_LEVEL] / (dry * dry + g2 * g2 + g1 * g1 + gu * gu).max(1.0).sqrt();
            l[i] = limit(self.out_dc[0].hp((dry * il + up_l + sub_l) * norm));
            r[i] = limit(self.out_dc[1].hp((dry * ir + up_r + sub_r) * norm));
        }
    }

    fn reset(&mut self) {
        self.bank.reset();
        self.ff.reset();
        self.rect.reset();
        self.in_hp.reset();
        for f in &mut self.up_hp {
            f.reset();
        }
        for f in self.sub_dc.iter_mut().chain(&mut self.out_dc) {
            f.reset();
        }
    }
}

#[inline]
fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

#[inline]
fn limit(y: f32) -> f32 {
    let a = y.abs();
    if a > 1.0 {
        (1.0 + 2.5 * fast_tanh((a - 1.0) / 2.5)).copysign(y)
    } else if a.is_finite() {
        y
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
