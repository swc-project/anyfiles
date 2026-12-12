// Port of image-q 4.0.0 src/image/nearestColor.ts, src/image/array.ts,
// src/image/riemersma.ts, src/image/spaceFillingCurves/hilbertCurve.ts, and
// `Palette.getNearestColor` of src/utils/palette.ts (MIT, Copyright
// 2015-2018 Igor Bezkrovnyi).

//! Nearest-color palette search with SIMD planar distance loops.

use fearless_simd::{Level, Simd};

use crate::palette::algorithm::exact::KeyMap;
use crate::palette::color::Color;
use crate::palette::distance::{
    ColorDistance, Lab, euclidean, lab_of, manhattan, pngquant_channel,
};
use crate::simd::dispatch;

/// Finds the nearest palette color, as image-q `Palette.getNearestColor`,
/// with a cache by the exact RGBA value. image-q caches by the same key.
pub(super) struct Searcher {
    pub(super) distance: ColorDistance,
    colors: Vec<[f64; 4]>,
    /// The channels of `colors` in four planes, for the vectorized search.
    planes: Planes,
    level: Level,
    /// The L*a*b* palette colors when the formula uses them, else empty.
    labs: Vec<Lab>,
    /// The chromas of `labs`.
    chromas: Vec<f64>,
    cache: KeyMap<u32, u32>,
    /// The index that the last call of `nearest` returned.
    last: usize,
}

impl Searcher {
    pub(super) fn new(palette: &[Color], distance: ColorDistance) -> Self {
        let colors: Vec<[f64; 4]> = palette.iter().map(|color| color.to_f64()).collect();
        let labs: Vec<Lab> = if distance.uses_lab() {
            colors.iter().map(|color| lab_of(*color)).collect()
        } else {
            Vec::new()
        };
        let chromas = labs.iter().map(chroma).collect();
        let planes = Planes::new(&colors);
        Self {
            distance,
            colors,
            planes,
            level: Level::new(),
            labs,
            chromas,
            cache: KeyMap::default(),
            last: 0,
        }
    }

    /// Returns the palette color of `index`.
    pub(super) fn color(&self, index: u32) -> [f64; 4] {
        self.colors.get(index as usize).copied().unwrap_or([0.0; 4])
    }

    /// Returns the index of the nearest color, from the cache when it has
    /// the color.
    pub(super) fn nearest(&mut self, color: Color) -> u32 {
        let key = u32::from_le_bytes(color.to_rgba());
        if let Some(index) = self.cache.get(&key) {
            self.last = *index as usize;
            return *index;
        }
        // Neighbor pixels have similar colors: the last result is a good
        // first guess for the L*a*b* search.
        let (index, _) = self.search_with_hint(color.to_f64(), Some(self.last));
        self.last = index;
        // The palette length fits in `u32` for every caller; a larger index
        // saturates and then maps to `(0, 0, 0, 0)` in `color`.
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        self.cache.insert(key, index);
        index
    }

    /// Returns the nearest index and its distance, without the cache.
    pub(super) fn search(&self, color: [f64; 4]) -> (usize, f64) {
        self.search_with_hint(color, None)
    }

    /// Returns the nearest index and its distance. `hint` is a palette index
    /// to try first; it does not change the result.
    fn search_with_hint(&self, color: [f64; 4], hint: Option<usize>) -> (usize, f64) {
        let distance = self.distance;
        let (index, value) = if distance.uses_lab() {
            self.search_lab(color, hint)
        } else {
            match distance {
                ColorDistance::ColorMetric => min_index(
                    self.colors
                        .iter()
                        .map(|other| ColorDistance::ColorMetric.raw(color, *other)),
                ),
                _ => dispatch!(self.level, simd => search_planes(
                    simd,
                    distance,
                    &self.planes,
                    color,
                )),
            }
        };
        match value {
            Some(value) => (index, value),
            // No distance is less than `Number.MAX_VALUE`, for example NaN:
            // image-q keeps index 0.
            None => (0, distance.raw(color, self.color(0))),
        }
    }
}

impl Searcher {
    /// The search of the formulas that use L*a*b*, with the L*a*b* palette
    /// colors converted once. The result is the same as `min_index`: the
    /// lowest index of the least distance. It skips a color whose lower
    /// bound (`ColorDistance::lab_lower_bound`) is more than the best
    /// distance so far, and starts with the distance of `hint`.
    fn search_lab(&self, color: [f64; 4], hint: Option<usize>) -> (usize, Option<f64>) {
        let distance = self.distance;
        let lab = lab_of(color);
        let color_chroma = chroma(&lab);
        let raw = |other: &[f64; 4], other_lab: &Lab| {
            distance.raw_with_lab(color, lab, *other, *other_lab)
        };
        let mut best = f64::MAX;
        let mut best_index = 0;
        let mut found = false;
        let mut hint_index = usize::MAX;
        if let Some(hint) = hint
            && let (Some(other), Some(other_lab)) = (self.colors.get(hint), self.labs.get(hint))
        {
            let value = raw(other, other_lab);
            if value < best {
                best = value;
                best_index = hint;
                hint_index = hint;
                found = true;
            }
        }
        let mut limit = best * best;
        let candidates = self.colors.iter().zip(&self.labs).zip(&self.chromas);
        for (index, ((other, other_lab), other_chroma)) in candidates.enumerate() {
            if index == hint_index {
                continue;
            }
            let bound = distance.lab_lower_bound(
                color[3],
                lab,
                color_chroma,
                other[3],
                *other_lab,
                *other_chroma,
            );
            if bound > limit {
                continue;
            }
            let value = raw(other, other_lab);
            if value < best || (value == best && index < best_index) {
                best = value;
                best_index = index;
                found = true;
                limit = best * best;
            }
        }
        (best_index, found.then_some(best))
    }
}

