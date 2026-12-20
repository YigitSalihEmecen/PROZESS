//! 2x polyphase oversampler with SIMD-friendly independent accumulators (24-tap Blackman-Harris sinc).

const TAPS: usize = 24;
const HALF: usize = TAPS / 2;

pub struct Os2 {
    even: [f32; HALF],
    odd: [f32; HALF],
    taps: [f32; TAPS],
    up: [f32; HALF * 2],
    up_pos: usize,
    down: [f32; TAPS * 2],
    down_pos: usize,
}

#[inline]
fn dot<const N: usize>(a: &[f32; N], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 4];
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        acc[i & 3] += x * y;
    }
    (acc[0] + acc[1]) + (acc[2] + acc[3])
}

impl Os2 {
    pub fn new() -> Self {
        let fc = 0.25 * 0.9;
        let mid = (TAPS - 1) as f32 / 2.0;
        let mut taps = [0.0f32; TAPS];
        for (i, t) in taps.iter_mut().enumerate() {
            let x = i as f32 - mid;
            let sinc = (2.0 * std::f32::consts::PI * fc * x).sin() / (std::f32::consts::PI * x);
            let p = 2.0 * std::f32::consts::PI * i as f32 / (TAPS - 1) as f32;
            let w = 0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos() - 0.01168 * (3.0 * p).cos();
            *t = sinc * w;
        }
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let mut even = [0.0; HALF];
        let mut odd = [0.0; HALF];
        for k in 0..HALF {
            even[k] = 2.0 * taps[2 * k];
            odd[k] = 2.0 * taps[2 * k + 1];
        }
        Self { even, odd, taps, up: [0.0; HALF * 2], up_pos: 0, down: [0.0; TAPS * 2], down_pos: 0 }
    }

    #[inline]
    pub fn up(&mut self, x: f32) -> [f32; 2] {
        self.up_pos = if self.up_pos == 0 { HALF - 1 } else { self.up_pos - 1 };
        self.up[self.up_pos] = x;
        self.up[self.up_pos + HALF] = x;
        let h = &self.up[self.up_pos..self.up_pos + HALF];
        [dot(&self.even, h), dot(&self.odd, h)]
    }

    #[inline]
    pub fn down(&mut self, s: [f32; 2]) -> f32 {
        for x in s {
            self.down_pos = if self.down_pos == 0 { TAPS - 1 } else { self.down_pos - 1 };
            self.down[self.down_pos] = x;
            self.down[self.down_pos + TAPS] = x;
        }
        dot(&self.taps, &self.down[self.down_pos..self.down_pos + TAPS])
    }

    pub fn reset(&mut self) {
        self.up.fill(0.0);
        self.down.fill(0.0);
    }
}
