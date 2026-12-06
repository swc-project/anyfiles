// Port of fdlibm e_atan2.c, s_atan.c, e_exp.c, e_log.c, and s_cbrt.c, as
// in FreeBSD msun. `atan2`, `atan`, and `exp` follow the Rust port in the libm
// crate 0.2.15 (MIT); `log` follows fdlibm, because the libm crate has the
// musl variant, which gives other results. s_cbrt.c was optimized by Bruce
// D. Evans.
//
// ====================================================
// Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
// Copyright (C) 2004 by Sun Microsystems, Inc. All rights reserved.
//
// Developed at SunSoft, a Sun Microsystems, Inc. business.
// Permission to use, copy, modify, and distribute this
// software is freely granted, provided that this notice
// is preserved.
// ====================================================

//! `atan2`, `cbrt`, `exp`, and `log` of fdlibm. V8 implements
//! `Math.atan2`, `Math.cbrt`, `Math.exp`, and `Math.log` with these
//! functions. The results of the Rust
//! standard library (the C library of the system) differ from them in the
//! last bit for about 1% to 15% of the arguments. CIEDE2000 and the
//! Riemersma dithering need the results of V8.

// The constants are the decimal values of fdlibm, which round to the
// intended bits.
#![allow(clippy::excessive_precision)]

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, LOG2_E, PI};

const PI_LO: f64 = 1.224_646_799_147_353_177_2e-16;

const ATAN_HI: [f64; 4] = [
    4.636_476_090_008_060_935_15e-1,
    FRAC_PI_4,
    9.827_937_232_473_290_540_82e-1,
    FRAC_PI_2,
];

const ATAN_LO: [f64; 4] = [
    2.269_877_745_296_168_709_24e-17,
    3.061_616_997_868_383_017_93e-17,
    1.390_331_103_123_099_845_16e-17,
    6.123_233_995_736_766_035_87e-17,
];

const AT: [f64; 11] = [
    3.333_333_333_333_293_180_27e-1,
    -1.999_999_999_987_648_324_76e-1,
    1.428_571_427_250_346_637_11e-1,
    -1.111_111_040_546_235_578_8e-1,
    9.090_887_133_436_506_561_96e-2,
    -7.691_876_205_044_829_994_95e-2,
    6.661_073_137_387_531_206_69e-2,
    -5.833_570_133_790_573_486_45e-2,
    4.976_877_994_615_932_360_17e-2,
    -3.653_157_274_421_691_552_7e-2,
    1.628_582_011_536_578_236_23e-2,
];

/// The high 32 bits of `x`.
fn high_word(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}

/// The low 32 bits of `x`.
fn low_word(x: f64) -> u32 {
    x.to_bits() as u32
}

/// The arctangent of `x`, as fdlibm `atan`.
fn atan(x: f64) -> f64 {
    let mut x = x;
    let mut ix = high_word(x);
    let sign = ix >> 31;
    ix &= 0x7fff_ffff;
    if ix >= 0x4410_0000 {
        // |x| >= 2^66.
        if x.is_nan() {
            return x;
        }
        let z = ATAN_HI[3] + f64::from_bits(0x0380_0000);
        return if sign != 0 { -z } else { z };
    }
    let id = if ix < 0x3fdc_0000 {
        // |x| < 0.4375.
        if ix < 0x3e40_0000 {
            // |x| < 2^-27.
            return x;
        }
        None
    } else {
        x = x.abs();
        if ix < 0x3ff3_0000 {
            // |x| < 1.1875.
            if ix < 0x3fe6_0000 {
                // 7/16 <= |x| < 11/16.
                x = (2.0 * x - 1.0) / (2.0 + x);
                Some(0)
            } else {
                // 11/16 <= |x| < 19/16.
                x = (x - 1.0) / (x + 1.0);
                Some(1)
            }
        } else if ix < 0x4003_8000 {
            // |x| < 2.4375.
            x = (x - 1.5) / (1.0 + 1.5 * x);
            Some(2)
        } else {
            // 2.4375 <= |x| < 2^66.
            x = -1.0 / x;
            Some(3)
        }
    };
    let z = x * x;
    let w = z * z;
    // The odd and the even terms of the sum of AT[i] * z^(i + 1).
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    let Some(id) = id else {
        return x - x * (s1 + s2);
    };
    let z = ATAN_HI[id] - (x * (s1 + s2) - ATAN_LO[id] - x);
    if sign != 0 { -z } else { z }
}

