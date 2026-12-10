// Port of image-q 4.0.0 src/image/nearestColor.ts, src/image/array.ts,
// src/image/riemersma.ts, src/image/spaceFillingCurves/hilbertCurve.ts, and
// `Palette.getNearestColor` of src/utils/palette.ts (MIT, Copyright
// 2015-2018 Igor Bezkrovnyi).

//! Maps pixels to the colors of a palette, with or without dithering.

use std::ops::Range;

use fearless_simd::{Level, Simd};

use super::color::Color;
use super::distance::{
    ColorDistance, Lab, euclidean, lab_of, manhattan, pngquant_channel, to_int32,
};
use super::fdlibm;
use super::sample::Sample;
use crate::error::{Float, ImageError};
use crate::simd::dispatch;

/// The dithering kernel. The kernels and the defaults are those of image-q 4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DitherKernel {
    /// No dithering: the nearest color.
    #[default]
    None,
    /// Floyd–Steinberg.
    FloydSteinberg,
    /// False Floyd–Steinberg.
    FalseFloydSteinberg,
    /// Stucki.
    Stucki,
    /// Atkinson.
    Atkinson,
    /// Jarvis, Judice, and Ninke.
    Jarvis,
    /// Burkes.
    Burkes,
    /// Sierra.
    Sierra,
    /// Two-row Sierra.
    TwoSierra,
    /// Sierra Lite.
    SierraLite,
    /// Riemersma dithering along a Hilbert curve.
    Riemersma,
}

impl DitherKernel {
    /// Every kernel.
    pub const ALL: &'static [Self] = &[
        Self::None,
        Self::FloydSteinberg,
        Self::FalseFloydSteinberg,
        Self::Stucki,
        Self::Atkinson,
        Self::Jarvis,
        Self::Burkes,
        Self::Sierra,
        Self::TwoSierra,
        Self::SierraLite,
        Self::Riemersma,
    ];

    /// Returns the stable identifier, for example `"floyd-steinberg"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FloydSteinberg => "floyd-steinberg",
            Self::FalseFloydSteinberg => "false-floyd-steinberg",
            Self::Stucki => "stucki",
            Self::Atkinson => "atkinson",
            Self::Jarvis => "jarvis",
            Self::Burkes => "burkes",
            Self::Sierra => "sierra",
            Self::TwoSierra => "two-sierra",
            Self::SierraLite => "sierra-lite",
            Self::Riemersma => "riemersma",
        }
    }

    /// Returns the kernel with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// The dithering and its options.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DitherOptions {
    /// The kernel.
    pub kernel: DitherKernel,
    /// Multiply the diffused error by this value, from 0 to 1.
    pub strength: f64,
    /// Alternate the scan direction of rows (error diffusion kernels).
    pub serpentine: bool,
    /// Do not diffuse the error of a pixel whose normalized distance to its
    /// palette color is less than this value (error diffusion kernels).
    pub min_distance: f64,
    /// Compute the error as GIMP does (error diffusion kernels).
    pub gimp_error: bool,
    /// The queue size of 'riemersma', from 2.
    pub queue_size: u32,
    /// The error propagation of 'riemersma', 0 or more.
    pub propagation: f64,
}

impl Default for DitherOptions {
    fn default() -> Self {
        Self {
            kernel: DitherKernel::None,
            strength: 1.0,
            serpentine: true,
            min_distance: 0.0,
            gimp_error: false,
            queue_size: 16,
            propagation: 1.0,
        }
    }
}

impl DitherOptions {
    /// Returns the options of `kernel` with the default values.
    pub fn kernel(kernel: DitherKernel) -> Self {
        Self {
            kernel,
            ..Self::default()
        }
    }
}

/// The options of [`remap`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RemapOptions {
    /// The dithering.
    pub dither: DitherOptions,
    /// The distance formula that finds the nearest color.
    pub distance: ColorDistance,
    /// Map every pixel with alpha 0 to the color nearest `(0, 0, 0, 0)`, and
    /// neither give it nor take from it dither error. The pixels must already
    /// be cleared to `(0, 0, 0, 0)`.
    pub clear_transparent: bool,
}

/// Returns the index of the color of `palette` nearest to `color` and the
/// raw distance, as image-q `calculateRaw`. A tie goes to the lowest index.
/// `palette` must not be empty: an empty palette gives
/// `(0, f64::INFINITY)`.
///
/// The search is image-q `Palette._getNearestIndex`: the distance is
/// `calculateRaw(color, paletteColor)`, and a color replaces the best color
/// only when its distance is strictly less.
pub fn nearest_color(palette: &[Color], color: Color, distance: ColorDistance) -> (usize, f64) {
    if palette.is_empty() {
        return (0, f64::INFINITY);
    }
    Searcher::new(palette, distance).search(color.to_f64())
}

/// Maps each pixel of `image` to a color of `palette` and returns the index
/// of each pixel in row-major order. `palette` must not be empty.
///
/// With dither 'none', the result is image-q 4 `NearestColor`; with a
/// kernel, image-q `ErrorDiffusionArray` or `ErrorDiffusionRiemersma`.
///
/// `strength` multiplies the error that a pixel passes on. With
/// `clear_transparent`, a pixel with alpha 0 maps to the color nearest
/// `(0, 0, 0, 0)`. An error diffusion kernel does not diffuse its error, and
/// the error that other pixels give it is lost. 'riemersma' skips it: the
/// error queue does not change.
///
/// Fails with [`ImageError::InvalidArgument`] when `palette` is empty,
/// `strength` or `min_distance` is not from 0 to 1, `queue_size` is less
/// than 2, or `propagation` is negative or NaN. Fails with
/// [`ImageError::InvalidImage`] when the number of pixels is not
/// `width * height`.
pub(crate) fn remap(
    image: &Sample,
    palette: &[Color],
    options: &RemapOptions,
) -> Result<Vec<u32>, ImageError> {
    validate(palette, &options.dither)?;
    let width = image.width as usize;
    let height = image.height as usize;
    if width.checked_mul(height) != Some(image.pixels.len()) {
        return Err(ImageError::invalid_image(format!(
            "the sample has {} pixels, not {width}x{height}",
            image.pixels.len()
        )));
    }
    let mut searcher = Searcher::new(palette, options.distance);
    let transparent = options
        .clear_transparent
        .then(|| searcher.nearest(Color::TRANSPARENT));
    let mut indices = vec![0u32; image.pixels.len()];
    let dither = &options.dither;
    match dither.kernel {
        DitherKernel::None => {
            for (index, pixel) in indices.iter_mut().zip(&image.pixels) {
                *index = match transparent {
                    Some(transparent) if pixel.a == 0 => transparent,
                    _ => searcher.nearest(*pixel),
                };
            }
        }
        DitherKernel::Riemersma => {
            let weights = riemersma_weights(dither.queue_size, dither.propagation)?;
            let context = Context {
                pixels: &image.pixels,
                width,
                height,
                transparent,
                strength: dither.strength,
            };
            riemersma(&context, &mut searcher, &weights, &mut indices)?;
        }
        kernel => {
            let context = Context {
                pixels: &image.pixels,
                width,
                height,
                transparent,
                strength: dither.strength,
            };
            error_diffusion(
                &context,
                &mut searcher,
                kernel_entries(kernel),
                dither,
                &mut indices,
            )?;
        }
    }
    Ok(indices)
}

/// Checks the palette and the options that the design says fail.
#[inline(never)]
fn validate(palette: &[Color], dither: &DitherOptions) -> Result<(), ImageError> {
    if palette.is_empty() {
        return Err(ImageError::invalid_argument("the palette is empty"));
    }
    if !(0.0..=1.0).contains(&dither.strength) {
        return Err(ImageError::invalid_argument(format!(
            "strength must be from 0 to 1, not {}",
            Float(dither.strength)
        )));
    }
    if !(0.0..=1.0).contains(&dither.min_distance) {
        return Err(ImageError::invalid_argument(format!(
            "minDistance must be from 0 to 1, not {}",
            Float(dither.min_distance)
        )));
    }
    if dither.queue_size < 2 {
        return Err(ImageError::invalid_argument(format!(
            "queueSize must be 2 or more, not {}",
            dither.queue_size
        )));
    }
    if dither.propagation.is_nan() || dither.propagation < 0.0 {
        return Err(ImageError::invalid_argument(format!(
            "propagation must be 0 or more, not {}",
            Float(dither.propagation)
        )));
    }
    Ok(())
}

