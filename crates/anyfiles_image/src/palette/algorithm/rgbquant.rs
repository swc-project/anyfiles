// Port of image-q 4.0.0 src/palette/rgbquant/rgbquant.ts,
// src/palette/rgbquant/colorHistogram.ts, and src/utils/hueStatistics.ts
// (MIT, Copyright 2015-2018 Igor Bezkrovnyi; RgbQuant.js Copyright (c) 2015
// Leon Sorokin).

//! RgbQuant, as image-q 4.0.0 `RGBQuant`.
//!
//! The histogram of image-q is an object with the packed colors as keys.
//! `Object.keys` lists such keys in ascending numeric order (the key
//! `4294967295` is not an array index and comes after the others, which is
//! also its numeric place), and the stable sort by count keeps that order
//! for equal counts.

use super::exact::{CellGrid, CellGridBuilder, KeyMap, stable_sort_u32};
use super::imageq_sort::{HUE_GROUPS, finish, hue_group, pack, rgb2hsl, unpack};
use super::{BuildInput, RgbQuantHistogram};
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::distance::ColorDistance;
use crate::palette::sample::Sample;

/// The box size of the 'min-pop' histogram.
const BOX_SIZE: u32 = 64;
/// The pixels of a full box that a color needs in 'min-pop'.
const BOX_PIXELS: f64 = 2.0;
const INITIAL_DISTANCE: f64 = 0.01;
const DISTANCE_INCREMENT: f64 = 0.005;

/// Builds the palette.
pub(crate) fn build(
    input: &BuildInput<'_>,
    histogram: RgbQuantHistogram,
) -> Result<Vec<PaletteColor>, ImageError> {
    if input.images.iter().all(|i| i.pixels.is_empty()) {
        return Ok(Vec::new());
    }
    let colors = input.colors as usize;
    let mut hist = ColorHistogram::new(histogram, input.colors);
    for image in input.images {
        hist.sample(image);
    }
    let idxi32 = hist.importance_sorted_colors();
    // image-q throws "No colors in image" here. This happens only when no
    // color reaches the count of 'min-pop' and every hue group has more than
    // `4 * colors` samples.
    if idxi32.is_empty() {
        return Ok(Vec::new());
    }
    let palette = reduce(&idxi32, colors, input);
    Ok(finish(palette, input))
}

