//! Per-model amp topologies, running at the oversampled rate.

use crate::tonestack::{self, ToneStack};
use crate::tube::{stage, Bypass, PowerAmp, PowerCfg, Stage, Svf};
use crate::os::HalfBand;
use prozess_core::dsp::OnePole;

pub const BLUE: usize = 0;
pub const RED: usize = 1;
pub const YELLOW: usize = 2;

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Knobs {
    pub gain: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub presence: f32,
    pub master: f32,
    pub sag: f32,
    pub resonance: f32,
    pub bright: f32,
}

pub struct Engine {
    model: usize,
    st: Vec<Stage>,
    ts: ToneStack,
    pa: PowerAmp,
    bright_hp: OnePole,
    hb: HalfBand,
    lo_split: Svf,
    hi_split: Svf,
    att: f32,
    bright: f32,
    v_ref_inv: f32,
    cf: f32,
    drive_nom: f32,
    makeup: [f32; 11],
    knobs: Option<Knobs>,
}

/// Cathode follower: grid conduction squashes positive swings well before negative ones.
#[inline]
fn cathode_follower(x: f32, lim: f32) -> f32 {
    if x > 0.0 {
        x / (1.0 + (x / lim) * (x / lim)).sqrt()
    } else {
        let l = lim * 2.5;
        x / (1.0 + (x / l) * (x / l)).sqrt()
    }
}

impl Engine {
    pub fn new(model: usize, fs: f32) -> Self {
        use Bypass::*;
        let mk = |cfgs: &[crate::tube::StageCfg]| cfgs.iter().map(|c| Stage::new(*c, fs)).collect::<Vec<_>>();
        let (st, parts, pcfg, v_ref, cf, drive_nom, makeup) = match model {
            BLUE => (
                mk(&[stage(1500.0, Full, 2.0, 2.0, 22000.0), stage(1500.0, Full, 4.0, 12.0, 16000.0)]),
                tonestack::FENDER,
                PowerCfg { c0: 1.0, beta: 0.25, sag: 0.07, res_hz: 90.0, res_gain: 1.6, ind_gain: 0.5, pi_clip: 0.35, bloom: 10.0, mismatch: 0.02 },
                70.0,
                200.0,
                0.35,
                [24.8, 20.0, 15.2, 10.4, 5.7, 1.0, -3.3, -7.3, -10.8, -13.9, -16.3],
            ),
            RED => (
                mk(&[
                    stage(2700.0, Partial(87.0), 3.0, 4.0, 20000.0),
                    stage(10000.0, None, 6.0, 10.0, 14000.0),
                    stage(1200.0, Partial(200.0), 5.0, 12.0, 12000.0),
                ]),
                tonestack::MARSHALL,
                PowerCfg { c0: 0.7, beta: 0.15, sag: 0.12, res_hz: 100.0, res_gain: 2.0, ind_gain: 0.6, pi_clip: 0.45, bloom: 12.0, mismatch: 0.03 },
                60.0,
                45.0,
                0.6,
                [6.3, 2.0, -2.0, -5.5, -8.4, -10.4, -11.9, -12.9, -13.7, -14.2, -14.6],
            ),
            YELLOW => (
                mk(&[
                    stage(1800.0, Partial(120.0), 25.0, 3.0, 20000.0),
                    stage(1500.0, Partial(160.0), 90.0, 5.0, 12000.0),
                    stage(4700.0, None, 30.0, 5.0, 9000.0),
                    stage(1500.0, Partial(220.0), 20.0, 5.0, 6500.0),
                ]),
                tonestack::MODERN,
                PowerCfg { c0: 0.8, beta: 0.3, sag: 0.08, res_hz: 85.0, res_gain: 2.4, ind_gain: 0.5, pi_clip: 0.4, bloom: 8.0, mismatch: 0.015 },
                60.0,
                40.0,
                0.45,
                [-8.3, -10.0, -11.3, -12.2, -12.7, -12.9, -12.8, -12.7, -12.9, -13.2, -13.3],
            ),
            _ => (
                mk(&[
                    stage(1500.0, Full, 3.0, 3.0, 22000.0),
                    stage(1500.0, Full, 2.0, 30.0, 8000.0),
                    stage(1500.0, Partial(150.0), 6.0, 12.0, 14000.0),
                    stage(4700.0, None, 6.0, 12.0, 12000.0),
                    stage(820.0, Full, 30.0, 6.0, 9000.0),
                ]),
                tonestack::PRISM,
                PowerCfg { c0: 1.3, beta: 0.08, sag: 0.2, res_hz: 95.0, res_gain: 1.8, ind_gain: 0.4, pi_clip: 0.4, bloom: 14.0, mismatch: 0.04 },
                60.0,
                50.0,
                0.7,
                [-0.8, -4.4, -7.4, -9.5, -10.8, -11.4, -11.7, -12.0, -12.4, -12.6, -12.8],
            ),
        };
        Self {
            model,
            st,
            ts: ToneStack::new(parts, fs),
            pa: PowerAmp::new(pcfg, fs * 0.5),
            hb: HalfBand::new(),
            bright_hp: OnePole::new(fs, 1200.0),
            lo_split: Svf::new(fs, 260.0, 0.6),
            hi_split: Svf::new(fs, 1900.0, 0.6),
            att: 0.1,
            bright: 0.0,
            v_ref_inv: 1.0 / v_ref,
            cf,
            drive_nom,
            makeup,
            knobs: Option::None,
        }
    }

