/// Power-of-two circular buffer with a compile-time length, so masked indexing needs no bounds checks.
pub struct Ring<const L: usize> {
    buf: Box<[f32; L]>,
    pos: usize,
}

impl<const L: usize> Ring<L> {
    pub const LEN: usize = L;
    const MASK: usize = {
        assert!(L.is_power_of_two() && L >= 16);
        L - 1
    };

    pub fn new() -> Self {
        let buf: Box<[f32; L]> = match vec![0.0f32; L].into_boxed_slice().try_into() {
            Ok(b) => b,
            Err(_) => unreachable!(),
        };
        Self { buf, pos: 0 }
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.pos = (self.pos + 1) & Self::MASK;
        self.buf[self.pos] = x;
    }

    #[inline]
    pub fn write(&mut self, xs: &[f32]) {
        let len = xs.len().min(L);
        let start = (self.pos + 1) & Self::MASK;
        let first = len.min(L - start);
        self.buf[start..start + first].copy_from_slice(&xs[..first]);
        self.buf[..len - first].copy_from_slice(&xs[first..len]);
        self.pos = (self.pos + len) & Self::MASK;
    }

    /// Integer delay; 0 = the sample just pushed.
    #[inline]
    pub fn tap(&self, d: usize) -> f32 {
        self.buf[self.pos.wrapping_sub(d) & Self::MASK]
    }

    #[inline]
    pub fn read_linear(&self, d: f32) -> f32 {
        let d = d.clamp(0.0, (L - 3) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let a = self.tap(i);
        a + (self.tap(i + 1) - a) * f
    }

    /// After writing a block of `out.len()` samples, reads it back delayed by a constant `d` (linear
    /// interpolation). Contiguous slices let the compiler vectorise the common no-wrap case.
    #[inline]
    pub fn read_block_const(&self, d: f32, out: &mut [f32]) {
        let len = out.len();
        let d = d.clamp(0.0, (L - len - 3) as f32);
        let i = d as usize;
        let f = d - i as f32;
        let start = self.pos.wrapping_add(L).wrapping_sub(len + i) & Self::MASK;
        if start + len < L {
            let src = &self.buf[start..start + len + 1];
            for n in 0..len {
                out[n] = src[n + 1] + (src[n] - src[n + 1]) * f;
            }
        } else {
            for (n, o) in out.iter_mut().enumerate() {
                let a = self.buf[(start + n + 1) & Self::MASK];
                let b = self.buf[(start + n) & Self::MASK];
                *o = a + (b - a) * f;
            }
        }
    }

    /// Reads `out.len()` consecutive samples starting `back` samples behind the write head, oldest first:
    /// `out[n] = tap(back - n)`. Used to read a whole chunk before it is overwritten (`back >= out.len()`).
    #[inline]
    pub fn read_block_ahead(&self, back: usize, out: &mut [f32]) {
        let len = out.len();
        let start = self.pos.wrapping_sub(back) & Self::MASK;
        if start + len <= L {
            out.copy_from_slice(&self.buf[start..start + len]);
        } else {
            for (n, o) in out.iter_mut().enumerate() {
                *o = self.buf[(start + n) & Self::MASK];
            }
        }
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}
