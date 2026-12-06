//! The quality of a quantized image, on the MSE unit of libimagequant.
//!
//! The formulas are anyfiles's own (design section 5 "Quality"); they port
//! no reference code.

use super::color::Color;

/// The exponent of the quality curve.
const EXPONENT: f64 = 1.1;

/// The factor of the MSE in the quality curve.
const FACTOR: f64 = 4.3;

/// Quality 20 is the end of the power curve: `MSE20 = 80^1.1 / 4.3`.
fn mse20() -> f64 {
    80f64.powf(EXPONENT) / FACTOR
}

/// Returns the color with r, g, and b premultiplied by alpha, from 0 to 255.
fn premultiplied(color: Color) -> [f64; 4] {
    let [r, g, b, a] = color.to_f64();
    [r * a / 255.0, g * a / 255.0, b * a / 255.0, a]
}

/// Returns the mean squared error of a remapped image: for each pixel, the
/// sum of the squared differences of r, g, b, and a, premultiplied by alpha,
/// in units of 0 to 255, divided by 6, then the mean over the pixels.
/// `indices[i]` is the palette index of `original[i]`.
///
/// An index that is not in `palette` counts as `(0, 0, 0, 0)`. Returns 0 for
/// no pixels.
pub(crate) fn mse(original: &[Color], palette: &[Color], indices: &[u32]) -> f64 {
    let premultiplied_palette: Vec<[f64; 4]> = palette.iter().copied().map(premultiplied).collect();
    let mut sum = 0.0;
    let mut count = 0usize;
    for (pixel, index) in original.iter().zip(indices) {
        let p = premultiplied(*pixel);
        let q = usize::try_from(*index)
            .ok()
            .and_then(|index| premultiplied_palette.get(index))
            .copied()
            .unwrap_or([0.0; 4]);
        let d: f64 = (0..4).map(|c| (p[c] - q[c]) * (p[c] - q[c])).sum();
        sum += d / 6.0;
        count += 1;
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// Returns the quality from 0 to 100 of an MSE:
/// `100 - (4.3 * mse)^(1 / 1.1)` up to `MSE20 = 80^1.1 / 4.3`, and
/// `20 * (MSE20 / mse)^2` above it. An MSE of 0 or less gives 100, and an
/// infinite MSE gives 0.
pub fn quality_from_mse(mse: f64) -> f64 {
    if mse <= 0.0 {
        return 100.0;
    }
    let mse20 = mse20();
    if mse <= mse20 {
        100.0 - (FACTOR * mse).powf(1.0 / EXPONENT)
    } else {
        let ratio = mse20 / mse;
        20.0 * ratio * ratio
    }
}

/// Returns the largest MSE that reaches `quality`, the inverse of
/// [`quality_from_mse`]. Quality 100 or more gives 0, and quality 0 or less
/// gives infinity.
pub fn mse_from_quality(quality: f64) -> f64 {
    if quality >= 100.0 {
        0.0
    } else if quality >= 20.0 {
        (100.0 - quality).powf(EXPONENT) / FACTOR
    } else if quality > 0.0 {
        mse20() / (quality / 20.0).sqrt()
    } else if quality <= 0.0 {
        f64::INFINITY
    } else {
        // NaN.
        quality
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mse_is_premultiplied_and_divided_by_6() {
        let palette = [Color::rgb(0, 0, 0), Color::new(255, 255, 255, 0)];
        // (255^2) / 6.
        assert_eq!(mse(&[Color::rgb(255, 0, 0)], &palette, &[0]), 10837.5);
        // The r, g, and b of a pixel with alpha 128 count 128 each, and its
        // palette color with alpha 0 counts 0: 4 * 128^2 / 6.
        let half = Color::new(255, 255, 255, 128);
        assert_eq!(mse(&[half], &palette, &[1]), 65536.0 / 6.0);
        // The mean of the two pixels.
        let both = mse(&[Color::rgb(255, 0, 0), half], &palette, &[0, 1]);
        assert_eq!(both, (10837.5 + 65536.0 / 6.0) / 2.0);
        // The r, g, and b hidden by alpha 0 do not count.
        let hidden = [Color::new(9, 200, 77, 0)];
        assert_eq!(mse(&hidden, &[Color::TRANSPARENT], &[0]), 0.0);
        assert_eq!(mse(&[], &palette, &[]), 0.0);
        // An index outside the palette counts as (0, 0, 0, 0).
        assert_eq!(
            mse(&[Color::new(0, 0, 0, 6)], &palette, &[7]),
            1.0 * 36.0 / 6.0
        );
    }

    #[test]
    fn quality_follows_the_curve() {
        let mse20 = 28.835702093922563;
        assert_eq!(super::mse20(), mse20);
        assert_eq!(quality_from_mse(0.0), 100.0);
        assert_eq!(quality_from_mse(-1.0), 100.0);
        // (4.3 * 10^1.1 / 4.3)^(1 / 1.1) = 10.
        assert!((quality_from_mse(10f64.powf(1.1) / 4.3) - 90.0).abs() < 1e-12);
        assert!((quality_from_mse(mse20) - 20.0).abs() < 1e-12);
        // 20 * (1 / 2)^2.
        assert_eq!(quality_from_mse(2.0 * mse20), 5.0);
        assert_eq!(quality_from_mse(f64::INFINITY), 0.0);
        // The curve is continuous and decreasing at MSE20.
        let below = quality_from_mse(mse20 * (1.0 - 1e-12));
        let above = quality_from_mse(mse20 * (1.0 + 1e-12));
        assert!(below > above && below - above < 1e-9);
    }

    #[test]
    fn mse_from_quality_is_the_inverse() {
        assert_eq!(mse_from_quality(100.0), 0.0);
        assert_eq!(mse_from_quality(120.0), 0.0);
        assert_eq!(mse_from_quality(0.0), f64::INFINITY);
        assert!((mse_from_quality(90.0) - 10f64.powf(1.1) / 4.3).abs() < 1e-12);
        assert_eq!(mse_from_quality(5.0), 2.0 * 28.835702093922563);
        assert!(mse_from_quality(f64::NAN).is_nan());
        for i in 1..=1000 {
            let quality = f64::from(i) / 10.0;
            let round_trip = quality_from_mse(mse_from_quality(quality));
            assert!(
                (round_trip - quality).abs() <= 1e-9,
                "{quality} {round_trip}"
            );
        }
    }
}