    pub fn set(&mut self, k: &Knobs) {
        if self.knobs == Some(*k) {
            return;
        }
        self.knobs = Some(*k);
        let g = k.gain.clamp(0.0, 1.0);
        self.att = 10f32.powf(2.4 * (g - 1.0));
        self.bright = k.bright;
        self.ts.set(k.treble, k.mid, k.bass);
        let p = g * 10.0;
        let i = (p as usize).min(9);
        let f = p - i as f32;
        let mk_db = self.makeup[i] + (self.makeup[i + 1] - self.makeup[i]) * f;
        let master_db = (k.master - 0.5) * 30.0;
        let drive = self.drive_nom * 10f32.powf(master_db / 20.0);
        let makeup = 10f32.powf((mk_db + 0.15 * master_db - if self.model == BLUE { 12.0 } else { 5.0 } * k.bright * (1.0 - g) * (1.0 - g) + 0.0) / 20.0);
        self.pa.set(drive, k.presence, k.resonance, k.sag, makeup);
    }

    #[inline]
    fn pot(&mut self, b: &mut [f32]) {
        let hf = self.bright * (1.0 - self.att).min(2.0 * self.att);
        for x in b.iter_mut() {
            let hp = self.bright_hp.hp(*x);
            *x = self.att.mul_add(*x, hf * hp);
        }
    }

    #[inline]
    fn run(&mut self, i: usize, b: &mut [f32], scale: f32) {
        if let Some(s) = self.st.get_mut(i) {
            for x in b.iter_mut() {
                *x = s.tick(*x * scale);
            }
        }
    }

    #[inline]
    fn follower_and_stack(&mut self, b: &mut [f32]) {
        for x in b.iter_mut() {
            *x = self.ts.tick(cathode_follower(*x, self.cf));
        }
    }

    #[inline]
    fn preamp(&mut self, b: &mut [f32]) {
        self.run(0, b, 1.0);
        match self.model {
            BLUE => {
                for x in b.iter_mut() {
                    *x = self.ts.tick(*x);
                }
                self.pot(b);
                self.run(1, b, 1.0);
            }
            RED => {
                self.pot(b);
                self.run(1, b, 1.0);
                self.run(2, b, 0.5);
                self.follower_and_stack(b);
            }
            YELLOW => {
                self.pot(b);
                self.run(1, b, 1.0);
                self.run(2, b, 0.5);
                self.run(3, b, 0.12);
                self.follower_and_stack(b);
            }
            _ => {
                self.pot(b);
                let n = b.len().min(4);
                let (mut lo, mut mid, mut hi) = ([0.0f32; 4], [0.0f32; 4], [0.0f32; 4]);
                for i in 0..n {
                    let (l, _, _) = self.lo_split.tick(b[i]);
                    let (_, _, h) = self.hi_split.tick(b[i]);
                    lo[i] = l;
                    hi[i] = h;
                    mid[i] = b[i] - l - h;
                }
                self.run(1, &mut lo[..n], 0.35);
                self.run(2, &mut mid[..n], 1.0);
                self.run(3, &mut mid[..n], 0.5);
                let duck = -0.6 * self.st.get(1).map_or(0.0, |s| s.bias_shift());
                if let Some(s) = self.st.get_mut(4) {
                    for x in &mut hi[..n] {
                        *x = s.tick_biased(*x * 2.5, duck);
                    }
                }
                for i in 0..n {
                    b[i] = lo[i] + mid[i] + 0.7 * hi[i];
                }
                self.follower_and_stack(b);
            }
        }
    }

    /// `x`: oversampled (4x) block of up to 4 samples; `out`: half as many power-amp (2x) samples.
    #[inline]
    pub fn block(&mut self, x: &[f32], out: &mut [f32]) {
        let n = x.len().min(4) & !1;
        let mut b = [0.0f32; 4];
        b[..n].copy_from_slice(&x[..n]);
        self.preamp(&mut b[..n]);
        for (k, o) in out.iter_mut().take(n / 2).enumerate() {
            let p = self.hb.process(b[2 * k], b[2 * k + 1]) * self.v_ref_inv;
            *o = self.pa.tick(p);
        }
    }

    pub fn reset(&mut self) {
        self.st.iter_mut().for_each(Stage::reset);
        self.ts.reset();
        self.pa.reset();
        self.hb.reset();
        self.bright_hp.reset();
        self.lo_split.reset();
        self.hi_split.reset();
    }
}