/// Slots in [`ExactCache`]. The length is a power of two, so the slot index
/// is a shift of the hash. 16384 slots occupy 128 KiB.
const EXACT_CACHE_BITS: u32 = 14;
const EXACT_CACHE_LEN: usize = 1 << EXACT_CACHE_BITS;

/// Palette index stored for an empty slot. `nearest` does not cache this
/// index: a palette index does not use it unless the index does not fit in
/// `u32`, and then the search runs again.
const EXACT_CACHE_EMPTY: u32 = u32::MAX;

/// Open-addressed cache of the palette index for one exact RGBA key.
///
/// The key is the little-endian RGBA word. Each key has one slot, the high
/// bits of a multiplicative hash. A lookup returns the stored index when
/// that slot holds the key. A different key replaces the slot. A later
/// lookup of the replaced key misses, and the search computes the same
/// index. The distance does not read the cache.
struct ExactCache {
    /// Packed slots. The low 32 bits are the key and the high 32 bits are
    /// the palette index. [`EXACT_CACHE_EMPTY`] in the high half means the
    /// slot is empty.
    slots: Vec<u64>,
}

impl ExactCache {
    fn new() -> Self {
        Self {
            slots: vec![u64::from(EXACT_CACHE_EMPTY) << 32; EXACT_CACHE_LEN],
        }
    }

    /// Returns the slot of `key`. The multiplier is odd, so the hash is a
    /// bijection, and the high bits mix the whole key.
    #[inline]
    fn slot(key: u32) -> usize {
        let mixed = u64::from(key).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        (mixed >> (64 - EXACT_CACHE_BITS)) as usize
    }

    /// Returns the palette index stored for `key`.
    #[inline]
    fn get(&self, key: u32) -> Option<u32> {
        let packed = self.slots[Self::slot(key)];
        let index = (packed >> 32) as u32;
        if index != EXACT_CACHE_EMPTY && packed as u32 == key {
            Some(index)
        } else {
            None
        }
    }

    /// Stores `index` for `key`. `index` must not be [`EXACT_CACHE_EMPTY`].
    /// A key that already occupies the slot is replaced.
    #[inline]
    fn insert(&mut self, key: u32, index: u32) {
        debug_assert!(index != EXACT_CACHE_EMPTY);
        let packed = u64::from(index) << 32 | u64::from(key);
        self.slots[Self::slot(key)] = packed;
    }
}

/// Finds the nearest palette color, as image-q `Palette.getNearestColor`,
/// with a cache by the exact RGBA value. image-q caches by the same key.
struct Searcher {
    distance: ColorDistance,
    colors: Vec<[f64; 4]>,
    /// The channels of `colors` in four planes, for the vectorized search.
    planes: Planes,
    level: Level,
    /// The L*a*b* palette colors when the formula uses them, else empty.
    labs: Vec<Lab>,
    /// The chromas of `labs`.
    chromas: Vec<f64>,
    cache: ExactCache,
    /// The index that the last call of `nearest` returned.
    last: usize,
}

impl Searcher {
    fn new(palette: &[Color], distance: ColorDistance) -> Self {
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
            cache: ExactCache::new(),
            last: 0,
        }
    }

    /// Returns the palette color of `index`.
    fn color(&self, index: u32) -> [f64; 4] {
        self.colors.get(index as usize).copied().unwrap_or([0.0; 4])
    }

    /// Returns the index of the nearest color, from the cache when it has
    /// the color.
    fn nearest(&mut self, color: Color) -> u32 {
        let key = u32::from_le_bytes(color.to_rgba());
        if let Some(index) = self.cache.get(key) {
            self.last = index as usize;
            return index;
        }
        // Neighbor pixels have similar colors: the last result is a good
        // first guess for the L*a*b* search.
        let (index, _) = self.search_with_hint(color.to_f64(), Some(self.last));
        self.last = index;
        // The palette length fits in `u32` for every caller; a larger index
        // saturates and then maps to `(0, 0, 0, 0)` in `color`.
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        // `u32::MAX` is the empty mark. Skipping the store leaves the
        // previous key in the slot. The returned index stays `u32::MAX`.
        if index != EXACT_CACHE_EMPTY {
            self.cache.insert(key, index);
        }
        index
    }

    /// Returns the nearest index and its distance, without the cache.
    fn search(&self, color: [f64; 4]) -> (usize, f64) {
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
fn min_index(distances: impl Iterator<Item = f64>) -> (usize, Option<f64>) {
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

/// JavaScript `Math.round`: the nearest integer, and a half rounds up.
fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// image-q `inRange0to255Rounded` followed by `Point.createByRGBA` (`| 0`).
/// NaN gives 0.
fn round_channel(value: f64) -> u8 {
    // The cast saturates and maps NaN to 0.
    js_round(value).clamp(0.0, 255.0) as u8
}

/// The pixels and the options that the dithering loops share.
struct Context<'a> {
    pixels: &'a [Color],
    width: usize,
    height: usize,
    /// The index of the color nearest `(0, 0, 0, 0)` with
    /// `clear_transparent`.
    transparent: Option<u32>,
    strength: f64,
}

impl Context<'_> {
    /// Returns the index of a transparent pixel with `clear_transparent`.
    fn transparent_index(&self, pixel: Color) -> Option<u32> {
        self.transparent.filter(|_| pixel.a == 0)
    }
}

/// An entry of an error diffusion kernel: the weight, the x offset in the
/// scan direction, and the row offset.
type KernelEntry = (f64, isize, usize);

// Stucki and Jarvis have the most neighbors.
const MAX_KERNEL_ENTRIES: usize = 12;

