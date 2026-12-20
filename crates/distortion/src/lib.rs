use prozess_core::dsp::{db_to_gain, fast_tanh, Biquad, BiquadType, DcBlocker, OnePole, Smoother};
use prozess_core::{Category, Effect, EffectInfo, ParamSpec, Preset};

mod os;
use os::{Os4, OS};
const CTRL: usize = 16;
const DIODE_RC_HZ: f32 = 8000.0;
const FOCUS_Q: f32 = 0.8;

const P_DRIVE: usize = 0;
const P_TIGHT: usize = 1;
const P_FOCUS: usize = 2;
const P_DEPTH: usize = 3;
const P_TONE: usize = 4;
const P_BITE: usize = 5;
const P_STARVE: usize = 6;
const P_LEVEL: usize = 7;
const P_CLIP: usize = 8;
const N_SMOOTH: usize = 8;

static PARAMS: [ParamSpec; 9] = [
    ParamSpec::new("drive", "DRIVE", 0.0, 10.0, 5.0, ""),
    ParamSpec::new("tight", "TIGHT", 0.0, 10.0, 5.0, ""),
    ParamSpec::new("focus", "FOCUS", 200.0, 3500.0, 900.0, "Hz").log(),
    ParamSpec::new("depth", "DEPTH", 0.0, 18.0, 6.0, "dB"),
    ParamSpec::new("tone", "TONE", 0.0, 10.0, 5.0, ""),
    ParamSpec::new("bite", "BITE", -1.0, 1.0, 0.3, ""),
    ParamSpec::new("starve", "STARVE", 0.0, 1.0, 0.0, ""),
    ParamSpec::new("level", "LEVEL", -20.0, 12.0, 0.0, "dB"),
    ParamSpec::choice("clip", "CLIP", &["Silicon", "Asym", "LED", "Germanium", "Rail"], 1),
];

/// Diode pair per clip voicing: (ln(Is/C) side+, n·Vt side+, ln(Is/C) side-, n·Vt side-, typical clip voltage).
const VT: f32 = 0.025_85;
const VOICINGS: [[f32; 5]; 5] = [
    [-1.378, 1.752 * VT, -1.378, 1.752 * VT, 0.55],
    [-1.378, 1.752 * VT, -1.378, 2.0 * 1.752 * VT, 0.8],
    [-23.0, 1.9 * VT, -23.0, 1.9 * VT, 1.55],
    [2.3, 1.3 * VT, 1.6, 1.3 * VT, 0.32],
    [-80.0, 0.05, -80.0, 0.05, 4.0],
];

static PRESETS: [Preset; 8] = [
    Preset { name: "Edge", values: &[("drive", 1.8), ("tight", 4.0), ("focus", 850.0), ("depth", 4.0), ("tone", 6.0), ("bite", 0.5), ("clip", 0.0)] },
    Preset { name: "Crunch", values: &[("drive", 4.0), ("tight", 5.0), ("focus", 1000.0), ("depth", 6.0), ("tone", 5.5), ("bite", 0.35), ("clip", 1.0)] },
    Preset { name: "Classic", values: &[("drive", 6.0), ("tight", 4.5), ("focus", 720.0), ("depth", 9.0), ("tone", 5.0), ("bite", 0.2), ("clip", 0.0)] },
    Preset { name: "Wall", values: &[("drive", 9.5), ("tight", 7.5), ("focus", 1400.0), ("depth", 5.0), ("tone", 4.5), ("bite", -0.15), ("clip", 0.0)] },
    Preset { name: "Starved", values: &[("drive", 6.5), ("tight", 4.0), ("focus", 650.0), ("depth", 7.0), ("tone", 4.0), ("bite", 0.6), ("starve", 0.85), ("clip", 3.0)] },
    Preset { name: "Bloom", values: &[("drive", 7.0), ("tight", 5.5), ("focus", 600.0), ("depth", 10.0), ("tone", 5.0), ("bite", -0.9), ("clip", 2.0)] },
    Preset { name: "Yowl", values: &[("drive", 7.5), ("tight", 6.0), ("focus", 480.0), ("depth", 16.0), ("tone", 5.5), ("bite", 1.0), ("clip", 1.0)] },
    Preset { name: "Glass", values: &[("drive", 3.0), ("tight", 6.0), ("focus", 1800.0), ("depth", 5.0), ("tone", 7.0), ("bite", 0.4), ("clip", 4.0)] },
];

