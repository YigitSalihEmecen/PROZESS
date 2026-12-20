//! GHOST BASS: guitar-to-bass converter.
//!
//! Two parallel bass sources are morphed by tracking confidence:
//! - a pitch-synchronous octave shifter (low latency, follows chords and articulation), and
//! - a "ghost string": a waveguide bass string re-plucked at the tracked pitch by each guitar attack,
//!   with the voice's own pluck shape, pickup position, decay and fingerboard buzz.
//!
//! Then pick/finger attack shaping, compression, a bass amp (tone stack + 2x oversampled drive) and cab.

mod os;
mod shifter;
mod string;
mod tracker;
#[cfg(test)]
mod tests;

use prozess_core::dsp::*;
use prozess_core::*;
use os::Os2;
use shifter::Shifter;
use string::{Rng, Str, Synth};
use tracker::Tracker;

const CTL: usize = 32;
const STR_GAIN: f32 = 1.3;
const SYN_GAIN: f32 = 1.1;
const OUT_CAL: f32 = 1.0;

const VOICE: usize = 0;
const OCT: usize = 1;
const REBUILD: usize = 2;
const BODY: usize = 3;
const TONE: usize = 4;
const ATTACK: usize = 5;
const COMP: usize = 6;
const DRIVE: usize = 7;
const BLEND: usize = 8;
const LEVEL: usize = 9;

macro_rules! voice {
    ($($f:ident),* $(,)?) => {
        #[derive(Clone, Copy)]
        struct Voice { $($f: f32),* }
        impl Voice {
            fn approach(&mut self, t: &Voice, k: f32) {
                $(self.$f += (t.$f - self.$f) * k;)*
            }
        }
    };
}

voice!(
    string, synth, t60, t60_hf, pickup, depth, pluck, width, buzz, mwah, glide, slide, low_db, mid_hz, mid_db,
    mid_q, pres_db, hi_hz, fuzz, click, shift_lp, saw, res, fenv, gen, makeup,
);

const ZERO: Voice = Voice {
    string: 1.0,
    synth: 0.0,
    t60: 5.0,
    t60_hf: 0.5,
    pickup: 0.24,
    depth: 0.7,
    pluck: 0.2,
    width: 0.35,
    buzz: 0.0,
    mwah: 0.0,
    glide: 3.0,
    slide: 0.0,
    low_db: 2.0,
    mid_hz: 250.0,
    mid_db: 3.0,
    mid_q: 1.0,
    pres_db: -2.0,
    hi_hz: 3200.0,
    fuzz: 0.0,
    click: 0.6,
    shift_lp: 1800.0,
    saw: 0.7,
    res: 0.5,
    fenv: 0.0,
    gen: 0.59,
    makeup: 1.0,
};

const VOICES: [Voice; 6] = [
    // SPLIT: split-coil passive bass, round thump with low-mid growl.
    ZERO,
    // TWIN: two single coils, scooped mids, bright zing and clear lows.
    Voice {
        t60: 4.5,
        t60_hf: 0.9,
        pickup: 0.12,
        depth: 0.8,
        pluck: 0.15,
        width: 0.28,
        low_db: 3.0,
        mid_hz: 500.0,
        mid_db: -4.0,
        mid_q: 0.8,
        pres_db: 3.0,
        hi_hz: 5000.0,
        click: 0.8,
        shift_lp: 2600.0,
        gen: 0.77,
        makeup: 1.3,
        ..ZERO
    },
    // FRETLESS: long singing harmonics, fingerboard buzz and a vowel formant that opens as the note sustains.
    Voice {
        t60: 6.0,
        t60_hf: 1.6,
        pickup: 0.12,
        depth: 0.6,
        pluck: 0.18,
        width: 0.3,
        buzz: 0.6,
        mwah: 8.0,
        glide: 35.0,
        slide: 1.0,
        low_db: 1.0,
        mid_hz: 900.0,
        mid_db: 3.0,
        mid_q: 1.2,
        pres_db: 1.0,
        hi_hz: 4500.0,
        click: 0.3,
        shift_lp: 2200.0,
        gen: 1.92,
        ..ZERO
    },
    // UPRIGHT: short woody decay, big body, dark top, finger thump.
    Voice {
        t60: 1.4,
        t60_hf: 0.15,
        pickup: 0.5,
        depth: 0.3,
        pluck: 0.3,
        width: 0.6,
        buzz: 0.15,
        glide: 6.0,
        low_db: 4.0,
        mid_hz: 180.0,
        mid_db: 4.0,
        mid_q: 1.4,
        pres_db: -4.0,
        hi_hz: 1800.0,
        click: 0.35,
        shift_lp: 1200.0,
        gen: 0.91,
        ..ZERO
    },
    // SYNTH: analog-style saw/square mono synth with resonant filter sweep and portamento.
    Voice {
        string: 0.0,
        synth: 1.0,
        glide: 20.0,
        slide: 1.0,
        low_db: 2.0,
        mid_db: 0.0,
        pres_db: 0.0,
        hi_hz: 8000.0,
        click: 0.1,
        shift_lp: 2000.0,
        saw: 0.7,
        res: 0.65,
        fenv: 1.0,
        gen: 1.36,
        makeup: 1.15,
        ..ZERO
    },
    // FUZZ: split-coil string into a raspy asymmetric fuzz with the clean lows blended back under it.
    Voice {
        t60_hf: 0.8,
        pickup: 0.2,
        fuzz: 1.0,
        low_db: 0.0,
        mid_hz: 700.0,
        mid_db: 4.0,
        mid_q: 0.7,
        pres_db: 2.0,
        hi_hz: 3800.0,
        click: 0.4,
        shift_lp: 2600.0,
        gen: 0.6,
        makeup: 0.4,
        ..ZERO
    },
];