/// The channels of the palette colors in four planes: all reds, then all
/// greens, all blues, and all alphas. The distance loops read each channel
/// from contiguous memory, so the compiler computes the distances of several
/// colors at a time.
struct Planes {
    r: Vec<f64>,
    g: Vec<f64>,
    b: Vec<f64>,
    a: Vec<f64>,
}

impl Planes {
    fn new(colors: &[[f64; 4]]) -> Self {
        Self {
            r: colors.iter().map(|color| color[0]).collect(),
            g: colors.iter().map(|color| color[1]).collect(),
            b: colors.iter().map(|color| color[2]).collect(),
            a: colors.iter().map(|color| color[3]).collect(),
        }
    }
}

/// The number of distances that [`search_planes`] calculates before it
/// looks for the least one.
const DISTANCE_BLOCK: usize = 64;

/// The search of the formulas with no L*a*b* and no integer conversion. The
/// result is the same as `min_index` of the distances in palette order: the
/// distances use the same operations in the same order, and the search
/// takes the first least distance. `dispatch!` compiles it for each SIMD
/// level of the CPU.
#[inline(always)]
fn search_planes<S: Simd>(
    _simd: S,
    distance: ColorDistance,
    planes: &Planes,
    color: [f64; 4],
) -> (usize, Option<f64>) {
    let mut best = 0;
    let mut minimum = f64::MAX;
    let mut found = false;
    let mut values = [0.0; DISTANCE_BLOCK];
    let len = planes.r.len();
    let mut start = 0;
    while start < len {
        let end = len.min(start + DISTANCE_BLOCK);
        let values = &mut values[..end - start];
        let channels = [
            &planes.r[start..end],
            &planes.g[start..end],
            &planes.b[start..end],
            &planes.a[start..end],
        ];
        distances(distance, color, channels, values);
        // `f64::min` ignores NaN, as the comparison `value < minimum` does,
        // and the compiler vectorizes this loop. Only a block with a less
        // distance needs the scan for the first index of that distance.
        let block_minimum = values.iter().copied().fold(f64::MAX, f64::min);
        if block_minimum < minimum
            && let Some(offset) = values.iter().position(|&value| value == block_minimum)
        {
            minimum = values[offset];
            best = start + offset;
            found = true;
        }
        start = end;
    }
    (best, found.then_some(minimum))
}

/// Writes the distance from `color` to each palette color of `channels` to
/// `out`. Each formula has its own loop with no branches, so the compiler
/// vectorizes it.
#[inline(always)]
fn distances(distance: ColorDistance, color: [f64; 4], channels: [&[f64]; 4], out: &mut [f64]) {
    let [r, g, b, a] = channels;
    let others = r.iter().zip(g).zip(b).zip(a);
    let pairs = out.iter_mut().zip(others);
    match distance {
        ColorDistance::Euclidean
        | ColorDistance::EuclideanBt709
        | ColorDistance::EuclideanBt709NoAlpha => {
            let (weights, _) = distance.linear_weights().expect("euclidean");
            for (out, (((&r, &g), &b), &a)) in pairs {
                *out = euclidean(weights, color, [r, g, b, a]);
            }
        }
        ColorDistance::Manhattan => {
            for (out, (((&r, &g), &b), &a)) in pairs {
                *out = (r - color[0]).abs()
                    + (g - color[1]).abs()
                    + (b - color[2]).abs()
                    + (a - color[3]).abs();
            }
        }
        ColorDistance::ManhattanBt709 | ColorDistance::ManhattanNommyde => {
            let (weights, _) = distance.linear_weights().expect("manhattan");
            for (out, (((&r, &g), &b), &a)) in pairs {
                *out = manhattan(weights, color, [r, g, b, a]);
            }
        }
        ColorDistance::Pngquant => {
            let [r1, g1, b1, a1] = color;
            for (out, (((&r2, &g2), &b2), &a2)) in pairs {
                let alphas = a2 - a1;
                *out = pngquant_channel(r1, r2, alphas)
                    + pngquant_channel(g1, g2, alphas)
                    + pngquant_channel(b1, b2, alphas);
            }
        }
        ColorDistance::ColorMetric
        | ColorDistance::Cie94Textiles
        | ColorDistance::Cie94GraphicArts
        | ColorDistance::Ciede2000 => unreachable!(),
    }
}

/// The chroma `sqrt(a*^2 + b*^2)` of an L*a*b* color.
fn chroma(lab: &Lab) -> f64 {
    (lab.a * lab.a + lab.b * lab.b).sqrt()
}

/// Returns the index of the first least distance, as image-q: the best
/// distance starts at `Number.MAX_VALUE`, and only a strictly less distance
/// replaces it. The distance is `None` when no distance is less than
/// `f64::MAX`.
#[inline(always)]
pub(super) fn min_index(distances: impl Iterator<Item = f64>) -> (usize, Option<f64>) {
    let mut best = 0;
    let mut minimum = f64::MAX;
    let mut found = false;
    for (index, distance) in distances.enumerate() {
        if distance < minimum {
            minimum = distance;
            best = index;
            found = true;
        }
    }
    (best, found.then_some(minimum))
}