/// `_buildPalette` without the final sort.
fn reduce(idxi32: &[u32], colors: usize, input: &BuildInput<'_>) -> Vec<Color> {
    let mut color_array: Vec<Color> = idxi32.iter().map(|&v| unpack(v)).collect();
    let points: Vec<[f64; 4]> = color_array.iter().map(|c| c.to_f64()).collect();
    let len = color_array.len();
    let mut used = vec![true; len];
    let mut removed: Vec<(usize, f64)> = Vec::new();
    let mut pal_len = len;
    let mut threshold = INITIAL_DISTANCE;
    let max_distance = input.distance.max();
    let mut candidates = Vec::new();
    while pal_len > colors {
        removed.clear();
        let grid = Grid::new(&points, &used, threshold, input.distance, max_distance);
        for i in 0..len {
            if !used[i] {
                continue;
            }
            let pxi = points[i];
            let mut test = |j: usize, used: &mut [bool]| {
                let dist = input.distance.raw(pxi, points[j]) / max_distance;
                if dist < threshold {
                    removed.push((j, dist));
                    used[j] = false;
                    pal_len -= 1;
                }
            };
            match &grid {
                Some(grid) => {
                    grid.candidates(i, &pxi, &used, &mut candidates);
                    for &j in &candidates {
                        if used[j] {
                            test(j, &mut used);
                        }
                    }
                }
                None => {
                    for j in i + 1..len {
                        if used[j] {
                            test(j, &mut used);
                        }
                    }
                }
            }
        }
        threshold += if pal_len as f64 > colors as f64 * 3.0 {
            INITIAL_DISTANCE
        } else {
            DISTANCE_INCREMENT
        };
    }
    // Add back the removed colors of the last pass with the largest
    // distances.
    if pal_len < colors {
        let mut order: Vec<u32> = (0..removed.len()).map(|i| i as u32).collect();
        stable_sort_u32(&mut order, &mut |a, b| {
            removed[b as usize]
                .1
                .partial_cmp(&removed[a as usize].1)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for &pos in order.iter().take(colors - pal_len) {
            used[removed[pos as usize].0] = true;
        }
    }
    // Remove the unused colors: each is replaced by the last color.
    let mut count = len;
    for index in (0..len).rev() {
        if !used[index] {
            if index != count - 1 {
                color_array[index] = color_array[count - 1];
            }
            count -= 1;
        }
    }
    color_array.truncate(count);
    color_array
}

/// The colors of a reduction pass in a grid. image-q compares every pair of
/// colors; the grid finds the same pairs faster for the Euclidean and the
/// Manhattan formulas.
///
/// A channel difference of `limit` or more gives a normalized distance of at
/// least the threshold: the term of the channel alone is a lower bound of the
/// distance, and `limit` has a margin for the rounding. So two colors whose
/// distance is less than the threshold differ by less than `limit` in each
/// channel, and their cells of size `ceil(limit)` are the same or adjacent.
struct Grid {
    /// The cell size of each channel, or 0 for a channel that the grid does
    /// not split.
    size: [u32; 4],
    cells: CellGrid,
}

impl Grid {
    /// Returns the grid of the used colors, or `None` when the formula has
    /// no lower bound of this form or the grid would have one cell.
    fn new(
        points: &[[f64; 4]],
        used: &[bool],
        threshold: f64,
        distance: ColorDistance,
        max_distance: f64,
    ) -> Option<Self> {
        let (k, euclidean): ([f64; 4], bool) = match distance {
            ColorDistance::Euclidean => ([1.0; 4], true),
            ColorDistance::EuclideanBt709 => ([0.2126, 0.7152, 0.0722, 1.0], true),
            ColorDistance::EuclideanBt709NoAlpha => ([0.2126, 0.7152, 0.0722, 0.0], true),
            ColorDistance::Manhattan => ([1.0; 4], false),
            ColorDistance::ManhattanBt709 => ([0.2126, 0.7152, 0.0722, 1.0], false),
            ColorDistance::ManhattanNommyde => ([0.4984, 0.8625, 0.2979, 1.0], false),
            _ => return None,
        };
        let mut size = [0u32; 4];
        for (size, &k) in size.iter_mut().zip(&k) {
            if k <= 0.0 {
                continue;
            }
            let weight = if euclidean { k.sqrt() } else { k };
            let limit = threshold * max_distance / weight * (1.0 + 1e-6) + 1e-6;
            if limit < 128.0 {
                *size = limit.ceil().max(1.0) as u32;
            }
        }
        if size == [0; 4] {
            return None;
        }
        let mut builder = CellGridBuilder::with_capacity(points.len());
        let mut items = Vec::with_capacity(points.len());
        for (i, p) in points.iter().enumerate() {
            if used[i] {
                builder.push(Self::key(Self::cell(&size, p)));
                items.push(i as u32);
            }
        }
        Some(Self {
            size,
            cells: builder.finish(Some(&items)),
        })
    }

    fn cell(size: &[u32; 4], p: &[f64; 4]) -> [u32; 4] {
        let mut cell = [0; 4];
        for ((cell, &size), &value) in cell.iter_mut().zip(size).zip(p) {
            *cell = (value as u32).checked_div(size).unwrap_or(0);
        }
        cell
    }

    fn key(cell: [u32; 4]) -> u64 {
        cell.iter().fold(0, |key, &c| key * 257 + u64::from(c))
    }

    /// Writes the indices after `i` of the used colors in the cell of `p`
    /// and in the adjacent cells to `out`, in ascending order.
    fn candidates(&self, i: usize, p: &[f64; 4], used: &[bool], out: &mut Vec<usize>) {
        out.clear();
        let base = Self::cell(&self.size, p);
        // Each channel that the grid splits has the offsets -1, 0, and 1.
        let mut offsets = self.size.map(|size| if size > 0 { -1i64 } else { 0 });
        loop {
            let mut cell = [0u32; 4];
            let mut valid = true;
            for c in 0..4 {
                let value = i64::from(base[c]) + offsets[c];
                valid &= value >= 0;
                cell[c] = value.max(0) as u32;
            }
            if valid && let Some(pos) = self.cells.get(Self::key(cell)) {
                let (start, end) = self.cells.ranges[pos];
                out.extend(
                    self.cells.members[start as usize..end as usize]
                        .iter()
                        .map(|&j| j as usize)
                        .filter(|&j| j > i && used[j]),
                );
            }
            // The next combination of offsets.
            let mut c = 0;
            loop {
                if c == 4 {
                    out.sort_unstable();
                    return;
                }
                if self.size[c] > 0 && offsets[c] < 1 {
                    offsets[c] += 1;
                    break;
                }
                offsets[c] = if self.size[c] > 0 { -1 } else { 0 };
                c += 1;
            }
        }
    }
}

/// image-q `HueStatistics` with 10 groups.
struct HueStatistics {
    min_cols: u64,
    num: [u64; HUE_GROUPS as usize + 1],
    cols: [Vec<u32>; HUE_GROUPS as usize + 1],
    groups_full: u32,
    /// `check` replaces itself with a function that does nothing when it
    /// finds every group full.
    disabled: bool,
}

impl HueStatistics {
    fn new(min_cols: u64) -> Self {
        Self {
            min_cols,
            num: [0; HUE_GROUPS as usize + 1],
            cols: Default::default(),
            groups_full: 0,
            disabled: false,
        }
    }

    fn check(&mut self, i32: u32) {
        if self.disabled {
            return;
        }
        if self.groups_full == HUE_GROUPS + 1 {
            // This call still runs; the later calls do nothing.
            self.disabled = true;
        }
        let c = unpack(i32);
        let group = if c.r == c.g && c.g == c.b {
            0
        } else {
            let [h, _, _] = rgb2hsl(f64::from(c.r), f64::from(c.g), f64::from(c.b));
            1 + hue_group(h, HUE_GROUPS)
        } as usize;
        let num = &mut self.num[group];
        *num += 1;
        if *num > self.min_cols {
            return;
        }
        if *num == self.min_cols {
            self.groups_full += 1;
        }
        self.cols[group].push(i32);
    }

    fn inject_into_dictionary(&self, histogram: &mut KeyMap<u32, u32>) {
        for (num, cols) in self.num.iter().zip(&self.cols) {
            if *num <= self.min_cols {
                for &col in cols {
                    let count = histogram.entry(col).or_insert(0);
                    *count = count.saturating_add(1);
                }
            }
        }
    }

    /// `injectIntoArray`. The array holds the histogram keys as strings and
    /// the injected colors as numbers, and `indexOf` compares strictly, so a
    /// color is added unless it was injected before, even when the array
    /// has it as a string.
    fn inject_into_array(&self, array: &mut Vec<u32>) {
        let mut injected: KeyMap<u32, u32> = KeyMap::default();
        for (num, cols) in self.num.iter().zip(&self.cols) {
            if *num <= self.min_cols {
                for &col in cols {
                    if injected.insert(col, 0).is_none() {
                        array.push(col);
                    }
                }
            }
        }
    }
}

/// image-q `ColorHistogram`.
struct ColorHistogram {
    method: RgbQuantHistogram,
    hue_stats: HueStatistics,
    histogram: KeyMap<u32, u32>,
    init_colors: usize,
}

impl ColorHistogram {
    fn new(method: RgbQuantHistogram, colors: u32) -> Self {
        // `colors << 2`; the caller limits `colors` to 65536.
        let min_hue_cols = u64::from(colors) << 2;
        Self {
            method,
            hue_stats: HueStatistics::new(min_hue_cols),
            histogram: KeyMap::default(),
            init_colors: min_hue_cols as usize,
        }
    }

    fn sample(&mut self, image: &Sample) {
        match self.method {
            RgbQuantHistogram::TopPop => {
                for &pixel in &image.pixels {
                    let col = pack(pixel);
                    self.hue_stats.check(col);
                    let count = self.histogram.entry(col).or_insert(0);
                    *count = count.saturating_add(1);
                }
            }
            RgbQuantHistogram::MinPop => self.color_stats_2d(image),
        }
    }

    /// `_colorStats2D`: in each box of 64 by 64 pixels, a color goes into
    /// the histogram when it has `effc` pixels in the box, or when it is
    /// already there.
    fn color_stats_2d(&mut self, image: &Sample) {
        let width = image.width;
        let height = image.height;
        let area = f64::from(BOX_SIZE * BOX_SIZE);
        // Each box has at most `BOX_SIZE * BOX_SIZE = 4096` pixels, so `u32`
        // holds every local count.
        let mut local: KeyMap<u32, u32> = KeyMap::default();
        for (x, y, w, h) in boxes(width, height) {
            let mut effc = ((f64::from(w) * f64::from(h)) / area).round() * BOX_PIXELS;
            if effc < 2.0 {
                effc = 2.0;
            }
            local.clear();
            for row in y..y + h {
                for column in x..x + w {
                    let index = row as usize * width as usize + column as usize;
                    let Some(&pixel) = image.pixels.get(index) else {
                        continue;
                    };
                    let col = pack(pixel);
                    self.hue_stats.check(col);
                    if let Some(count) = self.histogram.get_mut(&col) {
                        *count = count.saturating_add(1);
                    } else if let Some(count) = local.get_mut(&col) {
                        *count += 1;
                        if f64::from(*count) >= effc {
                            self.histogram.insert(col, *count);
                        }
                    } else {
                        local.insert(col, 1);
                    }
                }
            }
        }
        self.hue_stats.inject_into_dictionary(&mut self.histogram);
    }

    /// `getImportanceSortedColorsIDXI32`.
    fn importance_sorted_colors(&self) -> Vec<u32> {
        let mut sorted: Vec<(u32, u32)> = self.histogram.iter().map(|(&k, &v)| (k, v)).collect();
        // Descending count, then the key order of `Object.keys`.
        sorted.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if sorted.is_empty() {
            return Vec::new();
        }
        match self.method {
            RgbQuantHistogram::MinPop => sorted.into_iter().map(|(k, _)| k).collect(),
            RgbQuantHistogram::TopPop => {
                let limit = sorted.len().min(self.init_colors);
                let freq = sorted[limit.max(1) - 1].1;
                let mut end = limit;
                while end < sorted.len() && sorted[end].1 == freq {
                    end += 1;
                }
                let mut idxi32: Vec<u32> = sorted[..end].iter().map(|&(k, _)| k).collect();
                self.hue_stats.inject_into_array(&mut idxi32);
                idxi32
            }
        }
    }
}

/// `_makeBoxes` with boxes of 64 by 64: `(x, y, w, h)` in rows.
fn boxes(width: u32, height: u32) -> impl Iterator<Item = (u32, u32, u32, u32)> {
    let wrem = width % BOX_SIZE;
    let hrem = height % BOX_SIZE;
    let xend = width - wrem;
    let yend = height - hrem;
    (0..height).step_by(BOX_SIZE as usize).flat_map(move |y| {
        (0..width).step_by(BOX_SIZE as usize).map(move |x| {
            let w = if x == xend { wrem } else { BOX_SIZE };
            let h = if y == yend { hrem } else { BOX_SIZE };
            (x, y, w, h)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::algorithm::imageq_sort::reference::{Case, check};

    #[test]
    fn empty_input_gives_no_color() {
        let images = [Sample::row(Vec::new())];
        let input = BuildInput {
            images: &images,
            colors: 4,
            alpha: false,
            distance: ColorDistance::Euclidean,
        };
        assert!(build(&input, RgbQuantHistogram::MinPop).unwrap().is_empty());
        assert!(build(&input, RgbQuantHistogram::TopPop).unwrap().is_empty());
    }

    #[test]
    fn matches_image_q() {
        check(CASES, &|input, case| {
            build(input, RgbQuantHistogram::from_name(case.option).unwrap()).unwrap()
        });
    }

    #[test]
    #[ignore = "timing: run in release mode with --nocapture"]
    fn timing() {
        crate::palette::algorithm::imageq_sort::reference::time("rgbquant min-pop", &|input| {
            build(input, RgbQuantHistogram::MinPop).unwrap()
        });
        crate::palette::algorithm::imageq_sort::reference::time("rgbquant top-pop", &|input| {
            build(input, RgbQuantHistogram::TopPop).unwrap()
        });
    }

    /// `node tests/palette-reference/imageq.mjs rgbquant`
    const CASES: &[Case] = &[
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xdc2deed0e49e2ab2,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x499f722dc2d6ec7f,
            population: 0x07558ee41aa0bdaa,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xa0d3959f25959465,
            population: 0xf4e1f71b2b767bff,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xe6988fc5cc362d93,
            population: 0x1c8708d74a95d47d,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xa082f52100ecc1ae,
            population: 0x03f5495824505cdb,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x50b932e568d7df8f,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xad8d8b18ee2e25b3,
            population: 0x7857b099e8d2b561,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x305537cb94325b2d,
            population: 0x8b2c92bd99a1325b,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x702266bece76ece5,
            population: 0x748009e37c54ff15,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x72f8f64273e33a2c,
            population: 0xcb43fa091d4b1ad3,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x3105275681ddc042,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xd7d903fed5396f14,
            population: 0x24da1e38c0c49090,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xd29584cf2cbe24ca,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xd40394fc15f87a88,
            population: 0x9de5e6f05fb5f6d6,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x7932c52569235ab7,
            population: 0xe76de843137a7eea,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x1ba8b68de941bb3d,
            population: 0x20908de808c5dc59,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x125c1f27d0947eef,
            population: 0x69fbf31facdfafcf,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xf0c4fd6d0d477273,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xe356de6e20bcc52c,
            population: 0xe2f6861e4a4e3d40,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xdcf2c27491c8c4c9,
            population: 0xeebf7af76fff7e1e,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xf980f1e99811fd2c,
            population: 0xa33a076c29748f63,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x64ac69bbbabfbc26,
            population: 0x8c4e9faab637d93a,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xa57924d1b45297e9,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x96688c2023d91725,
            population: 0x87890a22f519db80,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x103986c484c276f4,
            population: 0x2a26ced1b67de4b3,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x3751163498923db0,
            population: 0x9bb7735fa5fd761d,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x2685b991b323aa4e,
            population: 0x79cef5ddc7b3bc57,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "photo:1:1x1",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xdc2deed0e49e2ab2,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x499f722dc2d6ec7f,
            population: 0x07558ee41aa0bdaa,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xa0d3959f25959465,
            population: 0xf4e1f71b2b767bff,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xe6988fc5cc362d93,
            population: 0x1c8708d74a95d47d,
        },
        Case {
            option: "min-pop",
            images: "photo:3:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xa082f52100ecc1ae,
            population: 0x03f5495824505cdb,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x50b932e568d7df8f,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf6cec2e35587464b,
            population: 0xb58baa744b9e187d,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x0c2452bea964a7f2,
            population: 0x313bb1da791deac3,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xd02e9e4e83c29ef5,
            population: 0xfd20f1dceae21245,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xae0b3f3aa8256622,
            population: 0x3d17a9b1c0e74c2b,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x3105275681ddc042,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd7d903fed5396f14,
            population: 0x24da1e38c0c49090,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xd29584cf2cbe24ca,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd40394fc15f87a88,
            population: 0x9de5e6f05fb5f6d6,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x7932c52569235ab7,
            population: 0xe76de843137a7eea,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x1ba8b68de941bb3d,
            population: 0x20908de808c5dc59,
        },
        Case {
            option: "min-pop",
            images: "photo:6:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x125c1f27d0947eef,
            population: 0x69fbf31facdfafcf,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x1e71489ec007acc1,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xc4bcdb3f909719ef,
            population: 0xca2a55a3e272ce0c,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x6169503f865642b6,
            population: 0xdc4263fbf6858b58,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x6a0d9e6c73f185cc,
            population: 0x2239a99e626cd727,
        },
        Case {
            option: "min-pop",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x8590be92acd6212e,
            population: 0x9746ddbbafb4d73a,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xa57924d1b45297e9,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x96688c2023d91725,
            population: 0x87890a22f519db80,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xb2c0856b2f567642,
            population: 0xeab07670b74fd2b0,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xc22c55af4e1c5b14,
            population: 0x0f5152cda294c9ef,
        },
        Case {
            option: "min-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x045216928b1f9c76,
            population: 0x5622e301fbab674b,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xdc2deed0e49e2ab2,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x499f722dc2d6ec7f,
            population: 0x07558ee41aa0bdaa,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x998ef542c73ae397,
            population: 0x4de915a541168253,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xe6988fc5cc362d93,
            population: 0x1c8708d74a95d47d,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xa082f52100ecc1ae,
            population: 0x03f5495824505cdb,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x50b932e568d7df8f,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xad8d8b18ee2e25b3,
            population: 0x7857b099e8d2b561,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x567964d41ae6da00,
            population: 0x3328ff8905eb11c3,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x702266bece76ece5,
            population: 0x748009e37c54ff15,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x72f8f64273e33a2c,
            population: 0xcb43fa091d4b1ad3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x3105275681ddc042,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xd7d903fed5396f14,
            population: 0x24da1e38c0c49090,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 24,
            hash: 0xf44738c5342e67f1,
            population: 0x757afe250d17b9a5,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 24,
            hash: 0xf44738c5342e67f1,
            population: 0x757afe250d17b9a5,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xd29584cf2cbe24ca,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xd40394fc15f87a88,
            population: 0x9de5e6f05fb5f6d6,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x7932c52569235ab7,
            population: 0xe76de843137a7eea,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xe79872347893f961,
            population: 0xd9d033ee607941fd,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xa4be8990d3a182f4,
            population: 0x05dabe4575ff09c1,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xf0c4fd6d0d477273,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xe356de6e20bcc52c,
            population: 0xe2f6861e4a4e3d40,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xa062a774c3c72048,
            population: 0xc91511b928651fbe,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x7706b90aa970d4d3,
            population: 0x40da6b672d41530f,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xcdc01659211cb69f,
            population: 0x25f06cf451edf96d,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xa57924d1b45297e9,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xebc71a5acd5e893e,
            population: 0xe9f30677606088f9,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x2a15bbe108912472,
            population: 0x8e24bbb4ef0d7145,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xc08a58d931acfc65,
            population: 0xccd10ff62e0214c7,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xe6e3f1171cff29fd,
            population: 0x8e21328e150fff6d,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "photo:1:1x1",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf91b23dc21861e65,
            population: 0x392209f14dea4c24,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xb699e8d8d2c51959,
            population: 0xea23f4293ad533e3,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xdc2deed0e49e2ab2,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x499f722dc2d6ec7f,
            population: 0x07558ee41aa0bdaa,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x998ef542c73ae397,
            population: 0x4de915a541168253,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xe6988fc5cc362d93,
            population: 0x1c8708d74a95d47d,
        },
        Case {
            option: "top-pop",
            images: "photo:3:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xa082f52100ecc1ae,
            population: 0x03f5495824505cdb,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x50b932e568d7df8f,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf6cec2e35587464b,
            population: 0xb58baa744b9e187d,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xdcb34689ef4efdde,
            population: 0x2e714127596747fd,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xd02e9e4e83c29ef5,
            population: 0xfd20f1dceae21245,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xae0b3f3aa8256622,
            population: 0x3d17a9b1c0e74c2b,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x3105275681ddc042,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd7d903fed5396f14,
            population: 0x24da1e38c0c49090,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 24,
            hash: 0xf44738c5342e67f1,
            population: 0x757afe250d17b9a5,
        },
        Case {
            option: "top-pop",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 24,
            hash: 0xf44738c5342e67f1,
            population: 0x757afe250d17b9a5,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xd29584cf2cbe24ca,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd40394fc15f87a88,
            population: 0x9de5e6f05fb5f6d6,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x7932c52569235ab7,
            population: 0xe76de843137a7eea,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xe79872347893f961,
            population: 0xd9d033ee607941fd,
        },
        Case {
            option: "top-pop",
            images: "photo:6:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xa4be8990d3a182f4,
            population: 0x05dabe4575ff09c1,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x1e71489ec007acc1,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xc4bcdb3f909719ef,
            population: 0xca2a55a3e272ce0c,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x6169503f865642b6,
            population: 0xdc4263fbf6858b58,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x1c595ce96d140db7,
            population: 0x04e550f4e0e78b86,
        },
        Case {
            option: "top-pop",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x19b64afa11d45279,
            population: 0x7334cb4d007222b0,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xa57924d1b45297e9,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x96688c2023d91725,
            population: 0x87890a22f519db80,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x110ac4386b689724,
            population: 0xd6c198f4b0947a4f,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x67259beb767ccfab,
            population: 0x648d3e45c97dadf7,
        },
        Case {
            option: "top-pop",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x34974dd701287dae,
            population: 0x573eeceb30d0aa5f,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x0c2452bea964a7f2,
            population: 0x313bb1da791deac3,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x38b398391edc21ae,
            population: 0xa3701f5c8bfe2be1,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x9d8dc9c1c4cf4298,
            population: 0xe529b53af15626d9,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x5a6f40ea206cbfe9,
            population: 0xc27d4c7e8415e705,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0xa71ad9c0dcd30786,
            population: 0xa837aa75bca8dadb,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x5a6f40ea206cbfe9,
            population: 0xc27d4c7e8415e705,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan",
            len: 16,
            hash: 0x2992619d76e8e8d8,
            population: 0x379885bdb341c145,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan",
            len: 16,
            hash: 0x02e1f86880ece496,
            population: 0x4bd70c85d654f8d3,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x0bdc80defdaa57db,
            population: 0xde8b7b5e8091ef23,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0xb824fddfe7eadaaf,
            population: 0xfcfc051cc8c2286b,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x8ce9b6f928060004,
            population: 0xddebab0fdcfd4ecf,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x9deea5517089562e,
            population: 0xe566ace0df7fc02f,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x971d0e5bddccbc46,
            population: 0xf1daf2dab645ab4b,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-textiles",
            len: 16,
            hash: 0xdaf9df0f20b6b36c,
            population: 0xac95cc4414aef6f5,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0xe271bdfd35accfff,
            population: 0x436b083c6fd63529,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x4315de74bc693a6e,
            population: 0x66daa2265078112d,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "ciede2000",
            len: 16,
            hash: 0xb1cdb3ba16b0c174,
            population: 0xf271eb439d0990c3,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "ciede2000",
            len: 16,
            hash: 0x3137eac7d8f28a22,
            population: 0x15e492d3f54b2427,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "color-metric",
            len: 16,
            hash: 0x0e5ea22ba2146622,
            population: 0xb2256747b51e9c7f,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "color-metric",
            len: 16,
            hash: 0xec178fef280f8187,
            population: 0x1742a6aab4992e43,
        },
        Case {
            option: "min-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "pngquant",
            len: 16,
            hash: 0x47cbe035120de79f,
            population: 0x9216d71404ea0df5,
        },
        Case {
            option: "min-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "pngquant",
            len: 16,
            hash: 0xe41d9455f545887a,
            population: 0x24067d857359aa8d,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xdcb34689ef4efdde,
            population: 0x2e714127596747fd,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xb072cb470da24895,
            population: 0xe59d01f1c0b6f207,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x4b30c3766f435730,
            population: 0xacb85966e76977db,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x7b4293d4ebdc179c,
            population: 0x30e3dabae147ae61,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x9fa0b51558b845a8,
            population: 0x3f986c453f2b7719,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x684b616101e124be,
            population: 0x960826a1e5fdcec9,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan",
            len: 16,
            hash: 0x8609040dc7fc7683,
            population: 0x1a7381a98af1c007,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan",
            len: 16,
            hash: 0x7d7b4c090632185a,
            population: 0xc055dedfd428ae51,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x89a8eb03bf0e0f02,
            population: 0x0b2be529ec3644d7,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x9037977677e42d43,
            population: 0x18012222e7c41429,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0xc58754f87c85c25d,
            population: 0x5c009c6193ae57fb,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x43db9bffeff70f24,
            population: 0x81d99c800516a2a9,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-textiles",
            len: 16,
            hash: 0xc9ce7d64889e1c74,
            population: 0xc41f097f7567f45d,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x558f57ebbb0d4a8a,
            population: 0x4e30e85943fbbabd,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0xdc44ea47d9d2ce41,
            population: 0x097a1a7e132262c7,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x84c699f626fb8f49,
            population: 0x094c9e46a5c11f0d,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "ciede2000",
            len: 16,
            hash: 0x352dd43b6ff467eb,
            population: 0xe5e43e4640966ed5,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "ciede2000",
            len: 16,
            hash: 0x3f2367aa55b0534f,
            population: 0x0ae93f5283e85939,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "color-metric",
            len: 16,
            hash: 0x443caf61437fcf1a,
            population: 0x22f372517911b21d,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "color-metric",
            len: 16,
            hash: 0x78221987a8bb1fb2,
            population: 0xe662265a51ac51dd,
        },
        Case {
            option: "top-pop",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "pngquant",
            len: 16,
            hash: 0xadb06b247896ce97,
            population: 0xfb671ae3ca465242,
        },
        Case {
            option: "top-pop",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "pngquant",
            len: 16,
            hash: 0x2f736f5e9f17368a,
            population: 0xb58cc466e993c373,
        },
    ];
}
