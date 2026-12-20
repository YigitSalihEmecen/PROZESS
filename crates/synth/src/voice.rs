use prozess_core::dsp::{fast_tanh, Biquad, BiquadType, OnePole};
use std::f32::consts::TAU;

/// Control-rate period: modulation, glide, envelopes for filters/FM and coefficients update every CR samples.
pub const CR: usize = 16;

pub const E_ORGAN: u8 = 1;
pub const E_TAPE: u8 = 2;
pub const E_FM: u8 = 3;

/// sin(2*pi*p) for any p, ~1e-5 accuracy. Branch-free quarter-wave fold + 9th order Taylor.
#[inline]
pub fn sin2pi(p: f32) -> f32 {
    let x = p - p.floor() - 0.5;
    let a = x.abs();
    let t = (0.5 - a).min(a).copysign(x) * TAU;
    let t2 = t * t;
    -t * (1.0 + t2 * (-1.0 / 6.0 + t2 * (1.0 / 120.0 + t2 * (-1.0 / 5040.0 + t2 * (1.0 / 362_880.0)))))
}

#[derive(Clone, Copy, Default)]
pub struct Rng(pub u32);
impl Rng {
    #[inline]
    pub fn next(&mut self) -> f32 {
        let mut x = self.0 | 1;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as i32) as f32 * (1.0 / 2_147_483_648.0)
    }
}

pub fn hash01(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA6B;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x >> 8) as f32 / 16_777_216.0
}

#[inline]
fn coef(ms: f32, rate: f32) -> f32 {
    (1.0 - (-1000.0 / (ms.max(0.02) * rate)).exp()).min(1.0)
}

/// Envelope rates for a given update rate (per-sample or control-rate).
#[derive(Clone, Copy, Default)]
pub struct Rates {
    a: f32,
    d: f32,
    r: f32,
    pub s: f32,
}

impl Rates {
    pub fn new(rate: f32, a_ms: f32, d_ms: f32, s: f32, r_ms: f32) -> Self {
        Self { a: coef(a_ms / 1.466, rate), d: coef(d_ms / 4.6, rate), r: coef(r_ms / 4.6, rate), s }
    }
}

/// Analog-style ADSR: RC attack toward 1.3, exponential decay/release. Retriggers from the current level (click-free).
#[derive(Clone, Copy, Default)]
pub struct Adsr {
    pub level: f32,
    stage: u8,
}

impl Adsr {
    pub fn on(&mut self) {
        self.stage = 1;
    }
    pub fn off(&mut self) {
        if self.stage != 0 {
            self.stage = 3;
        }
    }
    #[inline]
    pub fn active(&self) -> bool {
        self.stage != 0
    }
    #[inline]
    pub fn next(&mut self, r: &Rates) -> f32 {
        match self.stage {
            1 => {
                self.level += (1.3 - self.level) * r.a;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = 2;
                }
            }
            2 => {
                self.level += (r.s - self.level) * r.d;
                if self.level < 1e-5 && r.s < 1e-4 {
                    self.level = 0.0;
                    self.stage = 0;
                }
            }
            3 => {
                self.level += (-0.01 - self.level) * r.r;
                if self.level <= 0.0 {
                    self.level = 0.0;
                    self.stage = 0;
                }
            }
            _ => {}
        }
        self.level
    }
}

/// Division-free cubic saturator: unity slope at 0, smooth limit at +-1 (reached at +-1.5).
#[inline]
fn soft(x: f32) -> f32 {
    let c = x.clamp(-1.5, 1.5);
    c - (4.0 / 27.0) * c * c * c
}

/// 2^x via range reduction and a 6th-order polynomial (~1e-7 relative error); pitch math at control rate.
#[inline]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-120.0, 120.0);
    let n = x.round();
    let f = (x - n) * std::f32::consts::LN_2;
    let p = 1.0 + f * (1.0 + f * (0.5 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f * (1.0 / 720.0))))));
    p * f32::from_bits(((n as i32 + 127) as u32) << 23)
}

#[inline]
fn fexp(x: f32) -> f32 {
    exp2(x * std::f32::consts::LOG2_E)
}

#[inline]
fn hz(note: f32) -> f32 {
    440.0 * exp2((note - 69.0) * (1.0 / 12.0))
}

#[inline]
fn blep(f: f32) -> (f32, f32) {
    (0.5 * f * f, -0.5 * (1.0 - f) * (1.0 - f))
}

