// Port of image-q 4.0.0 src/distance and src/conversion/rgb2lab.ts (MIT,
// Copyright 2015-2018 Igor Bezkrovnyi).

//! The color distance formulas of image-q 4.

use super::algorithm::imageq_sort::to_int32 as fast_to_int32;
use super::fdlibm;

/// A color distance formula. The names and the formulas are those of
/// image-q 4.0.0 (`src/distance`), with the default white point
/// `(255, 255, 255, 255)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColorDistance {
    /// The square root of the sum of the squared differences of r, g, b, and
    /// a (`Euclidean`).
    #[default]
    Euclidean,
    /// As `Euclidean`, with the BT.709 weights of r, g, and b
    /// (`EuclideanBT709`).
    EuclideanBt709,
    /// As `EuclideanBt709`, without alpha (`EuclideanBT709NoAlpha`).
    EuclideanBt709NoAlpha,
    /// The sum of the absolute differences (`Manhattan`).
    Manhattan,
    /// As `Manhattan`, with the BT.709 weights (`ManhattanBT709`).
    ManhattanBt709,
    /// As `Manhattan`, with the weights of Nommyde (`ManhattanNommyde`).
    ManhattanNommyde,
    /// CIE94 for textiles (`CIE94Textiles`).
    Cie94Textiles,
    /// CIE94 for graphic arts (`CIE94GraphicArts`).
    Cie94GraphicArts,
    /// CIEDE2000 (`CIEDE2000`).
    Ciede2000,
    /// The low-cost approximation of compuphase (`CMetric`).
    ColorMetric,
    /// The formula of image-q's `PNGQuant` class. It does not reproduce
    /// pngquant or libimagequant.
    Pngquant,
}

