use prozess_core::dsp::{db_to_gain, fast_tanh, DcBlocker};
use prozess_core::*;
use std::f32::consts::{FRAC_PI_2, PI};

mod ring;
#[cfg(test)]
mod tests;

use ring::Ring;

type LineBuf = Ring<16384>;
type DiffBuf = Ring<16384>;
type PreBuf = Ring<32768>;
type ShiftBuf = Ring<8192>;

const N: usize = 16;
const DCH: usize = 8;
const STAGES: usize = 4;
const HEADS: usize = 3;
/// 1/sqrt(sum of Hann^2 over three heads) = 1/sqrt(9/8): constant power for a dense tail.
const HANN_NORM: f32 = 0.94280904;
const CHUNK: usize = 64;
const MIN_DELAY: f32 = CHUNK as f32 + 2.0;

const MIX: usize = 0;
const DECAY: usize = 1;
const SIZE: usize = 2;
const PREDELAY: usize = 3;
const TONE: usize = 4;
const MOD: usize = 5;
const WIDTH: usize = 6;
const SHIMMER: usize = 7;
const INTERVAL: usize = 8;
const BLOOM: usize = 9;
const FREEZE: usize = 10;
const LEVEL: usize = 11;

const SHIFT_WIN_S: f32 = 0.07;
const LATE_GAIN: f32 = 1.05;
const SHIM_DIRECT: f32 = 0.9;

/// Line lengths in ms at scale 1, exponentially spread with jitter, interleaved so neighbours differ.
const LINE_MS: [f32; N] = [
    33.1, 71.9, 45.7, 101.3, 38.9, 83.3, 57.1, 117.7, 35.9, 66.1, 49.3, 93.7, 41.3, 77.9, 53.3, 109.1,
];

const fn hrow<const L: usize>(row: usize, scale: f32) -> [f32; L] {
    let mut v = [0.0; L];
    let mut j = 0;
    while j < L {
        v[j] = if (row & j).count_ones() & 1 == 0 { scale } else { -scale };
        j += 1;
    }
    v
}
const OUT_L: [f32; N] = hrow::<N>(3, 0.25);
const OUT_R: [f32; N] = hrow::<N>(12, 0.25);
const SHIM_U: [[f32; N]; 2] = [hrow::<N>(5, 0.25), hrow::<N>(10, 0.25)];
const IN_SIGN: [f32; N] = hrow::<N>(9, std::f32::consts::FRAC_1_SQRT_2);
const ER_L: [f32; DCH] = hrow::<DCH>(3, 0.5);
const ER_R: [f32; DCH] = hrow::<DCH>(5, 0.5);

const INTERVALS: [(f32, f32); 6] = [
    (2.0, 2.0),
    (1.4983071, 1.4983071),
    (2.9966141, 2.9966141),
    (0.5, 0.5),
    (2.0, 1.4983071),
    (2.0, 0.5),
];

static PARAMS: [ParamSpec; 12] = [
    ParamSpec::new("mix", "Mix", 0.0, 1.0, 0.35, ""),
    ParamSpec::new("decay", "Decay", 0.3, 30.0, 2.8, "s").log(),
    ParamSpec::new("size", "Size", 0.0, 1.0, 0.6, ""),
    ParamSpec::new("predelay", "Predelay", 0.0, 250.0, 18.0, "ms"),
    ParamSpec::new("tone", "Tone", 0.0, 1.0, 0.55, ""),
    ParamSpec::new("mod", "Mod", 0.0, 1.0, 0.3, ""),
    ParamSpec::new("width", "Width", 0.0, 1.5, 1.0, ""),
    ParamSpec::new("shimmer", "Shimmer", 0.0, 1.0, 0.0, ""),
    ParamSpec::choice("interval", "Interval", &["+12 OCT", "+7 FIFTH", "+19 OCT+5", "-12 SUB", "+12 & +7", "+12 & -12"], 0),
    ParamSpec::new("bloom", "Bloom", 0.0, 1.0, 0.0, ""),
    ParamSpec::toggle("freeze", "Freeze", false),
    ParamSpec::new("level", "Level", -12.0, 12.0, 0.0, "dB"),
];

