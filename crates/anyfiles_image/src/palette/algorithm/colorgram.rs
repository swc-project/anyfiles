// Port of colorgram.py 1.2.0 colorgram/colorgram.py (MIT, Copyright (c) 2016 Samuel Messner),
// which ports colorgram.js 0.2.0 (MIT, Copyright (c) Jan Forst).

//! The buckets of colorgram.py 1.2.0.
//!
//! Each pixel goes to one of 64 buckets by the top two bits of its luma, its
//! hue, and its lightness. The color of a bucket is the floor of the mean of
//! its pixels. colorgram.js 0.2.0 computes the hue in floating point, but its
//! top two bits are the same for every r, g, and b.

use fearless_simd::{Level, Simd};

use super::BuildInput;
use super::exact::sort_by_population;
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::simd::dispatch;

/// The number of buckets.
const BUCKETS: usize = 64;
const LUMA_BOUNDARY: u8 = 1 << 6;

/// Returns `0bBYYhhll`, where `YY`, `hh`, and `ll` hold the luma, hue, and
/// lightness buckets. `B` marks an exact luma threshold.
#[inline(always)]
fn bucket(pixel: Color) -> u8 {
    let (r, g, b) = (i32::from(pixel.r), i32::from(pixel.g), i32::from(pixel.b));
    let most = r.max(g).max(b);
    let least = r.min(g).min(b);
    let chroma = most - least;
    // Compare the numerator before both divisions. The hue bucket increases
    // at 64, 128, and 192. Gray has chroma zero and always uses hue bucket zero.
    let hue_numerator = if most == r {
        (g - b) * 255 + if g < b { 1530 * chroma } else { 0 }
    } else if most == g {
        (b - r) * 255 + 510 * chroma
    } else {
        (r - g) * 255 + 1020 * chroma
    };
    let hue = if chroma == 0 {
        0
    } else {
        u8::from(hue_numerator >= 384 * chroma)
            + u8::from(hue_numerator >= 768 * chroma)
            + u8::from(hue_numerator >= 1152 * chroma)
    };
    // Scale the luma formula by 10,000 so all lanes use integer arithmetic.
    // Away from a threshold the smallest possible difference is 1 / 10,000.
    // Only exact thresholds can round down to another bucket in colorgram.py.
    let luma = r * 2126 + g * 7152 + b * 722;
    let boundary = (luma == 640_000) | (luma == 1_280_000) | (luma == 1_920_000);
    let luma =
        u8::from(luma >= 640_000) + u8::from(luma >= 1_280_000) + u8::from(luma >= 1_920_000);
    let lightness = ((most + least) >> 7) as u8;
    (u8::from(boundary) * LUMA_BOUNDARY) | (luma << 4) | (hue << 2) | lightness
}

// Keep the scalar histogram outside the fixed-size loop compiled for each
// SIMD level. The extra pixel lets the compiler vectorize RGB loads without
// reading beyond the last color when it skips the alpha channel.
const BLOCK: usize = 257;

#[inline(always)]
fn classify_block<S: Simd>(_simd: S, pixels: &[Color; BLOCK], bins: &mut [u8; BLOCK]) {
    for (bin, &pixel) in bins.iter_mut().zip(pixels) {
        *bin = bucket(pixel);
    }
}

fn adjust_luma(bin: u8, pixel: Color) -> u8 {
    if bin & LUMA_BOUNDARY == 0 {
        return bin;
    }
    let bin = bin ^ LUMA_BOUNDARY;
    let luma =
        f64::from(pixel.r) * 0.2126 + f64::from(pixel.g) * 0.7152 + f64::from(pixel.b) * 0.0722;
    let threshold = f64::from((bin >> 4) * 64);
    bin - 16 * u8::from(luma < threshold)
}

fn add_pixel(sums: &mut [[u64; 4]; BUCKETS], bin: u8, pixel: Color) {
    let bin = adjust_luma(bin, pixel);
    let sum = &mut sums[usize::from(bin)];
    sum[0] += u64::from(pixel.r);
    sum[1] += u64::from(pixel.g);
    sum[2] += u64::from(pixel.b);
    sum[3] += 1;
}

