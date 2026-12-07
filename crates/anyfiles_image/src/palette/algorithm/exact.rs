// Behavior of Pillow 13.0.0 `Image.getcolors` (MIT-CMU, Copyright 1997-2011 Secret Labs AB,
// 1995-2011 Fredrik Lundh and contributors, 2010 Jeffrey A. Clark and contributors).

//! The exact colors, as Pillow `getcolors`, sorted by count.
//!
//! The module also holds the fast map of color keys that the Pillow,
//! extcolors, and exact algorithms share.

use super::BuildInput;
use crate::error::ImageError;
use crate::map::U64Map;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::sample::Sample;

/// Returns the key of the r, g, and b of a color.
pub(crate) const fn rgb_key(color: Color) -> u32 {
    (color.r as u32) << 16 | (color.g as u32) << 8 | color.b as u32
}

/// Returns the key of the r, g, b, and a of a color.
pub(crate) const fn rgba_key(color: Color) -> u32 {
    u32::from_be_bytes(color.to_rgba())
}

/// Stable descending sort by `population`, shared across palette modules.
#[inline(never)]
pub(crate) fn sort_by_population(colors: &mut [PaletteColor]) {
    let mut order: Vec<(u64, u32)> = colors
        .iter()
        .enumerate()
        .map(|(i, c)| (!c.population, i as u32))
        .collect();
    order.sort_unstable();
    let copy = colors.to_vec();
    for (slot, &(_, idx)) in colors.iter_mut().zip(&order) {
        *slot = copy[idx as usize];
    }
}

/// The distinct colors of a list of pixels, in first-seen order.
pub(crate) struct Distinct {
    /// The distinct colors.
    pub(crate) colors: Vec<Color>,
    /// The number of pixels of each color.
    pub(crate) counts: Vec<u64>,
    /// The index in `colors` of each pixel, when the caller asks for it.
    pub(crate) of_pixel: Vec<u32>,
}

impl Distinct {
    /// Counts the distinct colors of `images`. When `alpha` is false, only r,
    /// g, and b are keyed and each stored color has alpha 255. With
    /// `keep_index`, [`Self::of_pixel`] holds the index of each pixel.
    #[inline(never)]
    pub(crate) fn from_slices(images: &[&[Color]], alpha: bool, keep_index: bool) -> Self {
        let mut map = U64Map::new();
        let mut colors = Vec::new();
        let mut counts: Vec<u64> = Vec::new();
        let mut of_pixel = Vec::new();
        // The index of the previous pixel. Runs of equal pixels skip the map.
        let mut last: Option<(u32, u32)> = None;
        for &pixels in images {
            for &pixel in pixels {
                let k = if alpha {
                    rgba_key(pixel)
                } else {
                    rgb_key(pixel)
                };
                let index = match last {
                    Some((last_key, index)) if last_key == k => index,
                    _ => {
                        let next = u32::try_from(colors.len()).unwrap_or(u32::MAX);
                        let index = *map.entry_or_insert(u64::from(k), u64::from(next)) as u32;
                        if index == next {
                            colors.push(if alpha { pixel } else { pixel.opaque() });
                            counts.push(0);
                        }
                        last = Some((k, index));
                        index
                    }
                };
                if let Some(count) = counts.get_mut(index as usize) {
                    *count += 1;
                }
                if keep_index {
                    of_pixel.push(index);
                }
            }
        }
        Self {
            colors,
            counts,
            of_pixel,
        }
    }

    /// Counts the distinct colors of `samples`.
    #[inline(never)]
    pub(crate) fn from_samples(samples: &[Sample], alpha: bool) -> Self {
        let slices: Vec<&[Color]> = samples.iter().map(|s| s.pixels.as_slice()).collect();
        Self::from_slices(&slices, alpha, false)
    }
}