#[inline]
fn shape(x: f32, g: f32, fuzz: f32) -> f32 {
    const B: f32 = 0.2;
    let y = fast_tanh(g * x + B) - fast_tanh(B);
    if fuzz > 1e-3 {
        y + fuzz * ((y * 3.0).clamp(-0.55, 0.7) - y)
    } else {
        y
    }
}

fn gr_db(over: f32, ratio: f32) -> f32 {
    const KNEE: f32 = 6.0;
    let s = 1.0 - 1.0 / ratio;
    if over <= -KNEE * 0.5 {
        0.0
    } else if over >= KNEE * 0.5 {
        over * s
    } else {
        s * (over + KNEE * 0.5).powi(2) / (2.0 * KNEE)
    }
}

pub struct Bass {
    sr: f32,
    fast: [Smoother; 4],
    slow: [Smoother; 4],
    slow_t: [f32; 4],
    voice: Voice,
    voice_idx: usize,
    voice_k: f32,
    oct: usize,
    og: [Smoother; 3],
    tracker: Tracker,
    sh: [Shifter; 2],
    strings: [Str; 2],
    active: usize,
    synth: Synth,
    rng: Rng,
    env_fast: f32,
    env_slow: f32,
    hf_fast: f32,
    hf_slow: f32,
    hf_r: (f32, f32, f32),
    ef: (f32, f32),
    es: (f32, f32),
    note_peak: f32,
    peak_win: usize,
    holdoff: usize,
    pending: bool,
    pend_t: usize,
    vel: f32,
    last_f0: f32,
    cand: f32,
    since_pluck: usize,
    conf_s: f32,
    ready: f32,
    ready_t: f32,
    ready_k: f32,
    attack: f32,
    shift_lp: Biquad,
    click_hp: Biquad,
    mwah: Biquad,
    eq: [Biquad; 3],
    fuzz_low: Biquad,
    cab: [Biquad; 3],
    os: Os2,
    drive_g: f32,
    drive_norm: f32,
    fuzz: f32,
    comp_env: f32,
    comp_gain: f32,
    comp_target: f32,
    comp_a: f32,
    comp_r: f32,
    comp_k: f32,
    sub_osc: (f32, f32),
    sub_rot: (f32, f32),
    sub_env: f32,
    sub_r: f32,
    dc_in: DcBlocker,
    dc_out: DcBlocker,
    ctl: usize,
}

fn coef(sr: f32, sec: f32) -> f32 {
    1.0 - (-1.0 / (sec * sr)).exp()
}

