//! Triode gain stages (Koren 12AX7 solved on the load line at init) and a push-pull power stage.

use prozess_core::dsp::OnePole;
use std::f32::consts::PI;

const MU: f64 = 100.0;
const EX: f64 = 1.4;
const KG1: f64 = 1060.0;
const KP: f64 = 600.0;
const KVB: f64 = 300.0;
const RP: f64 = 62_500.0;

fn koren(vp: f64, vgk: f64) -> f64 {
    if vp <= 0.0 {
        return 0.0;
    }
    let z = KP * (1.0 / MU + vgk / (KVB + vp * vp).sqrt());
    let soft = if z > 30.0 { z } else { z.exp().ln_1p() };
    let e1 = vp / KP * soft;
    if e1 > 0.0 {
        2.0 * e1.powf(EX) / KG1
    } else {
        0.0
    }
}

/// Plate current for grid voltage `vg`. `vk` fixed = bypassed cathode, None = cathode follows Ip*Rk.
fn solve_ip(bplus: f64, ra: f64, rk: f64, vg: f64, vk: Option<f64>) -> f64 {
    let (mut lo, mut hi) = (0.0, bplus / ra);
    for _ in 0..36 {
        let ip = 0.5 * (lo + hi);
        let (vp, vgk) = match vk {
            Some(vk) => (bplus - ip * ra - vk, vg - vk),
            None => (bplus - ip * (ra + rk), vg - ip * rk),
        };
        if ip - koren(vp, vgk) > 0.0 {
            hi = ip;
        } else {
            lo = ip;
        }
    }
    0.5 * (lo + hi)
}

#[derive(Clone, Copy)]
pub enum Bypass {
    Full,
    None,
    /// Cathode cap corner in Hz: full gain above, degenerated gain below.
    Partial(f32),
}

#[derive(Clone, Copy)]
pub struct StageCfg {
    pub bplus: f32,
    pub ra: f32,
    pub rk: f32,
    pub bypass: Bypass,
    /// Input coupling cap / grid leak corner; also the bias-shift recovery rate.
    pub cc_hz: f32,
    /// Grid-leak to source impedance ratio: how fast grid conduction charges the coupling cap.
    pub bloom: f32,
    /// Miller-capacitance input lowpass.
    pub miller_hz: f32,
}

pub const fn stage(rk: f32, bypass: Bypass, cc_hz: f32, bloom: f32, miller_hz: f32) -> StageCfg {
    StageCfg { bplus: 300.0, ra: 100_000.0, rk, bypass, cc_hz, bloom, miller_hz }
}

const LUT_N: usize = 2048;
const LUT_LO: f32 = -32.0;
const LUT_HI: f32 = 16.0;

/// One common-cathode triode with coupling cap, grid conduction and bias shift.
pub struct Stage {
    lut: Vec<f32>,
    inv_step: f32,
    von: f32,
    a_leak: f32,
    a_charge: f32,
    vc: f32,
    dvc: f32,
    a_mil: f32,
    mz: f32,
    lf_cut: f32,
    a_k: f32,
    kz: f32,
}

#[inline]
/// Smooth ReLU with a quadratic knee of half-width `k` (C1, no sqrt).
fn srelu(v: f32, k: f32) -> f32 {
    let t = v.max(-k).min(k) + k;
    (t * t).mul_add(0.25 / k, (v - k).max(0.0))
}

