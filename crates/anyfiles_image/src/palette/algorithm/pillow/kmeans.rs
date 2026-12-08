// Port of Pillow 13.0.0 src/libImaging/Quant.c (MIT-CMU, Copyright (c) 1998 Toby J Sargeant,
// Copyright (c) 1998-2004 Secret Labs AB): the distance tables, the pixel mapping, and
// `k_means`.

//! The mapping of Pillow's median cut and maximum coverage, and its k-means.
//!
//! Pillow maps each distinct r, g, b value once (its `h2` cache), so the
//! functions here work on the distinct colors with their counts. The result
//! is the same as Pillow's loop over the pixels.

use crate::palette::algorithm::exact::stable_sort_u32;
use crate::palette::color::Color;

/// `_DISTSQR`: the squared distance of r, g, and b.
pub(super) fn distance(a: Color, b: Color) -> u32 {
    let d = |x: u8, y: u8| {
        let v = i32::from(x) - i32::from(y);
        v * v
    };
    // At most 3 * 255^2, so the value fits.
    (d(a.r, b.r) + d(a.g, b.g) + d(a.b, b.b)).unsigned_abs()
}

/// The largest palette with Pillow's distance tables. A table has
/// `n * n` entries, so a larger palette uses [`Searcher::Sorted`].
const TABLE_LIMIT: usize = 1024;

/// Finds the palette color of a pixel as Pillow does.
pub(super) enum Searcher {
    /// Pillow's tables: the distance of each pair of palette colors, and
    /// for each color the other colors by distance.
    Tables {
        /// The number of colors.
        n: usize,
        /// `dist[i * n + j]`.
        dist: Vec<u32>,
        /// Row `i` lists the colors by their distance to color `i`.
        order: Vec<u32>,
    },
    /// The colors sorted by r, for palettes larger than [`TABLE_LIMIT`] and
    /// for the first mapping. It returns the nearest color: `start` when it
    /// is one of the nearest, otherwise the nearest color with the least
    /// distance to `start`, then the lowest index. This is the result of the
    /// tables before Pillow re-sorts them. After a re-sort, Pillow's rows
    /// are not always sorted, so Pillow can stop its search before the
    /// nearest color.
    Sorted(Vec<u32>),
}

impl Searcher {
    /// `build_distance_tables`: the rows are sorted by distance, then by
    /// index.
    pub(super) fn new(palette: &[Color]) -> Self {
        let n = palette.len();
        if n > TABLE_LIMIT {
            return Self::fresh(palette);
        }
        let mut dist = vec![0_u32; n * n];
        for (i, &a) in palette.iter().enumerate() {
            for (j, &b) in palette.iter().enumerate() {
                if let Some(slot) = dist.get_mut(i * n + j) {
                    *slot = distance(a, b);
                }
            }
        }
        let mut order: Vec<u32> = Vec::with_capacity(n * n);
        for i in 0..n {
            let start = order.len();
            order.extend((0..n).map(|j| j as u32));
            let row = dist.get(i * n..(i + 1) * n).unwrap_or(&[]);
            if let Some(slice) = order.get_mut(start..) {
                stable_sort_u32(slice, &mut |a, b| {
                    let da = row.get(a as usize).copied().unwrap_or(0);
                    let db = row.get(b as usize).copied().unwrap_or(0);
                    (da, a).cmp(&(db, b))
                });
            }
        }
        Self::Tables { n, dist, order }
    }

    /// A searcher with the result of freshly built tables, which Pillow's
    /// first mapping uses. It is faster than the tables when the search
    /// radius is large.
    pub(super) fn fresh(palette: &[Color]) -> Self {
        let mut sorted: Vec<u32> = (0..palette.len()).map(|i| i as u32).collect();
        stable_sort_u32(&mut sorted, &mut |a, b| {
            let ra = palette.get(a as usize).map_or(0, |c| c.r);
            let rb = palette.get(b as usize).map_or(0, |c| c.r);
            ra.cmp(&rb)
        });
        Self::Sorted(sorted)
    }

    /// `resort_distance_tables`: computes the distances again and runs
    /// Pillow's insertion sort on each row, with its defect.
    pub(super) fn resort(&mut self, palette: &[Color]) {
        match self {
            Self::Tables { n, dist, order } => {
                let n = *n;
                for (i, &a) in palette.iter().enumerate().take(n) {
                    for (j, &b) in palette.iter().enumerate().take(n) {
                        if let Some(slot) = dist.get_mut(i * n + j) {
                            *slot = distance(a, b);
                        }
                    }
                }
                for (i, row) in order.chunks_exact_mut(n.max(1)).enumerate() {
                    let distances = dist.get(i * n..(i + 1) * n).unwrap_or(&[]);
                    let d = |j: u32| distances.get(j as usize).copied().unwrap_or(0);
                    // Pillow's insertion sort compares `skRow[k - 1]` with
                    // `skRow[k]` after the shift, not with the moving
                    // element, so an element usually moves one place.
                    for j in 1..row.len() {
                        let element = row[j];
                        let mut k = j;
                        while k > 0 && d(row[k - 1]) > d(row[k]) {
                            row[k] = row[k - 1];
                            k -= 1;
                        }
                        if k != j {
                            row[k] = element;
                        }
                    }
                }
            }
            Self::Sorted(_) => *self = Self::new(palette),
        }
    }