impl Bass {
    fn new(sr: f32) -> Self {
        let d = |i: usize| INFO.params[i].default;
        let csr = sr / CTL as f32;
        Self {
            sr,
            fast: [
                Smoother::new(sr, 20.0, d(REBUILD)),
                Smoother::new(sr, 20.0, d(ATTACK)),
                Smoother::new(sr, 20.0, d(BLEND)),
                Smoother::new(sr, 20.0, db_to_gain(d(LEVEL))),
            ],
            slow: [
                Smoother::new(csr, 30.0, d(BODY)),
                Smoother::new(csr, 30.0, d(TONE)),
                Smoother::new(csr, 30.0, d(COMP)),
                Smoother::new(csr, 30.0, d(DRIVE)),
            ],
            slow_t: [d(BODY), d(TONE), d(COMP), d(DRIVE)],
            voice: VOICES[0],
            voice_idx: 0,
            voice_k: 1.0 - (-(CTL as f32) / (0.04 * sr)).exp(),
            oct: 0,
            og: [Smoother::new(sr, 30.0, 1.0), Smoother::new(sr, 30.0, 0.0), Smoother::new(sr, 30.0, 0.0)],
            tracker: Tracker::new(sr),
            sh: [Shifter::new(sr, 0.5), Shifter::new(sr, 0.25)],
            strings: [Str::new(sr), Str::new(sr)],
            active: 0,
            synth: Synth::new(sr),
            rng: Rng(0x2545_F491),
            env_fast: 0.0,
            env_slow: 0.0,
            hf_fast: 0.0,
            hf_slow: 0.0,
            hf_r: (coef(sr, 0.01), coef(sr, 0.02), coef(sr, 0.15)),
            ef: (coef(sr, 0.0003), coef(sr, 0.025)),
            es: (coef(sr, 0.025), coef(sr, 0.25)),
            note_peak: 0.0,
            peak_win: 0,
            holdoff: 0,
            pending: false,
            pend_t: 0,
            vel: 0.0,
            last_f0: 110.0,
            cand: 0.0,
            since_pluck: 0,
            conf_s: 0.0,
            ready: 0.0,
            ready_t: 0.0,
            ready_k: coef(sr, 0.008),
            attack: d(ATTACK),
            shift_lp: Biquad::new(BiquadType::LowPass, sr, 1800.0, 0.6),
            click_hp: Biquad::new(BiquadType::HighPass, sr, 1200.0, 0.7),
            mwah: Biquad::default(),
            eq: [Biquad::default(); 3],
            fuzz_low: Biquad::new(BiquadType::LowPass, sr, 140.0, 0.7),
            cab: [Biquad::new(BiquadType::HighPass, sr, 38.0, 0.7), Biquad::default(), Biquad::default()],
            os: Os2::new(),
            drive_g: 1.0,
            drive_norm: 1.0,
            fuzz: 0.0,
            comp_env: 0.0,
            comp_gain: 1.0,
            comp_target: 1.0,
            comp_a: coef(sr, 0.002),
            comp_r: coef(sr, 0.12),
            comp_k: coef(sr, 0.001),
            sub_osc: (1.0, 0.0),
            sub_rot: (1.0, 0.0),
            sub_env: 0.0,
            sub_r: coef(sr, 0.06),
            dc_in: DcBlocker::default(),
            dc_out: DcBlocker::default(),
            ctl: 0,
        }
    }

    fn alive(&self) -> bool {
        self.note_peak > 1e-4 && self.env_slow > 0.06 * self.note_peak && self.env_slow > 2e-4
    }

    fn out_freq(&self, f: f32) -> f32 {
        (f / if self.oct == 1 { 4.0 } else { 2.0 }).clamp(15.0, 800.0)
    }

    fn onset(&mut self) {
        self.holdoff = (0.06 * self.sr) as usize;
        self.pending = true;
        self.pend_t = 0;
        self.note_peak = self.env_fast;
        self.peak_win = (0.03 * self.sr) as usize;
        self.strings[self.active].damp = true;
        self.ready_t = 0.0;
    }

    fn pluck(&mut self, f: f32, vel: f32) {
        let fo = self.out_freq(f);
        let v = self.voice;
        let was_alive = self.alive() && self.synth.amp_t > 0.0;
        self.pending = false;
        self.strings[self.active].damp = true;
        self.active ^= 1;
        let width = (v.width * (1.7 - 1.4 * self.attack)).clamp(0.04, 0.9);
        let noise = self.attack * self.attack * 0.6;
        let amp = (vel / 0.3).clamp(0.05, 3.0);
        self.strings[self.active].pluck(self.sr / fo, amp, width, v.pluck, noise);
        self.synth.trigger(fo, v.slide < 0.5 || !was_alive);
        self.vel = vel;
        self.ready_t = 1.0;
        self.last_f0 = f;
        self.since_pluck = 0;
    }