impl Stage {
    pub fn new(cfg: StageCfg, fs: f32) -> Self {
        let (b, ra, rk) = (cfg.bplus as f64, cfg.ra as f64, cfg.rk as f64);
        let ip0 = solve_ip(b, ra, rk, 0.0, None);
        let vk0 = ip0 * rk;
        let vp0 = b - ip0 * (ra + rk);
        let fixed = !matches!(cfg.bypass, Bypass::None);
        let step = (LUT_HI - LUT_LO) as f64 / (LUT_N - 1) as f64;
        let mut von = LUT_HI;
        let lut: Vec<f32> = (0..LUT_N)
            .map(|i| {
                let vg = LUT_LO as f64 + i as f64 * step;
                let (vp, vk) = if fixed {
                    let ip = solve_ip(b, ra, rk, vg, Some(vk0));
                    (b - ip * ra - vk0, vk0)
                } else {
                    let ip = solve_ip(b, ra, rk, vg, None);
                    (b - ip * (ra + rk), ip * rk)
                };
                if vg >= vk && (vg as f32) < von {
                    von = vg as f32;
                }
                (vp - vp0) as f32
            })
            .collect();
        let lf_cut = match cfg.bypass {
            Bypass::Partial(_) => (1.0 - (RP + ra) / (RP + ra + (MU + 1.0) * rk)) as f32,
            _ => 0.0,
        };
        let fk = match cfg.bypass {
            Bypass::Partial(f) => f,
            _ => 10.0,
        };
        let a = |f: f32| 1.0 - (-2.0 * PI * f / fs).exp();
        let a_leak = a(cfg.cc_hz);
        Self {
            lut,
            inv_step: 1.0 / step as f32,
            von,
            a_leak,
            a_charge: (a_leak * cfg.bloom).min(0.5),
            vc: 0.0,
            dvc: 0.0,
            a_mil: a(cfg.miller_hz.min(fs * 0.45)),
            mz: 0.0,
            lf_cut,
            a_k: a(fk),
            kz: 0.0,
        }
    }

    #[inline]
    fn eval(&self, v: f32) -> f32 {
        let p = ((v - LUT_LO) * self.inv_step).max(0.0).min((LUT_N - 2) as f32);
        let i = p as usize;
        let f = p - i as f32;
        let a = self.lut.get(i).copied().unwrap_or(0.0);
        let b = self.lut.get(i + 1).copied().unwrap_or(0.0);
        (b - a).mul_add(f, a)
    }

    /// Coupling-cap charge in volts: how far grid conduction has pushed this stage colder.
    pub fn bias_shift(&self) -> f32 {
        self.vc
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.tick_biased(x, 0.0)
    }

    /// `bias` shifts the grid after the coupling cap (negative = colder).
    #[inline]
    pub fn tick_biased(&mut self, x: f32, bias: f32) -> f32 {
        self.mz = (x - self.mz).mul_add(self.a_mil, self.mz);
        let raw = self.mz - self.vc + bias;
        let s = srelu(raw - self.von, 0.2);
        let vg = (-0.97f32).mul_add(s, raw);
        // One-tick-late cap update: negligible at these rates, halves the loop-carried latency.
        self.vc += self.dvc;
        self.dvc = self.a_leak.mul_add(vg, self.a_charge * s);
        self.kz = (vg - self.kz).mul_add(self.a_k, self.kz);
        self.eval((-self.lf_cut).mul_add(self.kz, vg))
    }

    pub fn reset(&mut self) {
        self.vc = 0.0;
        self.dvc = 0.0;
        self.mz = 0.0;
        self.kz = 0.0;
    }
}

/// Topology-preserving state-variable filter.
#[derive(Clone, Copy, Default)]
pub struct Svf {
    pub k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
}

impl Svf {
    pub fn new(fs: f32, f: f32, q: f32) -> Self {
        let g = (PI * f.min(fs * 0.45) / fs).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self { k, a1, a2: g * a1, a3: g * g * a1, ic1: 0.0, ic2: 0.0 }
    }
    /// (lowpass, bandpass, highpass)
    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = self.a1.mul_add(self.ic1, self.a2 * v3);
        let v2 = self.a3.mul_add(v3, self.a2.mul_add(self.ic1, self.ic2));
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1, x - self.k * v1 - v2)
    }
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }
}

#[derive(Clone, Copy)]
pub struct PowerCfg {
    /// Idle bias in grid-bias units: low = cold class AB (crossover grit), high = hot / class A.
    pub c0: f32,
    /// Global negative feedback ratio.
    pub beta: f32,
    /// Rectifier/supply sag depth at sag knob 0.5.
    pub sag: f32,
    pub res_hz: f32,
    /// Speaker resonance impedance peak (linear, added to 1).
    pub res_gain: f32,
    /// Voice-coil inductance treble rise at zero feedback.
    pub ind_gain: f32,
    /// Phase inverter clip sharpness.
    pub pi_clip: f32,
    pub bloom: f32,
    /// Output tube pair mismatch: even harmonics.
    pub mismatch: f32,
}