impl ColorDistance {
    /// Every formula.
    pub const ALL: &'static [Self] = &[
        Self::Euclidean,
        Self::EuclideanBt709,
        Self::EuclideanBt709NoAlpha,
        Self::Manhattan,
        Self::ManhattanBt709,
        Self::ManhattanNommyde,
        Self::Cie94Textiles,
        Self::Cie94GraphicArts,
        Self::Ciede2000,
        Self::ColorMetric,
        Self::Pngquant,
    ];

    /// Returns the stable identifier of the formula, for example
    /// `"euclidean-bt709"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Euclidean => "euclidean",
            Self::EuclideanBt709 => "euclidean-bt709",
            Self::EuclideanBt709NoAlpha => "euclidean-bt709-noalpha",
            Self::Manhattan => "manhattan",
            Self::ManhattanBt709 => "manhattan-bt709",
            Self::ManhattanNommyde => "manhattan-nommyde",
            Self::Cie94Textiles => "cie94-textiles",
            Self::Cie94GraphicArts => "cie94-graphic-arts",
            Self::Ciede2000 => "ciede2000",
            Self::ColorMetric => "color-metric",
            Self::Pngquant => "pngquant",
        }
    }

    /// Returns the formula with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    /// Returns the channel weights and whether the formula is Euclidean
    /// (`true`) or Manhattan (`false`), or `None` for non-linear formulas.
    pub(crate) const fn linear_weights(self) -> Option<([f64; 4], bool)> {
        match self {
            Self::Euclidean => Some(([1.0, 1.0, 1.0, 1.0], true)),
            Self::EuclideanBt709 => Some(([Y_RED, Y_GREEN, Y_BLUE, 1.0], true)),
            Self::EuclideanBt709NoAlpha => Some(([Y_RED, Y_GREEN, Y_BLUE, 0.0], true)),
            Self::Manhattan => Some(([1.0, 1.0, 1.0, 1.0], false)),
            Self::ManhattanBt709 => Some(([Y_RED, Y_GREEN, Y_BLUE, 1.0], false)),
            Self::ManhattanNommyde => Some(([0.4984, 0.8625, 0.2979, 1.0], false)),
            _ => None,
        }
    }

    /// Returns the raw distance between two colors, as image-q
    /// `calculateRaw`. The channels are from 0 to 255 and can have
    /// fractions, for example during dithering.
    pub fn raw(self, a: [f64; 4], b: [f64; 4]) -> f64 {
        if let Some((weights, is_euclidean)) = self.linear_weights() {
            return if is_euclidean {
                euclidean(weights, a, b)
            } else {
                manhattan(weights, a, b)
            };
        }
        let [r1, g1, b1, a1] = a;
        let [r2, g2, b2, a2] = b;
        match self {
            Self::Cie94Textiles | Self::Cie94GraphicArts | Self::Ciede2000 => {
                self.raw_with_lab(a, lab_of(a), b, lab_of(b))
            }
            Self::ColorMetric => {
                let rmean = (r1 + r2) / 2.0;
                let r = r1 - r2;
                let g = g1 - g2;
                let b = b1 - b2;
                // JavaScript `>>` converts its left operand to a 32-bit
                // integer first.
                let d_e = f64::from(to_int32((512.0 + rmean) * r * r) >> 8)
                    + 4.0 * g * g
                    + f64::from(to_int32((767.0 - rmean) * b * b) >> 8);
                let d_a = a2 - a1;
                (d_e + d_a * d_a).sqrt()
            }
            Self::Pngquant => {
                let alphas = a2 - a1;
                pngquant_channel(r1, r2, alphas)
                    + pngquant_channel(g1, g2, alphas)
                    + pngquant_channel(b1, b2, alphas)
            }
            _ => unreachable!(),
        }
    }

    /// Returns true when the formula converts the colors to L*a*b*: the CIE94
    /// and CIEDE2000 formulas.
    pub(crate) const fn uses_lab(self) -> bool {
        matches!(
            self,
            Self::Cie94Textiles | Self::Cie94GraphicArts | Self::Ciede2000
        )
    }

    /// Returns [`raw`](Self::raw) with the L*a*b* colors already converted:
    /// `lab_a` is `lab_of(a)` and `lab_b` is `lab_of(b)`. The result is the
    /// same. For a formula that does not use L*a*b*, the L*a*b* colors are
    /// ignored.
    pub(crate) fn raw_with_lab(self, a: [f64; 4], lab_a: Lab, b: [f64; 4], lab_b: Lab) -> f64 {
        match self {
            Self::Cie94Textiles => {
                cie94(2.0, 0.048, 0.014, 0.25 * 50.0 / 255.0, a, lab_a, b, lab_b)
            }
            Self::Cie94GraphicArts => {
                cie94(1.0, 0.045, 0.015, 0.25 * 100.0 / 255.0, a, lab_a, b, lab_b)
            }
            Self::Ciede2000 => {
                let d_a = (b[3] - a[3]) * CIEDE2000_KA;
                let d_e2 = ciede2000_in_lab(lab_a, lab_b);
                (d_e2 + d_a * d_a).sqrt()
            }
            _ => self.raw(a, b),
        }
    }

    /// Returns a lower bound of the square of
    /// [`raw_with_lab`](Self::raw_with_lab) for the formulas that use
    /// L*a*b*, and 0 for the other formulas. The arguments are the alphas,
    /// the L*a*b* colors, and the chromas `sqrt(a*^2 + b*^2)` of `a` and
    /// `b`. The bound is about 1e-9 relative below the computed value at
    /// least, so that the rounding errors cannot break it.
    ///
    /// Both formulas give `dC^2 + dH^2 >= da^2 + db^2` with the differences
    /// `da` and `db` of a* and b*.
    ///
    /// - CIE94: the square is `(dL / kL)^2 + (dC / (1 + K1 * c1))^2 +
    ///   (dH / (1 + K2 * c1))^2 + dAlpha^2` and `K1 > K2`.
    /// - CIEDE2000: the square is `dE2 + dA^2` with `dE2 = (dL / S_L)^2 +
    ///   x^2 + y^2 + R_T * x * y`, `x = dC' / S_C`, and `y = dH' / S_H`.
    ///   `|R_T| <= 2 * sin(60°) < 1.74`, so `dE2 >= (dL / S_L)^2 + 0.13 *
    ///   (x^2 + y^2)`. `S_L < 1.75` for L* from 0 to 100. `dC'^2 + dH'^2 >=
    ///   da^2 + db^2` because `a' = (1 + G) * a` with `G >= 0`.
    ///   `S_H <= S_C = 1 + 0.045 * (C1' + C2') / 2` because `T < 1.93`, and
    ///   `C' <= 1.5 * C` because `G <= 0.5`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lab_lower_bound(
        self,
        alpha_a: f64,
        lab_a: Lab,
        chroma_a: f64,
        alpha_b: f64,
        lab_b: Lab,
        chroma_b: f64,
    ) -> f64 {
        let d_l = lab_a.l - lab_b.l;
        let d_ab =
            (lab_a.a - lab_b.a) * (lab_a.a - lab_b.a) + (lab_a.b - lab_b.b) * (lab_a.b - lab_b.b);
        let d_alpha = alpha_b - alpha_a;
        let bound = match self {
            Self::Cie94Textiles | Self::Cie94GraphicArts => {
                let (kl, k1, ka) = if self == Self::Cie94Textiles {
                    (2.0, 0.048, 0.25 * 50.0 / 255.0)
                } else {
                    (1.0, 0.045, 0.25 * 100.0 / 255.0)
                };
                let s = 1.0 + k1 * chroma_a;
                (d_l / kl) * (d_l / kl) + d_ab / (s * s) + (d_alpha * ka) * (d_alpha * ka)
            }
            Self::Ciede2000 => {
                let s_c = 1.0 + 0.034 * (chroma_a + chroma_b);
                let d_a = d_alpha * CIEDE2000_KA;
                d_l * d_l / (1.75 * 1.75) + 0.13 * d_ab / (s_c * s_c) + d_a * d_a
            }
            _ => 0.0,
        };
        bound * (1.0 - 1e-9)
    }

    /// Returns the raw distance from `(255, 255, 255, 255)` to
    /// `(0, 0, 0, 0)`, as image-q `_maxDistance`.
    pub fn max(self) -> f64 {
        self.raw([255.0; 4], [0.0; 4])
    }

    /// Returns the raw distance divided by [`max`](Self::max), as image-q
    /// `calculateNormalized`.
    pub fn normalized(self, a: [f64; 4], b: [f64; 4]) -> f64 {
        self.raw(a, b) / self.max()
    }
}

