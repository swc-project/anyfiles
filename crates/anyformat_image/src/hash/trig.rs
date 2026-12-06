//! `sin` and `cos` with the same results on every target.
//!
//! The libm of each platform rounds some results differently in the last
//! bit: glibc, the musl-based libm of WebAssembly, and the libms of macOS
//! and Windows. The hashes compare floating-point values, so one bit can
//! change a hash. The functions here compute the correctly rounded result
//! in double-double arithmetic, which is the same on every target.
//!
//! A fast evaluation with a known error bound runs first. When every value
//! within the error bound rounds to the same `f64`, that `f64` is the
//! correctly rounded result. Otherwise, a slower evaluation with more terms
//! computes the result. Both evaluations give the same results.
//!
//! SciPy computes the DCT twiddles with the `sin` and `cos` of glibc. For a
//! few of these arguments, glibc does not return the correctly rounded
//! result. `glibc_trig.rs` lists the results of glibc 2.39 on x86-64 for
//! these arguments, so that the DCT gives the same bits as SciPy on the
//! reference platform. glibc selects another implementation of `sin` and
//! `cos` for a CPU without FMA. The table holds the results of the FMA
//! implementation. `tests/fixtures/imagehash/generate.py` makes that
//! file.

#[path = "glibc_trig.rs"]
mod glibc;

/// The results of glibc for `x`: the sine and the cosine.
fn glibc_result(x: f64) -> Option<(f64, f64)> {
    let bits = x.to_bits();
    glibc::TABLE
        .binary_search_by_key(&bits, |entry| entry.0)
        .ok()
        .map(|index| {
            let (_, sin, cos) = glibc::TABLE[index];
            (f64::from_bits(sin), f64::from_bits(cos))
        })
}

/// A double-double number: `hi + lo` with `|lo| <= ulp(hi) / 2`.
#[derive(Clone, Copy, Debug)]
struct Dd(f64, f64);

#[inline]
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    (s, (a - (s - bb)) + (b - bb))
}

#[inline]
fn quick_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    Dd(s, b - (s - a))
}

/// Splits `a` into two halves of 26 bits (Dekker), without FMA.
#[inline]
fn split(a: f64) -> (f64, f64) {
    let c = 134_217_729.0 * a;
    let hi = c - (c - a);
    (hi, a - hi)
}

#[inline]
fn two_prod(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
}

impl Dd {
    fn add(self, other: Self) -> Self {
        let (s, e) = two_sum(self.0, other.0);
        quick_two_sum(s, e + self.1 + other.1)
    }

    fn sub_exact(self, value: f64) -> Self {
        let (s, e) = two_sum(self.0, -value);
        quick_two_sum(s, e + self.1)
    }

    fn mul(self, other: Self) -> Self {
        let (p, e) = two_prod(self.0, other.0);
        quick_two_sum(p, e + (self.0 * other.1 + self.1 * other.0))
    }

    fn div_f64(self, value: f64) -> Self {
        let q = self.0 / value;
        let (p, e) = two_prod(q, value);
        let r = (self.0 - p - e + self.1) / value;
        quick_two_sum(q, r)
    }

    fn neg(self) -> Self {
        Self(-self.0, -self.1)
    }
}

/// The sine and the cosine of `r`, for `|r| <= pi / 4`, by Taylor series.
fn sin_cos_reduced(r: Dd) -> (Dd, Dd) {
    let r2 = r.mul(r);
    let mut sin = r;
    let mut cos = Dd(1.0, 0.0);
    let mut sin_term = r;
    let mut cos_term = Dd(1.0, 0.0);
    // (pi/4)^31 / 31! is far below 2^-110.
    for k in 1..=15u32 {
        let k = f64::from(k);
        sin_term = sin_term.mul(r2).div_f64(2.0 * k * (2.0 * k + 1.0)).neg();
        cos_term = cos_term.mul(r2).div_f64((2.0 * k - 1.0) * (2.0 * k)).neg();
        sin = sin.add(sin_term);
        cos = cos.add(cos_term);
    }
    (sin, cos)
}

/// pi/2 in four parts (fdlibm). The first three parts have 33 bits, so
/// their products with a small integer are exact.
const PIO2_1: f64 = f64::from_bits(0x3FF9_21FB_5440_0000);
const PIO2_2: f64 = f64::from_bits(0x3DD0_B461_1A60_0000);
const PIO2_3: f64 = f64::from_bits(0x3BA3_198A_2E00_0000);
const PIO2_3T: f64 = f64::from_bits(0x397B_839A_2520_49C1);