const FB_LP_HZ: f32 = 3000.0;
/// Typical preamp peak in power-amp input units.
const REF_IN: f32 = 0.5;
const PRES_HZ: f32 = 2500.0;
const RES_LP_HZ: f32 = 160.0;

pub struct PowerAmp {
    cfg: PowerCfg,
    vca: f32,
    vcb: f32,
    a_leak: f32,
    a_charge: f32,
    vb: f32,
    sag_att: f32,
    sag_rel: f32,
    idle: f32,
    slope: f32,
    res: Svf,
    fb_lp: OnePole,
    pres_lp: OnePole,
    res_lp: OnePole,
    comp_lp: OnePole,
    ind_lp: OnePole,
    ot_hp: OnePole,
    ot_lp: OnePole,
    prev: f32,
    prev2: f32,
    inv_hr: f32,
    pi_inv: f32,
    drive: f32,
    presence: f32,
    k_fb: f32,
    k_pl: f32,
    k_rl: f32,
    res_k: f32,
    dvca: f32,
    dvcb: f32,
    sag_amt: f32,
    comp_hi: f32,
    ind: f32,
    pres_shelf: f32,
    norm: f32,
}

#[inline]
fn tube_i(v: f32) -> f32 {
    let s = srelu(v, 0.15);
    s * s
}

impl PowerAmp {
    pub fn new(cfg: PowerCfg, fs: f32) -> Self {
        let a = |f: f32| 1.0 - (-2.0 * PI * f / fs).exp();
        let a_leak = a(12.0);
        let eps = 1e-3;
        let d = |u: f32| tube_i(u + cfg.c0) * (1.0 + cfg.mismatch) - tube_i(-u + cfg.c0);
        let res = Svf::new(fs, cfg.res_hz, 2.2);
        Self {
            res_k: cfg.res_gain * res.k,
            cfg,
            vca: 0.0,
            vcb: 0.0,
            a_leak,
            a_charge: (a_leak * cfg.bloom).min(0.5),
            vb: 1.0,
            sag_att: a(25.0),
            sag_rel: a(4.0),
            idle: tube_i(cfg.c0) * (2.0 + cfg.mismatch),
            slope: (d(eps) - d(-eps)) / (2.0 * eps),
            res,
            fb_lp: OnePole::new(fs, FB_LP_HZ),
            pres_lp: OnePole::new(fs, PRES_HZ),
            res_lp: OnePole::new(fs, RES_LP_HZ),
            comp_lp: OnePole::new(fs, FB_LP_HZ),
            ind_lp: OnePole::new(fs, 1800.0),
            ot_hp: OnePole::new(fs, 45.0),
            ot_lp: OnePole::new(fs, 17_000.0),
            prev: 0.0,
            prev2: 0.0,
            inv_hr: 1.0,
            pi_inv: 1.0 / cfg.pi_clip,
            drive: 1.0,
            presence: 0.0,
            k_fb: cfg.beta,
            k_pl: 0.0,
            k_rl: 0.0,
            dvca: 0.0,
            dvcb: 0.0,
            sag_amt: 0.0,
            comp_hi: 1.0,
            ind: 0.0,
            pres_shelf: 0.0,
            norm: 1.0,
        }
    }

    /// Per-chunk control update. `presence`/`resonance` in 0..1, `sag` knob 0..1.
    pub fn set(&mut self, drive: f32, presence: f32, resonance: f32, sag: f32, makeup: f32) {
        self.drive = drive;
        let (pres, res) = (0.92 * presence, 0.92 * resonance);
        self.presence = pres;
        let beta = self.cfg.beta;
        self.k_fb = beta * (1.0 - pres);
        self.k_pl = beta * pres;
        self.k_rl = beta * res;
        self.sag_amt = self.cfg.sag * 2.0 * sag;
        let a = drive * self.slope;
        let l0 = self.cfg.beta * a;
        self.comp_hi = 1.0 / (1.0 + l0);
        self.ind = self.cfg.ind_gain / (1.0 + 2.0 * l0 * (1.0 - self.presence));
        self.pres_shelf = if presence < 0.5 { presence - 0.5 } else { 2.0 * (presence - 0.5) };
        self.norm = REF_IN / self.static_out(REF_IN).max(1e-4) * makeup;
    }