pub static INFO: EffectInfo = EffectInfo {
    id: "distortion",
    name: "DISTORTION",
    category: Category::Pedal,
    tagline: "diode distortion, alive",
    description: "Circuit-modelled distortion: an op-amp gain stage clipping into its supply rails, then a diode \
clipper solved per sample (Newton), 4x oversampled with anti-derivative anti-aliasing, so it stays smooth and \
cleans up when you pick softly or roll back the guitar volume. \
DRIVE (0-10): gain into the clippers, from edge-of-breakup (1-2) through crunch (4) to saturated lead (8-10). \
TIGHT (0-10): how much bass gets driven; higher = tighter, less flubby low end and clearer chords, lower = fatter. \
FOCUS (200-3500 Hz) and DEPTH (0-18 dB): the band that hits the clippers hardest; low focus = thick, vocal, woolly; \
around 700-1000 Hz = classic mid-hump; high focus = biting, aggressive. DEPTH 0 turns the focus off; high depth = \
honky, singing, more pronounced. \
TONE (0-10): post-clipping brightness; lower = darker/smoother/less fizz, higher = brighter/more cut. \
BITE (-1..1): pick-attack dynamics. Positive: each hard pick briefly adds drive and asymmetric spit and sweeps the \
focus upward (a vocal 'yow' on the attack). Negative: attacks come through cleaner and the distortion blooms in as \
the note sustains. 0 = static. \
STARVE (0-1): dying-battery voltage starve: lower headroom, power sag, uneven clipping and gated sputter on note \
tails; 0 = healthy 9 V. \
LEVEL (-20..+12 dB): output volume; output is roughly loudness-matched at 0 dB. \
CLIP: diode voicing. Silicon = tight, compressed classic; Asym = 1+2 diodes, warmer with even harmonics (default); \
LED = louder, more open, more headroom; Germanium = soft, saggy, smooth; Rail = no diodes, open op-amp clipping, \
raw and punchy. Changing it morphs smoothly.",
    params: &PARAMS,
    presets: &PRESETS,
    create,
};

fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(Distortion::new(sample_rate))
}

/// Antiderivative of the cubic clipper 1.5t - 0.5t³ (saturating at |t| = 1), 0 at 0.
#[inline]
fn cubic_ad(t: f32) -> f32 {
    let a = t.abs();
    if a >= 1.0 {
        a - 0.375
    } else {
        let a2 = a * a;
        a2 * (0.75 - 0.125 * a2)
    }
}

/// Op-amp output swinging into asymmetric supply rails (cubic knee, hard at the rail), first-order ADAA.
struct Rails {
    rp: f32,
    rn: f32,
    isp: f32,
    isn: f32,
    u0: f32,
    g0: f32,
}

impl Rails {
    fn new() -> Self {
        let mut r = Self { rp: 0.0, rn: 0.0, isp: 0.0, isn: 0.0, u0: 0.0, g0: 0.0 };
        r.set(4.5, 4.5);
        r
    }
    fn set(&mut self, rp: f32, rn: f32) {
        self.rp = rp;
        self.rn = rn;
        self.isp = 1.0 / (1.5 * rp);
        self.isn = 1.0 / (1.5 * rn);
        self.g0 = self.ad(self.u0);
    }
    #[inline]
    fn ad(&self, u: f32) -> f32 {
        if u >= 0.0 {
            1.5 * self.rp * self.rp * cubic_ad(u * self.isp)
        } else {
            1.5 * self.rn * self.rn * cubic_ad(u * self.isn)
        }
    }
    #[inline]
    fn shape(&self, u: f32) -> f32 {
        let (r, t) = if u >= 0.0 { (self.rp, (u * self.isp).min(1.0)) } else { (self.rn, (u * self.isn).max(-1.0)) };
        r * t * (1.5 - 0.5 * t * t)
    }
    #[inline]
    fn process(&mut self, u1: f32) -> f32 {
        let u0 = self.u0;
        let g1 = self.ad(u1);
        let du = u1 - u0;
        let y = if u0 * self.isp >= 1.0 && u1 * self.isp >= 1.0 {
            self.rp
        } else if u0 * self.isn <= -1.0 && u1 * self.isn <= -1.0 {
            -self.rn
        } else if du.abs() < 1e-3 * self.rp.min(self.rn) {
            self.shape(0.5 * (u0 + u1))
        } else {
            (g1 - self.g0) / du
        };
        self.u0 = u1;
        self.g0 = g1;
        y
    }
    fn reset(&mut self) {
        self.u0 = 0.0;
        self.g0 = 0.0;
    }
}

