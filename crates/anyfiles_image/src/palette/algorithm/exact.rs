// Behavior of Pillow 13.0.0 `Image.getcolors` (MIT-CMU, Copyright 1997-2011 Secret Labs AB,
// 1995-2011 Fredrik Lundh and contributors, 2010 Jeffrey A. Clark and contributors).

//! The exact colors, as Pillow `getcolors`, sorted by count.
//!
//! The module also holds the fast map of color keys and shared sort helpers
//! that the other palette code shares. The palette code shares one
//! `KeyMap<u32, u32>` instantiation, so prefer it to other maps.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

use super::BuildInput;
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::sample::Sample;

/// A fast hasher for integer keys. The keys are colors that the caller
/// packs into integers, so a multiply and a fold give enough spread.
#[derive(Clone, Copy, Default)]
pub(crate) struct KeyHasher(u64);

const MULTIPLIER: u64 = 0x9e37_79b9_7f4a_7c15;

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(byte)).wrapping_mul(MULTIPLIER);
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(value)).wrapping_mul(MULTIPLIER);
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(5) ^ value).wrapping_mul(MULTIPLIER);
    }
}

/// A hash map with [`KeyHasher`].
pub(crate) type KeyMap<K, V> = HashMap<K, V, BuildHasherDefault<KeyHasher>>;

/// Returns the key of the r, g, and b of a color.
pub(crate) const fn rgb_key(color: Color) -> u32 {
    (color.r as u32) << 16 | (color.g as u32) << 8 | color.b as u32
}