    /// Returns the color of `pixel`, as the loops of `map_image_pixels*`:
    /// start at `start`, then try the colors of its row while their
    /// distance to it is at most 4 times the distance of the pixel to it.
    /// The first color that is strictly nearer than the best one wins.
    pub(super) fn search(&self, palette: &[Color], pixel: Color, start: u32) -> u32 {
        let Some(&first) = palette.get(start as usize) else {
            return start;
        };
        let initial = distance(first, pixel);
        let mut best_distance = initial;
        let mut best = start;
        match self {
            Self::Tables { n, dist, order } => {
                let n = *n;
                let s = start as usize;
                let limit = initial << 2;
                let row = order.get(s * n..(s + 1) * n).unwrap_or(&[]);
                let distances = dist.get(s * n..(s + 1) * n).unwrap_or(&[]);
                for &index in row {
                    if distances.get(index as usize).copied().unwrap_or(u32::MAX) > limit {
                        break;
                    }
                    if let Some(&color) = palette.get(index as usize) {
                        let d = distance(color, pixel);
                        if d < best_distance {
                            best_distance = d;
                            best = index;
                        }
                    }
                }
            }
            Self::Sorted(sorted) => {
                // Every color at least as near as `start` is in Pillow's
                // candidates, so Pillow returns the nearest color: `start`
                // when it is one of the nearest, otherwise the first nearest
                // color in the row of `start`.
                let red = |index: u32| palette.get(index as usize).map_or(0, |c| c.r);
                let far = |index: u32, best: u32| {
                    let d = i32::from(red(index)) - i32::from(pixel.r);
                    (d * d).unsigned_abs() > best
                };
                let position = sorted.partition_point(|&i| red(i) < pixel.r);
                let mut state = Nearest {
                    palette,
                    first,
                    pixel,
                    start,
                    best,
                    best_distance,
                };
                for &index in sorted.get(position..).unwrap_or(&[]) {
                    if far(index, state.best_distance) {
                        break;
                    }
                    state.consider(index);
                }
                for &index in sorted.get(..position).unwrap_or(&[]).iter().rev() {
                    if far(index, state.best_distance) {
                        break;
                    }
                    state.consider(index);
                }
                best = state.best;
            }
        }
        best
    }
}

/// The state of the search of [`Searcher::Sorted`].
struct Nearest<'a> {
    palette: &'a [Color],
    first: Color,
    pixel: Color,
    start: u32,
    best: u32,
    best_distance: u32,
}

impl Nearest<'_> {
    /// The tie key of Pillow's first table row of `start`.
    fn key(&self, index: u32) -> (u32, u32) {
        let color = self
            .palette
            .get(index as usize)
            .copied()
            .unwrap_or_default();
        (distance(self.first, color), index)
    }

    fn consider(&mut self, index: u32) {
        if index == self.start {
            return;
        }
        let Some(&color) = self.palette.get(index as usize) else {
            return;
        };
        let d = distance(color, self.pixel);
        if d < self.best_distance
            || (d == self.best_distance
                && self.best != self.start
                && self.key(index) < self.key(self.best))
        {
            self.best_distance = d;
            self.best = index;
        }
    }
}

/// `(int)(.5 + (double)sum / (double)count)` stored in an `unsigned char`.
/// A count of 0 gives NaN, which x86-64 and ARM64 convert to a value whose
/// low byte is 0.
fn mean(sum: u64, count: u64) -> u8 {
    if count == 0 {
        return 0;
    }
    let value = 0.5 + sum as f64 / count as f64;
    // At most 255.5, so the cast truncates to at most 255.
    value as u8
}

/// The sums of r, g, and b and the count of the pixels of each palette
/// color.
struct Sums {
    rgb: Vec<[u64; 3]>,
    count: Vec<u64>,
}

impl Sums {
    fn add(&mut self, index: u32, color: Color, count: u64) {
        if let (Some(rgb), Some(n)) = (
            self.rgb.get_mut(index as usize),
            self.count.get_mut(index as usize),
        ) {
            rgb[0] += u64::from(color.r) * count;
            rgb[1] += u64::from(color.g) * count;
            rgb[2] += u64::from(color.b) * count;
            *n += count;
        }
    }