/// RC low-pass into an antiparallel diode pair, trapezoidal rule:
/// C dv/dt = (u - v)/R - Is1 (e^{v/a1} - 1) + Is2 (e^{-v/a2} - 1).
/// Each step needs the root of v(1 + h wc) + h Id(v) = c, a monotone function of c alone, so the root is
/// solved exactly (f64 safeguarded Newton) at creation into one table per voicing; voicing changes blend tables.
const TABLE_N: usize = 4096;
const TABLE_C: f32 = 8.0;

struct DiodeClipper {
    #[cfg(test)]
    h: f32,
    #[cfg(test)]
    wc: f32,
    hwc: f32,
    tables: Vec<f32>,
    weights: [f32; VOICINGS.len()],
    solo: Option<usize>,
    s: f32,
}

impl DiodeClipper {
    fn new(rate: f32) -> Self {
        let h = 0.5 / rate as f64;
        let wc = 2.0 * std::f64::consts::PI * DIODE_RC_HZ as f64;
        let lin = 1.0 + h * wc;
        let mut tables = Vec::with_capacity(TABLE_N * VOICINGS.len());
        for voice in VOICINGS {
            let [k1, a1, k2, a2, _] = voice.map(|x| x as f64);
            let phi = |v: f64| {
                let (e1, e2) = ((v / a1 + k1).exp(), (-v / a2 + k2).exp());
                (v * lin + h * (e1 - k1.exp() - e2 + k2.exp()), lin + h * (e1 / a1 + e2 / a2))
            };
            let mut v = -TABLE_C as f64;
            for i in 0..TABLE_N {
                let c = (i as f64 / (TABLE_N - 1) as f64 * 2.0 - 1.0) * TABLE_C as f64;
                let (mut lo, mut hi) = (v - 1e-9, TABLE_C as f64);
                let mut last = f64::INFINITY;
                for _ in 0..200 {
                    let (g, dg) = phi(v);
                    let g = g - c;
                    if g < 0.0 { lo = v } else { hi = v }
                    let mut next = v - g / dg;
                    if !(next > lo && next < hi) || g.abs() > 0.5 * last {
                        next = 0.5 * (lo + hi);
                    }
                    last = g.abs();
                    let done = (next - v).abs() < 1e-12;
                    v = next;
                    if done {
                        break;
                    }
                }
                tables.push(v as f32);
            }
        }
        Self {
            #[cfg(test)]
            h: h as f32,
            #[cfg(test)]
            wc: wc as f32,
            hwc: (h * wc) as f32,
            tables,
            weights: [0.0; VOICINGS.len()],
            solo: None,
            s: 0.0,
        }
    }

    #[inline]
    fn solve(&self, c: f32) -> f32 {
        const SCALE: f32 = (TABLE_N - 1) as f32 / (2.0 * TABLE_C);
        let x = (c * SCALE + TABLE_C * SCALE).clamp(0.0, (TABLE_N - 1) as f32 - 1e-3);
        let i = x as usize;
        let t = x - i as f32;
        let lerp = |k: usize| match (self.tables.get(k * TABLE_N + i), self.tables.get(k * TABLE_N + i + 1)) {
            (Some(&a), Some(&b)) => a + (b - a) * t,
            _ => 0.0,
        };
        if let Some(k) = self.solo {
            return lerp(k);
        }
        let mut acc = 0.0;
        for (k, &w) in self.weights.iter().enumerate() {
            if w > 1e-4 {
                acc += w * lerp(k);
            }
        }
        acc
    }

    /// Trapezoidal state update folded into one recurrence: c[n+1] = 2 v[n] - c[n] + h wc (u[n] + u[n+1]).
    #[inline]
    fn process(&mut self, u: f32) -> f32 {
        let c = self.s + self.hwc * u;
        let v = self.solve(c);
        self.s = 2.0 * v - c + self.hwc * u;
        v
    }

    fn reset(&mut self) {
        self.s = 0.0;
    }
}