    fn retune(&mut self, f: f32) {
        let fo = self.out_freq(f);
        self.strings[self.active].retune(self.sr / fo);
        self.synth.f_t = fo;
    }

    fn on_pitch(&mut self) {
        let c = self.tracker.conf;
        let f = self.sr / self.tracker.period.max(1.0);
        let k = if c > self.conf_s { 0.5 } else { 0.03 };
        self.conf_s += (c - self.conf_s) * k;
        if self.pending {
            let t = self.pend_t as f32;
            let wait = 0.6 * self.tracker.window() as f32 + self.tracker.period;
            if c > 0.72 && t >= wait {
                self.pluck(f, self.note_peak);
            } else if t > 0.15 * self.sr {
                self.pending = false;
            }
            return;
        }
        if c <= 0.72 || !self.alive() {
            return;
        }
        let jump = (f / self.last_f0.max(1.0)).log2().abs() * 12.0;
        if jump <= 0.8 {
            self.retune(f);
            self.last_f0 = f;
            self.cand = 0.0;
        } else if c < 0.88 || self.since_pluck < (0.08 * self.sr) as usize {
            // Polyphony or a glitch: hold the current note, the morph favors the shifter meanwhile.
            self.cand = 0.0;
        } else if self.cand > 0.0 && ((f / self.cand).log2().abs() * 12.0) < 0.5 {
            if self.voice.slide < 0.5 {
                let vel = self.env_fast.max(self.note_peak * 0.3) * 0.7;
                self.pluck(f, vel);
            } else {
                self.retune(f);
            }
            self.last_f0 = f;
            self.cand = 0.0;
        } else {
            self.cand = f;
        }
    }

    fn control(&mut self) {
        let sr = self.sr;
        let target = VOICES[self.voice_idx.min(VOICES.len() - 1)];
        self.voice.approach(&target, self.voice_k);
        let v = self.voice;
        let body = self.slow[0].next(self.slow_t[0]);
        let tone = self.slow[1].next(self.slow_t[1]);
        let comp = self.slow[2].next(self.slow_t[2]);
        let drive = self.slow[3].next(self.slow_t[3]);

        let rel = (self.env_slow / self.note_peak.max(1e-4)).clamp(0.0, 1.0);
        let alive = self.alive();
        if !alive {
            self.strings[self.active].damp = true;
        }
        let hf = v.t60_hf * 2f32.powf((tone - 0.5) * 2.5);
        let gk = coef(sr, v.glide.max(0.5) * 0.001);
        for s in &mut self.strings {
            s.glide = gk;
            s.configure(sr, v.t60, hf, v.pickup, v.depth, v.buzz);
        }
        self.synth.glide = gk;
        self.synth.saw = v.saw;
        self.synth.amp_t = if alive { self.vel * rel.sqrt() } else { 0.0 };
        self.synth.set_filter(sr, 120.0 * 2f32.powf(tone * 4.5), v.fenv, v.res);

        let slp = (v.shift_lp * 2f32.powf((tone - 0.5) * 1.6)).min(0.45 * sr);
        self.shift_lp.set(BiquadType::LowPass, sr, slp, 0.6);
        if v.mwah > 0.05 {
            self.mwah.set(BiquadType::Peak(v.mwah), sr, 380.0 * 2f32.powf(2.0 * (1.0 - rel)), 2.2);
        }
        self.eq[0].set(BiquadType::LowShelf(v.low_db + (body - 0.5) * 14.0), sr, 85.0, 0.7);
        self.eq[1].set(BiquadType::Peak(v.mid_db), sr, v.mid_hz, v.mid_q);
        self.eq[2].set(BiquadType::HighShelf(v.pres_db + (tone - 0.5) * 10.0), sr, 2200.0, 0.7);

        self.drive_g = 1.0 + 10.0 * drive * drive + v.fuzz * (20.0 + 60.0 * drive);
        self.fuzz = v.fuzz;
        self.drive_norm = 0.3 / shape(0.3, self.drive_g, v.fuzz).max(1e-3);

        let hc = (v.hi_hz * 2f32.powf((tone - 0.5) * 1.4)).min(0.45 * sr);
        self.cab[1].set(BiquadType::LowPass, sr, hc, 0.6);
        self.cab[2].set(BiquadType::LowPass, sr, (hc * 1.15).min(0.45 * sr), 1.0);

        let w = 2.0 * std::f32::consts::PI * self.out_freq(self.last_f0) * 0.5 / sr;
        self.sub_rot = (w.cos(), w.sin());
        let (x, y) = self.sub_osc;
        let norm = (1.5 - 0.5 * (x * x + y * y)).clamp(0.5, 1.5);
        self.sub_osc = (x * norm, y * norm);

        let thr = -16.0 - 18.0 * comp;
        let ratio = 1.0 + 8.0 * comp;
        let makeup = gr_db(-16.0 - thr, ratio);
        let lvl = gain_to_db(self.comp_env);
        self.comp_target = db_to_gain(makeup - gr_db(lvl - thr, ratio));
    }
}