/// Returns the key of the r, g, b, and a of a color.
pub(crate) const fn rgba_key(color: Color) -> u32 {
    u32::from_be_bytes(color.to_rgba())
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
    /// Counts the distinct colors of the pixels of `images`, one image after
    /// the other. With `alpha`, a color is r, g, b, and a; otherwise r, g,
    /// and b, and each color has alpha 255. With `keep_index`,
    /// [`Self::of_pixel`] holds the index of each pixel.
    ///
    /// The function is not generic, so each caller shares one copy of the
    /// loop and of the hash map code.
    #[inline(never)]
    pub(crate) fn count(images: &[&[Color]], alpha: bool, keep_index: bool) -> Self {
        // `rgb_key` is `rgba_key` without the alpha byte.
        let shift = if alpha { 0 } else { 8 };
        let mut map: KeyMap<u32, u32> = KeyMap::default();
        let mut colors = Vec::new();
        let mut counts: Vec<u64> = Vec::new();
        let mut of_pixel = Vec::new();
        // The index of the previous pixel. Runs of equal pixels skip the map.
        let mut last: Option<(u32, u32)> = None;
        for image in images {
            for &pixel in *image {
                let k = rgba_key(pixel) >> shift;
                let index = match last {
                    Some((last_key, index)) if last_key == k => index,
                    _ => {
                        let next = u32::try_from(colors.len()).unwrap_or(u32::MAX);
                        let index = *map.entry(k).or_insert(next);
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

    /// Counts the distinct r, g, and b values of the pixels of `images`.
    /// Each color has alpha 255.
    pub(crate) fn rgb(images: &[&[Color]], keep_index: bool) -> Self {
        Self::count(images, false, keep_index)
    }
}

/// Returns the pixels of each sample.
pub(crate) fn pixels_of(images: &[Sample]) -> Vec<&[Color]> {
    images.iter().map(|image| image.pixels.as_slice()).collect()
}

/// Stably sorts `colors` by descending population. Shared across the palette
/// algorithms so `mergesort::<PaletteColor>` is instantiated once.
#[inline(never)]
pub(crate) fn sort_by_population(colors: &mut [PaletteColor]) {
    colors.sort_by_key(|a| std::cmp::Reverse(a.population));
}

/// Stably sorts `values` with `cmp`. Shared across the palette algorithms so
/// `mergesort::<u32>` is instantiated once.
#[inline(never)]
pub(crate) fn stable_sort_u32(values: &mut [u32], cmp: &mut dyn FnMut(u32, u32) -> Ordering) {
    values.sort_by(|&a, &b| cmp(a, b));
}

/// Spatial cell index mapping `u64` cell keys to contiguous slices of `u32`
/// item indices in insertion order. Shared by `extcolors` and `rgbquant` so
/// neither instantiates another `KeyMap` type or pays binary-search overhead.
pub(crate) struct CellGrid {
    table: Vec<(u64, u32)>,
    mask: usize,
    pub(crate) ranges: Vec<(u32, u32)>,
    pub(crate) members: Vec<u32>,
}

/// Incremental builder for [`CellGrid`] that avoids intermediate `(u64, u32)`
/// buffers.
pub(crate) struct CellGridBuilder {
    table: Vec<(u64, u32)>,
    mask: usize,
    counts: Vec<u32>,
    cell_of: Vec<u32>,
}

impl CellGridBuilder {
    #[inline(never)]
    pub(crate) fn with_capacity(items: usize) -> Self {
        let init_cap = 64;
        Self {
            table: vec![(0u64, u32::MAX); init_cap],
            mask: init_cap - 1,
            counts: Vec::new(),
            cell_of: Vec::with_capacity(items),
        }
    }

    #[inline(never)]
    fn grow(&mut self) {
        let new_cap = self.table.len() * 2;
        let new_mask = new_cap - 1;
        let mut next = vec![(0u64, u32::MAX); new_cap];
        for &(key, val) in &self.table {
            if val != u32::MAX {
                let mut i = CellGrid::slot(key, new_mask);
                while next[i].1 != u32::MAX {
                    i = (i + 1) & new_mask;
                }
                next[i] = (key, val);
            }
        }
        self.table = next;
        self.mask = new_mask;
    }

    /// Records the cell of the next item.
    #[inline]
    pub(crate) fn push(&mut self, key: u64) {
        if (self.counts.len() + 1) * 2 > self.table.len() {
            self.grow();
        }
        let mut i = CellGrid::slot(key, self.mask);
        let cell = loop {
            let (k, v) = self.table[i];
            if v == u32::MAX {
                let idx = self.counts.len() as u32;
                self.table[i] = (key, idx);
                self.counts.push(1);
                break idx;
            }
            if k == key {
                self.counts[v as usize] += 1;
                break v;
            }
            i = (i + 1) & self.mask;
        };
        self.cell_of.push(cell);
    }

    /// Finishes the grid using explicit item indices, or `0..len` when `items`
    /// is `None`.
    #[inline(never)]
    pub(crate) fn finish(self, items: Option<&[u32]>) -> CellGrid {
        let mut ranges = Vec::with_capacity(self.counts.len());
        let mut offsets = Vec::with_capacity(self.counts.len());
        let mut start = 0u32;
        for count in self.counts {
            let end = start + count;
            ranges.push((start, end));
            offsets.push(start);
            start = end;
        }
        let mut members = vec![0u32; self.cell_of.len()];
        match items {
            Some(items) => {
                for (&item, &cell) in items.iter().zip(&self.cell_of) {
                    let pos = &mut offsets[cell as usize];
                    members[*pos as usize] = item;
                    *pos += 1;
                }
            }
            None => {
                for (index, &cell) in self.cell_of.iter().enumerate() {
                    let pos = &mut offsets[cell as usize];
                    members[*pos as usize] = u32::try_from(index).unwrap_or(u32::MAX);
                    *pos += 1;
                }
            }
        }
        CellGrid {
            table: self.table,
            mask: self.mask,
            ranges,
            members,
        }
    }
}

impl CellGrid {
    #[inline]
    fn slot(key: u64, mask: usize) -> usize {
        let h = (key ^ (key >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
        ((h ^ (h >> 33)) as usize) & mask
    }

    /// Returns the index in `self.ranges` for `key`, if present.
    #[inline]
    pub(crate) fn get(&self, key: u64) -> Option<usize> {
        let mut i = Self::slot(key, self.mask);
        loop {
            let (k, v) = self.table[i];
            if v == u32::MAX {
                return None;
            }
            if k == key {
                return Some(v as usize);
            }
            i = (i + 1) & self.mask;
        }
    }
}

/// Builds the palette: the distinct colors of the samples of every image
/// with their counts, sorted by count, largest first, with ties in
/// first-seen order. With alpha, the colors are r, g, b, and a; otherwise
/// r, g, and b with alpha 255. Returns at most `input.colors` colors.
pub(crate) fn build(input: &BuildInput<'_>) -> Result<Vec<PaletteColor>, ImageError> {
    let distinct = Distinct::count(&pixels_of(input.images), input.alpha, false);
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
