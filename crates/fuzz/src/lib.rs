use prozess_core::dsp::{db_to_gain, fast_tanh, Biquad, BiquadType, DcBlocker, OnePole, Smoother};

mod os;
use os::Oversampler4;
use prozess_core::{Category, Effect, EffectInfo, ParamSpec, Preset};
use std::f32::consts::PI;

const OS: usize = 4;
const CHUNK: usize = 32;
const FB_K: f32 = 0.22;
const G2: f32 = 3.5;

const P_FUZZ: usize = 0;
const P_BIAS: usize = 1;
const P_TONE: usize = 2;
const P_FUNK: usize = 3;
const P_QUACK: usize = 4;
const P_DECAY: usize = 5;
const P_LEVEL: usize = 6;
const P_VOICE: usize = 7;
const P_TRANS: usize = 8;
const P_SWEEP: usize = 9;

static PARAMS: [ParamSpec; 10] = [
    ParamSpec::new("fuzz", "FUZZ", 0.0, 1.0, 0.65, ""),
    ParamSpec::new("bias", "BIAS", 0.0, 1.0, 0.15, ""),
    ParamSpec::new("tone", "TONE", 0.0, 1.0, 0.55, ""),
    ParamSpec::new("funk", "FUNK", 0.0, 1.0, 0.4, ""),
    ParamSpec::new("quack", "QUACK", 0.0, 1.0, 0.5, ""),
    ParamSpec::new("decay", "DECAY", 40.0, 1500.0, 260.0, "ms").log(),
    ParamSpec::new("level", "LEVEL", -24.0, 12.0, 0.0, "dB"),
    ParamSpec::choice("voice", "VOICE", &["Fuzz", "Octave", "Synth", "Ring"], 0),
    ParamSpec::choice("transistor", "TRANS", &["Germanium", "Silicon"], 0),
    ParamSpec::choice("sweep", "SWEEP", &["Up", "Down", "Split"], 0),
];

static PRESETS: [Preset; 7] = [
    Preset {
        name: "Fat Fuzz",
        values: &[("fuzz", 0.78), ("bias", 0.08), ("tone", 0.42), ("funk", 0.0), ("transistor", 0.0)],
    },
    Preset {
        name: "Velcro",
        values: &[("fuzz", 0.92), ("bias", 0.82), ("tone", 0.62), ("funk", 0.0), ("transistor", 1.0)],
    },
    Preset {
        name: "Quack",
        values: &[("fuzz", 0.5), ("bias", 0.12), ("tone", 0.7), ("funk", 0.82), ("quack", 0.85), ("decay", 220.0)],
    },
    Preset {
        name: "Octave Funk",
        values: &[
            ("voice", 1.0),
            ("fuzz", 0.7),
            ("tone", 0.65),
            ("funk", 0.6),
            ("quack", 0.6),
            ("decay", 320.0),
            ("transistor", 1.0),
        ],
    },
    Preset {
        name: "Synth Fuzz",
        values: &[("voice", 2.0), ("fuzz", 0.6), ("tone", 0.6), ("funk", 0.72), ("quack", 0.78), ("decay", 480.0)],
    },
    Preset {
        name: "Dying Battery",
        values: &[("fuzz", 0.88), ("bias", 1.0), ("tone", 0.4), ("funk", 0.3), ("decay", 650.0), ("sweep", 1.0)],
    },
    Preset {
        name: "Ring Split",
        values: &[("voice", 3.0), ("fuzz", 0.55), ("tone", 0.6), ("funk", 0.7), ("quack", 0.7), ("decay", 380.0), ("sweep", 2.0)],
    },
];