/// PolyBLEP saw/square/pulse with hard sync and a sub-octave square. Output is delayed one sample so both
/// halves of every BLEP residual (including sync resets) can be applied exactly.
#[derive(Clone, Copy, Default)]
pub struct Osc {
    mp: f32,
    sp: f32,
    z: f32,
    sub: f32,
    subz: f32,
}

impl Osc {
    pub fn reset(&mut self, phase: f32) {
        *self = Self { mp: phase, sp: phase, z: 0.0, sub: 1.0, subz: 0.0 };
    }

    #[inline]
    fn naive(p: f32, pw: f32, k: f32) -> f32 {
        let b = p + pw;
        let b = b - b.floor();
        (2.0 * p - 1.0) - k * (2.0 * b - 1.0)
    }

    /// Plain PolyBLEP saw (no pulse/sync/sub), for the tape sources.
    #[inline(always)]
    pub fn saw(&mut self, dt: f32) -> f32 {
        self.sp += dt;
        let (mut cp, mut cn) = (0.0, 0.0);
        if self.sp >= 1.0 {
            self.sp -= 1.0;
            let (a, b) = blep((self.sp / dt).min(1.0));
            cp = -2.0 * a;
            cn = -2.0 * b;
        }
        let y = self.z + cp;
        self.z = 2.0 * self.sp - 1.0 + cn;
        y
    }

    /// `k` blends a second, `pw`-shifted saw in (k=1, pw=0.5 is a square). Returns (main, sub).
    #[inline]
    pub fn tick(&mut self, mdt: f32, sdt: f32, pw: f32, k: f32, sync: bool) -> (f32, f32) {
        let (mut cp, mut cn, mut sp, mut sn) = (0.0, 0.0, 0.0, 0.0);
        let mut reset = false;
        self.mp += mdt;
        if self.mp >= 1.0 {
            self.mp -= 1.0;
            let f = (self.mp / mdt).min(1.0);
            let (a, b) = blep(f);
            let h = -2.0 * self.sub;
            self.sub = -self.sub;
            sp += h * a;
            sn += h * b;
            if sync {
                let at = self.sp + sdt * (1.0 - f);
                let at = at - at.floor();
                let new = f * sdt;
                let h = Self::naive(new, pw, k) - Self::naive(at, pw, k);
                cp += h * a;
                cn += h * b;
                self.sp = new;
                reset = true;
            }
        }
        if !reset {
            let old = self.sp;
            self.sp += sdt;
            if self.sp >= 1.0 {
                self.sp -= 1.0;
                let (a, b) = blep((self.sp / sdt).min(1.0));
                cp -= 2.0 * a;
                cn -= 2.0 * b;
            }
            if k != 0.0 {
                let ob = old + pw;
                let nb = ob + sdt;
                if nb.floor() > ob.floor() {
                    let (a, b) = blep(((nb - nb.floor()) / sdt).min(1.0));
                    cp += 2.0 * k * a;
                    cn += 2.0 * k * b;
                }
            }
        }
        let y = self.z + cp;
        self.z = Self::naive(self.sp, pw, k) + cn;
        let s = self.subz + sp;
        self.subz = self.sub + sn;
        (y, s)
    }
}

/// Zero-delay-feedback 4-pole ladder (TPT, pre-saturated feedback solve) and TPT state-variable filter.
#[derive(Clone, Copy, Default)]
pub struct Filt {
    s: [f32; 4],
}

impl Filt {
    #[inline]
    fn ladder(&mut self, x: f32, g: f32, k: f32, inv: f32) -> f32 {
        let s = &mut self.s;
        let h = 1.0 - g;
        let b = [s[0] * h, s[1] * h, s[2] * h, s[3] * h];
        let xin = x * 0.6 * (1.0 + 0.6 * k) * inv;
        let sig = (g.mul_add(g.mul_add(g.mul_add(b[0], b[1]), b[2]), b[3])) * k * inv;
        let y0 = soft(xin - sig).mul_add(g, b[0]);
        let y1 = y0.mul_add(g, b[1]);
        let y2 = y1.mul_add(g, b[2]);
        let y3 = y2.mul_add(g, b[3]);
        s[0] = 2.0f32.mul_add(y0, -s[0]);
        s[1] = 2.0f32.mul_add(y1, -s[1]);
        s[2] = 2.0f32.mul_add(y2, -s[2]);
        s[3] = 2.0f32.mul_add(y3, -s[3]);
        y3 * (1.0 / 0.6)
    }

