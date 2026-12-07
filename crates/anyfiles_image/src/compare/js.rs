//! JavaScript number conversions, so that the ports give the same results as
//! pixelmatch.

/// `ToInt32` of JavaScript, as in `x | 0`.
pub(super) fn to_int32(x: f64) -> i32 {
    if !x.is_finite() {
        return 0;
    }
    // Every finite f64 of 2^63 or more is a multiple of 2^32, so the
    // saturating cast to i64 keeps the low 32 bits correct for this range
    // only. pixelmatch uses values far below 2^53. The cast truncates
    // toward zero, as JavaScript does.
    (x as i64) as i32
}

/// The conversion of a JavaScript number to a `Uint8Array` element:
/// truncation toward zero, then modulo 256.
#[cfg(test)]
pub(super) fn to_uint8(x: f64) -> u8 {
    if !x.is_finite() {
        return 0;
    }
    (x as i64).rem_euclid(256) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_like_javascript() {
        assert_eq!(to_int32(3.9), 3);
        assert_eq!(to_int32(-3.9), -3);
        assert_eq!(to_int32(4_294_967_297.0), 1);
        assert_eq!(to_uint8(255.000_002_6), 255);
        assert_eq!(to_uint8(256.5), 0);
        assert_eq!(to_uint8(-1.5), 255);
        assert_eq!(to_uint8(f64::NAN), 0);
    }
}