static PRESETS: [Preset; 8] = [
    Preset { name: "Room", values: &[("mix", 0.28), ("decay", 0.8), ("size", 0.22), ("predelay", 4.0), ("tone", 0.62), ("mod", 0.15)] },
    Preset { name: "Hall", values: &[("mix", 0.33), ("decay", 3.2), ("size", 0.72), ("predelay", 24.0), ("tone", 0.5), ("mod", 0.3)] },
    Preset { name: "Cathedral", values: &[("mix", 0.42), ("decay", 9.0), ("size", 1.0), ("predelay", 45.0), ("tone", 0.4), ("mod", 0.35), ("bloom", 0.2)] },
    Preset { name: "Shimmer", values: &[("mix", 0.45), ("decay", 6.5), ("size", 0.85), ("predelay", 30.0), ("tone", 0.6), ("mod", 0.22), ("shimmer", 0.6), ("interval", 0.0)] },
    Preset { name: "Shimmer Fifths", values: &[("mix", 0.45), ("decay", 7.5), ("size", 0.9), ("predelay", 35.0), ("tone", 0.58), ("mod", 0.2), ("shimmer", 0.55), ("interval", 4.0), ("width", 1.25)] },
    Preset { name: "Ambient Wash", values: &[("decay", 14.0), ("size", 1.0), ("predelay", 60.0), ("tone", 0.45), ("mod", 0.55), ("mix", 0.5), ("bloom", 0.75), ("width", 1.3)] },
    Preset { name: "Glacier", values: &[("mix", 0.5), ("decay", 30.0), ("size", 0.95), ("predelay", 80.0), ("tone", 0.32), ("mod", 0.65), ("shimmer", 0.35), ("interval", 5.0), ("bloom", 0.5)] },
    Preset { name: "Spring Plate", values: &[("mix", 0.3), ("decay", 1.5), ("size", 0.15), ("predelay", 0.0), ("tone", 0.75), ("mod", 0.45), ("width", 1.2)] },
];

pub static INFO: EffectInfo = EffectInfo {
    id: "reverb",
    name: "REVERB",
    category: Category::Pedal,
    tagline: "lush halls, shimmer, bloom",
    description: "Dense, smooth algorithmic reverb (16-line feedback delay network with input diffusion and early \
reflections) with an optional pitch-shifted shimmer tail, a bloom swell and an infinite freeze. \
MIX: dry/wet balance (equal power; 0 = dry only, 1 = fully wet). \
DECAY: reverb time in seconds (RT60), 0.3 s small room to 30 s near-infinite wash. \
SIZE: room size; small = tight, fast, slightly metallic plate-like; large = slow-building, spacious hall. \
PREDELAY: gap in ms before the reverb starts; more keeps the dry note clear and in front. \
TONE: darkness vs brightness of the tail; low = dark, warm, highs die fast; high = bright, airy, sparkly. Lower it for 'less fizzy/darker', raise it for 'brighter/airier'. \
MOD: slow chorus-like movement in the tail; 0 = static, high = lush, wobbly, detuned. \
WIDTH: stereo width of the reverb (0 = mono, 1 = natural, 1.5 = extra wide). \
SHIMMER: amount of pitch-shifted feedback; the tail climbs by INTERVAL each time it recirculates (angelic, organ-like pad). 0 = off. \
INTERVAL: shimmer pitch: +12 octave up, +7 fifth, +19 octave+fifth, -12 octave down, '+12 & +7' octaves and fifths, '+12 & -12' up and down octaves. \
BLOOM: the reverb ducks while you play and swells up after you stop, and its onset is smeared into a slow rise; 0 = normal reverb, high = ambient swells. \
FREEZE: holds the current tail forever as a pad you can play over (new input is not added while frozen). \
LEVEL: output level in dB.",
    params: &PARAMS,
    presets: &PRESETS,
    create,
};

fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(Reverb::new(sample_rate))
}

/// Per-block one-pole smoothing with a per-sample linear ramp inside the block.
#[derive(Clone, Copy)]
struct Ramp {
    cur: f32,
    step: f32,
    tau: f32,
}