    fn remove(&mut self, index: u32, color: Color, count: u64) {
        if let (Some(rgb), Some(n)) = (
            self.rgb.get_mut(index as usize),
            self.count.get_mut(index as usize),
        ) {
            rgb[0] = rgb[0].wrapping_sub(u64::from(color.r) * count);
            rgb[1] = rgb[1].wrapping_sub(u64::from(color.g) * count);
            rgb[2] = rgb[2].wrapping_sub(u64::from(color.b) * count);
            *n = n.wrapping_sub(count);
        }
    }

    /// `recompute_palette_from_averages`, except for the first `fixed`
    /// colors. The alpha does not change.
    fn apply(&self, palette: &mut [Color], fixed: usize) {
        for ((color, rgb), &count) in palette
            .iter_mut()
            .zip(&self.rgb)
            .zip(&self.count)
            .skip(fixed)
        {
            color.r = mean(rgb[0], count);
            color.g = mean(rgb[1], count);
            color.b = mean(rgb[2], count);
        }
    }
}

/// Maps each distinct color from palette color 0, as `map_image_pixels`
/// with freshly built tables.
pub(super) fn map_from_first(palette: &[Color], colors: &[Color]) -> Vec<u32> {
    let searcher = Searcher::fresh(palette);
    colors
        .iter()
        .map(|&color| searcher.search(palette, color, 0))
        .collect()
}

/// Returns the number of pixels of each palette color.
pub(super) fn populations(n: usize, mapping: &[u32], counts: &[u64]) -> Vec<u64> {
    let mut result = vec![0_u64; n];
    for (&index, &count) in mapping.iter().zip(counts) {
        if let Some(slot) = result.get_mut(index as usize) {
            *slot += count;
        }
    }
    result
}

/// `k_means(..., threshold)`: refines `palette` from the mapping `mapping`
/// of the distinct `colors` with `counts`, until `threshold` or fewer
/// pixels change their color in one iteration. The first `fixed` colors do
/// not move. Updates `mapping` and returns the population of each color.
pub(super) fn refine(
    colors: &[Color],
    counts: &[u64],
    palette: &mut [Color],
    mapping: &mut [u32],
    fixed: usize,
    threshold: u64,
) -> Vec<u64> {
    let n = palette.len();
    let mut sums = Sums {
        rgb: vec![[0; 3]; n],
        count: vec![0; n],
    };
    // `compute_palette_from_quantized_pixels`.
    for ((&color, &count), &index) in colors.iter().zip(counts).zip(mapping.iter()) {
        sums.add(index, color, count);
    }
    sums.apply(palette, fixed);
    let mut searcher = Searcher::new(palette);
    let mut first = true;
    loop {
        if !first {
            sums.apply(palette, fixed);
            searcher.resort(palette);
        }
        first = false;
        // `map_image_pixels_from_quantized_pixels`.
        let mut changes = 0_u64;
        for ((&color, &count), index) in colors.iter().zip(counts).zip(mapping.iter_mut()) {
            let best = searcher.search(palette, color, *index);
            if best != *index {
                changes += count;
                sums.add(best, color, count);
                sums.remove(*index, color, count);
                *index = best;
            }
        }
        if changes <= threshold {
            break;
        }
    }
    sums.count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(n: usize) -> Vec<Color> {
        let mut rng = crate::palette::test_support::XorShift::new(n as u32);
        (0..n)
            .map(|_| {
                let v = rng.next();
                // Few values, so that many distances are equal.
                Color::rgb(
                    (v as u8) & 0xf0,
                    ((v >> 8) as u8) & 0xf0,
                    ((v >> 16) as u8) & 0xf0,
                )
            })
            .collect()
    }

    #[test]
    fn sorted_search_matches_the_tables() {
        let palette = palette(300);
        let tables = Searcher::new(&palette);
        let mut sorted: Vec<u32> = (0..palette.len() as u32).collect();
        sorted.sort_by_key(|&i| palette[i as usize].r);
        let sorted = Searcher::Sorted(sorted);
        let mut rng = crate::palette::test_support::XorShift::new(7);
        for _ in 0..3000 {
            let v = rng.next();
            let pixel = Color::rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8);
            let start = (v >> 24) % palette.len() as u32;
            assert_eq!(
                tables.search(&palette, pixel, start),
                sorted.search(&palette, pixel, start),
                "{pixel:?} {start}"
            );
        }
    }

    #[test]
    fn mean_rounds_half_up_and_gives_zero_without_pixels() {
        assert_eq!(mean(3, 2), 2);
        assert_eq!(mean(5, 4), 1);
        assert_eq!(mean(255 * 7, 7), 255);
        assert_eq!(mean(0, 0), 0);
    }
}