    #[inline]
    fn svf(&mut self, x: f32, g: f32, k: f32, mode: u8) -> f32 {
        let s = &mut self.s;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - s[1];
        let v1 = a1 * s[0] + a2 * v3;
        let v2 = s[1] + a2 * s[0] + a3 * v3;
        s[0] = 2.0 * v1 - s[0];
        s[1] = 2.0 * v2 - s[1];
        match mode {
            1 => v2,
            2 => v1 * k,
            _ => x - k * v1 - v2,
        }
    }

    fn reset(&mut self) {
        self.s = [0.0; 4];
    }
}

/// Everything a voice needs from the synth for one control period.
#[derive(Clone, Copy, Default)]
pub struct Ctx {
    pub sr: f32,
    pub engine: u8,
    pub filter: u8,
    pub tsrc: u8,
    pub algo: u8,
    pub amp: Rates,
    pub fenv: Rates,
    pub menv: Rates,
    pub tenv: Rates,
    pub glide: f32,
    pub bend: f32,
    pub vib: f32,
    pub lfo: f32,
    pub shape: f32,
    pub sub: f32,
    pub noise: f32,
    pub sync: f32,
    pub detune: f32,
    pub drawbars: [f32; 9],
    pub perc_k: u8,
    pub perc_lvl: f32,
    pub perc_coef: f32,
    pub click: f32,
    pub age: f32,
    pub index: f32,
    pub cut_oct: f32,
    pub res: f32,
    pub env_amt: f32,
    pub expr_oct: f32,
    pub osc_k: f32,
    pub osc_pw: f32,
    pub sync_on: bool,
    pub sub_norm: f32,
    pub hiss: f32,
    pub sat: f32,
}

/// FM: two operator pairs (2->1, 4->3), feedback on op 2.
pub struct FmAlgo {
    pub ratios: [f32; 4],
    pub i1: f32,
    pub i2: f32,
    pub fb: f32,
    pub m_sus: f32,
    pub t_sus: f32,
    pub t_dec: f32,
    pub mix: [f32; 2],
    pub tine_amp: bool,
}

pub static FM_ALGOS: [FmAlgo; 5] = [
    // Electric piano: soft 1:1 body + 14:1 "tine" bark that fades fast.
    FmAlgo { ratios: [1.0, 1.0, 1.0, 14.0], i1: 1.5, i2: 2.4, fb: 0.0, m_sus: 0.12, t_sus: 0.0, t_dec: 0.18, mix: [1.0, 0.45], tine_amp: true },
    // Bells: inharmonic 1:3.5 and a slightly detuned 2:1.41 pair.
    FmAlgo { ratios: [1.0, 3.5, 2.006, 1.41], i1: 2.6, i2: 1.8, fb: 0.0, m_sus: 0.0, t_sus: 0.0, t_dec: 0.6, mix: [0.6, 0.45], tine_amp: false },
    // Glass: fundamental plus a 2.76 partial, both lightly modulated; bright attack.
    FmAlgo { ratios: [1.0, 2.0, 2.76, 5.4], i1: 1.0, i2: 1.4, fb: 0.0, m_sus: 0.15, t_sus: 0.0, t_dec: 0.3, mix: [0.7, 0.4], tine_amp: true },
    // Bass: 1:1 with feedback for growl, plus a pure sine sub.
    FmAlgo { ratios: [1.0, 1.0, 0.5, 1.0], i1: 3.0, i2: 0.0, fb: 0.7, m_sus: 0.25, t_sus: 0.0, t_dec: 1.0, mix: [0.8, 0.45], tine_amp: false },
    // Brass: index swells with the attack, two slightly detuned stacks.
    FmAlgo { ratios: [1.0, 1.0, 1.004, 1.0], i1: 2.2, i2: 1.8, fb: 0.3, m_sus: 0.7, t_sus: 0.6, t_dec: 1.0, mix: [0.6, 0.6], tine_amp: false },
];

/// Drawbar harmonic numbers relative to the 16' sub: 16', 5 1/3', 8', 4', 2 2/3', 2', 1 3/5', 1 1/3', 1'.
const HARM: [u32; 9] = [1, 3, 2, 4, 6, 8, 10, 12, 16];

