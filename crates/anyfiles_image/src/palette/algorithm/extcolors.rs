// Port of extcolors 1.0.0 extcolors/__init__.py and difference.py (MIT, Copyright (c) 2017
// Thomas Cairns) and convcolors 2.2.0 convcolors/__init__.py (MIT, Copyright (c) 2022 Thomas
// Cairns).

//! The tolerance grouping of extcolors 1.0.0.
//!
//! extcolors counts the exact colors, sorts them by count, and lets each
//! color absorb every later color that is not yet absorbed and whose CIE76
//! distance to its own Lab value is less than the tolerance. extcolors
//! compares every pair. This port puts the Lab values in a grid of cells at
//! least as large as the tolerance and compares only the colors of the 27
//! cells around a color. The same `f64` test decides, so the result is the
//! same, and the cost is about linear.

use super::BuildInput;
use super::exact::{Distinct, sort_by_population};
use crate::error::ImageError;
use crate::map::U64Map;
use crate::palette::color::PaletteColor;

/// `_pivot_rgb_to_xyz(v / 255.0)` of convcolors for each channel value.
fn linear_table() -> [f64; 256] {
    let mut table = [0.0; 256];
    for (value, entry) in (0_u8..=255).zip(table.iter_mut()) {
        let v = f64::from(value) / 255.0;
        *entry = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
    }
    table
}

/// `_pivot_xyz_to_lab` of convcolors.
fn pivot_lab(value: f64) -> f64 {
    if value > 0.008856 {
        value.powf(0.3333333)
    } else {
        ((value * 903.3) + 16.0) / 116.0
    }
}

/// `rgb_to_lab` of convcolors 2.2.0, with the same order of operations.
fn lab(linear: &[f64; 256], r: u8, g: u8, b: u8) -> [f64; 3] {
    let r = linear[usize::from(r)];
    let g = linear[usize::from(g)];
    let b = linear[usize::from(b)];
    let x = (r * 0.4124564 + g * 0.3575761 + b * 0.1804375) * 100.0;
    let y = (r * 0.2126729 + g * 0.7151522 + b * 0.0721750) * 100.0;
    let z = (r * 0.0193339 + g * 0.1191920 + b * 0.9503041) * 100.0;
    let x = pivot_lab(x / 95.047);
    let y = pivot_lab(y / 100.000);
    let z = pivot_lab(z / 108.883);
    // Python `max(0.0, v)` returns 0.0 unless v is greater.
    let l = (116.0 * y) - 16.0;
    let l = if l > 0.0 { l } else { 0.0 };
    [l, (x - y) * 500.0, (y - z) * 200.0]
}

/// `difference.cie76(larger, smaller)` of extcolors.
fn cie76(larger: &[f64; 3], smaller: &[f64; 3]) -> f64 {
    let l = smaller[0] - larger[0];
    let a = smaller[1] - larger[1];
    let b = smaller[2] - larger[2];
    ((l * l) + (a * a) + (b * b)).sqrt()
}

/// The smallest grid cell. A smaller tolerance uses this cell, so that the
/// cell coordinates stay small and their rounding stays far below one cell.
const MIN_CELL: f64 = 1e-3;

/// Returns the cell of a Lab value.
fn cell_of(lab: &[f64; 3], size: f64) -> [i32; 3] {
    // Lab values are within ±200, so the coordinates fit in `i32`.
    lab.map(|v| (v / size).floor() as i32)
}

/// Packs three signed cell coordinates (within ±200,000) into a 63-bit key
/// that never equals `U64Map::EMPTY`.
fn pack_cell([x, y, z]: [i32; 3]) -> u64 {
    const MASK: u64 = (1 << 21) - 1;
    ((x as u64) & MASK) | (((y as u64) & MASK) << 21) | (((z as u64) & MASK) << 42)
}

