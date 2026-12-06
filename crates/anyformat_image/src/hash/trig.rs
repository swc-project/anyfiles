//! `sin` and `cos` with the same results on every target.
//!
//! The libm of each platform rounds some results differently in the last
//! bit: glibc, the musl-based libm of WebAssembly, and the libms of macOS
//! and Windows. The hashes compare floating-point values, so one bit can
//! change a hash. The functions here compute the correctly rounded result
//! in double-double arithmetic, which is the same on every target.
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

/// The correctly rounded sine and cosine of `x`, for `|x| <= 64`.
fn sin_cos(x: f64) -> (f64, f64) {
    debug_assert!(x.abs() <= 64.0);
    let k = (x * std::f64::consts::FRAC_2_PI).round();
    let r = Dd(x, 0.0)
        .sub_exact(k * PIO2_1)
        .sub_exact(k * PIO2_2)
        .sub_exact(k * PIO2_3)
        .sub_exact(k * PIO2_3T);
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
        None => sin_cos(x).0,
    }
}

/// The cosine of `x` (`|x| <= 64`), as [`sin`] computes the sine.
pub(crate) fn cos(x: f64) -> f64 {
    match glibc_result(x) {
        Some((_, cos)) => cos,
        None => sin_cos(x).1,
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
}