fn fold_harm(k: u32, fsub: f32, sr: f32) -> u8 {
    let mut k = k;
    // Tonewheel generators stop near 5.9 kHz; higher footages fold back an octave.
    while k as f32 * fsub > 5900.0 && k.is_multiple_of(2) {
        k /= 2;
    }
    if k as f32 * fsub > 0.45 * sr {
        0
    } else {
        k as u8
    }
}

#[derive(Clone, Copy, Default)]
pub struct Voice {
    pub note: u8,
    pub held: bool,
    pub age: u32,
    pub pan_l: f32,
    pub pan_r: f32,
    vel: f32,
    pub pitch: f32,
    target: f32,
    vib_fade: f32,
    pub amp: Adsr,
    fenv: Adsr,
    menv: Adsr,
    tenv: Adsr,
    osc: [Osc; 3],
    pub rng: Rng,
    inc: [f32; 3],
    dinc: [f32; 3],
    ratio: f32,
    dratio: f32,
    side: f32,
    side_norm: f32,
    filt: Filt,
    fg: f32,
    dfg: f32,
    finv: f32,
    dfinv: f32,
    fk: f32,
    // organ
    oph: f32,
    ogate: [f32; 9],
    odelay: [u16; 9],
    orate: f32,
    gating: bool,
    hidx: [u8; 9],
    perc_idx: u8,
    bars: [u8; 9],
    nbars: u8,
    kmax: u8,
    coef: [f32; 18],
    perc: f32,
    click: f32,
    click_z: f32,
    // tape
    t: u32,
    tg: f32,
    dtg: f32,
    bq: [Biquad; 3],
    tlp: [OnePole; 2],
    pers: [f32; 4],
    wph: f32,
    fph: [f32; 2],
    vph: [f32; 3],
    drop: f32,
    breath: f32,
    bq_key: f32,
    tfloor: f32,
    bq_pitch: f32,
    pub finished: bool,
    // fm
    ph: [f32; 4],
    fb: [f32; 2],
    i1: f32,
    di1: f32,
    i2: f32,
    di2: f32,
    tamp: f32,
    dtamp: f32,
    algo: u8,
}

impl Voice {
    #[inline]
    pub fn active(&self) -> bool {
        self.amp.active() && !self.finished
    }

    pub fn start(&mut self, note: u8, vel: f32, from: Option<f32>, perc: bool, age: u32) {
        let fresh = !self.active();
        self.note = note;
        self.held = true;
        self.age = age;
        self.vel = vel.clamp(0.0, 1.0);
        self.target = note as f32;
        self.pitch = from.unwrap_or(self.target);
        self.vib_fade = 0.0;
        self.finished = false;
        if fresh {
            let r = self.rng.next() * 0.5 + 0.5;
            self.osc[0].reset(0.0);
            self.osc[1].reset(r);
            self.osc[2].reset(1.0 - r * 0.7);
            self.filt.reset();
            self.oph = 0.0;
            self.ph = [0.0; 4];
            self.fb = [0.0; 2];
            self.ogate = [0.0; 9];
            self.inc = [0.0; 3];
            self.fg = -1.0;
            self.tg = 0.0;
        }
        self.gating = true;
        self.amp.on();
        self.fenv.on();
        self.menv.on();
        self.tenv.on();
        if perc {
            self.perc = 1.0;
        }
        self.click = 1.0;
        self.start_tape(fresh);
    }

    fn start_tape(&mut self, fresh: bool) {
        self.t = 0;
        self.tfloor = if fresh { 0.0 } else { self.tg };
        let n = self.note as u32;
        self.pers = [
            0.84 + 0.32 * hash01(n * 4 + 1),
            hash01(n * 4 + 2) * 2.0 - 1.0,
            0.35 + 0.55 * hash01(n * 4 + 3),
            0.9 + 0.2 * hash01(n * 4 + 4),
        ];
        if fresh {
            self.wph = hash01(n + 77);
            self.fph = [self.rng.next(), self.rng.next()];
            self.vph = [self.rng.next(), self.rng.next(), self.rng.next()];
            self.tlp = [OnePole::default(); 2];
            for b in &mut self.bq {
                b.reset();
            }
        }
        self.bq_key = -1.0;
    }

    pub fn legato(&mut self, note: u8) {
        self.note = note;
        self.target = note as f32;
        self.held = true;
    }

    pub fn release(&mut self) {
        self.held = false;
        self.amp.off();
        self.fenv.off();
        self.menv.off();
        self.tenv.off();
    }