/// The arctangent of `y / x` in the quadrant of `(x, y)`, as fdlibm
/// `atan2` and V8 `Math.atan2`.
pub(crate) fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    let mut ix = high_word(x);
    let lx = low_word(x);
    let mut iy = high_word(y);
    let ly = low_word(y);
    if (ix.wrapping_sub(0x3ff0_0000) | lx) == 0 {
        // x = 1.
        return atan(y);
    }
    // 2 * sign(x) + sign(y).
    let m = ((iy >> 31) & 1) | ((ix >> 30) & 2);
    ix &= 0x7fff_ffff;
    iy &= 0x7fff_ffff;
    if (iy | ly) == 0 {
        // y = 0.
        return match m {
            0 | 1 => y,
            2 => PI,
            _ => -PI,
        };
    }
    if (ix | lx) == 0 {
        // x = 0.
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    if ix == 0x7ff0_0000 {
        // x is infinite.
        return if iy == 0x7ff0_0000 {
            match m {
                0 => PI / 4.0,
                1 => -PI / 4.0,
                2 => 3.0 * PI / 4.0,
                _ => -3.0 * PI / 4.0,
            }
        } else {
            match m {
                0 => 0.0,
                1 => -0.0,
                2 => PI,
                _ => -PI,
            }
        };
    }
    if ix.wrapping_add(64 << 20) < iy || iy == 0x7ff0_0000 {
        // |y / x| > 2^64.
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    let z = if (m & 2 != 0) && iy.wrapping_add(64 << 20) < ix {
        // |y / x| < 2^-64 and x < 0.
        0.0
    } else {
        atan((y / x).abs())
    };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

const HALF: [f64; 2] = [0.5, -0.5];
const LN2_HI: f64 = 6.931_471_803_691_238_164_9e-1;
const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
const INV_LN2: f64 = LOG2_E;
const P1: f64 = 1.666_666_666_666_660_190_37e-1;
const P2: f64 = -2.777_777_777_701_559_338_42e-3;
const P3: f64 = 6.613_756_321_437_934_361_17e-5;
const P4: f64 = -1.653_390_220_546_525_153_9e-6;
const P5: f64 = 4.138_136_797_057_238_460_39e-8;

/// `x * 2^n`, as C `scalbn`.
fn scalbn(x: f64, n: i32) -> f64 {
    let x1p1023 = f64::from_bits(0x7fe0_0000_0000_0000);
    let x1p_1022 = f64::from_bits(0x0010_0000_0000_0000);
    let x1p53 = f64::from_bits(0x4340_0000_0000_0000);
    let mut n = n;
    let mut y = x;
    if n > 1023 {
        y *= x1p1023;
        n -= 1023;
        if n > 1023 {
            y *= x1p1023;
            n = (n - 1023).min(1023);
        }
    } else if n < -1022 {
        // Scale by 2^(-1022 + 53) so that the result is rounded once.
        y *= x1p_1022 * x1p53;
        n += 1022 - 53;
        if n < -1022 {
            y *= x1p_1022 * x1p53;
            n = (n + 1022 - 53).max(-1022);
        }
    }
    // `n` is now from -1022 to 1023.
    y * f64::from_bits(((0x3ff + n) as u64) << 52)
}

/// `e^x`, as fdlibm `exp` and V8 `Math.exp`.
pub(crate) fn exp(x: f64) -> f64 {
    let x1p1023 = f64::from_bits(0x7fe0_0000_0000_0000);
    let mut x = x;
    let mut hx = high_word(x);
    let sign = (hx >> 31) as usize;
    hx &= 0x7fff_ffff;
    if hx >= 0x4086_232b {
        // |x| >= 708.39.
        if x.is_nan() {
            return x;
        }
        if x > 709.782_712_893_383_973_096 {
            return x * x1p1023;
        }
        if x < -745.133_219_101_941_108_42 {
            return 0.0;
        }
    }
    let (hi, lo, k) = if hx > 0x3fd6_2e42 {
        // |x| > 0.5 ln 2.
        let k = if hx >= 0x3ff0_a2b2 {
            // |x| >= 1.5 ln 2. The cast saturates; |x| is less than 746 here.
            (INV_LN2 * x + HALF[sign]) as i32
        } else {
            1 - 2 * sign as i32
        };
        let hi = x - f64::from(k) * LN2_HI;
        let lo = f64::from(k) * LN2_LO;
        x = hi - lo;
        (hi, lo, k)
    } else if hx > 0x3e30_0000 {
        // |x| > 2^-28.
        (x, 0.0, 0)
    } else {
        return 1.0 + x;
    };
    let xx = x * x;
    let c = x - xx * (P1 + xx * (P2 + xx * (P3 + xx * (P4 + xx * P5))));
    let y = 1.0 + (x * c / (2.0 - c) - lo + hi);
    if k == 0 { y } else { scalbn(y, k) }
}

const LG1: f64 = 6.666_666_666_666_735_13e-1;
const LG2: f64 = 3.999_999_999_940_941_908e-1;
const LG3: f64 = 2.857_142_874_366_239_149e-1;
const LG4: f64 = 2.222_219_843_214_978_396e-1;
const LG5: f64 = 1.818_357_216_161_805_012e-1;
const LG6: f64 = 1.531_383_769_920_937_332e-1;
const LG7: f64 = 1.479_819_860_511_658_591e-1;

/// The natural logarithm of `x`, as fdlibm `log` and V8 `Math.log`.
pub(crate) fn log(x: f64) -> f64 {
    let two54 = f64::from_bits(0x4350_0000_0000_0000);
    let mut x = x;
    let mut hx = (x.to_bits() >> 32) as u32 as i32;
    let lx = x.to_bits() as u32;
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        if ((hx & 0x7fff_ffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY;
        }
        if hx < 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= two54;
        hx = (x.to_bits() >> 32) as u32 as i32;
    }
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000f_ffff;
    let i = (hx + 0x95f64) & 0x10_0000;
    let high = (hx | (i ^ 0x3ff0_0000)) as u32;
    x = f64::from_bits((u64::from(high) << 32) | (x.to_bits() & 0xffff_ffff));
    k += i >> 20;
    let f = x - 1.0;
    if (0x000f_ffff & (2 + hx)) < 3 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = f64::from(k);
            return dk * LN2_HI + dk * LN2_LO;
        }
        let r = f * f * (0.5 - 0.333_333_333_333_333_33 * f);
        if k == 0 {
            return f - r;
        }
        let dk = f64::from(k);
        return dk * LN2_HI - ((r - dk * LN2_LO) - f);
    }
    let s = f / (2.0 + f);
    let dk = f64::from(k);
    let z = s * s;
    let mut i = hx - 0x6147a;
    let w = z * z;
    let j = 0x6b851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

/// The cube root, as FreeBSD msun `cbrt` and V8 `Math.cbrt`.
pub(crate) fn cbrt(x: f64) -> f64 {
    // B1 = (1023 - 1023 / 3 - 0.03306235651) * 2^20.
    const B1: u32 = 715_094_163;
    // B2 = (1023 - 1023 / 3 - 54 / 3 - 0.03306235651) * 2^20.
    const B2: u32 = 696_219_795;
    // |1 / cbrt(x) - p(x)| < 2^-23.5.
    const P0: f64 = f64::from_bits(0x3ffe_03e6_0f61_e692);
    const P1: f64 = f64::from_bits(0xbffe_28e0_92f0_2420);
    const P2: f64 = f64::from_bits(0x3ff9_f160_4a49_d6c2);
    const P3: f64 = f64::from_bits(0xbfe8_44cb_bee7_51d9);
    const P4: f64 = f64::from_bits(0x3fc2_b000_d4e4_edd7);

    let bits = x.to_bits();
    let mut hx = (bits >> 32) as u32;
    let low = bits as u32;
    let sign = hx & 0x8000_0000;
    hx ^= sign;
    if hx >= 0x7ff0_0000 {
        // NaN and infinity.
        return x + x;
    }
    // A rough cube root to 5 bits.
    let mut t = if hx < 0x0010_0000 {
        // Zero or subnormal.
        if (hx | low) == 0 {
            return x;
        }
        let t = f64::from_bits(0x4350_0000_u64 << 32) * x;
        let high = (t.to_bits() >> 32) as u32;
        f64::from_bits(u64::from(sign | ((high & 0x7fff_ffff) / 3 + B2)) << 32)
    } else {
        f64::from_bits(u64::from(sign | (hx / 3 + B1)) << 32)
    };
    // A cube root to 23 bits.
    let r = (t * t) * (t / x);
    t *= (P0 + r * (P1 + r * P2)) + ((r * r) * r) * (P3 + r * P4);
    // Round t away from zero to 23 bits.
    t = f64::from_bits(t.to_bits().wrapping_add(0x8000_0000) & 0xffff_ffff_c000_0000);
    // One Newton step to 53 bits, with an error below 0.667 units in the last
    // place.
    let s = t * t;
    let r = x / s;
    let w = t + t;
    let r = (r - t) / (w + r);
    t + t * r
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(x, Math.cbrt(x))` of Node.js 24 as bits, where glibc `cbrt` differs.
    const CBRT: [(u64, u64); 3] = [
        (0x3fd7_c6ed_fad6_e47e, 0x3fe7_011b_33a8_1c17),
        (0x3fda_8a10_accc_cccd, 0x3fe7_dcdb_0e91_cb74),
        (0x3fec_5318_9676_6c6f, 0x3fee_b987_03ba_bec7),
    ];

    #[test]
    fn cbrt_matches_v8() {
        for (x, expected) in CBRT {
            assert_eq!(cbrt(f64::from_bits(x)).to_bits(), expected);
        }
        assert_eq!(cbrt(0.0), 0.0);
        assert_eq!(cbrt(-8.0), -2.0);
        assert_eq!(cbrt(27.0), 3.0);
        assert!(cbrt(5e-320) > 0.0);
        assert!(cbrt(f64::NAN).is_nan());
        assert_eq!(cbrt(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn atan2_has_the_quadrants_of_v8() {
        assert_eq!(atan2(0.0, 1.0), 0.0);
        assert_eq!(atan2(0.0, -1.0), PI);
        assert_eq!(atan2(-0.0, -1.0), -PI);
        assert_eq!(atan2(1.0, 0.0), PI / 2.0);
        assert_eq!(atan2(-1.0, -1.0), -3.0 * PI / 4.0);
        // `Math.atan2(1, 3)` and `Math.atan2(-2, -7)` of Node.js 24.
        assert_eq!(atan2(1.0, 3.0), 0.3217505543966422);
        assert_eq!(atan2(-2.0, -7.0), -2.8632929945846817);
        assert!(atan2(f64::NAN, 1.0).is_nan());
    }

    #[test]
    fn exp_has_the_results_of_v8() {
        assert_eq!(exp(0.0), 1.0);
        // The values of `Math.exp` of Node.js 24.
        assert_eq!(exp(-1.0), 0.36787944117144233);
        assert_eq!(exp(-100.5), 2.256340135917036e-44);
        assert_eq!(exp(1e-30), 1.0);
        assert_eq!(exp(-745.0), 5e-324);
        assert_eq!(exp(709.5), 1.3549863193146328e308);
        assert_eq!(exp(-720.3), 1.5055136071e-313);
        assert_eq!(exp(-800.0), 0.0);
        assert_eq!(exp(f64::INFINITY), f64::INFINITY);
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
        assert!(exp(f64::NAN).is_nan());
        assert_eq!(scalbn(1.0, -1074), f64::from_bits(1));
        assert_eq!(scalbn(1.0, 2000), f64::INFINITY);
    }

    #[test]
    fn log_has_the_results_of_v8() {
        // The values of `Math.log` of Node.js 24.
        assert_eq!(log(16.0), 2.772588722239781);
        assert_eq!(log(2.0), std::f64::consts::LN_2);
        assert_eq!(log(1000.0) / log(2.0), 9.965784284662087);
        assert_eq!(log(1.0000001), 9.999999505838704e-8);
        assert_eq!(log(5e-324), -744.4400719213812);
        assert_eq!(log(0.75), -0.2876820724517809);
        assert_eq!(log(1.0), 0.0);
        assert_eq!(log(0.0), f64::NEG_INFINITY);
        assert!(log(-1.0).is_nan());
        assert_eq!(log(f64::INFINITY), f64::INFINITY);
    }
}
