//! Pitch-synchronous two-tap delay-line shifter for downward shifts.
//!
//! Each tap restarts at the smallest delay congruent (mod the tracked period) with the other tap,
//! so both taps always read the same waveform phase and their crossfade is seamless on single notes.
//! Grain length follows the period (min 5 ms), which keeps latency near one period.

use prozess_core::dsp::DelayLine;

#[derive(Clone, Copy)]
struct Tap {
    d: f32,
    start: f32,
    len: f32,
    inv: f32,
}

pub struct Shifter {
    line: DelayLine,
    slope: f32,
    taps: [Tap; 2],
    d0: f32,
    dmax: f32,
}

impl Shifter {
    pub fn new(sr: f32, ratio: f32) -> Self {
        let n = (sr * 0.08) as usize;
        let d0 = 2.0;
        let len = sr * 0.01;
        Self {
            line: DelayLine::new(n),
            slope: 1.0 - ratio,
            taps: [Tap { d: d0, start: d0, len, inv: 1.0 / len }, Tap { d: d0 + 0.5 * len, start: d0, len, inv: 1.0 / len }],
            d0,
            dmax: n as f32 - 8.0,
        }
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.line.push(x);
    }

    /// `period` aligns restarts, `target` is the desired grain length (both in samples).
    #[inline(always)]
    pub fn read(&mut self, period: f32, target: f32) -> f32 {
        let mut acc = 0.0;
        let mut ws = 0.0;
        for i in 0..2 {
            self.taps[i].d += self.slope;
            let t = self.taps[i];
            if t.d - t.start >= t.len {
                self.restart(i, period, target);
            }
            let t = self.taps[i];
            let u = ((t.d - t.start) * t.inv).clamp(0.0, 1.0);
            let q = u * (1.0 - u);
            let w = 16.0 * q * q;
            acc += w * self.line.read_hermite(t.d);
            ws += w;
        }
        acc / ws.max(0.25)
    }

    #[cold]
    #[inline(never)]
    fn restart(&mut self, i: usize, period: f32, target: f32) {
        let o = self.taps[1 - i];
        let p = period.max(8.0);
        let mut d = o.d - p * ((o.d - self.d0) / p).floor();
        if d.is_nan() || d < self.d0 {
            d = self.d0;
        }
        let rem = (o.start + o.len - o.d).max(0.0);
        let len = (2.0 * rem).clamp(0.6 * target, 1.6 * target).min(self.dmax - d).max(4.0);
        self.taps[i] = Tap { d, start: d, len, inv: 1.0 / len };
    }

    pub fn reset(&mut self) {
        self.line.clear();
    }
}