/// Merges the colors as extcolors `_compress` does. `colors` is sorted by
/// count. Returns the merged count of each color, or `None` for a color
/// that another color absorbed.
fn compress(labs: &[[f64; 3]], counts: &[u64], tolerance: f64) -> Vec<Option<u64>> {
    let mut merged: Vec<Option<u64>> = counts.iter().copied().map(Some).collect();
    // Two colors closer than the tolerance differ by less than one cell in
    // each coordinate. The cell is a little larger than the tolerance, so
    // that the rounding of the division cannot move a coordinate by two.
    let size = tolerance.max(MIN_CELL) * (1.0 + 1e-6);
    // Each cell holds the colors that are not yet processed or absorbed, in
    // ascending order.
    let mut cell_map = U64Map::new();
    let mut cell_lists: Vec<Vec<u32>> = Vec::new();
    for (index, lab) in labs.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let key = pack_cell(cell_of(lab, size));
        let next = cell_lists.len() as u64;
        let list_idx = *cell_map.entry_or_insert(key, next) as usize;
        if list_idx == cell_lists.len() {
            cell_lists.push(vec![index]);
        } else {
            cell_lists[list_idx].push(index);
        }
    }
    for (i, larger) in labs.iter().enumerate() {
        let Some(mut count) = merged.get(i).copied().flatten() else {
            continue;
        };
        let [cx, cy, cz] = cell_of(larger, size);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let key = pack_cell([cx + dx, cy + dy, cz + dz]);
                    let Some(list_idx) = cell_map.get(key) else {
                        continue;
                    };
                    let cell = &mut cell_lists[list_idx as usize];
                    if cell.is_empty() {
                        continue;
                    }
                    cell.retain(|&j| {
                        let j = j as usize;
                        // The cell of `i` holds `i`, which is processed now.
                        // Every color before `i` is processed or absorbed,
                        // so the other colors come after `i`.
                        if j == i {
                            return false;
                        }
                        let Some(smaller) = labs.get(j) else {
                            return false;
                        };
                        if cie76(larger, smaller) < tolerance {
                            if let Some(slot) = merged.get_mut(j) {
                                count += slot.take().unwrap_or(0);
                            }
                            false
                        } else {
                            true
                        }
                    });
                    if cell.is_empty() {
                        *cell = Vec::new();
                    }
                }
            }
        }
        if let Some(slot) = merged.get_mut(i) {
            *slot = Some(count);
        }
    }
    merged
}