const Y_RED: f64 = 0.2126;
const Y_GREEN: f64 = 0.7152;
const Y_BLUE: f64 = 0.0722;

#[inline]
pub(crate) fn euclidean(k: [f64; 4], a: [f64; 4], b: [f64; 4]) -> f64 {
    let d_r = b[0] - a[0];
    let d_g = b[1] - a[1];
    let d_b = b[2] - a[2];
    let d_a = b[3] - a[3];
    (k[0] * d_r * d_r + k[1] * d_g * d_g + k[2] * d_b * d_b + k[3] * d_a * d_a).sqrt()
}

#[inline]
pub(crate) fn manhattan(k: [f64; 4], a: [f64; 4], b: [f64; 4]) -> f64 {
    let d_r = (b[0] - a[0]).abs();
    let d_g = (b[1] - a[1]).abs();
    let d_b = (b[2] - a[2]).abs();
    let d_a = (b[3] - a[3]).abs();
    k[0] * d_r + k[1] * d_g + k[2] * d_b + k[3] * d_a
}

#[inline]
pub(crate) fn pngquant_channel(x: f64, y: f64, alphas: f64) -> f64 {
    let black = x - y;
    let white = black + alphas;
    black * black + white * white
}

/// The JavaScript `ToInt32` conversion.
#[inline]
pub(crate) fn to_int32(value: f64) -> i32 {
    fast_to_int32(value)
}

/// image-q `inRange0to255`. NaN stays NaN.
fn in_range_0_to_255(n: f64) -> f64 {
    n.clamp(0.0, 255.0)
}

/// A color in CIE L*a*b*.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lab {
    pub(crate) l: f64,
    pub(crate) a: f64,
    pub(crate) b: f64,
}