/// Returns the kernel of image-q `ErrorDiffusionArray._setKernel`.
fn kernel_entries(kernel: DitherKernel) -> &'static [KernelEntry] {
    const FLOYD_STEINBERG: &[KernelEntry] = &[
        (7.0 / 16.0, 1, 0),
        (3.0 / 16.0, -1, 1),
        (5.0 / 16.0, 0, 1),
        (1.0 / 16.0, 1, 1),
    ];
    const FALSE_FLOYD_STEINBERG: &[KernelEntry] =
        &[(3.0 / 8.0, 1, 0), (3.0 / 8.0, 0, 1), (2.0 / 8.0, 1, 1)];
    const STUCKI: &[KernelEntry] = &[
        (8.0 / 42.0, 1, 0),
        (4.0 / 42.0, 2, 0),
        (2.0 / 42.0, -2, 1),
        (4.0 / 42.0, -1, 1),
        (8.0 / 42.0, 0, 1),
        (4.0 / 42.0, 1, 1),
        (2.0 / 42.0, 2, 1),
        (1.0 / 42.0, -2, 2),
        (2.0 / 42.0, -1, 2),
        (4.0 / 42.0, 0, 2),
        (2.0 / 42.0, 1, 2),
        (1.0 / 42.0, 2, 2),
    ];
    const ATKINSON: &[KernelEntry] = &[
        (1.0 / 8.0, 1, 0),
        (1.0 / 8.0, 2, 0),
        (1.0 / 8.0, -1, 1),
        (1.0 / 8.0, 0, 1),
        (1.0 / 8.0, 1, 1),
        (1.0 / 8.0, 0, 2),
    ];
    const JARVIS: &[KernelEntry] = &[
        (7.0 / 48.0, 1, 0),
        (5.0 / 48.0, 2, 0),
        (3.0 / 48.0, -2, 1),
        (5.0 / 48.0, -1, 1),
        (7.0 / 48.0, 0, 1),
        (5.0 / 48.0, 1, 1),
        (3.0 / 48.0, 2, 1),
        (1.0 / 48.0, -2, 2),
        (3.0 / 48.0, -1, 2),
        (5.0 / 48.0, 0, 2),
        (3.0 / 48.0, 1, 2),
        (1.0 / 48.0, 2, 2),
    ];
    const BURKES: &[KernelEntry] = &[
        (8.0 / 32.0, 1, 0),
        (4.0 / 32.0, 2, 0),
        (2.0 / 32.0, -2, 1),
        (4.0 / 32.0, -1, 1),
        (8.0 / 32.0, 0, 1),
        (4.0 / 32.0, 1, 1),
        (2.0 / 32.0, 2, 1),
    ];
    const SIERRA: &[KernelEntry] = &[
        (5.0 / 32.0, 1, 0),
        (3.0 / 32.0, 2, 0),
        (2.0 / 32.0, -2, 1),
        (4.0 / 32.0, -1, 1),
        (5.0 / 32.0, 0, 1),
        (4.0 / 32.0, 1, 1),
        (2.0 / 32.0, 2, 1),
        (2.0 / 32.0, -1, 2),
        (3.0 / 32.0, 0, 2),
        (2.0 / 32.0, 1, 2),
    ];
    const TWO_SIERRA: &[KernelEntry] = &[
        (4.0 / 16.0, 1, 0),
        (3.0 / 16.0, 2, 0),
        (1.0 / 16.0, -2, 1),
        (2.0 / 16.0, -1, 1),
        (3.0 / 16.0, 0, 1),
        (2.0 / 16.0, 1, 1),
        (1.0 / 16.0, 2, 1),
    ];
    const SIERRA_LITE: &[KernelEntry] = &[(2.0 / 4.0, 1, 0), (1.0 / 4.0, -1, 1), (1.0 / 4.0, 0, 1)];
    match kernel {
        DitherKernel::FloydSteinberg => FLOYD_STEINBERG,
        DitherKernel::FalseFloydSteinberg => FALSE_FLOYD_STEINBERG,
        DitherKernel::Stucki => STUCKI,
        DitherKernel::Atkinson => ATKINSON,
        DitherKernel::Jarvis => JARVIS,
        DitherKernel::Burkes => BURKES,
        DitherKernel::Sierra => SIERRA,
        DitherKernel::TwoSierra => TWO_SIERRA,
        DitherKernel::SierraLite => SIERRA_LITE,
        DitherKernel::None | DitherKernel::Riemersma => &[],
    }
}

#[cold]
#[inline(never)]
fn too_large(what: &str) -> ImageError {
    ImageError::invalid_argument(format!("{what} is too large"))
}

/// Returns a zeroed vector, or an error when the memory is not available.
fn zeroed<T: Clone + Default>(len: usize, what: &str) -> Result<Vec<T>, ImageError> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).map_err(|_| too_large(what))?;
    values.resize(len, T::default());
    Ok(values)
}

/// A kernel entry prepared for one row and scan direction.
#[derive(Default)]
struct DiffusionNeighbor {
    weight: f64,
    /// The source columns for which this neighbor is inside the image.
    columns: Range<usize>,
    /// The ring index for a valid column `x` is `x.wrapping_add(offset)`.
    offset: usize,
}

/// image-q `ErrorDiffusionArray.quantize`.
fn error_diffusion(
    context: &Context<'_>,
    searcher: &mut Searcher,
    kernel: &[KernelEntry],
    dither: &DitherOptions,
    indices: &mut [u32],
) -> Result<(), ImageError> {
    let Context {
        pixels,
        width,
        height,
        strength,
        ..
    } = *context;
    if width == 0 {
        return Ok(());
    }
    // The error lines form a ring: `base` is the line of the current row,
    // and the line `dy` rows below is `(base + dy) % lines`.
    let lines = kernel.iter().map(|entry| entry.2 + 1).max().unwrap_or(1);
    let mut errors: Vec<[f64; 4]> = zeroed(lines.saturating_mul(width), "the image")?;
    let mut neighbors: [DiffusionNeighbor; MAX_KERNEL_ENTRIES] = Default::default();
    let mut base = 0;
    let max_distance = searcher.distance.max();
    let mut dir: isize = 1;
    for y in 0..height {
        if dither.serpentine {
            dir = -dir;
        }
        // image-q clears the line of the previous row and moves it to the
        // end.
        let start = base * width;
        if let Some(line) = errors.get_mut(start..start + width) {
            line.fill([0.0; 4]);
        }
        base = (base + 1) % lines;

        // Prepare the in-image neighbors once per row. image-q walks the
        // kernel backwards when the row goes left.
        let mut count = 0;
        let mut interior = 0..width;
        for k in 0..kernel.len() {
            let (weight, dx, dy) = kernel[if dir == 1 { k } else { kernel.len() - 1 - k }];
            if dy >= height - y {
                continue;
            }
            let dx = dx * dir;
            let columns = (-dx).max(0) as usize..width.saturating_sub(dx.max(0) as usize);
            if columns.is_empty() {
                continue;
            }
            interior.start = interior.start.max(columns.start);
            interior.end = interior.end.min(columns.end);
            let line = (base + dy) % lines;
            neighbors[count] = DiffusionNeighbor {
                weight,
                columns,
                offset: (line * width).wrapping_add_signed(dx),
            };
            count += 1;
        }
        let row_neighbors = &neighbors[..count];

        for step in 0..width {
            let x = if dir == 1 { step } else { width - 1 - step };
            let index = y * width + x;
            let (Some(pixel), Some(&error)) = (pixels.get(index), errors.get(base * width + x))
            else {
                continue;
            };
            if let Some(transparent) = context.transparent_index(*pixel) {
                if let Some(slot) = indices.get_mut(index) {
                    *slot = transparent;
                }
                continue;
            }
            let original = pixel.to_f64();
            let corrected = Color::new(
                round_channel(original[0] + error[0]),
                round_channel(original[1] + error[1]),
                round_channel(original[2] + error[2]),
                round_channel(original[3] + error[3]),
            );
            let palette_index = searcher.nearest(corrected);
            if let Some(slot) = indices.get_mut(index) {
                *slot = palette_index;
            }
            let palette_color = searcher.color(palette_index);
            // image-q tests `if (this._minColorDistance)`.
            if dither.min_distance != 0.0 {
                let distance = searcher.distance.raw(original, palette_color) / max_distance;
                if distance < dither.min_distance {
                    continue;
                }
            }
            let source = if dither.gimp_error {
                corrected.to_f64()
            } else {
                original
            };
            let e: [f64; 4] = std::array::from_fn(|c| (source[c] - palette_color[c]) * strength);
            let mut diffuse = |neighbor: &DiffusionNeighbor| {
                let cell = &mut errors[x.wrapping_add(neighbor.offset)];
                for c in 0..4 {
                    cell[c] += e[c] * neighbor.weight;
                }
            };
            if interior.contains(&x) {
                for neighbor in row_neighbors {
                    diffuse(neighbor);
                }
            } else {
                for neighbor in row_neighbors
                    .iter()
                    .filter(|neighbor| neighbor.columns.contains(&x))
                {
                    diffuse(neighbor);
                }
            }
        }
    }
    Ok(())
}

/// image-q `ErrorDiffusionRiemersma._createWeights`.
fn riemersma_weights(queue_size: u32, propagation: f64) -> Result<Vec<f64>, ImageError> {
    let size = f64::from(queue_size);
    let multiplier = fdlibm::exp(fdlibm::log(size) / (size - 1.0));
    let mut weights: Vec<f64> = zeroed(queue_size as usize, "queueSize")?;
    let mut next = 1.0;
    for weight in &mut weights {
        *weight = (f64::from(to_int32(next + 0.5)) / size) * propagation;
        next *= multiplier;
    }
    Ok(weights)
}