/// Builds the palette: up to `input.colors` buckets, by count, largest
/// first, with ties in ascending bucket order. The population of a color is
/// the count of its bucket. The alpha of the samples is ignored.
pub(crate) fn build(input: &BuildInput<'_>) -> Result<Vec<PaletteColor>, ImageError> {
    let mut sums = [[0_u64; 4]; BUCKETS];
    let level = Level::new();
    let mut bins = [0; BLOCK];
    for image in input.images {
        let (blocks, tail) = image.pixels.as_chunks::<BLOCK>();
        for pixels in blocks {
            dispatch!(level, simd => classify_block(simd, pixels, &mut bins));
            for (&bin, &pixel) in bins.iter().zip(pixels) {
                add_pixel(&mut sums, bin, pixel);
            }
        }
        for &pixel in tail {
            add_pixel(&mut sums, bucket(pixel), pixel);
        }
    }
    let mut colors: Vec<PaletteColor> = sums
        .iter()
        .filter(|sum| sum[3] > 0)
        .map(|&[r, g, b, count]| {
            // The floor of the mean is at most 255.
            let mean = |sum: u64| u8::try_from(sum / count).unwrap_or(u8::MAX);
            PaletteColor::new(Color::rgb(mean(r), mean(g), mean(b)), count)
        })
        .collect();
    // A stable sort keeps the bucket order of equal counts, as the stable
    // sorts of colorgram.py and colorgram.js.
    sort_by_population(&mut colors);
    colors.truncate(usize::try_from(input.colors).unwrap_or(usize::MAX));
    Ok(colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::distance::ColorDistance;
    use crate::palette::sample::Sample;
    use crate::palette::test_support::{Kind, test_image};

    fn run(images: &[Sample], colors: u32) -> Vec<PaletteColor> {
        build(&BuildInput {
            images,
            colors,
            alpha: false,
            distance: ColorDistance::default(),
        })
        .unwrap()
    }

    fn image(name: &str) -> Sample {
        match name {
            "P1" => test_image(1, 64, 64, Kind::Photo),
            "P2" => test_image(2, 200, 150, Kind::Photo),
            "F" => test_image(4, 40, 40, Kind::FewColors),
            "F1" => test_image(5, 8, 8, Kind::FewColors),
            "T" => test_image(6, 1, 1, Kind::Photo),
            "A1" => test_image(7, 64, 64, Kind::Alpha),
            _ => unreachable!(),
        }
    }

    fn format(colors: &[PaletteColor]) -> String {
        colors
            .iter()
            .map(|c| format!("{} {} {} {}", c.color.r, c.color.g, c.color.b, c.population))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `tests/palette-reference/colorgram_buckets.py`: `(images, colors,
    /// "r g b count, ...")`.
    const CASES: &[(&str, u32, &str)] = &[
        (
            "P1",
            12,
            "211 61 162 689, 53 134 60 459, 95 194 143 408, 160 61 112 347, 172 12 89 325, 42 188 116 270, 198 130 163 229, 72 18 46 206, 188 237 211 201, 95 236 165 168, 238 202 222 125, 17 58 37 120",
        ),
        (
            "P1",
            64,
            "211 61 162 689, 53 134 60 459, 95 194 143 408, 160 61 112 347, 172 12 89 325, 42 188 116 270, 198 130 163 229, 72 18 46 206, 188 237 211 201, 95 236 165 168, 238 202 222 125, 17 58 37 120, 38 34 12 92, 18 93 57 89, 235 162 197 86, 212 220 230 46, 163 151 143 43, 32 43 55 41, 107 96 89 36, 233 223 214 35, 82 92 103 32, 151 159 168 28, 86 53 51 4, 188 185 201 4, 130 131 117 3, 141 122 118 2, 120 123 137 2, 199 194 176 2, 63 56 78 1, 77 65 50 1, 214 184 178 1, 107 144 147 1",
        ),
        (
            "P2",
            6,
            "47 127 67 3241, 161 55 100 3120, 37 187 123 3061, 103 193 147 2707, 204 78 141 2497, 204 132 169 2127",
        ),
        ("P2", 1, "47 127 67 3241"),
        (
            "F",
            12,
            "43 187 47 256, 52 80 96 192, 4 24 1 128, 132 128 16 128, 12 114 49 128, 103 102 176 128, 252 44 58 128, 238 114 23 128, 69 189 218 128, 160 220 30 128, 249 171 234 128",
        ),
        (
            "F",
            5,
            "43 187 47 256, 52 80 96 192, 4 24 1 128, 132 128 16 128, 12 114 49 128",
        ),
        ("F1", 12, "165 160 20 64"),
        ("T", 12, "198 192 24 1"),
        (
            "A1",
            12,
            "225 63 131 456, 94 195 143 403, 158 61 112 334, 44 187 116 280, 49 121 83 263, 228 223 82 257, 196 130 164 234, 242 117 55 222, 142 80 24 221, 74 18 49 215, 188 237 211 206, 149 20 84 190",
        ),
        (
            "P1+F",
            12,
            "218 59 146 817, 42 188 82 526, 53 134 60 459, 95 194 143 408, 160 61 112 347, 172 12 89 325, 243 186 228 253, 10 40 18 248, 198 130 163 229, 56 81 97 224, 14 105 52 217, 72 18 46 206",
        ),
    ];

    #[test]
    fn matches_colorgram_py() {
        for &(names, colors, expected) in CASES {
            let images: Vec<Sample> = names.split('+').map(image).collect();
            assert_eq!(format(&run(&images, colors)), expected, "{names} {colors}");
        }
    }

    fn hue_lightness(r: i32, g: i32, b: i32) -> (i32, i32) {
        let most = r.max(g).max(b);
        let least = r.min(g).min(b);
        let l = (most + least) >> 1;
        if most == least {
            return (0, l);
        }
        let diff = most - least;
        let h = if most == r {
            ((g - b) * 255).div_euclid(diff) + if g < b { 1530 } else { 0 }
        } else if most == g {
            ((b - r) * 255).div_euclid(diff) + 510
        } else {
            ((r - g) * 255).div_euclid(diff) + 1020
        };
        (h.div_euclid(6), l)
    }

    #[test]
    fn buckets_match_at_hue_and_luma_boundaries() {
        fn reference(pixel: Color) -> u8 {
            let (r, g, b) = (i32::from(pixel.r), i32::from(pixel.g), i32::from(pixel.b));
            let (h, l) = hue_lightness(r, g, b);
            let luma =
                (f64::from(r) * 0.2126 + f64::from(g) * 0.7152 + f64::from(b) * 0.0722) as i32;
            (((luma >> 6) << 4) | ((h >> 6) << 2) | (l >> 6)) as u8
        }

        let level = Level::new();
        let mut bins = [0; BLOCK];
        for r in 0..=255 {
            for g in 0..=255 {
                let pixels = std::array::from_fn(|i| Color::rgb(r, g, i as u8));
                dispatch!(level, simd => classify_block(simd, &pixels, &mut bins));
                for (&bin, &pixel) in bins.iter().zip(&pixels) {
                    assert_eq!(adjust_luma(bin, pixel), reference(pixel), "{pixel:?}");
                }
            }
        }
    }

    #[test]
    fn hue_matches_colorgram_js_top_bits() {
        // colorgram.js: `h = ((g - b) / d + (g < b ? 6 : 0)) / 6 * 255`, and
        // so on, then `h & 192`.
        for r in (0..256).step_by(3) {
            for g in (0..256).step_by(5) {
                for b in 0..256 {
                    let (h, _) = hue_lightness(r, g, b);
                    let max = r.max(g).max(b);
                    let min = r.min(g).min(b);
                    if max == min {
                        continue;
                    }
                    let d = f64::from(max - min);
                    let (r, g, b) = (f64::from(r), f64::from(g), f64::from(b));
                    let mut js = if max as f64 == r {
                        (g - b) / d + if g < b { 6.0 } else { 0.0 }
                    } else if max as f64 == g {
                        (b - r) / d + 2.0
                    } else {
                        (r - g) / d + 4.0
                    };
                    js /= 6.0;
                    assert_eq!((js * 255.0) as i32 & 192, h & 192);
                }
            }
        }
    }

    #[test]
    fn ignores_alpha_and_handles_tiny_inputs() {
        let image = Sample::row(vec![Color::new(10, 20, 30, 0)]);
        assert_eq!(
            run(&[image], 12),
            [PaletteColor::new(Color::rgb(10, 20, 30), 1)]
        );
        assert!(run(&[Sample::default()], 12).is_empty());
    }

    #[test]
    #[ignore = "timing; run in release mode"]
    fn timing() {
        let images = [test_image(9, 1000, 1000, Kind::Photo)];
        let start = std::time::Instant::now();
        let colors = run(&images, 64);
        println!(
            "colorgram: {} colors in {:?}",
            colors.len(),
            start.elapsed()
        );
    }
}