struct Distortion {
    sr: f32,
    sm: [Smoother; N_SMOOTH],
    voicing: [Smoother; VOICINGS.len()],
    ctr: usize,
    gain: f32,
    gain_step: f32,
    out: f32,
    out_step: f32,
    bite: f32,
    bias_static: f32,
    dz: f32,
    idz: f32,
    rail_nom: f32,
    tight: OnePole,
    cf: OnePole,
    emph: Biquad,
    deemph: Biquad,
    tilt: Biquad,
    tone: Biquad,
    couple: OnePole,
    aa: Biquad,
    dc: DcBlocker,
    os: Os4,
    rails: Rails,
    diode: DiodeClipper,
    env_fast: f32,
    env_slow: f32,
    transient: f32,
    sag: f32,
    k_fast: (f32, f32),
    k_slow: (f32, f32),
    k_tr: f32,
    k_sag: (f32, f32),
}

fn coef(sr: f32, ms: f32) -> f32 {
    1.0 - (-1.0 / (ms * 0.001 * sr)).exp()
}

impl Distortion {
    fn new(sr: f32) -> Self {
        let csr = sr / CTRL as f32;
        let hi = sr * OS as f32;
        let sm = std::array::from_fn(|i| {
            let p = &PARAMS[i];
            let init = if i == P_FOCUS { p.default.ln() } else { p.default };
            Smoother::new(csr, 25.0, init)
        });
        let voicing = std::array::from_fn(|_| Smoother::new(csr, 30.0, 0.0));
        let mut d = Self {
            sr,
            sm,
            voicing,
            ctr: 0,
            gain: 1.0,
            gain_step: 0.0,
            out: 0.0,
            out_step: 0.0,
            bite: 0.0,
            bias_static: 0.0,
            dz: 0.0,
            idz: 0.0,
            rail_nom: 4.5,
            tight: OnePole::new(sr, 150.0),
            cf: OnePole::new(sr, 6000.0),
            emph: Biquad::default(),
            deemph: Biquad::default(),
            tilt: Biquad::default(),
            tone: Biquad::default(),
            couple: OnePole::new(hi, 25.0),
            aa: Biquad::new(BiquadType::LowPass, hi, 15000.0, 0.707),
            dc: DcBlocker::default(),
            os: Os4::new(),
            rails: Rails::new(),
            diode: DiodeClipper::new(hi),
            env_fast: 0.0,
            env_slow: 0.0,
            transient: 0.0,
            sag: 0.0,
            k_fast: (coef(sr, 0.5), coef(sr, 25.0)),
            k_slow: (coef(sr, 45.0), coef(sr, 300.0)),
            k_tr: coef(sr, 8.0),
            k_sag: (coef(sr, 15.0), coef(sr, 180.0)),
        };
        d.control(&INFO.defaults(), true);
        d.gain += d.gain_step * CTRL as f32;
        d.out += d.out_step * CTRL as f32;
        d.gain_step = 0.0;
        d.out_step = 0.0;
        d
    }