    /// Re-initialise per-engine state after the synth switched engine/source behind its mute gate.
    pub fn reengine(&mut self) {
        self.filt.reset();
        self.ogate = [1.0; 9];
        self.gating = false;
        self.fg = -1.0;
        self.start_tape(true);
        self.tg = 0.0;
    }

    pub fn control(&mut self, c: &Ctx) {
        let sr = c.sr;
        let inv = 1.0 / CR as f32;
        self.pitch += (self.target - self.pitch) * c.glide;
        self.vib_fade = (self.vib_fade + CR as f32 / (0.35 * sr)).min(1.0);
        let fenv = self.fenv.next(&c.fenv);
        let base = self.pitch + c.bend + c.vib * c.lfo * self.vib_fade;
        let nyq = 0.45 * sr;
        let mut cut_oct = c.cut_oct + (self.pitch - 60.0) / 24.0 + c.expr_oct;

        match c.engine {
            E_ORGAN => {
                let fsub = hz(base - 12.0);
                let target = fsub / sr;
                if self.inc[0] <= 0.0 {
                    self.inc[0] = target;
                }
                self.dinc[0] = (target - self.inc[0]) * inv;
                for i in 0..9 {
                    self.hidx[i] = if i == 0 && fsub < 32.0 { 2 } else { fold_harm(HARM[i], fsub, sr) };
                }
                self.perc_idx = fold_harm(c.perc_k as u32, fsub, sr);
                self.nbars = 0;
                self.kmax = if c.perc_lvl > 0.0 { self.perc_idx.max(2) } else { 2 };
                for i in 0..9 {
                    if c.drawbars[i] > 1e-5 {
                        self.bars[self.nbars as usize] = i as u8;
                        self.nbars += 1;
                        self.kmax = self.kmax.max(self.hidx[i]);
                    }
                }
                self.organ_coefs(c);
                let ramp_ms = 6.0 - 5.95 * c.click;
                self.orate = 1.0 / (ramp_ms * 0.001 * sr);
                if self.gating && self.ogate.iter().all(|g| *g == 0.0) && self.odelay.iter().all(|d| *d == 0) {
                    let jitter = c.click * 0.003 * sr;
                    for d in &mut self.odelay {
                        *d = ((self.rng.next() * 0.5 + 0.5) * jitter) as u16;
                    }
                }
            }
            E_TAPE => self.tape_control(c, base),
            E_FM => {
                let f = hz(base);
                let target = (f / sr).min(0.45);
                if self.inc[0] <= 0.0 {
                    self.inc[0] = target;
                }
                self.dinc[0] = (target - self.inc[0]) * inv;
                self.algo = c.algo % FM_ALGOS.len() as u8;
                let a = &FM_ALGOS[self.algo as usize];
                let m = self.menv.next(&c.menv);
                let t = self.tenv.next(&c.tenv);
                let vel = 0.35 + 0.65 * self.vel;
                let cap = |rc: f32, rm: f32| ((nyq - f * rc) / (f * rm) - 1.0).max(0.0);
                let i1 = (a.i1 * c.index * 2.0 * vel * m).min(cap(a.ratios[0], a.ratios[1]));
                let i2 = (a.i2 * c.index * 2.0 * vel * if a.tine_amp { t } else { m }).min(cap(a.ratios[2], a.ratios[3]));
                self.di1 = (i1 - self.i1) * inv;
                self.di2 = (i2 - self.i2) * inv;
                let ta = if a.tine_amp { 0.25 + 0.75 * t } else { 1.0 };
                self.dtamp = (ta - self.tamp) * inv;
            }
            _ => {
                let spread = 0.3 * c.detune * c.detune.sqrt();
                let dets = [0.0, -spread, spread * 1.07];
                for i in 0..3 {
                    let target = (hz(base + dets[i]) / sr).min(0.45);
                    if self.inc[i] <= 0.0 {
                        self.inc[i] = target;
                    }
                    self.dinc[i] = (target - self.inc[i]) * inv;
                }
                self.side = (c.detune * 5.0).min(1.0);
                self.side_norm = 1.0 / (1.0 + 0.9 * self.side);
                let ratio = 1.0 + 4.0 * c.sync * (0.6 + 0.4 * fenv);
                if self.ratio <= 0.0 {
                    self.ratio = ratio;
                }
                self.dratio = (ratio - self.ratio) * inv;
            }
        }

        cut_oct += c.env_amt * fenv * 5.0 * (0.5 + 0.5 * self.vel);
        let fc = exp2(cut_oct).clamp(20.0, nyq);
        let w = 0.5 * fc / sr;
        let g = sin2pi(w) / sin2pi(w + 0.25);
        let (g, k) = if c.filter == 0 { (g / (1.0 + g), 4.1 * c.res) } else { (g, 2.0 - 1.96 * c.res) };
        if self.fg < 0.0 {
            self.fg = g;
            self.finv = 1.0 / (1.0 + k * g * g * g * g);
        }
        self.dfg = (g - self.fg) * inv;
        self.dfinv = (1.0 / (1.0 + k * g * g * g * g) - self.finv) * inv;
        self.fk = k;
    }