pub static INFO: EffectInfo = EffectInfo {
    id: "fuzz",
    name: "FUZZ",
    category: Category::Pedal,
    tagline: "funky transistor fuzz-wah",
    description: "A two-transistor feedback fuzz (Fuzz Face style), 4x oversampled, with a built-in envelope-triggered \
resonant filter for fuzz-wah quack, an octave-up rectifier, and pitch-tracking synth voices. \
FUZZ: gain of the transistor pair; low is crunchy and cleans up with picking, high is a thick saturated wall. \
BIAS: transistor operating point / battery health. 0 is smooth and full; around 0.5 it gets spitty and asymmetric; \
1 is a starved, dying battery: quiet notes gate out, decays break into velcro sputter and the sound sags as you play harder. \
TONE: dark (0) to bright and fizzy (1). Lower it for less fizz. \
FUNK: how much of the auto-wah filter is in the sound and how far it sweeps; 0 is plain fuzz, high is a deep synthy quack on every pick. \
QUACK: filter resonance; low is a smooth wah, high is a vocal, whistling peak. \
DECAY: how long the filter sweep takes to fall back after each pick attack (short = tight funk quack, long = slow synth swell). \
LEVEL: output volume in dB, unity loudness at 0. \
VOICE: Fuzz = classic; Octave = full-wave rectifier octave-up fuzz (best on the neck pickup above the 12th fret); \
Synth = turns notes into pitch-tracking square waves plus a sub-octave square, like a monosynth; \
Ring = ring-modulates the fuzz with a tracked sub-octave square for metallic, clangy synth tones. \
TRANSISTOR: Germanium is warm, soft and round; Silicon is brighter, tighter and has more gain. \
SWEEP: direction of the filter on each pick: Up opens (classic quack), Down closes from bright to dark (reverse wah suck), \
Split sweeps the left channel up and the right channel down for a wide stereo swirl.",
    params: &PARAMS,
    presets: &PRESETS,
    create,
};

fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(Fuzz::new(sample_rate))
}

#[inline]
fn coef(sr: f32, ms: f32) -> f32 {
    (-1.0 / (ms.max(0.01) * 0.001 * sr)).exp()
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smooth rectifier: exponential-like cutoff knee of a transistor, algebraic so it stays cheap.
#[inline]
fn softplus(x: f32, c: f32) -> f32 {
    0.5 * (x + (x * x + c).sqrt())
}

/// Collector saturation towards the supply rail (input is the non-negative softplus output).
#[inline]
fn sat(y: f32, rail: f32) -> f32 {
    rail * y / (rail + y)
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn tan_pade(x: f32) -> f32 {
    let x2 = x * x;
    x * (15.0 - x2) / (15.0 - 6.0 * x2)
}

#[derive(Clone, Copy)]
struct Follower {
    a: f32,
    r: f32,
    v: f32,
}

impl Follower {
    fn new(sr: f32, att_ms: f32, rel_ms: f32) -> Self {
        Self { a: coef(sr, att_ms), r: coef(sr, rel_ms), v: 0.0 }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let c = if x > self.v { self.a } else { self.r };
        self.v = x + (self.v - x) * c;
        self.v
    }
}

/// Zero-delay-feedback state variable filter with a soft OTA-style limit on the band-pass integrator.
#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    #[inline]
    fn run(&mut self, x: f32, g: f32, k: f32) -> (f32, f32) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        let i1 = 2.0 * v1 - self.ic1;
        self.ic1 = i1 / (1.0 + 0.08 * i1.abs());
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }
}

struct Fuzz {
    sr: f32,
    fo: f32,
    primed: bool,
    // chunk-rate smoothers
    s_fuzz: Smoother,
    s_bias: Smoother,
    s_tone: Smoother,
    s_trans: Smoother,
    // sample-rate smoothers
    s_funk: Smoother,
    s_quack: Smoother,
    s_level: Smoother,
    s_oct: Smoother,
    s_syn: Smoother,
    s_ring: Smoother,
    s_dir: [Smoother; 2],

    os: Oversampler4,
    in_hp: OnePole,
    fb_hp: OnePole,
    miller: OnePole,
    oct_dc: OnePole,
    rect_dc: OnePole,
    fbd: [f32; OS],
    ffs: [f32; OS],
    dc: DcBlocker,
    tone: Biquad,
    sag_env: Follower,

    track_lp: Biquad,
    f0: f32,
    count: u32,
    armed: bool,
    ff: f32,
    prev_p: f32,
    prev_sub_p: f32,
    env_p: Follower,
    env_in: Follower,