impl Effect for Bass {
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]) {
        let p = |i: usize| params.get(i).copied().unwrap_or(INFO.params[i].default);
        self.voice_idx = p(VOICE).round().clamp(0.0, (VOICES.len() - 1) as f32) as usize;
        let oct = p(OCT).round().clamp(0.0, 2.0) as usize;
        if oct != self.oct {
            self.oct = oct;
            let f = self.last_f0;
            self.retune(f);
        }
        let ft = [p(REBUILD), p(ATTACK), p(BLEND), db_to_gain(p(LEVEL))];
        self.slow_t = [p(BODY), p(TONE), p(COMP), p(DRIVE)];
        let og_t = match oct {
            0 => [1.0, 0.0, 0.0],
            1 => [0.0, 1.0, 0.0],
            _ => [0.75, 0.55, 0.6],
        };
        let sr = self.sr;
        let fallback = (0.006 * sr, 0.014 * sr);
        let jmin = 0.005 * sr;
        let n = l.len().min(r.len());
        for i in 0..n {
            if self.ctl == 0 {
                self.control();
                self.ctl = CTL;
            }
            self.ctl -= 1;
            let rebuild = self.fast[0].next(ft[0]);
            let attack = self.fast[1].next(ft[1]);
            self.attack = attack;
            let blend = self.fast[2].next(ft[2]);
            let level = self.fast[3].next(ft[3]);
            let g1 = self.og[0].next(og_t[0]);
            let g2 = self.og[1].next(og_t[1]);
            let gs = self.og[2].next(og_t[2]);
            let v = self.voice;

            let (dl, dr) = (l[i], r[i]);
            let x = self.dc_in.process(0.5 * (dl + dr));
            let fresh = self.tracker.push(x);
            let ax = x.abs();
            let (a, rl) = self.ef;
            self.env_fast += if ax > self.env_fast { a } else { rl } * (ax - self.env_fast);
            let (a, rl) = self.es;
            self.env_slow += if ax > self.env_slow { a } else { rl } * (ax - self.env_slow);
            let xh = self.click_hp.process(x);
            let ah = xh.abs();
            self.hf_fast += if ah > self.hf_fast { self.ef.0 } else { self.hf_r.0 } * (ah - self.hf_fast);
            self.hf_slow += if ah > self.hf_slow { self.hf_r.1 } else { self.hf_r.2 } * (ah - self.hf_slow);
            if self.holdoff > 0 {
                self.holdoff -= 1;
            } else if self.hf_fast > 2.2 * self.hf_slow + 0.002 {
                self.onset();
            }
            if self.peak_win > 0 {
                self.peak_win -= 1;
                self.note_peak = self.note_peak.max(self.env_fast);
            }
            if self.pending {
                self.pend_t += 1;
            }
            self.since_pluck = self.since_pluck.saturating_add(1);
            if fresh {
                self.on_pitch();
            }
            let tr = ((self.env_fast - 1.25 * self.env_slow) / (self.env_fast + 1e-4)).max(0.0);

            // Shifted path: finger softening rounds the attack before it is stretched.
            let xs = x * (1.0 - (1.0 - attack) * 0.55 * tr);
            let (per, jt) = if self.tracker.conf > 0.45 {
                let p = self.tracker.period;
                (p, p.max(jmin))
            } else {
                fallback
            };
            self.sh[0].push(xs);
            self.sh[1].push(xs);
            let mut shifted = 0.0;
            if g1 > 1e-4 {
                shifted += g1 * self.sh[0].read(per, jt);
            }
            if g2 > 1e-4 {
                shifted += g2 * self.sh[1].read(per, jt);
            }
            shifted = self.shift_lp.process(shifted);

            // Ghost string / synth path.
            let st = self.strings[0].tick(&mut self.rng) + self.strings[1].tick(&mut self.rng);
            let sy = self.synth.tick();
            let mut gen = (st * (v.string * STR_GAIN * 0.3) + sy * (v.synth * SYN_GAIN)) * v.gen;
            if v.mwah > 0.05 {
                gen = self.mwah.process(gen);
            }
            let ag = gen.abs();
            self.sub_env = if ag > self.sub_env { ag } else { self.sub_env + (ag - self.sub_env) * self.sub_r };
            if gs > 1e-4 {
                let (c, s) = self.sub_rot;
                let (x, y) = self.sub_osc;
                self.sub_osc = (x * c - y * s, x * s + y * c);
                gen += gs * self.sub_env * self.sub_osc.1;
            }

            self.ready += (self.ready_t - self.ready) * self.ready_k;
            let gw = rebuild * ((self.conf_s - 0.72) * 5.5).clamp(0.0, 1.0) * self.ready;
            let mut core = shifted * (1.0 - gw) + gen * gw;
            core += xh * tr * tr * v.click * attack * attack * 3.0;

            let ac = core.abs();
            self.comp_env += if ac > self.comp_env { self.comp_a } else { self.comp_r } * (ac - self.comp_env);
            self.comp_gain += (self.comp_target - self.comp_gain) * self.comp_k;
            let mut y = core * self.comp_gain;
            for f in &mut self.eq {
                y = f.process(y);
            }

            let low = if self.fuzz > 1e-3 { self.fuzz_low.process(y) } else { 0.0 };
            let [h0, h1] = self.os.up(y);
            let hi = [shape(h0, self.drive_g, self.fuzz), shape(h1, self.drive_g, self.fuzz)];
            y = self.os.down(hi) * self.drive_norm + low * self.fuzz * 0.8;
            y = self.dc_out.process(y);
            for f in &mut self.cab {
                y = f.process(y);
            }
            y *= level * v.makeup * OUT_CAL;
            if y.abs() > 1.0 {
                y = y.signum() * (1.0 + 1.5 * fast_tanh(y.abs() - 1.0));
            }
            let bg = 1.0 - 0.4 * blend;
            let dg = 0.7 * blend;
            l[i] = y * bg + dl * dg;
            r[i] = y * bg + dr * dg;
        }
    }

    fn reset(&mut self) {
        self.tracker.reset();
        self.sh.iter_mut().for_each(Shifter::reset);
        self.strings.iter_mut().for_each(Str::reset);
        self.synth.reset();
        self.os.reset();
        for f in [&mut self.shift_lp, &mut self.click_hp, &mut self.mwah, &mut self.fuzz_low]
            .into_iter()
            .chain(self.eq.iter_mut())
            .chain(self.cab.iter_mut())
        {
            f.reset();
        }
        self.dc_in = DcBlocker::default();
        self.dc_out = DcBlocker::default();
        self.env_fast = 0.0;
        self.env_slow = 0.0;
        self.hf_fast = 0.0;
        self.hf_slow = 0.0;
        self.note_peak = 0.0;
        self.pending = false;
        self.conf_s = 0.0;
        self.ready = 0.0;
        self.ready_t = 0.0;
        self.comp_env = 0.0;
        self.sub_env = 0.0;
    }
}