    fn tape_control(&mut self, c: &Ctx, base: f32) {
        let sr = c.sr;
        let inv = 1.0 / CR as f32;
        let age = c.age;
        let tt = self.t as f32 / sr;
        self.t = self.t.saturating_add(CR as u32);
        let dt = CR as f32 / sr;

        self.wph += self.pers[2] * dt;
        self.fph[0] += 6.3 * dt;
        self.fph[1] += 9.7 * dt;
        let wow = sin2pi(self.wph) * age * 0.11;
        let flutter = (sin2pi(self.fph[0]) * 0.6 + sin2pi(self.fph[1]) * 0.4 + self.rng.next() * 0.3) * age * 0.035;
        let pinch = -(0.04 + 0.22 * age) * fexp(-tt / 0.07);
        let tune = self.pers[1] * (0.02 + 0.06 * age);
        let p = base + wow + flutter + pinch + tune;

        let (rates, depth, att, srcs): ([f32; 3], f32, f32, usize) = match c.tsrc {
            1 => ([4.9, 4.9, 4.9], 0.05, 0.045, 1),
            2 => ([0.31, 0.37, 0.43], 0.09, 0.16, 3),
            3 => ([5.3, 5.3, 5.3], 0.14, 0.08, 2),
            _ => ([5.1, 5.7, 6.3], 0.07, 0.09, 3),
        };
        let vib_on = if c.tsrc == 2 { 1.0 } else { ((tt - 0.25) / 0.5).clamp(0.0, 1.0) };
        let dets = [0.0, -0.09, 0.1];
        for i in 0..3 {
            self.vph[i] += rates[i] * dt;
            let pi = p + if i < srcs { dets[i] * (c.tsrc != 1) as u8 as f32 } else { 0.0 } + sin2pi(self.vph[i]) * depth * vib_on;
            let target = (hz(pi) / sr).min(0.45);
            if self.inc[i] <= 0.0 {
                self.inc[i] = target;
            }
            self.dinc[i] = (target - self.inc[i]) * inv;
        }

        self.drop += (self.rng.next() - self.drop) * 0.01;
        let dropout = (self.drop * 6.0).clamp(0.0, 1.0) * age * age * 0.5;
        let a = 1.0 - fexp(-tt / att);
        let env = a * a * fexp(-tt / 14.0);
        let runout = (1.0 - (tt - 8.0) / 0.25).clamp(0.0, 1.0);
        if runout <= 0.0 {
            self.finished = true;
        }
        let g = (env * (1.0 - dropout) * self.pers[0]).max(self.tfloor * fexp(-tt / 0.03)) * runout;
        self.dtg = (g - self.tg) * inv;
        self.breath = (0.03 + 0.25 * c.shape) * (1.0 + 4.0 * fexp(-tt / 0.035));

        let key = c.tsrc as f32 * 10.0 + c.shape + age * 0.01;
        let f0 = hz(self.pitch);
        if (key - self.bq_key).abs() > 0.002 || (c.tsrc == 1 && (self.pitch - self.bq_pitch).abs() > 0.3) {
            self.bq_key = key;
            self.bq_pitch = self.pitch;
            let sh = c.shape;
            let bright = self.pers[3] * (1.0 - 0.35 * age);
            let lp = match c.tsrc {
                1 => {
                    self.bq[0] = Biquad::new(BiquadType::BandPass, sr, f0, 4.0);
                    self.bq[1] = Biquad::new(BiquadType::Peak(3.0), sr, 1500.0, 0.8);
                    3000.0 + 5000.0 * sh
                }
                2 => {
                    let lerp3 = |a: f32, b: f32, cc: f32| if sh < 0.5 { a + (b - a) * sh * 2.0 } else { b + (cc - b) * (sh - 0.5) * 2.0 };
                    self.bq[0] = Biquad::new(BiquadType::BandPass, sr, lerp3(320.0, 730.0, 530.0), 5.0);
                    self.bq[1] = Biquad::new(BiquadType::BandPass, sr, lerp3(870.0, 1090.0, 1840.0), 7.0);
                    self.bq[2] = Biquad::new(BiquadType::BandPass, sr, lerp3(2240.0, 2440.0, 2480.0), 9.0);
                    5000.0 + 3000.0 * sh
                }
                3 => {
                    self.bq[0] = Biquad::new(BiquadType::Peak(7.0), sr, 220.0, 1.4);
                    self.bq[1] = Biquad::new(BiquadType::Peak(4.0), sr, 650.0, 1.5);
                    self.bq[2] = Biquad::new(BiquadType::Peak(-3.0), sr, 1600.0, 1.0);
                    1500.0 + 3500.0 * sh
                }
                _ => {
                    self.bq[0] = Biquad::new(BiquadType::Peak(4.0), sr, 350.0, 1.2);
                    self.bq[1] = Biquad::new(BiquadType::Peak(2.5), sr, 1400.0, 1.5);
                    self.bq[2] = Biquad::new(BiquadType::Peak(4.0), sr, 3200.0, 2.0);
                    2500.0 + 6500.0 * sh
                }
            };
            self.tlp[0].set(sr, lp * bright);
            self.tlp[1].set(sr, lp * bright * 1.3);
        }
    }