/// image-q `ErrorDiffusionRiemersma.quantize`.
fn riemersma(
    context: &Context<'_>,
    searcher: &mut Searcher,
    weights: &[f64],
    indices: &mut [u32],
) -> Result<(), ImageError> {
    let size = weights.len();
    let mut queue: Vec<[f64; 4]> = zeroed(size, "queueSize")?;
    let mut head = 0;
    hilbert_curve(context.width, context.height, |x, y| {
        let index = x + y * context.width;
        let Some(pixel) = context.pixels.get(index) else {
            return;
        };
        if let Some(transparent) = context.transparent_index(*pixel) {
            if let Some(slot) = indices.get_mut(index) {
                *slot = transparent;
            }
            return;
        }
        let original = pixel.to_f64();
        let mut sum = original;
        // `errorQueue[(i + head) % size]` for `i` from 0: the entries from
        // `head` to the end, then the entries before `head`.
        let (before_head, from_head) = queue.split_at(head.min(size));
        for (weight, e) in weights.iter().zip(from_head.iter().chain(before_head)) {
            for c in 0..4 {
                sum[c] += e[c] * weight;
            }
        }
        let corrected = Color::new(
            round_channel(sum[0]),
            round_channel(sum[1]),
            round_channel(sum[2]),
            round_channel(sum[3]),
        );
        let palette_index = searcher.nearest(corrected);
        if let Some(slot) = indices.get_mut(index) {
            *slot = palette_index;
        }
        let palette_color = searcher.color(palette_index);
        head = (head + 1) % size;
        let tail = (head + size - 1) % size;
        if let Some(e) = queue.get_mut(tail) {
            *e = std::array::from_fn(|c| (original[c] - palette_color[c]) * context.strength);
        }
    });
    Ok(())
}

/// A direction of the Hilbert curve of image-q.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Up,
    Left,
    Right,
    Down,
}

/// A step of `walkHilbert`: a walk of the next lower level, or a visit and
/// a move.
#[derive(Clone, Copy)]
enum Step {
    Walk(Direction),
    Visit(Direction),
}

impl Direction {
    const ALL: [Self; 4] = [Self::Up, Self::Left, Self::Right, Self::Down];

    const fn index(self) -> usize {
        match self {
            Self::Up => 0,
            Self::Left => 1,
            Self::Right => 2,
            Self::Down => 3,
        }
    }

    const fn delta(self) -> (i64, i64) {
        match self {
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Down => (0, 1),
        }
    }

    /// The steps of `walkHilbert` in this direction.
    const fn steps(self) -> [Step; 7] {
        use Direction::{Down, Left, Right, Up};
        use Step::{Visit, Walk};
        match self {
            Left => [
                Walk(Up),
                Visit(Right),
                Walk(Left),
                Visit(Down),
                Walk(Left),
                Visit(Left),
                Walk(Down),
            ],
            Right => [
                Walk(Down),
                Visit(Left),
                Walk(Right),
                Visit(Up),
                Walk(Right),
                Visit(Right),
                Walk(Up),
            ],
            Up => [
                Walk(Left),
                Visit(Down),
                Walk(Up),
                Visit(Right),
                Walk(Up),
                Visit(Up),
                Walk(Right),
            ],
            Down => [
                Walk(Right),
                Visit(Up),
                Walk(Down),
                Visit(Left),
                Walk(Down),
                Visit(Down),
                Walk(Left),
            ],
        }
    }
}

/// The positions that a walk visits, relative to its start: the move from
/// the start to the end, and the bounding box of the visits.
#[derive(Clone, Copy)]
struct WalkSummary {
    end: (i64, i64),
    /// `(min_x, min_y, max_x, max_y)`, or `None` without visits.
    bounds: Option<(i64, i64, i64, i64)>,
}

/// image-q `hilbertCurve`: calls `visit(x, y)` for each pixel in the order
/// of the curve. A walk whose visits are all outside the image is skipped:
/// image-q walks it, but visits no pixel in it.
fn hilbert_curve(width: usize, height: usize, mut visit: impl FnMut(usize, usize)) {
    if width == 0 || height == 0 {
        return;
    }
    // `Math.floor(Math.log(maxBound) / Math.log(2) + 1)`, at most 33.
    let max_bound = width.max(height) as f64;
    let level = (fdlibm::log(max_bound) / fdlibm::log(2.0) + 1.0).floor();
    let level = if level >= 1.0 { level as usize } else { 0 };
    // `summaries[l][d]` is the summary of a walk of level `l` in direction
    // `d`.
    let mut summaries = vec![
        [WalkSummary {
            end: (0, 0),
            bounds: None,
        }; 4];
        level + 1
    ];
    for l in 1..=level {
        for direction in Direction::ALL {
            let mut position = (0i64, 0i64);
            let mut bounds: Option<(i64, i64, i64, i64)> = None;
            let mut include = |b: (i64, i64, i64, i64)| {
                bounds = Some(match bounds {
                    None => b,
                    Some(a) => (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)),
                });
            };
            for step in direction.steps() {
                match step {
                    Step::Walk(child) => {
                        let summary = summaries[l - 1][child.index()];
                        if let Some(b) = summary.bounds {
                            include((
                                position.0 + b.0,
                                position.1 + b.1,
                                position.0 + b.2,
                                position.1 + b.3,
                            ));
                        }
                        position.0 += summary.end.0;
                        position.1 += summary.end.1;
                    }
                    Step::Visit(movement) => {
                        include((position.0, position.1, position.0, position.1));
                        let (dx, dy) = movement.delta();
                        position.0 += dx;
                        position.1 += dy;
                    }
                }
            }
            summaries[l][direction.index()] = WalkSummary {
                end: position,
                bounds,
            };
        }
    }
    let mut walker = Walker {
        x: 0,
        y: 0,
        width: width as i64,
        height: height as i64,
        summaries: &summaries,
        visit: &mut visit,
    };
    walker.walk(level, Direction::Up);
    walker.visit_and_move(None);
}

/// The state of `walkHilbert`.
struct Walker<'a, F> {
    x: i64,
    y: i64,
    width: i64,
    height: i64,
    summaries: &'a [[WalkSummary; 4]],
    visit: &'a mut F,
}