/// Reduces `x` (`|x| <= 64`) to `r = x - k * pi / 2` with `|r| <= pi / 4`
/// (a little more after the rounding of `k`). Returns `r` and `k`.
fn reduce(x: f64) -> (Dd, f64) {
    debug_assert!(x.abs() <= 64.0);
    let k = (x * std::f64::consts::FRAC_2_PI).round();
    let r = Dd(x, 0.0)
        .sub_exact(k * PIO2_1)
        .sub_exact(k * PIO2_2)
        .sub_exact(k * PIO2_3)
        .sub_exact(k * PIO2_3T);
    (r, k)
}

/// `1 / 6`, `1 / 120`, `1 / 24`, and `1 / 720` as double-double numbers.
const INV_6: Dd = Dd(
    f64::from_bits(0x3FC5_5555_5555_5555),
    f64::from_bits(0x3C65_5555_5555_5555),
);
const INV_120: Dd = Dd(
    f64::from_bits(0x3F81_1111_1111_1111),
    f64::from_bits(0x3C01_1111_1111_1111),
);
const INV_24: Dd = Dd(
    f64::from_bits(0x3FA5_5555_5555_5555),
    f64::from_bits(0x3C45_5555_5555_5555),
);
const INV_720: Dd = Dd(
    f64::from_bits(0x3F56_C16C_16C1_6C17),
    f64::from_bits(0xBBEF_49F4_9F49_F49F),
);

/// An upper bound of the relative error of [`sin_reduced_fast`] and
/// [`cos_reduced_fast`]. The `f64` tail of the series gives the largest
/// part, about 2^-65 for the sine and 2^-69 for the cosine. The truncation
/// of the series and the double-double operations add less than 2^-80. The
/// bound has a margin of more than 16 times.
const FAST_ERROR_BOUND: f64 = 1.0 / (1u64 << 60) as f64;

/// The sine of `r` (`|r| <= pi / 4`): `r * (1 - z / 3! + z^2 / 5! - ...)`
/// with `z = r^2`. The first three terms use double-double arithmetic, and
/// the terms from `z^3 / 7!` to `z^10 / 21!` use `f64`.
fn sin_reduced_fast(r: Dd) -> Dd {
    let z = r.mul(r);
    let zf = z.0;
    let tail = -1.0 / 5040.0
        + zf * (1.0 / 362_880.0
            + zf * (-1.0 / 39_916_800.0
                + zf * (1.0 / 6_227_020_800.0
                    + zf * (-1.0 / 1_307_674_368_000.0
                        + zf * (1.0 / 355_687_428_096_000.0
                            + zf * (-1.0 / 121_645_100_408_832_000.0
                                + zf * (1.0 / 51_090_942_171_709_440_000.0)))))));
    let q = z.mul(Dd(tail, 0.0)).add(INV_120);
    let q = z.mul(q).add(INV_6.neg());
    let q = z.mul(q).add(Dd(1.0, 0.0));
    r.mul(q)
}

/// The cosine of `r` (`|r| <= pi / 4`): `1 - z / 2! + z^2 / 4! - ...` with
/// `z = r^2`. The first four terms use double-double arithmetic, and the
/// terms from `z^4 / 8!` to `z^11 / 22!` use `f64`.
fn cos_reduced_fast(r: Dd) -> Dd {
    let z = r.mul(r);
    let zf = z.0;
    let tail = 1.0 / 40_320.0
        + zf * (-1.0 / 3_628_800.0
            + zf * (1.0 / 479_001_600.0
                + zf * (-1.0 / 87_178_291_200.0
                    + zf * (1.0 / 20_922_789_888_000.0
                        + zf * (-1.0 / 6_402_373_705_728_000.0
                            + zf * (1.0 / 2_432_902_008_176_640_000.0
                                + zf * (-1.0 / 1_124_000_727_777_607_680_000.0)))))));
    let q = z.mul(Dd(tail, 0.0)).add(INV_720.neg());
    let q = z.mul(q).add(INV_24);
    let q = z.mul(q).add(Dd(-0.5, 0.0));
    z.mul(q).add(Dd(1.0, 0.0))
}

/// Rounds `value` to `f64` when every number within the relative error
/// [`FAST_ERROR_BOUND`] of it rounds to the same `f64`. Then that `f64` is
/// the correctly rounded result.
fn round_if_certain(value: Dd) -> Option<f64> {
    let error = value.0.abs() * FAST_ERROR_BOUND;
    let low = value.0 + (value.1 - error);
    let high = value.0 + (value.1 + error);
    (low == high).then_some(low)
}

