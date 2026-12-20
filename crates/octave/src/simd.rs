//! Four-lane f32 vector: NEON on Apple Silicon (LLVM does not vectorize these loops on its own),
//! a plain lane loop elsewhere.

use std::ops::{Add, Div, Mul, Sub};

pub const SIGN: u32 = 0x8000_0000;

pub use imp::rsqrt;

#[derive(Clone, Copy, Default)]
#[repr(C, align(16))]
pub struct F4(pub [f32; 4]);

#[cfg(target_arch = "aarch64")]
mod imp {
    #![allow(unused_unsafe)]
    use super::F4;
    use std::arch::aarch64::*;

    #[inline(always)]
    fn ld(a: F4) -> float32x4_t {
        // SAFETY: F4 is a 16-byte aligned [f32; 4], layout-identical to float32x4_t.
        unsafe { std::mem::transmute::<F4, float32x4_t>(a) }
    }
    #[inline(always)]
    fn st(v: float32x4_t) -> F4 {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<float32x4_t, F4>(v) }
    }
    #[inline(always)]
    pub fn splat(v: f32) -> F4 {
        st(unsafe { vdupq_n_f32(v) })
    }
    #[inline(always)]
    pub fn sum(a: F4) -> f32 {
        unsafe { vaddvq_f32(ld(a)) }
    }
    #[inline(always)]
    pub fn add(a: F4, b: F4) -> F4 {
        st(unsafe { vaddq_f32(ld(a), ld(b)) })
    }
    #[inline(always)]
    pub fn sub(a: F4, b: F4) -> F4 {
        st(unsafe { vsubq_f32(ld(a), ld(b)) })
    }
    #[inline(always)]
    pub fn mul(a: F4, b: F4) -> F4 {
        st(unsafe { vmulq_f32(ld(a), ld(b)) })
    }
    #[inline(always)]
    pub fn div(a: F4, b: F4) -> F4 {
        st(unsafe { vdivq_f32(ld(a), ld(b)) })
    }
    #[inline(always)]
    pub fn max0(a: F4) -> F4 {
        st(unsafe { vmaxq_f32(ld(a), vdupq_n_f32(0.0)) })
    }
    #[inline(always)]
    pub fn clamp(a: F4, lo: f32, hi: f32) -> F4 {
        st(unsafe { vminq_f32(vmaxq_f32(ld(a), vdupq_n_f32(lo)), vdupq_n_f32(hi)) })
    }
    /// 1/sqrt(a) from the hardware estimate plus `N` Newton steps (2 steps: ~1e-7 relative error).
    #[inline(always)]
    pub fn rsqrt<const N: usize>(a: F4) -> F4 {
        unsafe {
            let x = ld(a);
            let mut y = vrsqrteq_f32(x);
            for _ in 0..N {
                y = vmulq_f32(y, vrsqrtsq_f32(vmulq_f32(x, y), y));
            }
            st(y)
        }
    }
    #[inline(always)]
    pub fn sign_of(a: F4, s: F4) -> F4 {
        unsafe {
            let m = vdupq_n_u32(super::SIGN);
            let r = vorrq_u32(vbicq_u32(vreinterpretq_u32_f32(ld(a)), m), vandq_u32(vreinterpretq_u32_f32(ld(s)), m));
            st(vreinterpretq_f32_u32(r))
        }
    }
    #[inline(always)]
    pub fn flip(a: F4, s: F4) -> F4 {
        unsafe {
            let m = vdupq_n_u32(super::SIGN);
            let r = veorq_u32(vreinterpretq_u32_f32(ld(a)), vandq_u32(vreinterpretq_u32_f32(ld(s)), m));
            st(vreinterpretq_f32_u32(r))
        }
    }
}

#[cfg(not(target_arch = "aarch64"))]
mod imp {
    use super::{F4, SIGN};
    #[inline(always)]
    fn zip(a: F4, b: F4, f: impl Fn(f32, f32) -> f32) -> F4 {
        F4(std::array::from_fn(|j| f(a.0[j], b.0[j])))
    }
    pub fn add(a: F4, b: F4) -> F4 {
        zip(a, b, |x, y| x + y)
    }
    pub fn sub(a: F4, b: F4) -> F4 {
        zip(a, b, |x, y| x - y)
    }
    pub fn mul(a: F4, b: F4) -> F4 {
        zip(a, b, |x, y| x * y)
    }
    pub fn div(a: F4, b: F4) -> F4 {
        zip(a, b, |x, y| x / y)
    }
    pub fn max0(a: F4) -> F4 {
        zip(a, a, |x, _| x.max(0.0))
    }
    pub fn clamp(a: F4, lo: f32, hi: f32) -> F4 {
        zip(a, a, |x, _| x.clamp(lo, hi))
    }
    pub fn rsqrt<const N: usize>(a: F4) -> F4 {
        zip(a, a, |x, _| 1.0 / x.sqrt())
    }
    pub fn splat(v: f32) -> F4 {
        F4([v; 4])
    }
    pub fn sum(a: F4) -> f32 {
        (a.0[0] + a.0[1]) + (a.0[2] + a.0[3])
    }
    pub fn sign_of(a: F4, s: F4) -> F4 {
        zip(a, s, |x, y| f32::from_bits((x.to_bits() & !SIGN) | (y.to_bits() & SIGN)))
    }
    pub fn flip(a: F4, s: F4) -> F4 {
        zip(a, s, |x, y| f32::from_bits(x.to_bits() ^ (y.to_bits() & SIGN)))
    }
}

impl F4 {
    #[inline(always)]
    pub fn splat(v: f32) -> F4 {
        imp::splat(v)
    }
    /// Fast sqrt for x >= 0 via the reciprocal-sqrt estimate (relative error ~1e-5 with one step).
    #[inline(always)]
    pub fn fsqrt(self) -> F4 {
        let x = imp::add(imp::max0(self), F4::splat(1e-30));
        imp::mul(x, imp::rsqrt::<1>(x))
    }
    /// Magnitude of `self` with the sign bit of `s`.
    #[inline(always)]
    pub fn sign_of(self, s: F4) -> F4 {
        imp::sign_of(self, s)
    }
    /// Negates lanes where `s` is negative.
    #[inline(always)]
    pub fn flip(self, s: F4) -> F4 {
        imp::flip(self, s)
    }
    /// Same Padé tanh as `prozess_core::dsp::fast_tanh`.
    #[inline(always)]
    pub fn tanh(self) -> F4 {
        let x = imp::clamp(self, -3.0, 3.0);
        let x2 = x * x;
        x * (x2 + F4::splat(27.0)) / (x2 * 9.0 + F4::splat(27.0))
    }
    pub fn sum(self) -> f32 {
        imp::sum(self)
    }
}

impl Add for F4 {
    type Output = F4;
    #[inline(always)]
    fn add(self, o: F4) -> F4 {
        imp::add(self, o)
    }
}
impl Sub for F4 {
    type Output = F4;
    #[inline(always)]
    fn sub(self, o: F4) -> F4 {
        imp::sub(self, o)
    }
}
impl Mul for F4 {
    type Output = F4;
    #[inline(always)]
    fn mul(self, o: F4) -> F4 {
        imp::mul(self, o)
    }
}
impl Mul<f32> for F4 {
    type Output = F4;
    #[inline(always)]
    fn mul(self, o: f32) -> F4 {
        imp::mul(self, F4::splat(o))
    }
}
impl Div for F4 {
    type Output = F4;
    #[inline(always)]
    fn div(self, o: F4) -> F4 {
        imp::div(self, o)
    }
}