    /// One output sample: engine, filter, amp envelope. The synth calls voices interleaved per sample so
    /// their serial dependency chains (ladder feedback, FM feedback, biquads) overlap in the CPU.
    #[inline]
    pub fn tick(&mut self, c: &Ctx) -> f32 {
        let x = match c.engine {
            E_ORGAN => self.organ(c),
            E_TAPE => self.tape(c),
            E_FM => self.fm(),
            _ => self.analog(c),
        };
        let y = if c.filter == 0 { self.filt.ladder(x, self.fg, self.fk, self.finv) } else { self.filt.svf(x, self.fg, self.fk, c.filter) };
        self.fg += self.dfg;
        self.finv += self.dfinv;
        y * self.amp.next(&c.amp) * (0.3 + 0.7 * self.vel)
    }

    pub fn end_chunk(&mut self) {
        if !self.amp.active() {
            self.filt.reset();
        }
    }

    #[inline(always)]
    fn analog(&mut self, c: &Ctx) -> f32 {
        let (k, pw, sync) = (c.osc_k, c.osc_pw, c.sync_on);
        let (y0, sub) = self.osc[0].tick(self.inc[0], self.inc[0] * self.ratio, pw, k, sync);
        let mut s = y0;
        if self.side > 0.0 {
            let (y1, _) = self.osc[1].tick(self.inc[1], self.inc[1] * self.ratio, pw, k, sync);
            let (y2, _) = self.osc[2].tick(self.inc[2], self.inc[2] * self.ratio, pw, k, sync);
            s += self.side * (y1 + y2);
        }
        for i in 0..3 {
            self.inc[i] += self.dinc[i];
        }
        self.ratio += self.dratio;
        (s * self.side_norm + sub * c.sub + self.rng.next() * c.noise) * c.sub_norm
    }

    fn organ_coefs(&mut self, c: &Ctx) {
        self.coef = [0.0; 18];
        for &i in &self.bars[..(self.nbars as usize).min(9)] {
            let i = i as usize % 9;
            self.coef[self.hidx[i] as usize % 18] += c.drawbars[i] * self.ogate[i];
        }
        self.coef[0] = 0.0;
    }