impl<F: FnMut(usize, usize)> Walker<'_, F> {
    /// `walkHilbert` with `data.level` equal to `level`.
    fn walk(&mut self, level: usize, direction: Direction) {
        if level < 1 {
            return;
        }
        for step in direction.steps() {
            match step {
                Step::Walk(child) => {
                    let summary = self.summaries[level - 1][child.index()];
                    let inside = summary.bounds.is_some_and(|b| {
                        self.x + b.0 < self.width
                            && self.x + b.2 >= 0
                            && self.y + b.1 < self.height
                            && self.y + b.3 >= 0
                    });
                    if inside {
                        self.walk(level - 1, child);
                    } else {
                        self.x += summary.end.0;
                        self.y += summary.end.1;
                    }
                }
                Step::Visit(movement) => self.visit_and_move(Some(movement)),
            }
        }
    }

    /// image-q `visit`: visits the position when it is in the image, then
    /// moves.
    fn visit_and_move(&mut self, movement: Option<Direction>) {
        if (0..self.width).contains(&self.x) && (0..self.height).contains(&self.y) {
            (self.visit)(self.x as usize, self.y as usize);
        }
        if let Some(movement) = movement {
            let (dx, dy) = movement.delta();
            self.x += dx;
            self.y += dy;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::color::WEB_PALETTE;
    use crate::palette::test_support::{Kind, XorShift, test_image};

    /// The palettes of `testPalette` in `tests/palette-reference/remap.mjs`.
    fn test_palette(name: &str) -> Vec<Color> {
        match name {
            "one" => vec![Color::rgb(90, 140, 30)],
            "two" => vec![Color::rgb(20, 30, 40), Color::new(230, 220, 200, 128)],
            "web" => WEB_PALETTE
                .iter()
                .map(|[r, g, b]| Color::rgb(*r, *g, *b))
                .collect(),
            _ => {
                let count = if name == "random16" { 16 } else { 256 };
                let mut rng = XorShift::new(count);
                let mut colors: Vec<Color> = (0..count)
                    .map(|_| {
                        let v = rng.next();
                        let a = [255, 200, 128, 64, 0][(rng.next() % 5) as usize];
                        Color::new(v as u8, (v >> 8) as u8, (v >> 16) as u8, a)
                    })
                    .collect();
                colors[count as usize - 1] = colors[5];
                colors
            }
        }
    }

    /// A case of `cases` in `remap.mjs`.
    #[derive(Clone, Debug)]
    struct Case {
        kind: Kind,
        seed: u32,
        width: u32,
        height: u32,
        palette: &'static str,
        distance: &'static str,
        dither: DitherOptions,
    }

    /// The cases of `cases` in `remap.mjs`, in the same order.
    fn cases() -> Vec<Case> {
        let mut list = Vec::new();
        let mut add = |image: (Kind, u32, u32, u32),
                       palette: &'static str,
                       distance: &'static str,
                       kernel: &'static str,
                       change: &dyn Fn(&mut DitherOptions)| {
            let mut dither = DitherOptions::kernel(DitherKernel::from_name(kernel).unwrap());
            change(&mut dither);
            list.push(Case {
                kind: image.0,
                seed: image.1,
                width: image.2,
                height: image.3,
                palette,
                distance,
                dither,
            });
        };
        let keep = |_: &mut DitherOptions| {};
        let kernels = [
            "floyd-steinberg",
            "false-floyd-steinberg",
            "stucki",
            "atkinson",
            "jarvis",
            "burkes",
            "sierra",
            "two-sierra",
            "sierra-lite",
        ];
        for image in [(Kind::Photo, 1, 40, 30), (Kind::Alpha, 2, 40, 30)] {
            for kernel in ["none"].into_iter().chain(kernels).chain(["riemersma"]) {
                for palette in ["two", "random16", "web", "random256"] {
                    add(image, palette, "euclidean", kernel, &keep);
                }
                if kernel != "none" && kernel != "riemersma" {
                    add(image, "random16", "euclidean", kernel, &|d| {
                        d.serpentine = false
                    });
                }
            }
            for distance in ColorDistance::ALL {
                for palette in ["two", "random16", "random256"] {
                    for kernel in ["none", "floyd-steinberg", "riemersma"] {
                        if *distance != ColorDistance::Euclidean {
                            add(image, palette, distance.as_str(), kernel, &keep);
                        }
                    }
                }
            }
            for kernel in ["floyd-steinberg", "stucki", "atkinson"] {
                for distance in ["euclidean", "ciede2000", "manhattan"] {
                    add(image, "random16", distance, kernel, &|d| {
                        d.min_distance = 0.05
                    });
                    add(image, "random16", distance, kernel, &|d| {
                        d.min_distance = 0.2
                    });
                    add(image, "random16", distance, kernel, &|d| {
                        d.gimp_error = true
                    });
                    add(image, "web", distance, kernel, &|d| {
                        d.gimp_error = true;
                        d.serpentine = false;
                        d.min_distance = 0.02;
                    });
                }
            }
            for (queue_size, propagation) in [
                (2, 1.0),
                (4, 0.5),
                (5, 1.0),
                (32, 1.0),
                (16, 0.0),
                (16, 2.0),
                (100, 0.25),
            ] {
                let change = |d: &mut DitherOptions| {
                    d.queue_size = queue_size;
                    d.propagation = propagation;
                };
                add(image, "random16", "euclidean", "riemersma", &change);
                add(image, "web", "pngquant", "riemersma", &change);
            }
        }
        for (w, h) in [(1, 1), (3, 1), (1, 5), (2, 2), (70, 9), (9, 70), (33, 1)] {
            for kernel in ["none", "floyd-steinberg", "jarvis", "riemersma"] {
                add(
                    (Kind::Photo, 3, w, h),
                    "random16",
                    "euclidean",
                    kernel,
                    &keep,
                );
                add((Kind::Alpha, 4, w, h), "one", "euclidean", kernel, &keep);
            }
        }
        list
    }

    fn fnv1a32(indices: &[u32]) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        for index in indices {
            for byte in index.to_le_bytes() {
                h ^= u32::from(byte);
                h = h.wrapping_mul(0x0100_0193);
            }
        }
        h
    }

    /// The output of `node tests/palette-reference/remap.mjs`.
    #[rustfmt::skip]
const EXPECTED: [u32; 442] = [
    0xd47b7514, 0x132d5e3a, 0x077f920f, 0xc2e18467, 0x3fb97b84, 0x1fe636fa, 0x89da5191, 0x00a82ee9,
    0x1cdd8469, 0xc64c4794, 0xeda08c78, 0x6a3255db, 0x594dd28f, 0x28b6444f, 0x2e68dca4, 0x8fffeabc,
    0xe294c0c6, 0x7f8318fe, 0x4c571ea0, 0xbf560365, 0x1922781f, 0x5be76770, 0x4e065498, 0xdda9009d,
    0x62e667d5, 0xed3a7aa7, 0x5b87a9e3, 0x90f2fb37, 0xdca2b0f0, 0x072c06d4, 0x93794c74, 0x94a56a3b,
    0x41758274, 0x7a89aed9, 0x4b699415, 0xa46c97a8, 0x39bebb85, 0xa2f2062a, 0x10f6680f, 0x25fff584,
    0x738884c7, 0xb7c3a43f, 0x616020dc, 0x7355b9af, 0xe6826034, 0x67c8e8c9, 0x6a344733, 0x98d72c05,
    0xbf442fa0, 0xf259c9f4, 0x7119f088, 0x6da1ddde, 0x634006d7, 0xf96bc134, 0xf73c1f24, 0x6e2b22e5,
    0x5a7680cd, 0x70f15e0c, 0x6ed66fcf, 0x820f23c4, 0x8d46933c, 0x1ee4f773, 0xa1bd0cd5, 0x24527d55,
    0xcc9aad85, 0x50334ce3, 0x3b2d1839, 0xb18d4b84, 0x8133b0d7, 0x7a458f47, 0x57c0969a, 0x8095cf85,
    0xbecdc744, 0x07d7cb25, 0xd211cd67, 0xf5d7e910, 0x0175e1f3, 0xe04900d5, 0x6b426a9e, 0xc890f904,
    0x41ea81f4, 0x5916c055, 0xee5f0ce5, 0x0428ec0b, 0x353c5fa8, 0x867ffe7d, 0xa77f490c, 0x71ac89a2,
    0x0f5776f9, 0x3d0c6574, 0x00c84904, 0x9fde2284, 0x4682f8a1, 0x5f7610f1, 0xfff52062, 0x2a48491a,
    0x83305703, 0x30b9690f, 0x469dac34, 0x6c6d91d4, 0x1f6ddb14, 0xba970fc3, 0x2e470a12, 0x3e3db18d,
    0xb2c89d31, 0x1a21395f, 0xa40e2846, 0x825f3fa4, 0x67e62a75, 0xf622c2d5, 0x9b482a01, 0x5d460528,
    0x8b367ea4, 0xf68525f6, 0xb1f955d8, 0xb1898ee5, 0xc469c074, 0xea837e85, 0x25c84fe5, 0x058bf1ca,
    0x2b28b1a1, 0xda87dc71, 0x4bbb1a66, 0x73dae520, 0x470b5428, 0xa7bafc35, 0xa66341f5, 0xff4bf265,
    0x6866e624, 0x1bcc7f3f, 0x83585590, 0x92d0970d, 0xae02e849, 0x5c1b9f54, 0xba8adf35, 0x5170e044,
    0x265c7e05, 0x130ea8d8, 0x953006ee, 0x143a31b0, 0x75aca554, 0x305f73fb, 0xce96c968, 0x1fe636fa,
    0x7cecfffe, 0x7579cf37, 0xeb600967, 0x2b28b1a1, 0x046a7d45, 0x94993566, 0xfa3e7bd5, 0xa90e89ad,
    0x03b37513, 0x0ea91e60, 0xd5370026, 0x4f1ad41e, 0xadbdd693, 0x667cdbb8, 0x233e07f4, 0xab8755c7,
    0xa20c923d, 0xdfc408d6, 0x724c1a30, 0xc19b5a99, 0x03db91c4, 0x81e96817, 0x9e8eb94b, 0x1922781f,
    0x09aa9ea3, 0x0f47e42f, 0x98837926, 0x280980af, 0x8c052790, 0xe0494d64, 0xd05b6e74, 0x69eefe87,
    0x92ab746b, 0x64b50d21, 0x52c4512a, 0xcc0bc35d, 0x0cae7e36, 0xb8f62c14, 0xf375796d, 0xa2c8618c,
    0xc6ac83ce, 0x958c1983, 0xa1e6b10e, 0x132d5e3a, 0x077f920f, 0x62655755, 0x8de8feb7, 0x4513dcd5,
    0x7e1aca01, 0x8571ee15, 0xa106b659, 0xc9688149, 0x3d824418, 0x3fdfece4, 0xd1329044, 0x6b2635a3,
    0x44d73a15, 0x8fd8e380, 0xe45bb905, 0x30f127ae, 0xbd8cd587, 0x3909c1d9, 0xcf0898a8, 0xc5529ce5,
    0x8715a2d9, 0xa455268b, 0x74f499b1, 0x0f5adeed, 0x28b3ebf5, 0x44c78c7c, 0x16af80c2, 0x9035e072,
    0xb591d229, 0x96ed1ad5, 0x57103297, 0x067d0b9d, 0xba7078dd, 0xb63bebb6, 0x7ce6a1d4, 0x54d050d3,
    0xfd696c92, 0x53567d4f, 0x076e3e9b, 0x5029f185, 0xc4cddb6c, 0x6e95a4c5, 0xad53cfc6, 0x7137d0a0,
    0xbb6ac735, 0xa0989e08, 0xa36a552c, 0xc1052b39, 0xb3935dc9, 0x1a6d38f4, 0x576492e1, 0xdd1ba24c,
    0x585443a1, 0x877a5eac, 0x3b0523f4, 0xe28f20fb, 0x6cd925b7, 0x41dba959, 0xcad92334, 0x68b279d5,
    0xeba7ac84, 0xd4b4674d, 0x7c069de9, 0xff4db805, 0x601e5488, 0x5cff8c40, 0x24e22f3a, 0x5e599f24,
    0xf965ddc4, 0xc677c465, 0x23778145, 0x71d26e45, 0x7aa1a2f0, 0x9c5779d3, 0x42de17e5, 0x154140f2,
    0x84826705, 0x7ea11f35, 0xcf8fed84, 0x31878548, 0x47ee9a1a, 0x3fb28e78, 0x105d471d, 0x6d2c7cd3,
    0x62967dc9, 0xaba23374, 0xb46393c4, 0x10d9ca15, 0xe7d04cfa, 0x15302180, 0x4f900cdb, 0x0c78139f,
    0xc3c79ada, 0xe31e7f9b, 0xdf2b6f14, 0x9ef3d194, 0x0f8fc5a5, 0xa6d6cdfa, 0x08fce36c, 0x42dbf4b4,
    0xcadad6fb, 0xa7d904f2, 0xc740bbd4, 0xd9ca0814, 0x7b69c9a4, 0xa0b5ecd5, 0x1570b5b5, 0x9be38277,
    0xbcc18120, 0x521343f9, 0xb1fa2b39, 0x5adbd439, 0x9ad07cf5, 0xddfd8025, 0x8e0af3b4, 0xe2abd28f,
    0x476c92ae, 0x53359e09, 0x9df49f56, 0x10cc739b, 0x9b2312ad, 0x8c71a484, 0x8c9cdcf5, 0x05a7b9c5,
    0x08cf0ba6, 0x1a7037ff, 0x19b14ba6, 0x717d21ce, 0xe989621b, 0xf81424ae, 0xbe8337b4, 0x97115115,
    0xd862a475, 0xcc90f4f7, 0xee0ce337, 0x618706a0, 0x5b354100, 0xcc3e58be, 0x0871047d, 0xe4c957e5,
    0x672245a4, 0xd4f82584, 0xccd667e1, 0xd6e56bc4, 0xe309b930, 0x953af787, 0x979a17ca, 0x6bd39b4d,
    0x59ebe3c3, 0x8a2505d2, 0x2254ec0b, 0xceb72009, 0xb1fcf40d, 0xe7e1f34d, 0x115c5d16, 0x354c2d91,
    0x1c9f2a5d, 0x01539dd8, 0x2c8e0f6d, 0x8b8b1185, 0x0f9bd40f, 0x35d341b7, 0x872ed946, 0xab708fff,
    0x731b75a0, 0x09455b6b, 0xfb59489c, 0xb6b95542, 0x2e356879, 0xde4d882c, 0x4370a0f9, 0x2f3553c5,
    0x906d912e, 0xc9408476, 0x77aa9bce, 0x147bf7bb, 0xd8df1174, 0x84234f5a, 0xdecd42de, 0x0814a79e,
    0xf7fb9daf, 0xc219abea, 0x5de44815, 0x970cf735, 0x7ea2af66, 0xe34f45ff, 0x2d251d3b, 0x8821e670,
    0xab223243, 0x48032722, 0xa7ad0851, 0x6243d300, 0xa106b659, 0xea522a6f, 0xe2073932, 0xa482ccb8,
    0x64f2b503, 0x3d38f0ac, 0x9bc23426, 0x4b95f515, 0x9bc23426, 0x4b95f515, 0x9bc23426, 0x4b95f515,
    0x9bc23426, 0x4b95f515, 0xa893b2d6, 0xe23c62b5, 0xa893b2d6, 0xe23c62b5, 0xa893b2d6, 0xe23c62b5,
    0xa893b2d6, 0xe23c62b5, 0xfe485786, 0xb9fee455, 0xfe485786, 0xb9fee455, 0xfe485786, 0xb9fee455,
    0xfe485786, 0xb9fee455, 0xd76d4b25, 0x69691905, 0xd76d4b25, 0x69691905, 0xd76d4b25, 0x69691905,
    0xd76d4b25, 0x69691905, 0x4c3f3d0c, 0x33726fa5, 0x425a9cea, 0x33726fa5, 0x0a5febf8, 0x33726fa5,
    0x94b1455c, 0x33726fa5, 0x22c0cf3c, 0x33726fa5, 0x19b00ca8, 0x33726fa5, 0x3c9b88b9, 0x33726fa5,
    0x1290c996, 0x33726fa5, 0xfdd22dd9, 0xe19e2f15, 0x4c9dfbca, 0xe19e2f15, 0x643de9e5, 0xe19e2f15,
    0x17b484a6, 0xe19e2f15,
];

    fn run(case: &Case) -> Vec<u32> {
        let image = test_image(case.seed, case.width, case.height, case.kind);
        let options = RemapOptions {
            dither: case.dither,
            distance: ColorDistance::from_name(case.distance).unwrap(),
            clear_transparent: false,
        };
        remap(&image, &test_palette(case.palette), &options).unwrap()
    }

    #[test]
    fn remap_matches_image_q() {
        let cases = cases();
        assert_eq!(cases.len(), EXPECTED.len());
        let failures: Vec<String> = cases
            .iter()
            .zip(EXPECTED)
            .enumerate()
            .filter_map(|(i, (case, expected))| {
                let actual = fnv1a32(&run(case));
                (actual != expected).then(|| format!("{i}: {case:?}: {actual:#010x}"))
            })
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    fn options(kernel: DitherKernel) -> RemapOptions {
        RemapOptions {
            dither: DitherOptions::kernel(kernel),
            ..RemapOptions::default()
        }
    }

    #[test]
    fn nearest_color_takes_the_lowest_index_of_a_tie() {
        let palette = [
            Color::rgb(10, 10, 10),
            Color::rgb(30, 10, 10),
            Color::rgb(10, 30, 10),
            Color::rgb(30, 10, 10),
        ];
        let color = Color::rgb(20, 10, 10);
        assert_eq!(
            nearest_color(&palette, color, ColorDistance::Euclidean),
            (0, 10.0)
        );
        assert_eq!(
            nearest_color(&palette, Color::rgb(30, 11, 10), ColorDistance::Manhattan),
            (1, 1.0)
        );
        // Equal colors: the first one.
        assert_eq!(
            nearest_color(&palette, Color::rgb(31, 10, 10), ColorDistance::Euclidean),
            (1, 1.0)
        );
        // Without alpha, colors that differ only in alpha tie.
        let palette = [Color::new(5, 5, 5, 0), Color::rgb(5, 5, 5)];
        let (index, distance) = nearest_color(
            &palette,
            Color::rgb(5, 5, 5),
            ColorDistance::EuclideanBt709NoAlpha,
        );
        assert_eq!((index, distance), (0, 0.0));
        assert_eq!(
            nearest_color(&palette, Color::rgb(5, 5, 5), ColorDistance::Euclidean),
            (1, 0.0)
        );
        // The distance is `calculateRaw(color, paletteColor)`: pngquant is not
        // symmetric.
        let (_, distance) = nearest_color(
            &[Color::new(0, 0, 0, 0)],
            Color::rgb(0, 0, 0),
            ColorDistance::Pngquant,
        );
        assert_eq!(distance, 3.0 * 255.0 * 255.0);
        assert_eq!(
            nearest_color(&[], color, ColorDistance::Euclidean),
            (0, f64::INFINITY)
        );
    }

    #[test]
    fn plane_search_equals_the_search_of_each_color() {
        // Palette lengths around `DISTANCE_BLOCK`, with duplicate colors, so
        // that the first of equal distances must win.
        let mut rng = crate::palette::test_support::XorShift::new(3);
        for len in [1, 2, 5, 63, 64, 65, 127, 128, 130, 256] {
            let palette: Vec<Color> = (0..len)
                .map(|i| {
                    if i % 9 == 4 {
                        Color::new(10, 20, 30, 255)
                    } else {
                        Color::from_rgba(rng.next().to_le_bytes())
                    }
                })
                .collect();
            for distance in ColorDistance::ALL.iter().copied() {
                let searcher = Searcher::new(&palette, distance);
                for _ in 0..50 {
                    let [r, g, b, a] = rng.next().to_le_bytes().map(f64::from);
                    let color = if rng.next().is_multiple_of(4) {
                        [10.0, 20.0, 30.0, 255.0]
                    } else {
                        [r + 0.25, g, b - 0.5, a]
                    };
                    let (index, value) = min_index(
                        palette
                            .iter()
                            .map(|other| distance.raw(color, other.to_f64())),
                    );
                    let expected = (index, value.expect("a finite distance"));
                    assert_eq!(searcher.search(color), expected, "{distance:?} {len}");
                }
            }
        }
    }

    #[test]
    fn exact_cache_returns_the_stored_index_until_the_slot_is_replaced() {
        let mut cache = ExactCache::new();
        let key = 0xAABB_CCDD;
        assert_eq!(cache.get(key), None);
        cache.insert(key, 3);
        assert_eq!(cache.get(key), Some(3));

        let slot = ExactCache::slot(key);
        let mut other = key.wrapping_add(1);
        for _ in 0..EXACT_CACHE_LEN.saturating_mul(8) {
            if other != key && ExactCache::slot(other) == slot {
                break;
            }
            other = other.wrapping_add(1);
        }
        assert_eq!(ExactCache::slot(other), slot);
        assert_ne!(other, key);
        cache.insert(other, 4);
        assert_eq!(cache.get(key), None);
        assert_eq!(cache.get(other), Some(4));
        cache.insert(key, 3);
        assert_eq!(cache.get(key), Some(3));
        assert_eq!(cache.get(other), None);
    }

    #[test]
    fn cached_nearest_matches_the_search_after_a_slot_is_replaced() {
        let palette = test_palette("random16");
        let colors: Vec<Color> = (0..EXACT_CACHE_LEN * 2)
            .map(|i| Color::from_rgba(u32::try_from(i).unwrap().to_le_bytes()))
            .collect();
        // One distance for each search path: planes, the scalar metric, and
        // L*a*b*. More colors than slots, so some stored keys are replaced.
        for distance in [
            ColorDistance::Euclidean,
            ColorDistance::ColorMetric,
            ColorDistance::Ciede2000,
        ] {
            let mut cached = Searcher::new(&palette, distance);
            let plain = Searcher::new(&palette, distance);
            for _ in 0..2 {
                for color in &colors {
                    let index = cached.nearest(*color);
                    let (expected, _) = plain.search(color.to_f64());
                    assert_eq!(
                        index,
                        u32::try_from(expected).unwrap_or(u32::MAX),
                        "{distance:?} {color:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn nearest_color_equals_the_search_of_remap() {
        let palette = test_palette("random256");
        let image = test_image(5, 16, 16, Kind::Alpha);
        for distance in ColorDistance::ALL {
            let options = RemapOptions {
                distance: *distance,
                ..RemapOptions::default()
            };
            let indices = remap(&image, &palette, &options).unwrap();
            for (pixel, index) in image.pixels.iter().zip(indices) {
                let (nearest, value) = nearest_color(&palette, *pixel, *distance);
                assert_eq!(nearest as u32, index);
                assert_eq!(
                    value,
                    distance.raw(pixel.to_f64(), palette[nearest].to_f64())
                );
            }
        }
    }

    #[test]
    fn strength_scales_the_error() {
        let palette = test_palette("random16");
        let image = test_image(1, 40, 30, Kind::Photo);
        let none = remap(&image, &palette, &options(DitherKernel::None)).unwrap();
        for kernel in [DitherKernel::FloydSteinberg, DitherKernel::Riemersma] {
            let mut options = options(kernel);
            let full = remap(&image, &palette, &options).unwrap();
            options.dither.strength = 0.0;
            assert_eq!(remap(&image, &palette, &options).unwrap(), none);
            options.dither.strength = 0.5;
            let half = remap(&image, &palette, &options).unwrap();
            assert_ne!(half, none);
            assert_ne!(half, full);
        }
    }

    #[test]
    fn clear_transparent_maps_alpha_0_to_the_transparent_color() {
        let palette = [
            Color::rgb(0, 0, 0),
            Color::rgb(255, 255, 255),
            Color::TRANSPARENT,
        ];
        let mut options = options(DitherKernel::None);
        options.clear_transparent = true;
        // A pixel with alpha 0 that is not cleared still maps to the color
        // nearest (0, 0, 0, 0).
        let image = Sample::row(vec![
            Color::new(250, 250, 250, 0),
            Color::rgb(250, 250, 250),
        ]);
        assert_eq!(remap(&image, &palette, &options).unwrap(), [2, 1]);
        options.clear_transparent = false;
        assert_eq!(remap(&image, &palette, &options).unwrap(), [1, 1]);

        // Floyd–Steinberg left to right with the GIMP error: the transparent
        // pixel gets 26.25 from the first pixel, maps to index 2, and passes
        // 26 * 7 / 16 to the last pixel, which becomes white. With
        // `clear_transparent`, it passes nothing.
        let image = Sample::row(vec![
            Color::rgb(60, 60, 60),
            Color::TRANSPARENT,
            Color::rgb(120, 120, 120),
        ]);
        let mut options = options_with(DitherKernel::FloydSteinberg, |d| {
            d.serpentine = false;
            d.gimp_error = true;
        });
        assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 1]);
        options.clear_transparent = true;
        assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 0]);

        // Riemersma with a queue of 2 (weights 0.5 and 1): the transparent
        // pixel takes a place in the queue, so the last pixel gets half the
        // error of the first one, 120, and becomes black. With
        // `clear_transparent`, the queue skips the pixel: 140 becomes white.
        let mut order = Vec::new();
        hilbert_curve(3, 1, |x, y| order.push((x, y)));
        assert_eq!(order, [(0, 0), (1, 0), (2, 0)]);
        let image = Sample::row(vec![
            Color::rgb(40, 40, 40),
            Color::TRANSPARENT,
            Color::rgb(100, 100, 100),
        ]);
        let mut options = options_with(DitherKernel::Riemersma, |d| d.queue_size = 2);
        assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 0]);
        options.clear_transparent = true;
        assert_eq!(remap(&image, &palette, &options).unwrap(), [0, 2, 1]);
    }

    fn options_with(kernel: DitherKernel, change: impl Fn(&mut DitherOptions)) -> RemapOptions {
        let mut options = options(kernel);
        change(&mut options.dither);
        options
    }

    #[test]
    fn clear_transparent_keeps_the_other_pixels() {
        let palette = test_palette("random16");
        let transparent = nearest_color(&palette, Color::TRANSPARENT, ColorDistance::Euclidean).0;
        let mut image = test_image(2, 40, 30, Kind::Alpha);
        for pixel in &mut image.pixels {
            if pixel.a == 0 {
                *pixel = Color::TRANSPARENT;
            }
        }
        for kernel in DitherKernel::ALL {
            let mut options = options(*kernel);
            options.clear_transparent = true;
            let cleared = remap(&image, &palette, &options).unwrap();
            for (pixel, index) in image.pixels.iter().zip(&cleared) {
                if pixel.a == 0 {
                    assert_eq!(*index as usize, transparent);
                }
            }
            // Without a transparent pixel, the option changes nothing.
            let opaque = test_image(1, 40, 30, Kind::Photo);
            let with = remap(&opaque, &palette, &options).unwrap();
            options.clear_transparent = false;
            assert_eq!(with, remap(&opaque, &palette, &options).unwrap());
        }
    }

    #[test]
    fn invalid_options_fail() {
        let palette = [Color::rgb(1, 2, 3)];
        let image = test_image(1, 4, 4, Kind::Photo);
        let fails = |options: RemapOptions, palette: &[Color]| {
            matches!(
                remap(&image, palette, &options),
                Err(ImageError::InvalidArgument { .. })
            )
        };
        assert!(fails(RemapOptions::default(), &[]));
        let invalid: [&dyn Fn(&mut DitherOptions); 9] = [
            &|d| d.strength = -0.1,
            &|d| d.strength = 1.5,
            &|d| d.strength = f64::NAN,
            &|d| d.min_distance = -0.01,
            &|d| d.min_distance = 1.01,
            &|d| d.queue_size = 1,
            &|d| d.queue_size = 0,
            &|d| d.propagation = -1.0,
            &|d| d.propagation = f64::NAN,
        ];
        for change in invalid {
            for kernel in DitherKernel::ALL {
                let mut options = options(*kernel);
                change(&mut options.dither);
                assert!(fails(options, &palette), "{options:?}");
            }
        }
        let valid: [&dyn Fn(&mut DitherOptions); 6] = [
            &|d| d.strength = 0.0,
            &|d| d.strength = 1.0,
            &|d| d.min_distance = 1.0,
            &|d| d.queue_size = 2,
            &|d| d.propagation = 0.0,
            &|d| d.propagation = 100.0,
        ];
        for change in valid {
            let mut options = options(DitherKernel::Riemersma);
            change(&mut options.dither);
            assert!(remap(&image, &palette, &options).is_ok(), "{options:?}");
        }
    }

    #[test]
    fn a_sample_of_the_wrong_size_fails() {
        let image = Sample {
            width: 3,
            height: 2,
            pixels: vec![Color::rgb(0, 0, 0); 5],
        };
        let result = remap(&image, &[Color::rgb(0, 0, 0)], &RemapOptions::default());
        assert!(matches!(result, Err(ImageError::InvalidImage { .. })));
    }

    #[test]
    fn an_empty_image_gives_no_indices() {
        for kernel in DitherKernel::ALL {
            for (width, height) in [(0, 0), (0, 5), (5, 0)] {
                let image = Sample {
                    width,
                    height,
                    pixels: Vec::new(),
                };
                let result = remap(&image, &[Color::rgb(0, 0, 0)], &options(*kernel));
                assert_eq!(result.unwrap(), Vec::<u32>::new());
            }
        }
    }

    /// `hilbertCurve` of image-q without the skipped walks.
    fn full_hilbert_curve(width: usize, height: usize) -> Vec<(usize, usize)> {
        fn walk(state: &mut (i64, i64, Vec<(i64, i64)>), level: usize, direction: Direction) {
            if level < 1 {
                return;
            }
            for step in direction.steps() {
                match step {
                    Step::Walk(child) => walk(state, level - 1, child),
                    Step::Visit(movement) => {
                        state.2.push((state.0, state.1));
                        let (dx, dy) = movement.delta();
                        state.0 += dx;
                        state.1 += dy;
                    }
                }
            }
        }
        let level = (fdlibm::log(width.max(height) as f64) / fdlibm::log(2.0) + 1.0).floor();
        let mut state = (0, 0, Vec::new());
        walk(&mut state, level as usize, Direction::Up);
        state.2.push((state.0, state.1));
        state
            .2
            .into_iter()
            .filter(|(x, y)| (0..width as i64).contains(x) && (0..height as i64).contains(y))
            .map(|(x, y)| (x as usize, y as usize))
            .collect()
    }

    #[test]
    fn skipped_walks_keep_the_order_of_the_curve() {
        let mut sizes: Vec<(usize, usize)> = Vec::new();
        for width in 1..=17 {
            for height in 1..=17 {
                sizes.push((width, height));
            }
        }
        sizes.extend([(1, 100), (100, 3), (64, 64), (65, 2), (128, 1), (129, 1)]);
        for (width, height) in sizes {
            let mut order = Vec::new();
            hilbert_curve(width, height, |x, y| order.push((x, y)));
            assert_eq!(order, full_hilbert_curve(width, height), "{width}x{height}");
            assert_eq!(order.len(), width * height);
        }
    }

    /// Prints the time of the remap of a 1-megapixel photo. Run with
    /// `cargo test --release -p anyfiles_image --lib remap_timing --
    /// --ignored --nocapture`.
    #[test]
    #[ignore]
    fn remap_timing() {
        let image = test_image(9, 1000, 1000, Kind::Photo);
        for (palette, distance, kernel) in [
            ("random256", ColorDistance::Euclidean, DitherKernel::None),
            (
                "random256",
                ColorDistance::Euclidean,
                DitherKernel::FloydSteinberg,
            ),
            ("random256", ColorDistance::Euclidean, DitherKernel::Jarvis),
            (
                "random256",
                ColorDistance::Euclidean,
                DitherKernel::Riemersma,
            ),
            (
                "random16",
                ColorDistance::Euclidean,
                DitherKernel::FloydSteinberg,
            ),
            (
                "random256",
                ColorDistance::Manhattan,
                DitherKernel::FloydSteinberg,
            ),
            (
                "random256",
                ColorDistance::Pngquant,
                DitherKernel::FloydSteinberg,
            ),
            ("random256", ColorDistance::Ciede2000, DitherKernel::None),
            (
                "random256",
                ColorDistance::Ciede2000,
                DitherKernel::FloydSteinberg,
            ),
            (
                "random16",
                ColorDistance::Ciede2000,
                DitherKernel::FloydSteinberg,
            ),
            (
                "random256",
                ColorDistance::Cie94Textiles,
                DitherKernel::FloydSteinberg,
            ),
        ] {
            let palette = test_palette(palette);
            let options = RemapOptions {
                dither: DitherOptions::kernel(kernel),
                distance,
                clear_transparent: false,
            };
            let start = std::time::Instant::now();
            let indices = remap(&image, &palette, &options).unwrap();
            let elapsed = start.elapsed();
            let start = std::time::Instant::now();
            let quality = crate::palette::quality::mse(&image.pixels, &palette, &indices);
            println!(
                "{} colors, {}, {}: {elapsed:?} (mse {quality:.1} in {:?})",
                palette.len(),
                distance.as_str(),
                kernel.as_str(),
                start.elapsed()
            );
        }
    }
}