    /// Open-loop static transfer (no sag, no cap dynamics).
    fn static_open(&self, u: f32) -> f32 {
        let c = (u * self.cfg.pi_clip).max(-1.0).min(1.0);
        let a = c * (c * c).mul_add(-1.0 / 3.0, 1.0) * self.pi_inv;
        let g = |x: f32| x - 0.97 * srelu(x - 1.0, 0.05);
        let ia = tube_i(g(a) + self.cfg.c0) * (1.0 + self.cfg.mismatch);
        let ib = tube_i(g(-a) + self.cfg.c0);
        let hr = 1.0 / (1.0 + 0.5 * self.sag_amt * (ia + ib - self.idle).max(0.0));
        let xs = ((ia - ib) / hr).max(-1.5).min(1.5);
        hr * xs * (xs * xs).mul_add(-4.0 / 27.0, 1.0)
    }

    /// Closed-loop static output for input peak `x`: loudness reference so MASTER changes tone, not level.
    fn static_out(&self, x: f32) -> f32 {
        let target = x * self.drive;
        let (mut lo, mut hi) = (0.0f32, target);
        for _ in 0..24 {
            let u = 0.5 * (lo + hi);
            if u + self.cfg.beta * self.static_open(u) > target {
                hi = u;
            } else {
                lo = u;
            }
        }
        self.static_open(0.5 * (lo + hi))
    }

    #[inline]
    fn grid(x: f32, vc: &mut f32, dvc: &mut f32, a_leak: f32, a_charge: f32) -> f32 {
        let raw = x - *vc;
        let s = srelu(raw - 1.0, 0.05);
        let vg = (-0.97f32).mul_add(s, raw);
        *vc += *dvc;
        *dvc = a_leak.mul_add(vg, a_charge * s);
        vg
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let p2 = self.prev2;
        let fb = self.fb_lp.lp(p2);
        let pl = self.pres_lp.lp(p2);
        let rl = self.res_lp.lp(p2);
        let fbs = self.k_fb.mul_add(fb, self.k_pl.mul_add(pl, -self.k_rl * rl));
        let u = x.mul_add(self.drive, -fbs);
        let c = (u * self.cfg.pi_clip).max(-1.0).min(1.0);
        let a = c * (c * c).mul_add(-1.0 / 3.0, 1.0) * self.pi_inv;
        let va = Self::grid(a, &mut self.vca, &mut self.dvca, self.a_leak, self.a_charge);
        let vb = Self::grid(-a, &mut self.vcb, &mut self.dvcb, self.a_leak, self.a_charge);
        let ia = tube_i(va + self.cfg.c0) * (1.0 + self.cfg.mismatch);
        let ib = tube_i(vb + self.cfg.c0);
        let d = ia - ib;
        let xs = (d * self.inv_hr).max(-1.5).min(1.5);
        let y = self.vb * xs * (xs * xs).mul_add(-4.0 / 27.0, 1.0);
        let target = 1.0 / (1.0 + self.sag_amt * (ia + ib - self.idle).max(0.0));
        let coef = if target < self.vb { self.sag_att } else { self.sag_rel };
        self.vb = coef.mul_add(target - self.vb, self.vb);
        self.inv_hr = 1.0 / self.vb;
        let (_, bp, _) = self.res.tick(y);
        let z = self.res_k.mul_add(bp, y);
        self.prev2 = self.prev;
        self.prev = z;
        let lo = self.comp_lp.lp(z);
        let flat = lo + self.comp_hi * (z - lo);
        let out = flat + (self.ind + self.pres_shelf) * (flat - self.ind_lp.lp(flat));
        self.ot_lp.lp(self.ot_hp.hp(out)) * self.norm
    }

    pub fn reset(&mut self) {
        self.vca = 0.0;
        self.vcb = 0.0;
        self.dvca = 0.0;
        self.dvcb = 0.0;
        self.vb = 1.0;
        self.inv_hr = 1.0;
        self.prev = 0.0;
        self.prev2 = 0.0;
        self.res.reset();
        for f in [&mut self.fb_lp, &mut self.pres_lp, &mut self.res_lp, &mut self.comp_lp, &mut self.ind_lp, &mut self.ot_hp, &mut self.ot_lp] {
            f.reset();
        }
    }
}