    env_fast: Follower,
    env_slow: Follower,
    holdoff: u32,
    sweep: f32,
    sweep_peak: f32,
    attack_left: u32,
    att_c: f32,
    svf: [Svf; 2],

    rng: u32,
}

impl Fuzz {
    fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 384_000.0);
        let fo = sr * OS as f32;
        let cr = sr / CHUNK as f32;
        let d = |i: usize| PARAMS[i].default;
        Self {
            sr,
            fo,
            primed: false,
            s_fuzz: Smoother::new(cr, 25.0, d(P_FUZZ)),
            s_bias: Smoother::new(cr, 40.0, d(P_BIAS)),
            s_tone: Smoother::new(cr, 25.0, d(P_TONE)),
            s_trans: Smoother::new(cr, 30.0, 0.0),
            s_funk: Smoother::new(sr, 20.0, d(P_FUNK)),
            s_quack: Smoother::new(sr, 20.0, d(P_QUACK)),
            s_level: Smoother::new(sr, 20.0, 1.0),
            s_oct: Smoother::new(sr, 15.0, 0.0),
            s_syn: Smoother::new(sr, 15.0, 0.0),
            s_ring: Smoother::new(sr, 15.0, 0.0),
            s_dir: [Smoother::new(sr, 25.0, 1.0); 2],
            os: Oversampler4::new(),
            in_hp: OnePole::new(sr, 70.0),
            fb_hp: OnePole::new(fo, 25.0),
            miller: OnePole::new(fo, 6000.0),
            oct_dc: OnePole::new(fo, 25.0),
            rect_dc: OnePole::new(fo, 20.0),
            fbd: [0.0; OS],
            ffs: [1.0; OS],
            dc: DcBlocker::default(),
            tone: Biquad::new(BiquadType::LowPass, sr, 4000.0, 0.6),
            sag_env: Follower::new(sr, 6.0, 220.0),
            track_lp: Biquad::new(BiquadType::LowPass, sr, 400.0, 0.6),
            f0: 300.0,
            count: 0,
            armed: false,
            ff: 1.0,
            prev_p: 0.0,
            prev_sub_p: 0.0,
            env_p: Follower::new(sr, 1.0, 40.0),
            env_in: Follower::new(sr, 2.0, 120.0),
            env_fast: Follower::new(sr, 0.5, 15.0),
            env_slow: Follower::new(sr, 40.0, 300.0),
            holdoff: 0,
            sweep: 0.0,
            sweep_peak: 0.0,
            attack_left: 0,
            att_c: 1.0 - coef(sr, 2.5),
            svf: [Svf::default(); 2],
            rng: 0x1234_5678,
        }
    }

    #[inline]
    fn noise(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0
    }
}

impl Effect for Fuzz {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let p = |i: usize| PARAMS[i].clamp(params.get(i).copied().unwrap_or(PARAMS[i].default));

        let t_fuzz = p(P_FUZZ);
        let t_bias = p(P_BIAS);
        let t_tone = p(P_TONE);
        let t_funk = p(P_FUNK);
        let t_quack = p(P_QUACK);
        let decay_c = coef(self.sr, p(P_DECAY));
        let t_level = db_to_gain(p(P_LEVEL));
        let voice = p(P_VOICE) as usize;
        let t_oct = (voice == 1) as u8 as f32;
        let t_syn = (voice == 2) as u8 as f32;
        let t_ring = (voice == 3) as u8 as f32;
        let t_trans = p(P_TRANS);
        let t_dir = match p(P_SWEEP) as usize {
            1 => [-1.0, -1.0],
            2 => [1.0, -1.0],
            _ => [1.0, 1.0],
        };

        if !self.primed {
            self.primed = true;
            self.s_fuzz.snap(t_fuzz);
            self.s_bias.snap(t_bias);
            self.s_tone.snap(t_tone);
            self.s_trans.snap(t_trans);
            self.s_funk.snap(t_funk);
            self.s_quack.snap(t_quack);
            self.s_level.snap(t_level);
            self.s_oct.snap(t_oct);
            self.s_syn.snap(t_syn);
            self.s_ring.snap(t_ring);
            self.s_dir[0].snap(t_dir[0]);
            self.s_dir[1].snap(t_dir[1]);
        }