/// The correctly rounded sine (`cosine == false`) or cosine of `x`
/// (`|x| <= 64`) by a fast evaluation. Returns `None` when the error of the
/// fast evaluation does not allow a certain rounding. Then [`sin_cos`] must
/// compute the result.
fn sin_or_cos_fast(x: f64, cosine: bool) -> Option<f64> {
    if x == 0.0 {
        return None;
    }
    let (r, k) = reduce(x);
    // sin(x) is sin(r), cos(r), -sin(r), -cos(r) for k = 0, 1, 2, 3 (mod 4).
    // cos(x) is cos(r), -sin(r), -cos(r), sin(r).
    let quadrant = (k as i64 + i64::from(cosine)).rem_euclid(4);
    let value = if quadrant % 2 == 0 {
        sin_reduced_fast(r)
    } else {
        cos_reduced_fast(r)
    };
    let value = round_if_certain(value)?;
    Some(if quadrant >= 2 { -value } else { value })
}

/// The correctly rounded sine and cosine of `x`, for `|x| <= 64`.
fn sin_cos(x: f64) -> (f64, f64) {
    let (r, k) = reduce(x);
    let (s, c) = sin_cos_reduced(r);
    // `hi` is the nearest f64 to `hi + lo`.
    let (s, c) = (s.0 + s.1, c.0 + c.1);
    match (k as i64).rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// The sine of `x` (`|x| <= 64`), as glibc 2.39 on x86-64 computes it for
/// the arguments of the DCT, and correctly rounded otherwise.
pub(crate) fn sin(x: f64) -> f64 {
    match glibc_result(x) {
        Some((sin, _)) => sin,
        None => sin_or_cos_fast(x, false).unwrap_or_else(|| sin_cos(x).0),
    }
}

/// The cosine of `x` (`|x| <= 64`), as [`sin`] computes the sine.
pub(crate) fn cos(x: f64) -> f64 {
    match glibc_result(x) {
        Some((_, cos)) => cos,
        None => sin_or_cos_fast(x, true).unwrap_or_else(|| sin_cos(x).1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_known_values() {
        use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, FRAC_PI_4, PI};
        assert_eq!(sin_cos(0.0), (0.0, 1.0));
        // Correctly rounded values, from mpmath with 200 bits.
        assert_eq!(sin_cos(PI / 6.0), (0.49999999999999994, 0.8660254037844387));
        let below = f64::from_bits(FRAC_1_SQRT_2.to_bits() - 1);
        assert_eq!(sin_cos(FRAC_PI_4), (below, FRAC_1_SQRT_2));
        assert_eq!(sin_cos(FRAC_PI_2), (1.0, 6.123233995736766e-17));
        assert_eq!(sin_cos(PI), (1.2246467991473532e-16, -1.0));
        assert_eq!(sin_cos(3.0 * PI), (3.6739403974420594e-16, -1.0));
        assert_eq!(sin_cos(-1.0), (-0.8414709848078965, 0.5403023058681398));
        assert_eq!(sin_cos(9.0), (0.4121184852417566, -0.9111302618846769));
    }

    #[test]
    fn uses_the_glibc_table() {
        let (x, sin_bits, cos_bits) = glibc::TABLE[0];
        let x = f64::from_bits(x);
        assert_eq!(sin(x).to_bits(), sin_bits);
        assert_eq!(cos(x).to_bits(), cos_bits);
        // The table holds only arguments where glibc differs.
        assert!(sin_cos(x) != (f64::from_bits(sin_bits), f64::from_bits(cos_bits)));
    }

    /// Checks that the fast path gives the result of the double-double path
    /// whenever it gives a result, and that it gives a result for most
    /// arguments.
    #[test]
    fn fast_path_agrees_with_the_slow_path() {
        use std::f64::consts::PI;
        let mut arguments = Vec::new();
        // Random arguments in [-64, 64].
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..20_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let unit = (state >> 11) as f64 / (1u64 << 53) as f64;
            arguments.push((unit * 2.0 - 1.0) * 64.0);
        }
        // The arguments of the Lanczos filter of the resize (`pillow.rs`).
        for (in_size, out_size) in [(1023usize, 32usize), (767, 32), (512, 9), (1920, 33)] {
            let scale = in_size as f64 / out_size as f64;
            for xx in 0..out_size {
                let center = (xx as f64 + 0.5) * scale;
                let xmin = (center - 3.0 * scale + 0.5).max(0.0) as usize;
                for x in xmin..(center + 3.0 * scale + 0.5).min(in_size as f64) as usize {
                    let t = (x as f64 - center + 0.5) / scale;
                    arguments.push(t * PI);
                    arguments.push(t / 3.0 * PI);
                }
            }
        }
        let mut fallbacks = 0;
        for &x in &arguments {
            let (sin, cos) = sin_cos(x);
            for (cosine, expected) in [(false, sin), (true, cos)] {
                match sin_or_cos_fast(x, cosine) {
                    Some(value) => assert_eq!(value.to_bits(), expected.to_bits(), "{x:e}"),
                    None => fallbacks += 1,
                }
            }
        }
        assert!(
            fallbacks * 50 < arguments.len() * 2,
            "{fallbacks} fallbacks"
        );
    }
}