/// sRGB to L*a*b*, as image-q `rgb2lab`.
pub(crate) fn rgb2lab(r: f64, g: f64, b: f64) -> Lab {
    fn correct_gamma(n: f64) -> f64 {
        if n > 0.04045 {
            ((n + 0.055) / 1.055).powf(2.4)
        } else {
            n / 12.92
        }
    }
    fn pivot(n: f64) -> f64 {
        if n > 0.008856 {
            n.powf(1.0 / 3.0)
        } else {
            7.787 * n + 16.0 / 116.0
        }
    }
    let r = correct_gamma(r / 255.0);
    let g = correct_gamma(g / 255.0);
    let b = correct_gamma(b / 255.0);
    let x = r * 0.4124 + g * 0.3576 + b * 0.1805;
    let y = r * 0.2126 + g * 0.7152 + b * 0.0722;
    let z = r * 0.0193 + g * 0.1192 + b * 0.9505;
    let x = pivot(x / 0.95047);
    let y = pivot(y / 1.0);
    let z = pivot(z / 1.08883);
    Lab {
        l: (116.0 * y - 16.0).max(0.0),
        a: 500.0 * (x - y),
        b: 200.0 * (y - z),
    }
}

/// Returns the L*a*b* color of the r, g, and b of `color`, clamped to 0 to
/// 255 first, as the CIE94 and CIEDE2000 formulas of image-q do.
pub(crate) fn lab_of(color: [f64; 4]) -> Lab {
    rgb2lab(
        in_range_0_to_255(color[0]),
        in_range_0_to_255(color[1]),
        in_range_0_to_255(color[2]),
    )
}

#[allow(clippy::too_many_arguments)]
fn cie94(
    kl: f64,
    k1: f64,
    k2: f64,
    ka: f64,
    a: [f64; 4],
    lab1: Lab,
    b: [f64; 4],
    lab2: Lab,
) -> f64 {
    let d_l = lab1.l - lab2.l;
    let d_a = lab1.a - lab2.a;
    let d_b = lab1.b - lab2.b;
    let c1 = (lab1.a * lab1.a + lab1.b * lab1.b).sqrt();
    let c2 = (lab2.a * lab2.a + lab2.b * lab2.b).sqrt();
    let d_c = c1 - c2;
    let delta_h = d_a * d_a + d_b * d_b - d_c * d_c;
    let delta_h = if delta_h < 0.0 { 0.0 } else { delta_h.sqrt() };
    let d_alpha = (b[3] - a[3]) * ka;
    ((d_l / kl).powi(2)
        + (d_c / (1.0 + k1 * c1)).powi(2)
        + (delta_h / (1.0 + k2 * c1)).powi(2)
        + d_alpha.powi(2))
    .sqrt()
}

const CIEDE2000_KA: f64 = 0.25 * 100.0 / 255.0;

/// `25 ** 7`, exact.
const POW_25_TO_7: f64 = 6_103_515_625.0;

fn degrees_to_radians(n: f64) -> f64 {
    n * (std::f64::consts::PI / 180.0)
}