    /// Additive tonewheel sum via Clenshaw's recurrence: one fused multiply-add per harmonic, no tables.
    #[inline(always)]
    fn organ(&mut self, c: &Ctx) -> f32 {
        self.oph += self.inc[0];
        self.oph -= self.oph.floor();
        self.inc[0] += self.dinc[0];
        if self.gating {
            let mut done = true;
            for i in 0..9 {
                if self.odelay[i] > 0 {
                    self.odelay[i] -= 1;
                    done = false;
                } else if self.ogate[i] < 1.0 {
                    self.ogate[i] = (self.ogate[i] + self.orate).min(1.0);
                    done = false;
                }
            }
            self.gating = !done;
            self.organ_coefs(c);
        }
        let s1 = sin2pi(self.oph);
        let c2 = 2.0 * sin2pi(self.oph + 0.25);
        let pk = self.perc_idx as usize;
        let pv = self.perc * c.perc_lvl;
        self.perc *= c.perc_coef;
        let (mut b1, mut b2) = (0.0f32, 0.0f32);
        for k in (1..(self.kmax as usize + 1).min(18)).rev() {
            let a = self.coef[k] + if k == pk { pv } else { 0.0 };
            let b = c2.mul_add(b1, a - b2);
            b2 = b1;
            b1 = b;
        }
        let mut s = b1 * s1;
        if self.click > 1e-4 {
            let nz = self.rng.next();
            self.click_z += 0.2 * (nz - self.click_z);
            s += (nz - self.click_z) * self.click * c.click * 0.25;
            self.click *= 0.9985 - 0.0035 * (1.0 - c.click);
        }
        s
    }

    #[inline(always)]
    fn tape(&mut self, c: &Ctx) -> f32 {
        let src = c.tsrc;
        let mut s = match src {
            1 => {
                self.oph += self.inc[0];
                self.oph -= self.oph.floor();
                let p = self.oph;
                let nz = self.rng.next();
                (sin2pi(p) + 0.12 * sin2pi(2.0 * p) + 0.04 * sin2pi(3.0 * p)) * 0.6 + self.bq[0].process(nz) * self.breath * 2.0
            }
            3 => {
                let a = self.osc[0].saw(self.inc[0]);
                let b = self.osc[1].saw(self.inc[1]);
                (a + b) * 0.5
            }
            _ => {
                let a = self.osc[0].saw(self.inc[0]);
                let b = self.osc[1].saw(self.inc[1]);
                let d = self.osc[2].saw(self.inc[2]);
                let nz = if src == 2 { self.rng.next() * 0.08 } else { 0.0 };
                (a + b + d) * 0.4 + nz
            }
        };
        for i in 0..3 {
            self.inc[i] += self.dinc[i];
        }
        s = self.tlp[0].lp(s);
        s = self.tlp[1].lp(s);
        s = match src {
            1 => self.bq[1].process(s),
            2 => (self.bq[0].process(s) + 0.7 * self.bq[1].process(s) + 0.35 * self.bq[2].process(s)) * 4.2,
            _ => {
                let a = self.bq[0].process(s);
                let b = self.bq[1].process(a);
                self.bq[2].process(b)
            }
        };
        s += self.rng.next() * c.hiss;
        let y = fast_tanh(s * c.sat) * (1.0 / c.sat) * self.tg;
        self.tg += self.dtg;
        y
    }

    #[inline(always)]
    fn fm(&mut self) -> f32 {
        let a = &FM_ALGOS[self.algo as usize % FM_ALGOS.len()];
        let r = a.ratios;
        let inv_tau = 1.0 / TAU;
        let inc = self.inc[0];
        for i in 0..4 {
            self.ph[i] += inc * r[i];
            self.ph[i] -= self.ph[i].floor();
        }
        let m2 = if a.fb == 0.0 {
            sin2pi(self.ph[1])
        } else {
            let m = sin2pi(self.ph[1] + a.fb * inv_tau * (self.fb[0] + self.fb[1]));
            self.fb[1] = self.fb[0];
            self.fb[0] = m;
            m
        };
        let o1 = sin2pi(self.ph[0] + self.i1 * m2 * inv_tau);
        let m4 = sin2pi(self.ph[3]);
        let o3 = sin2pi(self.ph[2] + self.i2 * m4 * inv_tau);
        self.inc[0] += self.dinc[0];
        self.i1 += self.di1;
        self.i2 += self.di2;
        let y = a.mix[0] * o1 + a.mix[1] * o3 * self.tamp;
        self.tamp += self.dtamp;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin2pi_and_exp2_are_accurate() {
        for i in -2000..2000 {
            let p = i as f32 * 0.00137;
            assert!((sin2pi(p) - (TAU * p).sin()).abs() < 2e-5, "sin at {p}");
            let x = i as f32 * 0.01;
            assert!((exp2(x) / x.exp2() - 1.0).abs() < 1e-6, "exp2 at {x}");
        }
    }
}
