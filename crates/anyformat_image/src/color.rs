//! Color conversions that the encoders share.

use fearless_simd::{Level, Simd, dispatch};

/// The default background color of an output without alpha.
pub(crate) const WHITE: [u8; 3] = [255, 255, 255];

/// Blends a color channel with the background as pngjs does:
/// `round((1 - a) * background + a * color)` with `a = alpha / 255`.
#[inline(always)]
fn blend(color: u8, alpha: f64, background: u8) -> u8 {
    byte_of_integer(
        ((1.0 - alpha) * f64::from(background) + alpha * f64::from(color))
            .round()
            .clamp(0.0, 255.0),
    )
}

/// Converts `value`, an integer from 0 to 255, to a byte.
///
/// On x86, `value as u8` gives the same result, but x86 has no saturating
/// conversion instruction, and the compiler does not vectorize the
/// saturation. The sum `value + 2^52` is exact, and the low bits of its
/// mantissa hold `value`. Other targets, for example AArch64 and
/// WebAssembly, have saturating conversion instructions, so `as` is
/// smaller there.
#[inline(always)]
pub(crate) fn byte_of_integer(value: f64) -> u8 {
    if cfg!(any(target_arch = "x86", target_arch = "x86_64")) {
        (value + 4_503_599_627_370_496.0).to_bits() as u8
    } else {
        value as u8
    }
}

/// The gray value of pngjs: `trunc((r + g + b) / 3)`.
pub(crate) const fn gray(r: u8, g: u8, b: u8) -> u8 {
    ((r as u16 + g as u16 + b as u16) / 3) as u8
}

/// Blends RGBA pixels with `background` and removes the alpha channel.
/// Returns RGB samples, or gray samples when `gray_output` is true.
pub(crate) fn flatten(rgba: &[u8], background: [u8; 3], gray_output: bool) -> Vec<u8> {
    let samples = if gray_output { 1 } else { 3 };
    let mut out = vec![0; rgba.len() / 4 * samples];
    if gray_output {
        dispatch!(Level::new(), simd => flatten_gray(simd, rgba, background, &mut out));
    } else {
        dispatch!(Level::new(), simd => flatten_rgb(simd, rgba, background, &mut out));
    }
    out
}

// `dispatch!` compiles the loops below for each SIMD level of the CPU, and
// the compiler vectorizes them. Each value is calculated with the same
// operations on each level, so the results are the same.

/// Blends one RGBA pixel with `background`.
#[inline(always)]
fn blend_pixel(pixel: [u8; 4], background: [u8; 3]) -> [u8; 3] {
    let alpha = f64::from(pixel[3]) / 255.0;
    [
        blend(pixel[0], alpha, background[0]),
        blend(pixel[1], alpha, background[1]),
        blend(pixel[2], alpha, background[2]),
    ]
}

/// The RGB loop of [`flatten`].
#[inline(always)]
fn flatten_rgb<S: Simd>(_simd: S, rgba: &[u8], background: [u8; 3], out: &mut [u8]) {
    for (out, pixel) in out
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        *out = blend_pixel(*pixel, background);
    }
}

/// The gray loop of [`flatten`].
#[inline(always)]
fn flatten_gray<S: Simd>(_simd: S, rgba: &[u8], background: [u8; 3], out: &mut [u8]) {
    for (out, pixel) in out.iter_mut().zip(rgba.as_chunks::<4>().0) {
        let [r, g, b] = blend_pixel(*pixel, background);
        *out = gray(r, g, b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_each_byte() {
        for value in 0..=255u8 {
            assert_eq!(byte_of_integer(f64::from(value)), value);
        }
    }

    #[test]
    fn flatten_matches_the_blend_of_each_pixel() {
        // Every color and alpha, with 3 backgrounds.
        let rgba: Vec<u8> = (0..=255u8)
            .flat_map(|alpha| (0..=255u8).flat_map(move |c| [c, 255 - c, c / 2, alpha]))
            .collect();
        for background in [WHITE, [0, 0, 0], [12, 200, 77]] {
            let rgb = flatten(&rgba, background, false);
            let luma = flatten(&rgba, background, true);
            for ((pixel, rgb), luma) in rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rgb.as_chunks::<3>().0)
                .zip(&luma)
            {
                let alpha = f64::from(pixel[3]) / 255.0;
                let expected: [u8; 3] = std::array::from_fn(|i| {
                    ((1.0 - alpha) * f64::from(background[i]) + alpha * f64::from(pixel[i]))
                        .round()
                        .clamp(0.0, 255.0) as u8
                });
                assert_eq!(*rgb, expected, "{pixel:?}");
                assert_eq!(*luma, gray(expected[0], expected[1], expected[2]));
            }
        }
    }
}
