//! Minimal in-place radix-2 complex FFT with a shared twiddle table (sizes up to `n_max`).

pub struct Fft {
    n_max: usize,
    tw_re: Vec<f32>,
    tw_im: Vec<f32>,
}

impl Fft {
    pub fn new(n_max: usize) -> Self {
        let n_max = n_max.next_power_of_two().max(2);
        let (tw_re, tw_im) = (0..n_max / 2)
            .map(|k| {
                let a = -2.0 * std::f64::consts::PI * k as f64 / n_max as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .unzip();
        Self { n_max, tw_re, tw_im }
    }

    /// Forward transform of `re[..n] + i im[..n]`; `n` is a power of two ≤ `n_max`, otherwise a no-op.
    pub fn forward(&self, re: &mut [f32], im: &mut [f32], n: usize) {
        if n < 2 || !n.is_power_of_two() || n > self.n_max || re.len() < n || im.len() < n {
            return;
        }
        let (re, im) = (&mut re[..n], &mut im[..n]);
        let shift = usize::BITS - n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> shift;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = self.n_max / len;
            for start in (0..n).step_by(len) {
                let (lo_re, hi_re) = re[start..start + len].split_at_mut(half);
                let (lo_im, hi_im) = im[start..start + len].split_at_mut(half);
                for k in 0..half {
                    let wr = self.tw_re[k * step];
                    let wi = self.tw_im[k * step];
                    let xr = hi_re[k] * wr - hi_im[k] * wi;
                    let xi = hi_re[k] * wi + hi_im[k] * wr;
                    hi_re[k] = lo_re[k] - xr;
                    hi_im[k] = lo_im[k] - xi;
                    lo_re[k] += xr;
                    lo_im[k] += xi;
                }
            }
            len <<= 1;
        }
    }
}