fn ciede2000_in_lab(lab1: Lab, lab2: Lab) -> f64 {
    let deg360 = degrees_to_radians(360.0);
    let deg180 = degrees_to_radians(180.0);
    let deg30 = degrees_to_radians(30.0);
    let deg6 = degrees_to_radians(6.0);
    let deg63 = degrees_to_radians(63.0);
    let deg275 = degrees_to_radians(275.0);
    let deg25 = degrees_to_radians(25.0);

    let calculate_hp = |b: f64, ap: f64| {
        let hp = fdlibm::atan2(b, ap);
        if hp >= 0.0 { hp } else { hp + deg360 }
    };

    let (l1, a1, b1) = (lab1.l, lab1.a, lab1.b);
    let (l2, a2, b2) = (lab2.l, lab2.a, lab2.b);
    let c1 = (a1 * a1 + b1 * b1).sqrt();
    let c2 = (a2 * a2 + b2 * b2).sqrt();
    let pow_a_c1_c2_to_7 = ((c1 + c2) / 2.0).powf(7.0);
    let g = 0.5 * (1.0 - (pow_a_c1_c2_to_7 / (pow_a_c1_c2_to_7 + POW_25_TO_7)).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = (a1p * a1p + b1 * b1).sqrt();
    let c2p = (a2p * a2p + b2 * b2).sqrt();
    let c1p_c2p = c1p * c2p;

    let h1p = calculate_hp(b1, a1p);
    let h2p = calculate_hp(b2, a2p);
    let h_bar = (h1p - h2p).abs();
    let d_lp = l2 - l1;
    let d_cp = c2p - c1p;
    let d_hp = {
        let dhp = if c1p_c2p == 0.0 {
            0.0
        } else if h_bar <= deg180 {
            h2p - h1p
        } else if h2p <= h1p {
            h2p - h1p + deg360
        } else {
            h2p - h1p - deg360
        };
        2.0 * c1p_c2p.sqrt() * (dhp / 2.0).sin()
    };
    let ahp = {
        let hp_sum = h1p + h2p;
        if c1p_c2p == 0.0 {
            hp_sum
        } else if h_bar <= deg180 {
            hp_sum / 2.0
        } else if hp_sum < deg360 {
            (hp_sum + deg360) / 2.0
        } else {
            (hp_sum - deg360) / 2.0
        }
    };
    let t = 1.0 - 0.17 * (ahp - deg30).cos()
        + 0.24 * (ahp * 2.0).cos()
        + 0.32 * (ahp * 3.0 + deg6).cos()
        - 0.2 * (ahp * 4.0 - deg63).cos();
    let a_cp = (c1p + c2p) / 2.0;
    // V8 computes `x ** 2` as `x * x`.
    let a_lp_minus_50 = (l1 + l2) / 2.0 - 50.0;
    let a_lp_minus_50_square = a_lp_minus_50 * a_lp_minus_50;
    let s_l = 1.0 + (0.015 * a_lp_minus_50_square) / (20.0 + a_lp_minus_50_square).sqrt();
    let s_c = 1.0 + 0.045 * a_cp;
    let s_h = 1.0 + 0.015 * t * a_cp;
    let r_t = {
        let a_cp_to_7 = a_cp.powf(7.0);
        let r_c = 2.0 * (a_cp_to_7 / (a_cp_to_7 + POW_25_TO_7)).sqrt();
        let q = (ahp - deg275) / deg25;
        let delta_theta = deg30 * fdlibm::exp(-(q * q));
        -(2.0 * delta_theta).sin() * r_c
    };
    let d_lp_sl = d_lp / s_l;
    let d_cp_sc = d_cp / s_c;
    let d_hp_sh = d_hp / s_h;
    d_lp_sl.powi(2) + d_cp_sc.powi(2) + d_hp_sh.powi(2) + r_t * d_cp_sc * d_hp_sh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::test_support::XorShift;

    #[test]
    fn names_round_trip() {
        for distance in ColorDistance::ALL {
            assert_eq!(ColorDistance::from_name(distance.as_str()), Some(*distance));
        }
        assert_eq!(ColorDistance::from_name("Euclidean"), None);
    }

    #[test]
    fn euclidean_is_the_square_root() {
        let d = ColorDistance::Euclidean.raw([0.0, 0.0, 0.0, 255.0], [3.0, 4.0, 0.0, 255.0]);
        assert_eq!(d, 5.0);
        assert_eq!(ColorDistance::Euclidean.max(), 510.0);
    }

    #[test]
    fn color_metric_truncates_like_javascript() {
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_int32(4_294_967_297.0), 1);
        assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
        assert_eq!(to_int32(f64::NAN), 0);
    }

    /// The color pairs of `pairs` in `tests/palette-reference/distance.mjs`:
    /// integers, fractions from -25 to 275, grays, and near colors that can
    /// be out of range.
    fn pairs(seed: u32, count: usize) -> Vec<([f64; 4], [f64; 4])> {
        let mut rng = XorShift::new(seed);
        let mut result = Vec::with_capacity(count);
        for i in 0..count {
            let mut byte = || f64::from(rng.next() & 255);
            let p: [f64; 8] = match i % 4 {
                0 => std::array::from_fn(|_| byte()),
                1 => std::array::from_fn(|_| f64::from(rng.next() % 30001) / 100.0 - 25.0),
                2 => {
                    let (v1, a1, v2, a2) = (byte(), byte(), byte(), byte());
                    [v1, v1, v1, a1, v2, v2, v2, a2]
                }
                _ => {
                    let c: [f64; 4] = std::array::from_fn(|_| byte());
                    let d: [f64; 4] =
                        std::array::from_fn(|k| c[k] + f64::from(rng.next() % 7) - 3.0);
                    [c[0], c[1], c[2], c[3], d[0], d[1], d[2], d[3]]
                }
            };
            result.push(([p[0], p[1], p[2], p[3]], [p[4], p[5], p[6], p[7]]));
        }
        result
    }

    /// FNV-1a 64 over the little-endian bits of the values, as `hash` in
    /// `distance.mjs`.
    fn hash(values: impl IntoIterator<Item = f64>) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for value in values {
            for byte in value.to_bits().to_le_bytes() {
                h ^= u64::from(byte);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// The hash of `calculateRaw` on `pairs(1, 4000)`, and `_maxDistance`,
    /// from `distance.mjs`.
    const EXPECTED: [(&str, u64, f64); 11] = [
        ("euclidean", 0x59366b00b334ca5f, 510.0),
        ("euclidean-bt709", 0x0ba1ab1c6a94eaea, 360.62445840513925),
        ("euclidean-bt709-noalpha", 0x3bc65a3dd82a8663, 255.0),
        ("manhattan", 0x1cb57819454abb4e, 1020.0),
        ("manhattan-bt709", 0x70bc4967e4c1d3cf, 510.0),
        ("manhattan-nommyde", 0x5a0928175f0531b8, 677.9939999999999),
        ("cie94-textiles", 0xdd18a236a0c0b01e, 51.53882163816931),
        ("cie94-graphic-arts", 0x6a417d6ac2ed5b45, 103.07764129946189),
        ("ciede2000", 0x6c403f108d2f7709, 103.07764146745897),
        ("color-metric", 0x42dc98bc577176f6, 806.2226739555271),
        ("pngquant", 0x78e093a7d46fa01a, 195075.0),
    ];

    #[test]
    fn formulas_match_image_q() {
        let pairs = pairs(1, 4000);
        for (name, expected_hash, expected_max) in EXPECTED {
            let distance = ColorDistance::from_name(name).unwrap();
            let values = pairs.iter().map(|(a, b)| distance.raw(*a, *b));
            if distance == ColorDistance::Ciede2000 {
                // `Math.sin` and `Math.cos` of V8 differ from those of the
                // system in the last bit for about 1% of the pairs.
                let max = distance.max();
                assert!((max - expected_max).abs() <= 1e-13, "{max}");
                continue;
            }
            assert_eq!(hash(values), expected_hash, "{name}");
            assert_eq!(distance.max().to_bits(), expected_max.to_bits(), "{name}");
        }
    }

    #[test]
    fn ciede2000_is_near_image_q() {
        const SUM: f64 = 129094.42743480849;
        const FIRST: [f64; 8] = [
            98.7960198852264,
            77.22614444159794,
            45.51798872594218,
            0.7601455825410564,
            46.72295747537029,
            61.878652343584264,
            46.980458124434705,
            2.0550866206855014,
        ];
        let pairs = pairs(1, 4000);
        let values: Vec<f64> = pairs
            .iter()
            .map(|(a, b)| ColorDistance::Ciede2000.raw(*a, *b))
            .collect();
        for (value, expected) in values.iter().zip(FIRST) {
            assert!(
                (value - expected).abs() <= expected * 1e-15,
                "{value} {expected}"
            );
        }
        let sum: f64 = values.iter().sum();
        assert!((sum - SUM).abs() <= SUM * 1e-14, "{sum}");
    }
}
