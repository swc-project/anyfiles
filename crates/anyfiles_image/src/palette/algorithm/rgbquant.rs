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
    finish(palette, input)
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
mod tests;