    fn control(&mut self, params: &[f32], snap: bool) {
        let mut v = [0.0f32; N_SMOOTH];
        for (i, out) in v.iter_mut().enumerate() {
            let target = params.get(i).copied().unwrap_or(PARAMS[i].default);
            let target = PARAMS[i].clamp(target);
            let target = if i == P_FOCUS { target.ln() } else { target };
            if snap {
                self.sm[i].snap(target);
            }
            *out = self.sm[i].next(target);
        }
        let clip = params.get(P_CLIP).copied().unwrap_or(PARAMS[P_CLIP].default);
        let clip = PARAMS[P_CLIP].clamp(clip) as usize;
        let mut vclip = 0.0;
        for (k, sm) in self.voicing.iter_mut().enumerate() {
            let target = if k == clip { 1.0 } else { 0.0 };
            if snap {
                sm.snap(target);
            }
            let w = sm.next(target);
            self.diode.weights[k] = w;
            vclip += w * VOICINGS[k][4];
        }
        self.diode.solo = (self.diode.weights[clip] > 0.9999).then_some(clip);

        let sr = self.sr;
        let drive = v[P_DRIVE];
        let starve = v[P_STARVE];
        self.bite = v[P_BITE];
        let g = db_to_gain(6.0 * drive);
        self.gain_step = (g - self.gain) / CTRL as f32;
        self.tight.set(sr, 40.0 * 2f32.powf(v[P_TIGHT] * 0.38));
        self.cf.set(sr, (6000.0 * (1000.0 / g).sqrt()).min(sr * 0.45));

        let tr = self.transient;
        let b = self.bite;
        let sweep = if b >= 0.0 { 1.3 * b * tr } else { 0.9 * b * tr };
        let focus = (v[P_FOCUS] + sweep * std::f32::consts::LN_2).exp();
        let depth = v[P_DEPTH];
        self.emph.set(BiquadType::Peak(depth), sr, focus, FOCUS_Q);
        self.deemph.set(BiquadType::Peak(-0.5 * depth), sr, focus, FOCUS_Q);

        let tone = v[P_TONE];
        self.tilt.set(BiquadType::HighShelf(tone - 5.0), sr, 1500.0, 0.6);
        self.tone.set(BiquadType::LowPass, sr, 2000.0 * 2f32.powf(tone * 0.26), 0.6);

        self.rail_nom = 4.5 * (1.0 - 0.72 * starve);
        let rp = self.rail_nom * (1.0 - (0.1 + 0.45 * starve) * self.sag);
        let rn = rp * (1.0 - 0.35 * starve);
        self.rails.set(rp, rn);
        self.dz = 0.3 * starve * rp;
        self.idz = if self.dz > 1e-5 { 1.0 / self.dz } else { 0.0 };
        self.bias_static = 0.2 * starve;

        let vclip = vclip.max(0.05).min(0.5 * (rp + rn));
        let comp = (0.125 / vclip + 0.6 / g) * (1.0 + 0.5 * starve) * db_to_gain(0.1 * depth - 0.5);
        let target = db_to_gain(v[P_LEVEL]) * comp;
        self.out_step = (target - self.out) / CTRL as f32;
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let ax = x.abs();
        let (fa, fr) = self.k_fast;
        self.env_fast += (ax - self.env_fast) * if ax > self.env_fast { fa } else { fr };
        let (sa, sr) = self.k_slow;
        self.env_slow += (ax - self.env_slow) * if ax > self.env_slow { sa } else { sr };
        let tr = ((self.env_fast - 1.3 * self.env_slow) / (self.env_fast + 2e-3)).clamp(0.0, 1.0);
        self.transient += (tr - self.transient) * self.k_tr;
        let tr = self.transient;

        let b = self.bite;
        let (dm, bias_dyn) = if b >= 0.0 { (1.0 + 3.0 * b * tr, 0.3 * b * tr) } else { (1.0 / (1.0 - 6.0 * b * tr), 0.0) };

        self.gain += self.gain_step;
        self.out += self.out_step;
        let hp = self.tight.hp(x);
        let pre = x + self.cf.lp((self.gain * dm - 1.0) * hp);
        let pre = self.emph.process(pre);

        let s = (pre.abs() / self.rail_nom).min(1.0);
        let (ga, gr) = self.k_sag;
        self.sag += (s - self.sag) * if s > self.sag { ga } else { gr };

        let bias = (self.bias_static + bias_dyn) * self.rails.rp;
        let bias_out = self.rails.shape(bias);
        let mut hi = self.os.up(pre);
        for s in hi.iter_mut() {
            let mut u = self.rails.process(*s + bias) - bias_out;
            if self.dz > 0.0 {
                u -= self.dz * fast_tanh(u * self.idz);
            }
            let u = self.couple.hp(u);
            let v = self.diode.process(u);
            *s = self.aa.process(v);
        }
        let y = self.os.down(&hi);
        let y = self.deemph.process(y);
        let y = self.tone.process(self.tilt.process(y));
        self.dc.process(y) * self.out
    }
}

impl Effect for Distortion {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            if self.ctr == 0 {
                self.control(params, false);
            }
            self.ctr = (self.ctr + 1) % CTRL;
            let y = self.tick(0.5 * (*a + *b));
            let y = if y.is_finite() { y.clamp(-3.95, 3.95) } else { 0.0 };
            *a = y;
            *b = y;
        }
        if !self.diode.s.is_finite() {
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.tight.reset();
        self.cf.reset();
        self.emph.reset();
        self.deemph.reset();
        self.tilt.reset();
        self.tone.reset();
        self.couple.reset();
        self.aa.reset();
        self.dc = DcBlocker::default();
        self.os.reset();
        self.rails.reset();
        self.diode.reset();
        self.env_fast = 0.0;
        self.env_slow = 0.0;
        self.transient = 0.0;
        self.sag = 0.0;
    }
}

#[cfg(test)]
mod tests;