        let sr = self.sr;
        let fo = self.fo;
        let fmax = 9000f32.min(sr * 0.4);
        let mut hi = [0.0f32; OS];
        let mut start = 0;
        while start < n {
            let end = (start + CHUNK).min(n);

            let fuzz = self.s_fuzz.next(t_fuzz);
            let bias = self.s_bias.next(t_bias);
            let tone = self.s_tone.next(t_tone);
            let tr = self.s_trans.next(t_trans);
            let sag = self.sag_env.v;

            let c1 = lerp(0.25, 0.04, tr);
            let c2 = c1 * 1.2;
            let drive = 2.0 * (fuzz * 30f32.ln()).exp() * lerp(1.0, 1.6, tr);
            let b1 = 0.35 - 0.3 * bias;
            let b2 = 0.5 - 2.4 * bias - 1.2 * bias * sag;
            let rail = 1.0 / (1.0 + 3.0 * bias * bias * sag);
            let rest1 = sat(softplus(b1, c1), 1.0);
            let rest2 = sat(softplus(b2, c2), rail);
            let crackle = 0.25 * bias * bias;
            self.miller.set(fo, lerp(5500.0, 10000.0, tr));
            self.tone.set(BiquadType::LowPass, sr, 650.0 * (tone * 4.2).exp2(), 0.6);
            self.track_lp.set(BiquadType::LowPass, sr, (self.f0 * 1.25).clamp(60.0, 1400.0), 0.6);
            // Starved bias loses level by design; give some back so presets stay near unity.
            let makeup = 0.5 * (1.0 + 1.2 * bias * bias) * lerp(1.0, 0.85, tr);

            for i in start..end {
                let funk = self.s_funk.next(t_funk);
                let quack = self.s_quack.next(t_quack);
                let level = self.s_level.next(t_level);
                let w_oct = self.s_oct.next(t_oct);
                let w_syn = self.s_syn.next(t_syn);
                let w_ring = self.s_ring.next(t_ring);
                let dir = [self.s_dir[0].next(t_dir[0]), self.s_dir[1].next(t_dir[1])];

                let x = 0.5 * (l[i] + r[i]);
                let x = if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
                let xh = self.in_hp.hp(x);
                let a = xh.abs();

                let ef = self.env_fast.run(a);
                let es = self.env_slow.run(a);
                let ein = self.env_in.run(a);
                if self.holdoff > 0 {
                    self.holdoff -= 1;
                } else if ef > 1.7 * es + 0.004 {
                    self.sweep_peak = 0.3;
                    self.attack_left = (0.006 * sr) as u32;
                    self.holdoff = (0.06 * sr) as u32;
                }
                if self.attack_left > 0 {
                    self.attack_left -= 1;
                    self.sweep_peak = self.sweep_peak.max((ef / 0.35).sqrt().min(1.0));
                    self.sweep += (self.sweep_peak - self.sweep) * self.att_c;
                } else {
                    self.sweep *= decay_c;
                }

                let pl = self.track_lp.process(xh);
                let ep = self.env_p.run(pl.abs());
                let eps = 0.08 * ep + 1e-7;
                let hyst = 0.2 * ep + 1e-6;
                let amp = (ein * 3.3).min(1.0).sqrt() * smoothstep((ein - 0.002) * 100.0);
                let noise = self.noise() * crackle * ein;
                let synth_on = w_syn + w_ring > 1e-4;

                self.os.up(xh * drive, &mut hi);
                let mut pj = [0.0f32; OS];
                for (j, pv) in pj.iter_mut().enumerate() {
                    let p = self.prev_p + (pl - self.prev_p) * ((j + 1) as f32 * (1.0 / OS as f32));
                    *pv = p;
                    self.count = self.count.saturating_add(1);
                    if p < -hyst {
                        self.armed = true;
                    }
                    if self.armed && self.prev_sub_p < 0.0 && p >= 0.0 {
                        self.ff = -self.ff;
                        self.armed = false;
                        let f = fo / self.count as f32;
                        if (40.0..1500.0).contains(&f) {
                            self.f0 += 0.35 * (f - self.f0);
                        }
                        self.count = 0;
                    }
                    self.ffs[j] = self.ff;
                    self.prev_sub_p = p;
                }

                // Feedback is delayed by one base sample (4 OS samples, ~5 us) so the transistor
                // stages of the 4 sub-samples are independent and vectorize.
                let mut s1 = [0.0f32; OS];
                for j in 0..OS {
                    let v1 = hi[j] - FB_K * self.fbd[j] + noise;
                    s1[j] = sat(softplus(v1 + b1, c1), 1.0) - rest1;
                }
                for v in s1.iter_mut() {
                    let m = self.miller.lp(*v);
                    let rect = (m - self.oct_dc.lp(m)).abs();
                    let oct = 2.2 * (rect - self.rect_dc.lp(rect));
                    *v = m + w_oct * (oct - m);
                }
                let mut s2 = [0.0f32; OS];
                for j in 0..OS {
                    s2[j] = sat(softplus(G2 * s1[j] + b2, c2), rail) - rest2;
                }
                for j in 0..OS {
                    self.fbd[j] = self.fb_hp.hp(s2[j]);
                }
                if synth_on {
                    let (k_fuzz, k_ring) = (1.0 - 0.8 * w_syn - w_ring, w_ring * 1.4);
                    for j in 0..OS {
                        let sq = pj[j] / (pj[j] * pj[j] + eps * eps).sqrt();
                        let sub = self.ffs[j] * sq;
                        let synth = amp * (0.55 * sq + 0.5 * sub);
                        hi[j] = s2[j] * (k_fuzz + k_ring * sub) + w_syn * synth;
                    }
                } else {
                    hi = s2;
                }
                self.prev_p = pl;

                let y = self.dc.process(self.os.down(&hi));
                self.sag_env.run(y.abs());
                let yt = self.tone.process(y);

                let wet = (funk * 4.0).min(1.0);
                let vmk = 1.0 + 0.3 * w_oct - 0.65 * w_syn - 0.3 * w_ring;
                let depth = 2.0 + funk * 3.2;
                let q = 0.7 + quack * 7.0;
                let k = 1.0 / q;
                let rcomp = 1.7 / (1.0 + 0.12 * (q - 0.7));
                let s = self.sweep;
                let split = (dir[0] - dir[1]).abs() > 1e-5;
                let mut out = [0.0f32; 2];
                for ch in 0..1 + split as usize {
                    let filt = if wet > 1e-5 {
                        let u = 0.5 * (dir[ch] + 1.0);
                        let pos = u * s + (1.0 - u) * (1.0 - s);
                        let fc = (220.0 * (depth * pos).exp2()).min(fmax);
                        let (lp, bp) = self.svf[ch].run(yt, tan_pade(PI * fc / sr), k);
                        (lp + 0.8 * quack * bp) * rcomp
                    } else {
                        self.svf[ch] = Svf::default();
                        yt
                    };
                    let o = (yt + wet * (filt - yt)) * level * makeup * vmk;
                    out[ch] = 2.0 * fast_tanh(0.5 * o);
                }
                if !split {
                    out[1] = out[0];
                    self.svf[1] = self.svf[0];
                }
                l[i] = out[0];
                r[i] = out[1];
            }
            start = end;
        }
    }

    fn reset(&mut self) {
        self.primed = false;
        self.os.reset();
        for f in [&mut self.in_hp, &mut self.fb_hp, &mut self.miller, &mut self.oct_dc, &mut self.rect_dc] {
            f.reset();
        }
        self.tone.reset();
        self.track_lp.reset();
        self.dc = DcBlocker::default();
        for e in [&mut self.sag_env, &mut self.env_p, &mut self.env_in, &mut self.env_fast, &mut self.env_slow] {
            e.v = 0.0;
        }
        self.svf = [Svf::default(); 2];
        self.fbd = [0.0; OS];
        self.f0 = 300.0;
        self.count = 0;
        self.armed = false;
        self.ff = 1.0;
        self.prev_p = 0.0;
        self.prev_sub_p = 0.0;
        self.holdoff = 0;
        self.sweep = 0.0;
        self.sweep_peak = 0.0;
        self.attack_left = 0;
    }
}