/// Builds the palette: the exact colors, merged as extcolors does with the
/// CIE76 tolerance, by merged count, largest first. A tolerance of 0 or less
/// does not merge. The alpha of the samples is ignored. Returns at most
/// `input.colors` colors.
pub(crate) fn build(
    input: &BuildInput<'_>,
    tolerance: f64,
) -> Result<Vec<PaletteColor>, ImageError> {
    let distinct = Distinct::from_samples(input.images, false);
    let mut colors: Vec<PaletteColor> = distinct
        .colors
        .iter()
        .zip(&distinct.counts)
        .map(|(&color, &count)| PaletteColor::new(color, count))
        .collect();
    // `colors.sort(reverse=True)` of Python is stable.
    sort_by_population(&mut colors);
    // extcolors merges unless `tolerance <= 0`. A NaN tolerance merges
    // nothing, because no distance is less than NaN.
    if tolerance > 0.0 {
        let linear = linear_table();
        let labs: Vec<[f64; 3]> = colors
            .iter()
            .map(|c| lab(&linear, c.color.r, c.color.g, c.color.b))
            .collect();
        let counts: Vec<u64> = colors.iter().map(|c| c.population).collect();
        let merged = compress(&labs, &counts, tolerance);
        colors = colors
            .iter()
            .zip(merged)
            .filter_map(|(color, count)| count.map(|count| PaletteColor::new(color.color, count)))
            .collect();
        sort_by_population(&mut colors);
    }
    colors.truncate(usize::try_from(input.colors).unwrap_or(usize::MAX));
    Ok(colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::color::Color;
    use crate::palette::distance::ColorDistance;
    use crate::palette::sample::Sample;
    use crate::palette::test_support::{Kind, test_image};

    fn run(images: &[Sample], colors: u32, tolerance: f64) -> Vec<PaletteColor> {
        build(
            &BuildInput {
                images,
                colors,
                alpha: false,
                distance: ColorDistance::default(),
            },
            tolerance,
        )
        .unwrap()
    }

    /// The test images, without the pixels with alpha 0, as extcolors
    /// removes them (the preset 'extcolors' sets `minAlpha: 1`).
    fn image(name: &str) -> Sample {
        let image = match name {
            "P1" => test_image(1, 64, 64, Kind::Photo),
            "P2" => test_image(2, 200, 150, Kind::Photo),
            "F" => test_image(4, 40, 40, Kind::FewColors),
            "F1" => test_image(5, 8, 8, Kind::FewColors),
            "T" => test_image(6, 1, 1, Kind::Photo),
            "A1" => test_image(7, 64, 64, Kind::Alpha),
            _ => unreachable!(),
        };
        Sample::row(
            image
                .pixels
                .into_iter()
                .filter(|pixel| pixel.a > 0)
                .map(Color::opaque)
                .collect(),
        )
    }

    fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash
    }

    fn summary(colors: &[PaletteColor]) -> (usize, u64, String) {
        let head = colors
            .iter()
            .take(3)
            .map(|c| format!("{} {} {} {}", c.color.r, c.color.g, c.color.b, c.population))
            .collect::<Vec<_>>()
            .join(", ");
        let hash = fnv(colors.iter().flat_map(|c| {
            let [r, g, b, _] = c.color.to_rgba();
            [r, g, b].into_iter().chain(c.population.to_le_bytes())
        }));
        (colors.len(), hash, head)
    }

    /// `tests/palette-reference/extcolors_merge.py`: `(images, tolerance,
    /// limit, length, hash, "r g b count" of the first 3 colors)`.
    const CASES: &[(&str, f64, u32, usize, u64, &str)] = &[
        (
            "P1",
            0.0,
            2147483647,
            3331,
            0x41e4cf8bab94c4d1,
            "208 91 111 192, 55 151 28 192, 209 23 249 192",
        ),
        (
            "P1",
            12.0,
            2147483647,
            119,
            0x297f26d0fbb3252e,
            "203 2 96 211, 208 91 111 200, 55 151 28 192",
        ),
        (
            "P1",
            32.0,
            2147483647,
            15,
            0x2621e4d0603f8e09,
            "208 91 111 1017, 197 234 215 645, 33 32 4 425",
        ),
        (
            "P1",
            100.0,
            2147483647,
            2,
            0x5b14bf97b3782012,
            "208 91 111 3480, 55 151 28 616",
        ),
        (
            "P1",
            12.0,
            12,
            12,
            0x5120ae5f8984ca38,
            "203 2 96 211, 208 91 111 200, 55 151 28 192",
        ),
        (
            "P1",
            2.5,
            2147483647,
            2014,
            0xc4aa50a31891ff8d,
            "208 91 111 192, 55 151 28 192, 209 23 249 192",
        ),
        (
            "P2",
            12.0,
            2147483647,
            145,
            0x76f934cc931da5cc,
            "59 191 133 1412, 182 97 143 1326, 130 216 152 1250",
        ),
        (
            "P2",
            32.0,
            6,
            6,
            0x111e39c34c1bd137,
            "130 216 152 7959, 182 97 143 7640, 186 158 172 2526",
        ),
        (
            "F",
            0.0,
            2147483647,
            12,
            0xa4aed04b2deb56eb,
            "52 80 96 192, 132 128 16 128, 4 24 1 128",
        ),
        (
            "F",
            12.0,
            2147483647,
            12,
            0xa4aed04b2deb56eb,
            "52 80 96 192, 132 128 16 128, 4 24 1 128",
        ),
        (
            "F",
            100.0,
            2147483647,
            3,
            0xa7e04edcdd474af8,
            "52 80 96 1344, 160 220 30 128, 252 44 58 128",
        ),
        (
            "F1",
            32.0,
            2147483647,
            1,
            0x1f7fac50e77f6cdc,
            "165 160 20 64",
        ),
        ("T", 32.0, 2147483647, 1, 0xd7e17a54d3772298, "198 192 24 1"),
        (
            "A1",
            32.0,
            2147483647,
            16,
            0xfe9a8bc72649fd0f,
            "95 194 151 714, 117 40 84 683, 253 50 109 465",
        ),
        (
            "A1",
            0.0,
            5,
            5,
            0x80f36c0e23dca435,
            "255 111 41 192, 148 78 15 159, 228 223 100 136",
        ),
        (
            "P1+F",
            32.0,
            2147483647,
            22,
            0x4cb68539644dc433,
            "208 91 111 1017, 55 151 28 803, 52 80 96 731",
        ),
    ];

    #[test]
    fn matches_extcolors() {
        for &(names, tolerance, limit, length, hash, head) in CASES {
            let images: Vec<Sample> = names.split('+').map(image).collect();
            let result = run(&images, limit, tolerance);
            assert_eq!(
                summary(&result),
                (length, hash, head.to_owned()),
                "{names} tolerance={tolerance} limit={limit}"
            );
        }
    }

    #[test]
    fn lab_matches_convcolors() {
        let linear = linear_table();
        // `convcolors.rgb_to_lab` of these colors, printed with `repr`.
        assert_eq!(
            lab(&linear, 255, 255, 255),
            [
                100.00000386666616,
                -1.666666449295917e-05,
                6.6666657971836685e-06
            ]
        );
        assert_eq!(lab(&linear, 0, 0, 0), [0.0, 0.0, 0.0]);
        assert_eq!(
            lab(&linear, 12, 200, 99),
            [71.06664521906625, -63.4573066324397, 38.84808632632459]
        );
    }

    #[test]
    fn merges_with_a_strict_test() {
        let linear = linear_table();
        let a = Color::rgb(100, 100, 100);
        let b = Color::rgb(104, 100, 100);
        let distance = cie76(&lab(&linear, a.r, a.g, a.b), &lab(&linear, b.r, b.g, b.b));
        let image = Sample::row(vec![a, a, b]);
        assert_eq!(
            run(std::slice::from_ref(&image), 10, distance),
            [PaletteColor::new(a, 2), PaletteColor::new(b, 1)]
        );
        assert_eq!(
            run(std::slice::from_ref(&image), 10, distance + 1e-9),
            [PaletteColor::new(a, 3)]
        );
        assert_eq!(
            run(std::slice::from_ref(&image), 10, 0.0),
            [PaletteColor::new(a, 2), PaletteColor::new(b, 1)]
        );
        assert_eq!(run(std::slice::from_ref(&image), 10, f64::NAN).len(), 2);
        assert_eq!(run(&[image], 1, 0.0), [PaletteColor::new(a, 2)]);
        assert!(run(&[Sample::default()], 10, 32.0).is_empty());
    }

    #[test]
    fn tiny_tolerances_use_the_grid_safely() {
        // Compare with the quadratic merge of extcolors.
        let images = [image("P1")];
        for tolerance in [1e-12, 0.5, 3.0, 12.0, 100.0, 1e9] {
            let result = run(&images, u32::MAX, tolerance);
            let distinct = Distinct::from_samples(&images, false);
            let mut colors: Vec<PaletteColor> = distinct
                .colors
                .iter()
                .zip(distinct.counts)
                .map(|(&c, n)| PaletteColor::new(c, n))
                .collect();
            colors.sort_by_key(|a| std::cmp::Reverse(a.population));
            let linear = linear_table();
            let labs: Vec<_> = colors
                .iter()
                .map(|c| lab(&linear, c.color.r, c.color.g, c.color.b))
                .collect();
            let mut absorbed = vec![false; colors.len()];
            for i in 0..colors.len() {
                if absorbed[i] {
                    continue;
                }
                for j in i + 1..colors.len() {
                    if !absorbed[j] && cie76(&labs[i], &labs[j]) < tolerance {
                        colors[i].population += colors[j].population;
                        absorbed[j] = true;
                    }
                }
            }
            let mut expected: Vec<PaletteColor> = colors
                .into_iter()
                .zip(absorbed)
                .filter(|(_, absorbed)| !absorbed)
                .map(|(c, _)| c)
                .collect();
            expected.sort_by_key(|a| std::cmp::Reverse(a.population));
            assert_eq!(result, expected, "{tolerance}");
        }
    }

    #[test]
    #[ignore = "timing; run in release mode"]
    fn timing() {
        let images = [test_image(9, 1000, 1000, Kind::Photo)];
        for tolerance in [0.0, 2.0, 12.0, 32.0, 100.0] {
            let start = std::time::Instant::now();
            let colors = run(&images, u32::MAX, tolerance);
            println!(
                "extcolors {tolerance}: {} colors in {:?}",
                colors.len(),
                start.elapsed()
            );
        }
    }
}
