//! Passive treble/mid/bass stack: Yeh & Smith analytic transfer function, bilinear-discretized.

#[derive(Clone, Copy)]
pub struct Parts {
    pub c1: f64,
    pub c2: f64,
    pub c3: f64,
    /// Treble pot.
    pub r1: f64,
    /// Bass pot.
    pub r2: f64,
    /// Mid pot.
    pub r3: f64,
    /// Slope resistor.
    pub r4: f64,
}

pub const FENDER: Parts = Parts { c1: 250e-12, c2: 100e-9, c3: 47e-9, r1: 250e3, r2: 250e3, r3: 10e3, r4: 100e3 };
pub const MARSHALL: Parts = Parts { c1: 470e-12, c2: 22e-9, c3: 22e-9, r1: 220e3, r2: 1e6, r3: 22e3, r4: 33e3 };
pub const MODERN: Parts = Parts { c1: 500e-12, c2: 47e-9, c3: 20e-9, r1: 250e3, r2: 1e6, r3: 25e3, r4: 47e3 };
pub const PRISM: Parts = Parts { c1: 330e-12, c2: 47e-9, c3: 22e-9, r1: 250e3, r2: 1e6, r3: 25e3, r4: 39e3 };

pub struct ToneStack {
    p: Parts,
    c: f64,
    b: [f64; 4],
    a: [f64; 3],
    z: [f64; 3],
}

impl ToneStack {
    pub fn new(p: Parts, fs: f32) -> Self {
        let mut t = Self { p, c: 2.0 * fs as f64, b: [0.0; 4], a: [0.0; 3], z: [0.0; 3] };
        t.set(0.5, 0.5, 0.5);
        t
    }

    /// Knobs 0..1; bass uses an audio taper like the real pot.
    pub fn set(&mut self, treble: f32, mid: f32, bass: f32) {
        let t = (treble as f64).clamp(0.002, 0.998);
        let m = (mid as f64).clamp(0.002, 0.998);
        let bass = (bass as f64).clamp(0.0, 1.0);
        let l = ((10f64.powf(2.0 * bass) - 1.0) / 99.0).clamp(0.002, 0.998);
        let Parts { c1, c2, c3, r1, r2, r3, r4 } = self.p;

        let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
        let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4) - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
        let c123 = c1 * c2 * c3;
        let b3 = l * m * (c123 * r1 * r2 * r3 + c123 * r2 * r3 * r4) - m * m * (c123 * r1 * r3 * r3 + c123 * r3 * r3 * r4)
            + m * (c123 * r1 * r3 * r3 + c123 * r3 * r3 * r4)
            + t * c123 * r1 * r3 * r4
            - t * m * c123 * r1 * r3 * r4
            + t * l * c123 * r1 * r2 * r4;
        let a1 = (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4) + m * c3 * r3 + l * (c1 * r2 + c2 * r2);
        let a2 = m * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
            - m * m * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
            + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
            + (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4 + c1 * c2 * r3 * r4 + c1 * c2 * r1 * r3 + c1 * c3 * r3 * r4 + c2 * c3 * r3 * r4);
        let a3 = l * m * (c123 * r1 * r2 * r3 + c123 * r2 * r3 * r4) - m * m * (c123 * r1 * r3 * r3 + c123 * r3 * r3 * r4)
            + m * (c123 * r3 * r3 * r4 + c123 * r1 * r3 * r3 - c123 * r1 * r3 * r4)
            + l * c123 * r1 * r2 * r4
            + c123 * r1 * r3 * r4;

        let c = self.c;
        let (c2_, c3_) = (c * c, c * c * c);
        let bz = [
            b1 * c + b2 * c2_ + b3 * c3_,
            b1 * c - b2 * c2_ - 3.0 * b3 * c3_,
            -b1 * c - b2 * c2_ + 3.0 * b3 * c3_,
            -b1 * c + b2 * c2_ - b3 * c3_,
        ];
        let az = [
            1.0 + a1 * c + a2 * c2_ + a3 * c3_,
            3.0 + a1 * c - a2 * c2_ - 3.0 * a3 * c3_,
            3.0 - a1 * c - a2 * c2_ + 3.0 * a3 * c3_,
            1.0 - a1 * c + a2 * c2_ - a3 * c3_,
        ];
        let inv = 1.0 / az[0];
        self.b = [bz[0] * inv, bz[1] * inv, bz[2] * inv, bz[3] * inv];
        self.a = [az[1] * inv, az[2] * inv, az[3] * inv];
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0].mul_add(x, self.z[0]);
        self.z[0] = self.b[1].mul_add(x, (-self.a[0]).mul_add(y, self.z[1]));
        self.z[1] = self.b[2].mul_add(x, (-self.a[1]).mul_add(y, self.z[2]));
        self.z[2] = self.b[3].mul_add(x, -self.a[2] * y);
        y as f32
    }

    pub fn reset(&mut self) {
        self.z = [0.0; 3];
    }
}