impl Ramp {
    fn new(v: f32, ms: f32, sr: f32) -> Self {
        Self { cur: v, step: 0.0, tau: ms * 0.001 * sr }
    }
    fn start(&mut self, target: f32, n: usize) {
        if (target - self.cur).abs() < 1e-5 * (1.0 + target.abs()) {
            self.cur = target;
            self.step = 0.0;
            return;
        }
        let k = 1.0 - (-(n as f32) / self.tau).exp();
        self.step = (target - self.cur) * k / n as f32;
    }
    #[inline]
    fn tick(&mut self) -> f32 {
        self.cur += self.step;
        self.cur
    }
}

struct Rng(u64);
impl Rng {
    fn uni(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

type Rows<const R: usize> = [[f32; CHUNK]; R];

/// Fast Walsh-Hadamard transform across rows, vectorised along the time axis.
#[inline]
fn hadamard_rows<const R: usize>(x: &mut Rows<R>) {
    let mut h = 1;
    while h < R {
        let mut i = 0;
        while i < R {
            for j in i..i + h {
                let (lo, hi) = x.split_at_mut(j + h);
                let (a, b) = (&mut lo[j], &mut hi[0]);
                for n in 0..CHUNK {
                    let (p, q) = (a[n], b[n]);
                    a[n] = p + q;
                    b[n] = p - q;
                }
            }
            i += 2 * h;
        }
        h *= 2;
    }
}

#[inline]
fn project<const R: usize>(x: &Rows<R>, u: &[f32; R]) -> [f32; CHUNK] {
    let mut acc = [0.0; CHUNK];
    for (row, &w) in x.iter().zip(u) {
        for n in 0..CHUNK {
            acc[n] += row[n] * w;
        }
    }
    acc
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 2.0 {
        x
    } else {
        x.signum() * (2.0 + 1.9 * fast_tanh((a - 2.0) / 1.9))
    }
}

#[inline]
fn one_pole_coef(fc: f32, sr: f32) -> f32 {
    1.0 - (-2.0 * PI * fc.min(0.45 * sr) / sr).exp()
}

/// Granular pitch shifter: three Hann-windowed read heads a third of a grain apart (window = sin^2, polynomial).
/// Hann^2 at three offsets sums to a constant, so a dense tail keeps constant power (no grain flutter).
#[inline]
fn shift(buf: &ShiftBuf, phase: &mut f32, inc: f32, w: f32, off: f32) -> f32 {
    *phase += inc;
    *phase -= phase.floor();
    let mut acc = 0.0;
    for k in 0..HEADS {
        let mut ph = *phase + k as f32 * (1.0 / HEADS as f32);
        if ph >= 1.0 {
            ph -= 1.0;
        }
        let q = 4.0 * ph * (1.0 - ph);
        let sn = q * (0.775 + 0.225 * q);
        acc += sn * sn * HANN_NORM * buf.read_linear(1.0 + off + ph * w);
    }
    acc
}

struct Reverb {
    sr: f32,
    rng: Rng,

    dry_g: Ramp,
    wet_g: Ramp,
    level: Ramp,
    width: Ramp,
    shim: Ramp,
    freeze: Ramp,
    bloom: Ramp,
    predelay: Ramp,
    er_level: Ramp,

    size_s: f32,
    decay_ln: f32,
    tone_s: f32,
    mod_s: f32,
    bloom_s: f32,

    pre: PreBuf,
    diff: Vec<DiffBuf>,
    diff_frac: [[f32; DCH]; STAGES],
    diff_d: [[f32; DCH]; STAGES],
    diff_step: [[f32; DCH]; STAGES],
    diff_perm: [[usize; DCH]; STAGES],
    diff_flip: [[f32; DCH]; STAGES],

    lines: Vec<LineBuf>,
    d_cur: [f32; N],
    d_step: [f32; N],
    ap: [f32; N],
    g: [f32; N],
    kl: [f32; N],
    kh: [f32; N],
    lo: [f32; N],
    hi: [f32; N],
    a_lo: f32,
    a_hi: f32,

    lfo_phase: [f32; N],
    lfo_rate: [f32; N],
    rnd_cur: [f32; N],
    rnd_target: [f32; N],
    rnd_timer: [f32; N],

    sbuf: [ShiftBuf; 2],
    sphase: [f32; 2],
    slp: [f32; 2],
    shp: [f32; 2],
    a_shp: f32,
    a_slp: f32,
    swin: f32,

    in_hp: f32,
    in_lp: f32,
    a_in_hp: f32,
    a_in_lp: f32,
    out_lp: [f32; 2],
    a_out_lp: f32,
    dc: [DcBlocker; 2],
    env: f32,
    duck: f32,
    a_env_att: f32,
    a_env_rel: f32,
    a_duck_att: f32,

    guard: f32,
    fresh: bool,
    dn: f32,
}

impl Reverb {
    fn new(sr: f32) -> Self {
        let sr = sr.clamp(8000.0, 384_000.0);
        let mut rng = Rng(0x5EED_CAFE_F00D);
        let d = INFO.defaults();

        let lines = (0..N).map(|_| LineBuf::new()).collect();
        let mut diff = Vec::with_capacity(STAGES * DCH);
        let mut diff_frac = [[0.0; DCH]; STAGES];
        let mut diff_perm = [[0; DCH]; STAGES];
        let mut diff_flip = [[1.0; DCH]; STAGES];
        for s in 0..STAGES {
            for c in 0..DCH {
                diff.push(DiffBuf::new());
                diff_frac[s][c] = (c as f32 + 0.15 + 0.7 * rng.uni()) / DCH as f32;
                diff_perm[s][c] = (c * 3 + s * 5 + 1) % DCH;
                diff_flip[s][c] = if (c + s) % 3 == 0 { -1.0 } else { 1.0 };
            }
        }
        let mut lfo_phase = [0.0; N];
        let mut lfo_rate = [0.0; N];
        let mut rnd_timer = [0.0; N];
        for i in 0..N {
            lfo_phase[i] = rng.uni();
            lfo_rate[i] = 0.07 + 0.55 * ((i as f32 * 0.618034 + 0.3) % 1.0);
            rnd_timer[i] = rng.uni() * sr;
        }
        let swin = (SHIFT_WIN_S * sr).min((ShiftBuf::LEN - CHUNK - 8) as f32);

        let mut r = Self {
            sr,
            rng,
            dry_g: Ramp::new(1.0, 25.0, sr),
            wet_g: Ramp::new(0.0, 25.0, sr),
            level: Ramp::new(1.0, 25.0, sr),
            width: Ramp::new(1.0, 40.0, sr),
            shim: Ramp::new(0.0, 60.0, sr),
            freeze: Ramp::new(0.0, 120.0, sr),
            bloom: Ramp::new(0.0, 60.0, sr),
            predelay: Ramp::new(d[PREDELAY] * 0.001 * sr, 150.0, sr),
            er_level: Ramp::new(0.0, 100.0, sr),
            size_s: d[SIZE],
            decay_ln: d[DECAY].ln(),
            tone_s: d[TONE],
            mod_s: d[MOD],
            bloom_s: 0.0,
            pre: PreBuf::new(),
            diff,
            diff_frac,
            diff_d: [[0.0; DCH]; STAGES],
            diff_step: [[0.0; DCH]; STAGES],
            diff_perm,
            diff_flip,
            lines,
            d_cur: [0.0; N],
            d_step: [0.0; N],
            ap: [0.0; N],
            g: [0.0; N],
            kl: [1.0; N],
            kh: [1.0; N],
            lo: [0.0; N],
            hi: [0.0; N],
            a_lo: one_pole_coef(250.0, sr),
            a_hi: 0.5,
            lfo_phase,
            lfo_rate,
            rnd_cur: [0.0; N],
            rnd_target: [0.0; N],
            rnd_timer,
            sbuf: [ShiftBuf::new(), ShiftBuf::new()],
            sphase: [0.0, 0.5],
            slp: [0.0; 2],
            shp: [0.0; 2],
            a_shp: one_pole_coef(90.0, sr),
            a_slp: one_pole_coef(6000.0, sr),
            swin,
            in_hp: 0.0,
            in_lp: 0.0,
            a_in_hp: one_pole_coef(70.0, sr),
            a_in_lp: 0.5,
            out_lp: [0.0; 2],
            a_out_lp: 0.5,
            dc: [DcBlocker::default(); 2],
            env: 0.0,
            duck: 0.0,
            a_env_att: one_pole_coef(1.0 / (2.0 * PI * 0.005), sr),
            a_env_rel: one_pole_coef(1.0 / (2.0 * PI * 0.08), sr),
            a_duck_att: one_pole_coef(1.0 / (2.0 * PI * 0.04), sr),
            guard: 1.0,
            fresh: true,
            dn: 1e-20,
        };
        r.snap(&d);
        r
    }

    fn line_scale(size: f32) -> f32 {
        0.25 + 0.87 * size.powf(1.4)
    }

    fn diff_total(&self) -> f32 {
        (0.01 + 0.05 * self.size_s) * (1.0 + 5.0 * self.bloom_s)
    }

    fn mod_depth(&self) -> f32 {
        self.mod_s.powf(1.5) * 0.001 * self.sr * (0.5 + self.size_s)
    }

    fn line_targets(&mut self, n: usize) -> [f32; N] {
        let scale = Self::line_scale(self.size_s) * 0.001 * self.sr;
        let depth = self.mod_depth();
        let rate_mul = 0.6 + 0.8 * self.mod_s;
        let k = 1.0 - (-(n as f32) / (0.4 * self.sr)).exp();
        let mut t = [0.0; N];
        for i in 0..N {
            self.lfo_phase[i] += self.lfo_rate[i] * rate_mul * n as f32 / self.sr;
            self.lfo_phase[i] -= self.lfo_phase[i].floor();
            self.rnd_timer[i] -= n as f32;
            if self.rnd_timer[i] <= 0.0 {
                self.rnd_target[i] = self.rng.uni() * 2.0 - 1.0;
                self.rnd_timer[i] = (0.3 + 0.9 * self.rng.uni()) * self.sr;
            }
            self.rnd_cur[i] += (self.rnd_target[i] - self.rnd_cur[i]) * k;
            let m = 0.7 * (2.0 * PI * self.lfo_phase[i]).sin() + 0.3 * self.rnd_cur[i];
            let base = LINE_MS[i] * scale;
            t[i] = if i & 3 == 3 && depth > 1e-3 { base + depth * (1.0 + m) } else { base.round() }.max(MIN_DELAY);
        }
        t
    }

    fn snap(&mut self, p: &[f32]) {
        self.size_s = p[SIZE];
        self.decay_ln = p[DECAY].ln();
        self.tone_s = p[TONE];
        self.mod_s = p[MOD];
        self.bloom_s = p[BLOOM];
        self.d_cur = self.line_targets(1);
        let total = self.diff_total() * self.sr;
        for s in 0..STAGES {
            for c in 0..DCH {
                self.diff_d[s][c] = self.diff_frac[s][c] * total * (1 << s) as f32 / 15.0;
            }
        }
        self.er_level.cur = 0.5 - 0.35 * self.size_s;
        self.predelay.cur = p[PREDELAY] * 0.001 * self.sr;
    }

    fn update_block(&mut self, p: &[f32], n: usize) {
        let nf = n as f32;
        let slow = 1.0 - (-nf / (0.35 * self.sr)).exp();
        let mid = 1.0 - (-nf / (0.08 * self.sr)).exp();
        self.size_s += (p[SIZE] - self.size_s) * slow;
        self.decay_ln += (p[DECAY].ln() - self.decay_ln) * mid;
        self.tone_s += (p[TONE] - self.tone_s) * mid;
        self.mod_s += (p[MOD] - self.mod_s) * mid;
        self.bloom_s += (p[BLOOM] - self.bloom_s) * mid;
        let rt = self.decay_ln.exp();
        let tone = self.tone_s;

        let targets = self.line_targets(n);
        for i in 0..N {
            if (targets[i] - self.d_cur[i]).abs() < 1e-3 {
                self.d_cur[i] = targets[i];
                self.d_step[i] = 0.0;
            } else {
                self.d_step[i] = (targets[i] - self.d_cur[i]) / nf;
            }
        }
        let total = self.diff_total() * self.sr;
        for s in 0..STAGES {
            for c in 0..DCH {
                let t = self.diff_frac[s][c] * total * (1 << s) as f32 / 15.0;
                if (t - self.diff_d[s][c]).abs() < 1e-3 {
                    self.diff_d[s][c] = t;
                    self.diff_step[s][c] = 0.0;
                } else {
                    self.diff_step[s][c] = (t - self.diff_d[s][c]) / nf;
                }
            }
        }

        let hf_ratio = 0.1 + 0.75 * tone;
        let lf_ratio = 1.3 - 0.45 * tone;
        self.a_hi = one_pole_coef(1800.0 + 4700.0 * tone, self.sr);
        self.a_in_lp = one_pole_coef(4000.0 * 4f32.powf(tone), self.sr);
        self.a_out_lp = one_pole_coef(3000.0 * 6f32.powf(tone), self.sr);
        for i in 0..N {
            let len = (self.d_cur[i] + targets[i]) * 0.5 + 0.5;
            let g = 10f32.powf(-3.0 * len / (rt * self.sr));
            self.g[i] = g;
            self.kl[i] = g.powf(1.0 / lf_ratio - 1.0);
            self.kh[i] = g.powf(1.0 / hf_ratio - 1.0);
        }

        let mix = p[MIX] * FRAC_PI_2;
        let norm = LATE_GAIN * (2.8 / rt).powf(0.38).clamp(0.45, 2.2);
        self.dry_g.start(mix.cos(), n);
        self.wet_g.start(mix.sin() * norm * (1.0 + 0.7 * p[BLOOM]), n);
        self.level.start(db_to_gain(p[LEVEL]), n);
        self.width.start(p[WIDTH], n);
        self.shim.start(p[SHIMMER] * 0.95, n);
        self.freeze.start(p[FREEZE], n);
        self.bloom.start(p[BLOOM], n);
        self.predelay.start(p[PREDELAY] * 0.001 * self.sr, n);
        self.er_level.start(0.5 - 0.35 * self.size_s, n);
    }

    /// Processes up to CHUNK samples. Every loop delay is longer than CHUNK, so each stage runs
    /// over the whole chunk at once (tank reads first, writes last), keeping the inner loops tight.
    fn chunk(&mut self, l: &mut [f32], r: &mut [f32], sinc: [f32; 2], a_duck_rel: f32) -> f32 {
        let len = l.len().min(r.len()).min(CHUNK);
        let back = |n: usize| (len - 1 - n) as f32;
        let mut fzv = [0.0f32; CHUNK];
        let mut duckv = [0.0f32; CHUNK];
        let mut sav = [0.0f32; CHUNK];

        for n in 0..len {
            self.dn = -self.dn;
            let x = 0.5 * (l[n] + r[n]);
            let fz = self.freeze.tick().clamp(0.0, 1.0);
            let bloom = self.bloom.tick();
            let ax = x.abs();
            self.env += if ax > self.env { self.a_env_att } else { self.a_env_rel } * (ax - self.env);
            let playing = self.env / (self.env + 0.02);
            self.duck += if playing > self.duck { self.a_duck_att } else { a_duck_rel } * (playing - self.duck);
            fzv[n] = fz;
            duckv[n] = 1.0 - bloom * 0.9 * self.duck * (1.0 - fz);
            sav[n] = self.shim.tick() * (1.0 - fz);
            self.in_hp += self.a_in_hp * (x - self.in_hp);
            let xh = x - self.in_hp + self.dn;
            self.in_lp += self.a_in_lp * (xh - self.in_lp);
            self.pre.push(self.in_lp);
        }

        let mut ch: Rows<DCH> = [[0.0; CHUNK]; DCH];
        if self.predelay.step == 0.0 {
            self.pre.read_block_const(self.predelay.cur, &mut ch[0][..len]);
        } else {
            for n in 0..len {
                ch[0][n] = self.pre.read_linear(self.predelay.tick() + back(n));
            }
        }
        for n in 0..len {
            let v = ch[0][n] * 0.35355339;
            for (c, row) in ch.iter_mut().enumerate() {
                row[n] = if c & 1 == 1 { -v } else { v };
            }
        }
        for s in 0..STAGES {
            let mut y: Rows<DCH> = [[0.0; CHUNK]; DCH];
            for c in 0..DCH {
                let line = &mut self.diff[s * DCH + c];
                line.write(&ch[c][..len]);
                let (mut d, st) = (self.diff_d[s][c], self.diff_step[s][c]);
                if st == 0.0 {
                    line.read_block_const(d, &mut y[c][..len]);
                } else {
                    for n in 0..len {
                        d += st;
                        y[c][n] = line.read_linear(d + back(n));
                    }
                    self.diff_d[s][c] = d;
                }
            }
            hadamard_rows(&mut y);
            for c in 0..DCH {
                let (src, f) = (self.diff_perm[s][c], self.diff_flip[s][c] * 0.35355339);
                for n in 0..CHUNK {
                    ch[c][n] = y[src][n] * f;
                }
            }
        }

        let mut o: Rows<N> = [[0.0; CHUNK]; N];
        for i in 0..N {
            let line = &self.lines[i];
            let (mut d, st, mut ap) = (self.d_cur[i], self.d_step[i], self.ap[i]);
            if st == 0.0 && d.fract() == 0.0 {
                line.read_block_ahead(d as usize - 1, &mut o[i][..len]);
                self.ap[i] = o[i][len - 1];
                continue;
            }
            for n in 0..len {
                d += st;
                let dd = d.max(MIN_DELAY);
                let i0f = (dd - 0.5).floor();
                let t = dd - i0f - 1.0;
                let a = -0.5 * t * (1.0 - 0.5 * t + 0.25 * t * t);
                let i0 = (i0f as usize).saturating_sub(n).max(1);
                let y = a * line.tap(i0 - 1) + line.tap(i0) - a * ap;
                ap = y;
                o[i][n] = y;
            }
            self.d_cur[i] = d;
            self.ap[i] = ap;
        }
        let mut energy = 0.0;
        for row in &o {
            for &y in &row[..len] {
                energy += y * y;
            }
        }
        let late_l = project(&o, &OUT_L);
        let late_r = project(&o, &OUT_R);

        let mut v: Rows<N> = [[0.0; CHUNK]; N];
        let guard = self.guard;
        let (a_lo, a_hi) = (self.a_lo, self.a_hi);
        let fz = fzv[len - 1];
        // Four lines per pass so the recursive shelving filters run as one 4-wide vector per sample.
        // Gains are piecewise constant per chunk (1.3 ms); freeze crossfades over ~120 ms so steps are inaudible.
        for b in (0..N).step_by(4) {
            let mut lo = [0.0f32; 4];
            let mut hi = [0.0f32; 4];
            let mut klm = [0.0f32; 4];
            let mut khm = [0.0f32; 4];
            let mut gg = [0.0f32; 4];
            for j in 0..4 {
                lo[j] = self.lo[b + j];
                hi[j] = self.hi[b + j];
                klm[j] = (self.kl[b + j] - 1.0) * (1.0 - fz);
                khm[j] = (self.kh[b + j] - 1.0) * (1.0 - fz);
                gg[j] = (self.g[b + j] + (1.0 - self.g[b + j]) * fz) * guard * 0.25;
            }
            let (o4, v4) = (&o[b..b + 4], &mut v[b..b + 4]);
            for n in 0..len {
                for j in 0..4 {
                    let x = o4[j][n];
                    lo[j] += a_lo * (x - lo[j]);
                    let x1 = x + klm[j] * lo[j];
                    hi[j] += a_hi * (x1 - hi[j]);
                    v4[j][n] = (x1 + khm[j] * (x1 - hi[j])) * gg[j];
                }
            }
            for j in 0..4 {
                self.lo[b + j] = lo[j];
                self.hi[b + j] = hi[j];
            }
        }
        hadamard_rows(&mut v);

        let mut ps = [[0.0f32; CHUNK]; 2];
        let shimmer_on = sav[..len].iter().any(|&a| a > 1e-5);
        for k in 0..2 {
            let s = project(&v, &SHIM_U[k]);
            let (mut hp, mut lp) = (self.shp[k], self.slp[k]);
            for &x in &s[..len] {
                hp += self.a_shp * (x - hp);
                lp += self.a_slp * (x - hp - lp);
                self.sbuf[k].push(lp);
            }
            self.shp[k] = hp;
            self.slp[k] = lp;
            if shimmer_on {
                let mut delta = [0.0f32; CHUNK];
                for n in 0..len {
                    let pk = shift(&self.sbuf[k], &mut self.sphase[k], sinc[k], self.swin, back(n));
                    ps[k][n] = pk;
                    delta[n] = sav[n] * (pk - s[n]);
                }
                for (row, &u) in v.iter_mut().zip(&SHIM_U[k]) {
                    for n in 0..CHUNK {
                        row[n] += delta[n] * u;
                    }
                }
            }
        }

        for i in 0..N {
            let (line, src, sg) = (&mut self.lines[i], &ch[i & (DCH - 1)], IN_SIGN[i]);
            let mut buf = [0.0f32; CHUNK];
            for n in 0..len {
                buf[n] = v[i][n] + src[n] * sg * (1.0 - fzv[n]);
            }
            line.write(&buf[..len]);
        }

        let er_l = project(&ch, &ER_L);
        let er_r = project(&ch, &ER_R);
        for n in 0..len {
            let erg = self.er_level.tick() * (1.0 - fzv[n]);
            let sd = sav[n] * SHIM_DIRECT;
            let mut wl = late_l[n] + er_l[n] * erg + sd * ps[0][n];
            let mut wr = late_r[n] + er_r[n] * erg + sd * ps[1][n];
            let w = self.width.tick();
            let m = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * w;
            wl = m + side;
            wr = m - side;
            self.out_lp[0] += self.a_out_lp * (wl - self.out_lp[0]);
            self.out_lp[1] += self.a_out_lp * (wr - self.out_lp[1]);
            let wl = self.dc[0].process(self.out_lp[0]);
            let wr = self.dc[1].process(self.out_lp[1]);
            let wg = self.wet_g.tick() * duckv[n];
            let dg = self.dry_g.tick();
            let lvl = self.level.tick();
            l[n] = soft_limit((l[n] * dg + wl * wg) * lvl);
            r[n] = soft_limit((r[n] * dg + wr * wg) * lvl);
        }
        energy
    }
}

impl Effect for Reverb {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        if n == 0 {
            return;
        }
        let mut p = [0.0f32; 12];
        for (i, spec) in PARAMS.iter().enumerate() {
            p[i] = spec.clamp(params.get(i).copied().unwrap_or(spec.default));
        }
        if self.fresh {
            self.fresh = false;
            self.snap(&p);
        }
        self.update_block(&p, n);

        let (ra, rb) = INTERVALS[(p[INTERVAL] as usize).min(INTERVALS.len() - 1)];
        let sinc = [(1.0 - ra) / self.swin, (1.0 - rb) / self.swin];
        let a_duck_rel = one_pole_coef(1.0 / (2.0 * PI * (0.12 + 0.6 * self.bloom_s)), self.sr);
        let mut energy = 0.0f32;
        let mut start = 0;
        while start < n {
            let len = (n - start).min(CHUNK);
            energy += self.chunk(&mut l[start..start + len], &mut r[start..start + len], sinc, a_duck_rel);
            start += len;
        }

        let mean = energy / n as f32;
        let target = if mean > 12.0 { (12.0 / mean).sqrt() } else { 1.0 };
        self.guard = if target < self.guard { target } else { self.guard + (target - self.guard) * 0.02 };
        if !self.guard.is_finite() || !mean.is_finite() {
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.pre.clear();
        self.diff.iter_mut().for_each(|d| d.clear());
        self.lines.iter_mut().for_each(|d| d.clear());
        self.sbuf.iter_mut().for_each(|d| d.clear());
        self.ap = [0.0; N];
        self.lo = [0.0; N];
        self.hi = [0.0; N];
        self.slp = [0.0; 2];
        self.shp = [0.0; 2];
        self.in_hp = 0.0;
        self.in_lp = 0.0;
        self.out_lp = [0.0; 2];
        self.dc = [DcBlocker::default(); 2];
        self.env = 0.0;
        self.duck = 0.0;
        self.guard = 1.0;
    }
}
