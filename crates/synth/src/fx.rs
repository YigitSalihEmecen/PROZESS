use crate::voice::{sin2pi, CR};
use prozess_core::dsp::{DelayLine, OnePole};

/// Per-sample linear ramp toward a control-rate target.
#[derive(Clone, Copy, Default)]
pub struct Ramp {
    pub v: f32,
    d: f32,
}

impl Ramp {
    pub fn set(&mut self, target: f32) {
        self.d = (target - self.v) / CR as f32;
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.v += self.d;
        self.v
    }
}

/// Cubic soft clipper with first-order antiderivative anti-aliasing.
#[derive(Clone, Copy, Default)]
pub struct Drive {
    x1: f32,
}

impl Drive {
    #[inline]
    fn f(x: f32) -> f32 {
        if x.abs() <= 1.0 {
            x - x * x * x / 3.0
        } else {
            x.signum() * (2.0 / 3.0)
        }
    }
    #[inline]
    fn big_f(x: f32) -> f32 {
        let a = x.abs();
        if a <= 1.0 {
            let x2 = x * x;
            x2 * 0.5 - x2 * x2 / 12.0
        } else {
            a * (2.0 / 3.0) - 0.25
        }
    }
    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let d = x - self.x1;
        let y = if d.abs() > 1e-4 { (Self::big_f(x) - Self::big_f(self.x1)) / d } else { Self::f(0.5 * (x + self.x1)) };
        self.x1 = x;
        y
    }
}

/// Rotating speaker: 800 Hz crossover, horn and drum with their own inertia, Doppler (modulated delay) and
/// directional amplitude modulation, picked up by two virtual microphones.
pub struct Rotary {
    sr: f32,
    horn: DelayLine,
    drum: DelayLine,
    xover: OnePole,
    horn_hz: f32,
    drum_hz: f32,
    horn_ang: f32,
    drum_ang: f32,
    hd: [Ramp; 2],
    hg: [Ramp; 2],
    dd: [Ramp; 2],
    dg: [Ramp; 2],
}

impl Rotary {
    pub fn new(sr: f32) -> Self {
        let mut s = Self {
            sr,
            horn: DelayLine::new((sr * 0.004) as usize),
            drum: DelayLine::new((sr * 0.004) as usize),
            xover: OnePole::new(sr, 800.0),
            horn_hz: 0.8,
            drum_hz: 0.7,
            horn_ang: 0.0,
            drum_ang: 0.3,
            hd: [Ramp::default(); 2],
            hg: [Ramp::default(); 2],
            dd: [Ramp::default(); 2],
            dg: [Ramp::default(); 2],
        };
        for i in 0..2 {
            s.hd[i].v = sr * 0.001;
            s.dd[i].v = sr * 0.001;
            s.hg[i].v = 0.7;
            s.dg[i].v = 0.8;
        }
        s
    }

    pub fn control(&mut self, fast: bool) {
        let dt = CR as f32 / self.sr;
        let (ht, dtg) = if fast { (6.8, 5.9) } else { (0.83, 0.7) };
        let h_tau = if ht > self.horn_hz { 0.55 } else { 0.9 };
        let d_tau = if dtg > self.drum_hz { 3.2 } else { 4.5 };
        self.horn_hz += (ht - self.horn_hz) * (dt / h_tau);
        self.drum_hz += (dtg - self.drum_hz) * (dt / d_tau);
        self.horn_ang = (self.horn_ang + self.horn_hz * dt).fract();
        self.drum_ang = (self.drum_ang + self.drum_hz * dt).fract();
        let ms = self.sr * 0.001;
        for (i, off) in [0.0f32, 0.37].into_iter().enumerate() {
            let a = self.horn_ang + off;
            self.hd[i].set(ms * (1.0 + 0.32 * sin2pi(a)));
            self.hg[i].set(0.62 + 0.38 * sin2pi(a + 0.25));
            let b = self.drum_ang + off;
            self.dd[i].set(ms * (1.0 + 0.1 * sin2pi(b)));
            self.dg[i].set(0.78 + 0.22 * sin2pi(b + 0.25));
        }
    }

    /// Keep the delay lines silent while bypassed so switching on is clean.
    #[inline]
    pub fn idle(&mut self) {
        self.horn.push(0.0);
        self.drum.push(0.0);
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let lo = self.xover.lp(x);
        self.horn.push(x - lo);
        self.drum.push(lo);
        let mut out = [0.0; 2];
        for (i, o) in out.iter_mut().enumerate() {
            *o = self.horn.read_hermite(self.hd[i].next()) * self.hg[i].next() + self.drum.read_linear(self.dd[i].next()) * self.dg[i].next();
        }
        (out[0] * 1.25, out[1] * 1.25)
    }
}

/// Three-phase string-machine ensemble: per channel three BBD-like taps swept by a slow and a fast LFO.
pub struct Ensemble {
    sr: f32,
    dl: [DelayLine; 2],
    slow: f32,
    fast: f32,
    d: [[Ramp; 3]; 2],
}

impl Ensemble {
    pub fn new(sr: f32) -> Self {
        let mut d = [[Ramp::default(); 3]; 2];
        for ch in &mut d {
            for t in ch.iter_mut() {
                t.v = sr * 0.0065;
            }
        }
        Self { sr, dl: [DelayLine::new((sr * 0.02) as usize), DelayLine::new((sr * 0.02) as usize)], slow: 0.0, fast: 0.0, d }
    }

    pub fn control(&mut self, depth: f32) {
        let dt = CR as f32 / self.sr;
        self.slow = (self.slow + 0.62 * dt).fract();
        self.fast = (self.fast + 5.3 * dt).fract();
        let ms = self.sr * 0.001;
        for ch in 0..2 {
            for t in 0..3 {
                let off = t as f32 / 3.0 + ch as f32 / 6.0;
                let del = 6.5 + depth * (1.8 * sin2pi(self.slow + off) + 0.25 * sin2pi(self.fast + off * 1.7));
                self.d[ch][t].set(ms * del);
            }
        }
    }

    #[inline]
    pub fn process(&mut self, l: f32, r: f32, wet: f32) -> (f32, f32) {
        self.dl[0].push(l);
        self.dl[1].push(r);
        let mut w = [0.0f32; 2];
        for ch in 0..2 {
            let mut acc = 0.0;
            for t in 0..3 {
                let d = self.d[ch][t].next();
                if wet > 1e-4 {
                    acc += self.dl[ch].read_linear(d);
                }
            }
            w[ch] = acc * (1.0 / 3.0);
        }
        let dry = 1.0 - 0.55 * wet;
        (l * dry + w[0] * wet, r * dry + w[1] * wet)
    }
}