fn create(sample_rate: f32) -> Box<dyn Effect> {
    Box::new(Bass::new(sample_rate))
}

pub static INFO: EffectInfo = EffectInfo {
    id: "bass",
    name: "GHOST BASS",
    category: Category::Pedal,
    tagline: "guitar in, bass out",
    description: "Turns a guitar into a bass guitar in real time (about 7-12 ms latency on single notes). \
Two engines run in parallel: a pitch-synchronous octave shifter that follows everything you play, chords included, \
and a 'ghost string', a modeled bass string that each guitar pick attack re-plucks at the tracked pitch an octave down. \
The pedal crossfades to the shifter automatically when it hears chords, so chords stay usable. \
VOICE picks the instrument: SPLIT (classic split-coil passive bass: round thump, low-mid growl), \
TWIN (dual single-coil bass: scooped mids, bright zing), FRETLESS (singing harmonics, fingerboard buzz, \
vowel-like 'mwah' and slides between notes), UPRIGHT (short woody double-bass thump, dark), \
SYNTH (analog saw/square synth bass with filter sweep and glide), FUZZ (raspy fuzz bass with clean lows underneath). \
OCTAVE: -1 (normal bass register), -2 (sub-bass, two octaves down), -1+-2 (both stacked, huge). \
REBUILD: 0 = only the shifted guitar (most natural for chords, keeps the guitar's articulation), \
1 = only the rebuilt bass string or synth (cleanest, most bass-like on single notes); the SYNTH voice needs REBUILD up to be heard. \
BODY: fundamental weight; up = fatter, deeper low end, down = tighter and leaner. \
TONE: brightness; down = darker, rounder, flatwound/old strings, up = brighter, fresh roundwounds, more zing and longer-ringing harmonics. \
ATTACK: 0 = soft fingerstyle (rounded attack, no click), 1 = hard pick (bright click and snap). \
COMP: built-in bass compressor; up = more even, sustained and punchy notes. \
DRIVE: bass amp grit; 0 = clean, up = warm tube growl (on FUZZ it sets fuzz intensity). \
BLEND: mixes your dry guitar back in on top of the bass (0 = bass only). LEVEL: output volume in dB. \
For 'more low end' raise BODY, 'darker / less clicky' lower TONE or ATTACK, 'more like a real bass on single notes' raise REBUILD, \
'better with chords' lower REBUILD, 'dirtier' raise DRIVE.",
    params: &[
        ParamSpec::choice("voice", "Voice", &["SPLIT", "TWIN", "FRETLESS", "UPRIGHT", "SYNTH", "FUZZ"], 0),
        ParamSpec::choice("octave", "Octave", &["-1", "-2", "-1+-2"], 0),
        ParamSpec::new("rebuild", "Rebuild", 0.0, 1.0, 0.65, ""),
        ParamSpec::new("body", "Body", 0.0, 1.0, 0.5, ""),
        ParamSpec::new("tone", "Tone", 0.0, 1.0, 0.5, ""),
        ParamSpec::new("attack", "Attack", 0.0, 1.0, 0.4, ""),
        ParamSpec::new("comp", "Comp", 0.0, 1.0, 0.4, ""),
        ParamSpec::new("drive", "Drive", 0.0, 1.0, 0.2, ""),
        ParamSpec::new("blend", "Blend", 0.0, 1.0, 0.0, ""),
        ParamSpec::new("level", "Level", -24.0, 12.0, 0.0, "dB"),
    ],
    presets: &[
        Preset {
            name: "Motown Thump",
            values: &[("voice", 0.0), ("attack", 0.12), ("tone", 0.3), ("body", 0.7), ("comp", 0.5), ("drive", 0.12), ("rebuild", 0.85)],
        },
        Preset {
            name: "Punk Pick",
            values: &[("voice", 0.0), ("attack", 0.95), ("tone", 0.65), ("drive", 0.45), ("comp", 0.6), ("rebuild", 0.7)],
        },
        Preset {
            name: "Funk Scoop",
            values: &[("voice", 1.0), ("attack", 0.7), ("tone", 0.75), ("body", 0.6), ("comp", 0.7), ("drive", 0.1), ("rebuild", 0.8)],
        },
        Preset {
            name: "Fretless Mwah",
            values: &[("voice", 2.0), ("attack", 0.2), ("tone", 0.55), ("comp", 0.5), ("drive", 0.1), ("rebuild", 0.9)],
        },
        Preset {
            name: "Walking Upright",
            values: &[("voice", 3.0), ("attack", 0.1), ("tone", 0.35), ("body", 0.6), ("comp", 0.3), ("drive", 0.05), ("rebuild", 0.85)],
        },
        Preset {
            name: "Acid Sub",
            values: &[("voice", 4.0), ("attack", 0.6), ("tone", 0.6), ("comp", 0.5), ("drive", 0.25), ("rebuild", 1.0)],
        },
        Preset {
            name: "Fuzz Riot",
            values: &[("voice", 5.0), ("drive", 0.7), ("tone", 0.6), ("attack", 0.7), ("comp", 0.5), ("rebuild", 0.6)],
        },
        Preset {
            name: "Doom Stack",
            values: &[("voice", 0.0), ("octave", 2.0), ("body", 0.75), ("tone", 0.4), ("drive", 0.35), ("rebuild", 0.5), ("blend", 0.15)],
        },
    ],
    create,
};