/// Builds the palette: the distinct colors of the samples of every image
/// with their counts, sorted by count, largest first, with ties in
/// first-seen order. With alpha, the colors are r, g, b, and a; otherwise
/// r, g, and b with alpha 255. Returns at most `input.colors` colors.
pub(crate) fn build(input: &BuildInput<'_>) -> Result<Vec<PaletteColor>, ImageError> {
    let distinct = Distinct::from_samples(input.images, input.alpha);
    let mut colors: Vec<PaletteColor> = distinct
        .colors
        .iter()
        .zip(&distinct.counts)
        .map(|(&color, &count)| PaletteColor::new(color, count))
        .collect();
    // A stable sort keeps the first-seen order of equal counts.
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

    fn run(images: &[Sample], colors: u32, alpha: bool) -> Vec<PaletteColor> {
        build(&BuildInput {
            images,
            colors,
            alpha,
            distance: ColorDistance::default(),
        })
        .unwrap()
    }

    fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }

    fn summary(colors: &[PaletteColor]) -> (usize, u64, u64) {
        (
            colors.len(),
            fnv(colors.iter().flat_map(|c| c.color.to_rgba())),
            fnv(colors.iter().flat_map(|c| c.population.to_le_bytes())),
        )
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

    /// `tests/palette-reference/pillow_getcolors.py`: `(image, alpha, colors,
    /// length, palette hash, population hash)`.
    const CASES: &[(&str, bool, u32, usize, u64, u64)] = &[
        (
            "P1",
            false,
            2147483647,
            3331,
            0xe792a6696e650778,
            0x0be0c071697b9a85,
        ),
        (
            "P1",
            true,
            2147483647,
            3331,
            0xe792a6696e650778,
            0x0be0c071697b9a85,
        ),
        ("P1", false, 10, 10, 0xdf31d022fd0739d6, 0x3e14fdc7196be864),
        (
            "P2",
            false,
            2147483647,
            23872,
            0xaabb67d726961e85,
            0xbeb786e6bee38457,
        ),
        (
            "F",
            false,
            2147483647,
            12,
            0x875a5c348912e1dd,
            0xa1003601f06219e5,
        ),
        ("F", false, 5, 5, 0xed331efc663224b0, 0x3940bc23dca3b305),
        ("F1", false, 256, 1, 0xebf73c746c23acb9, 0x6779ba74e3ecc205),
        ("T", false, 256, 1, 0xde80a1ae5f6aba52, 0x89cd31291d2aefa4),
        (
            "A1",
            false,
            2147483647,
            3330,
            0x006e5e46bd729bb3,
            0x4912aac1c9c7fcc7,
        ),
        (
            "A1",
            true,
            2147483647,
            3345,
            0x1b67d723619948fd,
            0x7d11724ddbab47ab,
        ),
        ("A1", true, 3, 3, 0xb50639c857298bc1, 0xfe58e379a080b856),
    ];

    #[test]
    fn matches_pillow_getcolors() {
        for &(name, alpha, colors, length, palette, populations) in CASES {
            let result = run(&[image(name)], colors, alpha);
            assert_eq!(
                summary(&result),
                (length, palette, populations),
                "{name} alpha={alpha} colors={colors}"
            );
        }
    }

    #[test]
    fn sorts_by_count_with_ties_in_first_seen_order() {
        let a = Color::rgb(1, 2, 3);
        let b = Color::rgb(4, 5, 6);
        let c = Color::new(1, 2, 3, 0);
        let image = Sample::row(vec![b, a, a, b, c, Color::rgb(9, 9, 9)]);
        let result = run(std::slice::from_ref(&image), 10, true);
        assert_eq!(
            result,
            [
                PaletteColor::new(b, 2),
                PaletteColor::new(a, 2),
                PaletteColor::new(c, 1),
                PaletteColor::new(Color::rgb(9, 9, 9), 1),
            ]
        );
        // Without alpha, `c` counts for `a`.
        let result = run(&[image], 1, false);
        assert_eq!(result, [PaletteColor::new(a, 3)]);
    }

    #[test]
    fn counts_the_samples_of_every_image() {
        let first = Sample::row(vec![Color::rgb(1, 1, 1)]);
        let second = Sample::row(vec![Color::rgb(2, 2, 2), Color::rgb(2, 2, 2)]);
        let result = run(&[first, second], 10, false);
        assert_eq!(
            result,
            [
                PaletteColor::new(Color::rgb(2, 2, 2), 2),
                PaletteColor::new(Color::rgb(1, 1, 1), 1),
            ]
        );
        assert!(run(&[Sample::default()], 10, false).is_empty());
    }

    #[test]
    #[ignore = "timing; run in release mode"]
    fn timing() {
        let images = [test_image(9, 1000, 1000, Kind::Photo)];
        let start = std::time::Instant::now();
        let colors = run(&images, u32::MAX, false);
        println!("exact: {} colors in {:?}", colors.len(), start.elapsed());
    }
}
