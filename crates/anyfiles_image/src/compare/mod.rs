//! Pixel-level image comparison, compatible with the npm package pixelmatch.
//!
//! The algorithms are ports of pixelmatch by Volodymyr Agafonkin and Mapbox
//! (ISC license, <https://github.com/mapbox/pixelmatch>). For each
//! [`Algorithm`], the diff count and the diff image are byte-identical to the
//! pixelmatch version that the algorithm names, when pixelmatch writes into a
//! `Uint8Array`.
//!
//! ```text
//! ISC License
//!
//! Copyright (c) 2025, Mapbox
//!
//! Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted, provided that the above
//! copyright notice and this permission notice appear in all copies.
//!
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
//! REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
//! AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
//! INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
//! LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
//! OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
//! PERFORMANCE OF THIS SOFTWARE.
//! ```

mod js;
mod pixelmatch6;
mod pixelmatch7;
mod pixelmatch8;

pub use crate::io::ImageInput;
pub use crate::raw::Rect;

use fearless_simd::{Level, Simd, dispatch};

use crate::codec::{DecodeOptions, EncodeOptions, encode, read_decode_header};
use crate::color::byte_of_integer;
use crate::error::{CompareInput, ImageError};
use crate::io::LoadedImage;
use crate::par;
use crate::raw::{PixelFormat, RawImage, RawImageRef};

/// The pixelmatch version whose results [`compare`] reproduces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Algorithm {
    /// pixelmatch 8.0.0: the OKLab HyAB color metric.
    #[default]
    Pixelmatch8,
    /// pixelmatch 7.2.0: the YIQ color metric with a checkerboard
    /// background.
    Pixelmatch7,
    /// pixelmatch 5.x and 6.x: the YIQ color metric with a white background.
    Pixelmatch6,
}

impl Algorithm {
    /// Every algorithm.
    pub const ALL: &'static [Self] = &[Self::Pixelmatch8, Self::Pixelmatch7, Self::Pixelmatch6];

    /// Returns the stable identifier of the algorithm, for example
    /// `"pixelmatch8"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pixelmatch8 => "pixelmatch8",
            Self::Pixelmatch7 => "pixelmatch7",
            Self::Pixelmatch6 => "pixelmatch6",
        }
    }

    /// Returns the algorithm with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// Options of [`compare`]. The names and the defaults are the names and the
/// defaults of pixelmatch 8.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CompareOptions<'a> {
    /// The pixelmatch version whose results to reproduce.
    pub algorithm: Algorithm,
    /// How different two colors must be to count as different, from 0 to 1.
    /// Default: 0.1.
    pub threshold: f64,
    /// Count anti-aliased pixels as differences. Default: `false`.
    pub include_aa: bool,
    /// The opacity of unchanged pixels in the diff image, from 0 to 1.
    /// Default: 0.1.
    pub alpha: f64,
    /// The color of anti-aliased pixels in the diff image.
    pub aa_color: [u8; 3],
    /// The color of different pixels in the diff image.
    pub diff_color: [u8; 3],
    /// The color of different pixels that are darker in the second image.
    /// `None` uses `diff_color`.
    pub diff_color_alt: Option<[u8; 3]>,
    /// Draw only the differences, on the existing content of the output.
    pub diff_mask: bool,
    /// Blend semi-transparent pixels with a checkerboard, not with white.
    /// `Pixelmatch6` ignores this option. Default: `true`.
    pub checkerboard: bool,
    /// Also calculate the largest diff count in any N x N window.
    pub window_size: Option<u32>,
    /// One byte for each pixel. The comparison skips pixels with a non-zero
    /// value.
    pub ignore_mask: Option<&'a [u8]>,
}

impl Default for CompareOptions<'_> {
    fn default() -> Self {
        Self {
            algorithm: Algorithm::Pixelmatch8,
            threshold: 0.1,
            include_aa: false,
            alpha: 0.1,
            aa_color: [255, 255, 0],
            diff_color: [255, 0, 0],
            diff_color_alt: None,
            diff_mask: false,
            checkerboard: true,
            window_size: None,
            ignore_mask: None,
        }
    }
}

/// The result of [`compare`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompareResult {
    /// The width of the images.
    pub width: u32,
    /// The height of the images.
    pub height: u32,
    /// The number of different pixels. This is the return value of
    /// pixelmatch without `windowSize`.
    pub diff_pixels: u64,
    /// The number of different pixels that the comparison ignored as
    /// anti-aliasing.
    pub antialiased_pixels: u64,
    /// The largest number of different pixels in any window. This is the
    /// return value of pixelmatch with `windowSize`. `None` when
    /// `window_size` is not set.
    pub window_diff_pixels: Option<u64>,
    /// The smallest rectangle that contains all different pixels.
    pub diff_bounds: Option<Rect>,
}

/// The number of pixels checked together by the SIMD fast-skip filter.
const SKIP_BLOCK: usize = 16;

/// The parts of a pixelmatch version that differ from the other versions.
trait Metric {
    /// Returns 0 when the colors at `pos` match. Otherwise returns 1, or -1
    /// when the pixel of `img2` is darker. Called only for pixels whose bytes
    /// differ.
    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8;

    /// Returns `true` when the colors are provably within the threshold, so
    /// [`Metric::delta`] would return 0. A cheap check before `delta`.
    fn within_threshold(&self, _p1: [u8; 4], _p2: [u8; 4]) -> bool {
        false
    }

    /// Returns `true` when every pixel pair in the [`SKIP_BLOCK`]-pixel block
    /// is either identical or provably within the threshold. Compiled inside
    /// `dispatch!` so the compiler vectorizes the block check.
    #[inline(always)]
    fn block_within_threshold(
        &self,
        _b1: &[[u8; 4]; SKIP_BLOCK],
        _b2: &[[u8; 4]; SKIP_BLOCK],
    ) -> bool {
        false
    }

    /// The brightness difference between the center pixel at `center` and
    /// its neighbor at `neighbor`, for the anti-aliasing detector.
    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64;

    /// The gray value of an unchanged pixel in the diff image.
    fn gray(img: &[u8], pos: usize, alpha: f64) -> f64;
}

/// The largest eigenvalue of the quadratic form of the YIQ metric,
/// 0.25607814..., rounded up.
const YIQ_LAMBDA_MAX: f64 = 0.2560782;

/// The largest sum of squared channel differences of two opaque colors that
/// is provably within `max_delta` in the YIQ metric. The YIQ delta is at most
/// `YIQ_LAMBDA_MAX * (dr^2 + dg^2 + db^2)`. The margin keeps a color on the
/// boundary from a wrong result because of floating-point rounding.
fn yiq_reject_bound(max_delta: f64) -> u32 {
    (max_delta / YIQ_LAMBDA_MAX * (1.0 - 1e-6)).floor() as u32
}

/// Returns `true` when both colors are opaque and the sum of the squared
/// channel differences is not more than `bound`.
fn yiq_within(p1: [u8; 4], p2: [u8; 4], bound: u32) -> bool {
    if p1[3] != 255 || p2[3] != 255 {
        return false;
    }
    let d = |c: usize| u32::from(p1[c].abs_diff(p2[c]));
    let (dr, dg, db) = (d(0), d(1), d(2));
    dr * dr + dg * dg + db * db <= bound
}

/// Returns `true` when every pixel pair in the block is identical, or all
/// pixels are opaque and within the squared YIQ `bound`.
#[inline(always)]
fn yiq_block_within(b1: &[[u8; 4]; SKIP_BLOCK], b2: &[[u8; 4]; SKIP_BLOCK], bound: u32) -> bool {
    let mut diff_or = 0u8;
    let mut alpha_and = 255u8;
    let mut max_sq = 0u32;
    for (&p1, &p2) in b1.iter().zip(b2) {
        diff_or |= (p1[0] ^ p2[0]) | (p1[1] ^ p2[1]) | (p1[2] ^ p2[2]) | (p1[3] ^ p2[3]);
        alpha_and &= p1[3] & p2[3];
        let dr = u32::from(p1[0].abs_diff(p2[0]));
        let dg = u32::from(p1[1].abs_diff(p2[1]));
        let db = u32::from(p1[2].abs_diff(p2[2]));
        max_sq = max_sq.max(dr * dr + dg * dg + db * db);
    }
    diff_or == 0 || (alpha_and == 255 && max_sq <= bound)
}

fn validate(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&[u8]>,
    options: &CompareOptions<'_>,
) -> Result<(), ImageError> {
    let PixelFormat::Rgba8 = a.pixel_format();
    let PixelFormat::Rgba8 = b.pixel_format();
    if a.dimensions() != b.dimensions() {
        return Err(ImageError::SizeMismatch {
            expected: a.dimensions(),
            actual: b.dimensions(),
        });
    }
    validate_options(options)?;
    let pixels = a.data().len() / 4;
    check_ignore_mask(options, pixels as u64)?;
    if let Some(output) = output
        && output.len() != a.data().len()
    {
        return Err(ImageError::invalid_argument(format!(
            "the output must have {} bytes, not {}",
            a.data().len(),
            output.len()
        )));
    }
    Ok(())
}

fn check_ignore_mask(options: &CompareOptions<'_>, pixels: u64) -> Result<(), ImageError> {
    if let Some(mask) = options.ignore_mask
        && mask.len() as u64 != pixels
    {
        return Err(ImageError::invalid_argument(format!(
            "the ignore mask must have {pixels} bytes (one for each pixel), not {}",
            mask.len()
        )));
    }
    Ok(())
}

/// Formats a floating-point value for an invalid-argument error message
/// without linking `core::fmt::float`.
#[cold]
#[inline(never)]
fn format_f64(value: f64) -> String {
    use std::fmt::Write;
    if value.is_nan() {
        return "NaN".to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    let abs = value.abs();
    if abs == 0.0 {
        return format!("{sign}0");
    }
    if abs.fract() == 0.0 && abs < ((1u64 << 53) as f64) {
        return format!("{sign}{}", abs as u64);
    }
    let mut out = String::from(sign);
    let (mantissa, exp) = if (1e-4..1e9).contains(&abs) {
        (abs, None)
    } else {
        let mut m = abs;
        let mut e = 0i32;
        while m >= 10.0 {
            m /= 10.0;
            e += 1;
        }
        while m < 1.0 {
            m *= 10.0;
            e -= 1;
        }
        (m, Some(e))
    };
    const SCALE: u64 = 1_000_000_000;
    let scaled = (mantissa * SCALE as f64).round() as u64;
    let int_part = scaled / SCALE;
    let mut frac = scaled % SCALE;
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        let mut digits = 9usize;
        while frac.is_multiple_of(10) {
            frac /= 10;
            digits -= 1;
        }
        let _ = write!(out, ".{frac:0digits$}");
    }
    if let Some(e) = exp {
        let _ = write!(out, "e{e}");
    }
    out
}

fn validate_options(options: &CompareOptions<'_>) -> Result<(), ImageError> {
    if !(0.0..=1.0).contains(&options.threshold) {
        return Err(ImageError::invalid_argument(format!(
            "threshold must be from 0 to 1, not {}",
            format_f64(options.threshold)
        )));
    }
    if !(0.0..=1.0).contains(&options.alpha) {
        return Err(ImageError::invalid_argument(format!(
            "alpha must be from 0 to 1, not {}",
            format_f64(options.alpha)
        )));
    }
    if options.window_size == Some(0) {
        return Err(ImageError::invalid_argument(
            "the window size must be 1 or more",
        ));
    }
    Ok(())
}

/// Compares two RGBA images pixel by pixel, as pixelmatch does.
///
/// When `output` is `Some`, the function draws the diff image into it. It
/// writes every pixel, except with `diff_mask`, where it writes only the
/// different pixels.
pub fn compare(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&mut [u8]>,
    options: &CompareOptions<'_>,
) -> Result<CompareResult, ImageError> {
    let height = a.height() as usize;
    let base_rows = (BAND_PIXELS / (a.width() as usize).max(1)).max(1);
    let band_rows = if height > base_rows {
        base_rows.max(height.div_ceil(par::max_tasks()))
    } else {
        base_rows
    };
    compare_in_bands(a, b, output, options, band_rows)
}

/// [`compare`] with bands of `band_rows` rows.
fn compare_in_bands(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&mut [u8]>,
    options: &CompareOptions<'_>,
    band_rows: usize,
) -> Result<CompareResult, ImageError> {
    validate(a, b, output.as_deref(), options)?;
    run(a, b, output, options, band_rows)
}

/// Concrete dispatch enum over the three pixelmatch metrics so `run`,
/// `run_band`, `antialiased`, and the rayon band pipeline are compiled once
/// instead of three times.
enum ActiveMetric {
    Pixelmatch8(Box<pixelmatch8::Pixelmatch8>),
    Pixelmatch7(pixelmatch7::Pixelmatch7),
    Pixelmatch6(pixelmatch6::Pixelmatch6),
}

impl ActiveMetric {
    fn new(options: &CompareOptions<'_>) -> Self {
        match options.algorithm {
            Algorithm::Pixelmatch8 => {
                Self::Pixelmatch8(Box::new(pixelmatch8::Pixelmatch8::new(options)))
            }
            Algorithm::Pixelmatch7 => Self::Pixelmatch7(pixelmatch7::Pixelmatch7::new(options)),
            Algorithm::Pixelmatch6 => Self::Pixelmatch6(pixelmatch6::Pixelmatch6::new(options)),
        }
    }

    #[inline]
    fn within_threshold(&self, p1: [u8; 4], p2: [u8; 4]) -> bool {
        match self {
            Self::Pixelmatch8(m) => m.within_threshold(p1, p2),
            Self::Pixelmatch7(m) => m.within_threshold(p1, p2),
            Self::Pixelmatch6(m) => m.within_threshold(p1, p2),
        }
    }

    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8 {
        match self {
            Self::Pixelmatch8(m) => m.delta(img1, img2, pos),
            Self::Pixelmatch7(m) => m.delta(img1, img2, pos),
            Self::Pixelmatch6(m) => m.delta(img1, img2, pos),
        }
    }

    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64 {
        match self {
            Self::Pixelmatch8(m) => m.brightness(img, center, neighbor),
            Self::Pixelmatch7(m) => m.brightness(img, center, neighbor),
            Self::Pixelmatch6(m) => m.brightness(img, center, neighbor),
        }
    }
}

fn draw(output: &mut [u8], pos: usize, [r, g, b]: [u8; 3]) {
    output[pos..pos + 4].copy_from_slice(&[r, g, b, 255]);
}

/// Draws the gray background of one row. Pixelmatch 7 and 8 use the exact
/// same gray formula, so only two SIMD loops are compiled.
fn draw_gray_row(level: Level, algorithm: Algorithm, output: &mut [u8], row: &[u8], alpha: f64) {
    match algorithm {
        Algorithm::Pixelmatch6 => {
            dispatch!(level, simd => draw_gray_row_with::<_, pixelmatch6::Pixelmatch6>(simd, output, row, alpha));
        }
        Algorithm::Pixelmatch7 | Algorithm::Pixelmatch8 => {
            dispatch!(level, simd => draw_gray_row_with::<_, pixelmatch7::Pixelmatch7>(simd, output, row, alpha));
        }
    }
}

/// Finds the first [`SKIP_BLOCK`]-pixel block in `row1[start_block..]` and
/// `row2[start_block..]` that cannot be skipped as identical or within
/// threshold. Pixelmatch 6 and 7 share the YIQ block filter.
fn next_active_block(
    level: Level,
    metric: &ActiveMetric,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    match metric {
        ActiveMetric::Pixelmatch8(m) => {
            dispatch!(level, simd => next_active_block_with(simd, m.as_ref(), row1, row2, start_block))
        }
        ActiveMetric::Pixelmatch7(m) => {
            let bound = m.reject_bound();
            dispatch!(level, simd => next_active_block_yiq(simd, bound, row1, row2, start_block))
        }
        ActiveMetric::Pixelmatch6(m) => {
            let bound = m.reject_bound();
            dispatch!(level, simd => next_active_block_yiq(simd, bound, row1, row2, start_block))
        }
    }
}

#[inline(always)]
fn next_active_block_with<S: Simd, M: Metric>(
    _simd: S,
    metric: &M,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    let blocks1 = row1.as_chunks::<SKIP_BLOCK>().0;
    let blocks2 = row2.as_chunks::<SKIP_BLOCK>().0;
    for index in start_block..blocks1.len() {
        if !metric.block_within_threshold(&blocks1[index], &blocks2[index]) {
            return index;
        }
    }
    blocks1.len()
}

#[inline(always)]
fn next_active_block_yiq<S: Simd>(
    _simd: S,
    bound: u32,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    let blocks1 = row1.as_chunks::<SKIP_BLOCK>().0;
    let blocks2 = row2.as_chunks::<SKIP_BLOCK>().0;
    for index in start_block..blocks1.len() {
        if !yiq_block_within(&blocks1[index], &blocks2[index], bound) {
            return index;
        }
    }
    blocks1.len()
}

/// The code of [`draw_gray_row`]. `dispatch!` compiles it for each SIMD
/// level of the CPU, and the compiler vectorizes the loop.
#[inline(always)]
fn draw_gray_row_with<S: Simd, M: Metric>(_simd: S, output: &mut [u8], row: &[u8], alpha: f64) {
    for (out, pixel) in output
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(row.as_chunks::<4>().0)
    {
        let gray = gray_byte(M::gray(pixel, 0, alpha));
        *out = [gray, gray, gray, 255];
    }
}

/// Converts a gray value of [`Metric::gray`] to a byte: `gray as u8`, with
/// an operation that the compiler vectorizes. `alpha` is from 0 to 1, so the
/// gray value is from 0 to a little more than 255, and the result is the
/// same as `js::to_uint8`.
#[inline(always)]
fn gray_byte(gray: f64) -> u8 {
    byte_of_integer(gray.trunc().clamp(0.0, 255.0))
}

/// The number of pixels in one band of rows. The comparison processes the
/// bands in parallel. An image with only one band is compared on the calling
/// thread, because the start of parallel work costs more than it saves.
const BAND_PIXELS: usize = 1 << 16;

/// The result of one band.
#[derive(Default)]
struct BandResult {
    diff_pixels: u64,
    antialiased_pixels: u64,
    diff_rows: Option<(usize, usize)>,
    min_x: usize,
    max_x: usize,
}

/// The read-only state that every band uses.
struct Shared<'a> {
    img1: &'a [u8],
    img2: &'a [u8],
    p1: &'a [[u8; 4]],
    p2: &'a [[u8; 4]],
    width: usize,
    height: usize,
    options: &'a CompareOptions<'a>,
}

fn merge_band_results(left: BandResult, right: BandResult) -> BandResult {
    let (diff_rows, min_x, max_x) = match (left.diff_rows, right.diff_rows) {
        (Some((l_first, _)), Some((_, r_last))) => (
            Some((l_first, r_last)),
            left.min_x.min(right.min_x),
            left.max_x.max(right.max_x),
        ),
        (Some(rows), None) => (Some(rows), left.min_x, left.max_x),
        (None, Some(rows)) => (Some(rows), right.min_x, right.max_x),
        (None, None) => (None, usize::MAX, 0),
    };
    BandResult {
        diff_pixels: left.diff_pixels + right.diff_pixels,
        antialiased_pixels: left.antialiased_pixels + right.antialiased_pixels,
        diff_rows,
        min_x,
        max_x,
    }
}

fn run_bands(
    shared: &Shared<'_>,
    y0: usize,
    y1: usize,
    output: Option<&mut [u8]>,
    mask: Option<&mut [u8]>,
    band_rows: usize,
) -> BandResult {
    let rows = y1 - y0;
    if rows <= band_rows {
        let mut metric = ActiveMetric::new(shared.options);
        return run_band(shared, &mut metric, y0, y1, output, mask);
    }
    let mid_rows = rows / 2;
    let mid_y = y0 + mid_rows;
    let (out_l, out_r) = match output {
        Some(out) => {
            let (l, r) = out.split_at_mut(mid_rows * shared.width * 4);
            (Some(l), Some(r))
        }
        None => (None, None),
    };
    let (mask_l, mask_r) = match mask {
        Some(m) => {
            let (l, r) = m.split_at_mut(mid_rows * shared.width);
            (Some(l), Some(r))
        }
        None => (None, None),
    };
    let (left, right) = par::join(
        || run_bands(shared, y0, mid_y, out_l, mask_l, band_rows),
        || run_bands(shared, mid_y, y1, out_r, mask_r, band_rows),
    );
    merge_band_results(left, right)
}

fn run(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&mut [u8]>,
    options: &CompareOptions<'_>,
    band_rows: usize,
) -> Result<CompareResult, ImageError> {
    let width = a.width() as usize;
    let height = a.height() as usize;
    let len = width * height;
    let (img1, img2) = (a.data(), b.data());
    let shared = Shared {
        img1,
        img2,
        p1: img1.as_chunks::<4>().0,
        p2: img2.as_chunks::<4>().0,
        width,
        height,
        options,
    };

    // 0: same or ignored, 1: different, 2: anti-aliased.
    let mut mask = options.window_size.map(|_| vec![0u8; len]);

    // Each leaf band makes its own metric, because a metric has a cache.
    let band = run_bands(&shared, 0, height, output, mask.as_deref_mut(), band_rows);

    let mut result = CompareResult {
        width: a.width(),
        height: a.height(),
        diff_pixels: band.diff_pixels,
        antialiased_pixels: band.antialiased_pixels,
        window_diff_pixels: options.window_size.map(|_| 0),
        diff_bounds: None,
    };

    if let Some((first_diff_y, last_diff_y)) = band.diff_rows {
        result.diff_bounds = Some(Rect {
            x: band.min_x as u32,
            y: first_diff_y as u32,
            width: (band.max_x - band.min_x + 1) as u32,
            height: (last_diff_y - first_diff_y + 1) as u32,
        });
        if let (Some(mask), Some(window_size)) = (mask, options.window_size) {
            result.window_diff_pixels = Some(max_window_count(
                &mask,
                width,
                height,
                window_size as usize,
                first_diff_y,
                last_diff_y,
            ));
        }
    }
    Ok(result)
}

fn run_band(
    shared: &Shared<'_>,
    metric: &mut ActiveMetric,
    y0: usize,
    y1: usize,
    mut output: Option<&mut [u8]>,
    mut mask: Option<&mut [u8]>,
) -> BandResult {
    let Shared {
        img1,
        img2,
        p1,
        p2,
        width,
        height,
        options,
    } = *shared;
    let row_bytes = width * 4;
    let alt_color = options.diff_color_alt.unwrap_or(options.diff_color);
    let level = Level::new();
    let mut result = BandResult {
        min_x: usize::MAX,
        ..BandResult::default()
    };

    // The result is the same as the pixel loop of pixelmatch: the loop first
    // draws the gray background of every pixel of a row, then draws over
    // the pixels that differ.
    for y in y0..y1 {
        let start = y * width;
        let local = (y - y0) * width;
        if let Some(output) = output.as_deref_mut()
            && !options.diff_mask
        {
            draw_gray_row(
                level,
                options.algorithm,
                &mut output[local * 4..local * 4 + row_bytes],
                &img1[start * 4..start * 4 + row_bytes],
                options.alpha,
            );
        }
        let row1 = &p1[start..start + width];
        let row2 = &p2[start..start + width];
        if row1 == row2 {
            continue;
        }

        let block_count = width / SKIP_BLOCK;
        let mut block = 0;
        loop {
            let active = next_active_block(level, metric, row1, row2, block);
            let (x_start, x_end) = if active < block_count {
                block = active + 1;
                (active * SKIP_BLOCK, (active + 1) * SKIP_BLOCK)
            } else {
                (block_count * SKIP_BLOCK, width)
            };
            for x in x_start..x_end {
                let i = start + x;
                if p1[i] == p2[i]
                    || metric.within_threshold(p1[i], p2[i])
                    || options.ignore_mask.is_some_and(|mask| mask[i] != 0)
                {
                    continue;
                }
                let pos = i * 4;
                let delta = metric.delta(img1, img2, pos);
                if delta == 0 {
                    continue;
                }
                let out_pos = (local + x) * 4;
                let excluded_aa = !options.include_aa
                    && (antialiased(&*metric, img1, x, y, width, height, p1, p2)
                        || antialiased(&*metric, img2, x, y, width, height, p2, p1));
                if excluded_aa {
                    if let Some(output) = output.as_deref_mut()
                        && !options.diff_mask
                    {
                        draw(output, out_pos, options.aa_color);
                    }
                    if let Some(mask) = mask.as_deref_mut() {
                        mask[local + x] = 2;
                    }
                    result.antialiased_pixels += 1;
                } else {
                    if let Some(output) = output.as_deref_mut() {
                        let color = if delta < 0 {
                            alt_color
                        } else {
                            options.diff_color
                        };
                        draw(output, out_pos, color);
                    }
                    if let Some(mask) = mask.as_deref_mut() {
                        mask[local + x] = 1;
                    }
                    result.diff_rows =
                        Some(result.diff_rows.map_or((y, y), |(first, _)| (first, y)));
                    result.min_x = result.min_x.min(x);
                    result.max_x = result.max_x.max(x);
                    result.diff_pixels += 1;
                }
            }
            if active >= block_count {
                break;
            }
        }
    }
    result
}

/// Returns the largest number of different pixels (mask value 1) in any
/// `n` x `n` window. A port of the windowed pass of pixelmatch 8, including
/// its 16-bit column sums.
fn max_window_count(
    mask: &[u8],
    width: usize,
    height: usize,
    window_size: usize,
    first_diff_y: usize,
    last_diff_y: usize,
) -> u64 {
    let n = window_size.max(1).min(width).min(height);
    let mut col_sum = vec![0u16; width];
    let mut max_count: u64 = 0;
    let mut band_total: i64 = 0;
    let y_end = (height - 1).min(last_diff_y + n - 1);
    let level = Level::new();

    for y in first_diff_y..=y_end {
        let entering = &mask[y * width..(y + 1) * width];
        if y >= n {
            let leaving = &mask[(y - n) * width..(y - n + 1) * width];
            band_total +=
                dispatch!(level, simd => update_window_cols(simd, &mut col_sum, entering, leaving));
        } else {
            band_total += add_window_cols(&mut col_sum, entering);
            if y + 1 < n {
                continue;
            }
        }

        if band_total <= max_count as i64 {
            continue;
        }

        let mut window_sum: u64 = col_sum[..n - 1].iter().map(|&v| u64::from(v)).sum();
        for x in n - 1..width {
            window_sum += u64::from(col_sum[x]);
            max_count = max_count.max(window_sum);
            window_sum -= u64::from(col_sum[x + 1 - n]);
        }
    }
    max_count
}

/// Adds an entering row of mask bits to `col_sum` and returns the row sum.
/// Runs only for the first `window_size` rows, so kept outside `dispatch!`.
fn add_window_cols(col_sum: &mut [u16], entering: &[u8]) -> i64 {
    let mut delta = 0i64;
    for (sum, &e) in col_sum.iter_mut().zip(entering) {
        let bit = e & 1;
        *sum = sum.wrapping_add(u16::from(bit));
        delta += i64::from(bit);
    }
    delta
}

/// Updates `col_sum` for an entering row and a leaving row, and returns the
/// net change in total count.
#[inline(always)]
fn update_window_cols<S: Simd>(
    _simd: S,
    col_sum: &mut [u16],
    entering: &[u8],
    leaving: &[u8],
) -> i64 {
    let mut delta = 0i64;
    for ((sum, &e), &l) in col_sum.iter_mut().zip(entering).zip(leaving) {
        let d = i16::from(e & 1) - i16::from(l & 1);
        *sum = sum.wrapping_add_signed(d);
        delta += i64::from(d);
    }
    delta
}

/// Checks if a pixel is likely a part of anti-aliasing, based on
/// "Anti-aliased Pixel and Intensity Slope Detector" by V. Vysniauskas, 2009.
#[allow(clippy::too_many_arguments)]
fn antialiased(
    metric: &ActiveMetric,
    img: &[u8],
    x1: usize,
    y1: usize,
    width: usize,
    height: usize,
    a32: &[[u8; 4]],
    b32: &[[u8; 4]],
) -> bool {
    let x0 = x1.saturating_sub(1);
    let y0 = y1.saturating_sub(1);
    let x2 = (x1 + 1).min(width - 1);
    let y2 = (y1 + 1).min(height - 1);
    let center = (y1 * width + x1) * 4;
    let mut zeroes = usize::from(x1 == x0 || x1 == x2 || y1 == y0 || y1 == y2);
    let (mut min, mut max) = (0.0, 0.0);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0, 0, 0, 0);

    // Go through the 8 adjacent pixels, column by column, as pixelmatch does.
    for x in x0..=x2 {
        for y in y0..=y2 {
            if x == x1 && y == y1 {
                continue;
            }
            let delta = metric.brightness(img, center, (y * width + x) * 4);
            if delta == 0.0 {
                zeroes += 1;
                if zeroes > 2 {
                    return false;
                }
            } else if delta < min {
                min = delta;
                min_x = x;
                min_y = y;
            } else if delta > max {
                max = delta;
                max_x = x;
                max_y = y;
            }
        }
    }

    if min == 0.0 || max == 0.0 {
        return false;
    }

    (has_many_siblings(a32, min_x, min_y, width, height)
        && has_many_siblings(b32, min_x, min_y, width, height))
        || (has_many_siblings(a32, max_x, max_y, width, height)
            && has_many_siblings(b32, max_x, max_y, width, height))
}

/// Checks if a pixel has 3 or more adjacent pixels of the same color.
fn has_many_siblings(img: &[[u8; 4]], x1: usize, y1: usize, width: usize, height: usize) -> bool {
    let x0 = x1.saturating_sub(1);
    let y0 = y1.saturating_sub(1);
    let x2 = (x1 + 1).min(width - 1);
    let y2 = (y1 + 1).min(height - 1);
    let value = img[y1 * width + x1];
    let mut zeroes = usize::from(x1 == x0 || x1 == x2 || y1 == y0 || y1 == y2);
    for x in x0..=x2 {
        for y in y0..=y2 {
            if x == x1 && y == y1 {
                continue;
            }
            zeroes += usize::from(value == img[y * width + x]);
            if zeroes > 2 {
                return true;
            }
        }
    }
    false
}

/// The diff output of [`compare_images`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffOutput {
    /// No diff output.
    #[default]
    None,
    /// A raw diff image.
    Raw,
    /// An encoded diff image.
    Encoded(EncodeOptions),
}

/// Options of [`compare_images`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct CompareImagesOptions<'a> {
    /// The comparison options.
    pub compare: CompareOptions<'a>,
    /// The decode options for inputs that are encoded files.
    pub decode: DecodeOptions,
    /// The diff output.
    pub diff: DiffOutput,
    /// Return the decoded pixels of the inputs that are encoded files, in
    /// [`CompareImagesResult::decoded_a`] and
    /// [`CompareImagesResult::decoded_b`].
    pub decoded: bool,
}

/// The result of [`compare_images`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompareImagesResult {
    /// The comparison result.
    pub result: CompareResult,
    /// The diff image, when `diff` is [`DiffOutput::Raw`].
    pub diff_image: Option<RawImage>,
    /// The encoded diff image, when `diff` is [`DiffOutput::Encoded`].
    pub diff_encoded: Option<Vec<u8>>,
    /// The decoded pixels of input a, when `decoded` is `true` and input a
    /// is an encoded file.
    pub decoded_a: Option<RawImage>,
    /// The decoded pixels of input b, when `decoded` is `true` and input b
    /// is an encoded file.
    pub decoded_b: Option<RawImage>,
}

/// Compares two images that are raw images or encoded files. Decodes the
/// encoded files, compares the pixels, and makes the diff output.
///
/// When both inputs are byte-identical encoded files, there is no diff
/// output, and `decoded` is `false`, the function reads only the header of
/// one file.
pub fn compare_images(
    a: ImageInput<'_>,
    b: ImageInput<'_>,
    options: &CompareImagesOptions<'_>,
) -> Result<CompareImagesResult, ImageError> {
    if let (ImageInput::Encoded(a), ImageInput::Encoded(b), DiffOutput::None) =
        (a, b, &options.diff)
        && a == b
        && !options.decoded
    {
        let info = read_decode_header(a, &options.decode)
            .map_err(|error| error.in_input(CompareInput::A))?;
        let (width, height) = crate::orientation::oriented_dimensions(
            match options.decode.orientation {
                crate::Orientation::Apply => info.orientation,
                crate::Orientation::Ignore => 1,
            },
            info.width,
            info.height,
        );
        validate_options(&options.compare)?;
        check_ignore_mask(&options.compare, u64::from(width) * u64::from(height))?;
        return Ok(CompareImagesResult {
            result: CompareResult {
                width,
                height,
                diff_pixels: 0,
                antialiased_pixels: 0,
                window_diff_pixels: options.compare.window_size.map(|_| 0),
                diff_bounds: None,
            },
            diff_image: None,
            diff_encoded: None,
            decoded_a: None,
            decoded_b: None,
        });
    }

    let (a, b) = ImageInput::load_pair(a, b, &options.decode)?;
    let mut diff = match options.diff {
        DiffOutput::None => None,
        DiffOutput::Raw | DiffOutput::Encoded(_) => {
            let a = a.image();
            Some(RawImage::zeroed(a.width(), a.height(), PixelFormat::Rgba8)?)
        }
    };
    let result = compare(
        a.image(),
        b.image(),
        diff.as_mut().map(RawImage::data_mut),
        &options.compare,
    )?;
    let decoded = |image: LoadedImage<'_>| match image {
        LoadedImage::Owned(image) if options.decoded => Some(image),
        _ => None,
    };
    let (diff_image, diff_encoded) = match (&options.diff, diff) {
        (DiffOutput::Raw, image) => (image, None),
        (DiffOutput::Encoded(encode_options), Some(image)) => {
            (None, Some(encode(image.as_ref(), encode_options)?))
        }
        _ => (None, None),
    };
    Ok(CompareImagesResult {
        result,
        diff_image,
        diff_encoded,
        decoded_a: decoded(a),
        decoded_b: decoded(b),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::decode;

    /// The gray background in the range of `alpha` converts to a byte with
    /// a cast, as `js::to_uint8` converts it.
    fn check_gray_cast<M: Metric>() {
        let mut state = 7u32;
        let mut alphas = vec![0.0, 0.1, 0.5, 0.999_999, 1.0];
        alphas.extend((0..20).map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            f64::from(state >> 8) / f64::from(1u32 << 24)
        }));
        for alpha in alphas {
            for r in (0..=255).step_by(5) {
                for g in (0..=255).step_by(3) {
                    for b in [0, 1, 128, 254, 255] {
                        for a in [0, 1, 77, 254, 255] {
                            let gray = M::gray(&[r, g, b, a], 0, alpha);
                            assert_eq!(gray_byte(gray), js::to_uint8(gray), "{gray}");
                            assert_eq!(gray_byte(gray), gray as u8, "{gray}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn formats_floats_for_errors() {
        assert_eq!(format_f64(f64::NAN), "NaN");
        assert_eq!(format_f64(f64::INFINITY), "inf");
        assert_eq!(format_f64(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_f64(0.0), "0");
        assert_eq!(format_f64(-0.0), "-0");
        assert_eq!(format_f64(-1.0), "-1");
        assert_eq!(format_f64(257.0), "257");
        assert_eq!(format_f64(-0.1), "-0.1");
        assert_eq!(format_f64(1.5), "1.5");
        assert_eq!(format_f64(1.0001), "1.0001");
        assert_eq!(format_f64(1e20), "1e20");
        assert_eq!(format_f64(-2.5e-8), "-2.5e-8");
    }

    #[test]
    fn gray_background_casts_like_javascript() {
        check_gray_cast::<pixelmatch6::Pixelmatch6>();
        check_gray_cast::<pixelmatch7::Pixelmatch7>();
        check_gray_cast::<pixelmatch8::Pixelmatch8>();
    }

    fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> RawImage {
        RawImage::new(
            width,
            height,
            PixelFormat::Rgba8,
            pixels.iter().flatten().copied().collect(),
        )
        .unwrap()
    }

    fn solid(width: u32, height: u32, color: [u8; 4]) -> RawImage {
        image(width, height, &vec![color; (width * height) as usize])
    }

    #[test]
    fn identical_images_have_no_diff() {
        let a = solid(4, 3, [10, 20, 30, 255]);
        for algorithm in Algorithm::ALL {
            let mut output = vec![0; 48];
            let options = CompareOptions {
                algorithm: *algorithm,
                ..CompareOptions::default()
            };
            let result = compare(a.as_ref(), a.as_ref(), Some(&mut output), &options).unwrap();
            assert_eq!(result.diff_pixels, 0);
            assert_eq!(result.diff_bounds, None);
            // Gray background: 255 + (y - 255) * 0.1.
            assert!(output.chunks(4).all(|p| p[3] == 255 && p[0] == p[1]));
        }
    }

    #[test]
    fn finds_a_changed_pixel() {
        let a = solid(5, 5, [255, 255, 255, 255]);
        let mut b = a.clone();
        b.data_mut()[(2 * 5 + 3) * 4..][..3].copy_from_slice(&[0, 0, 0]);
        for algorithm in Algorithm::ALL {
            let mut output = vec![0; 100];
            let options = CompareOptions {
                algorithm: *algorithm,
                window_size: Some(2),
                ..CompareOptions::default()
            };
            let result = compare(a.as_ref(), b.as_ref(), Some(&mut output), &options).unwrap();
            assert_eq!(result.diff_pixels, 1, "{algorithm:?}");
            assert_eq!(result.window_diff_pixels, Some(1));
            assert_eq!(
                result.diff_bounds,
                Some(Rect {
                    x: 3,
                    y: 2,
                    width: 1,
                    height: 1
                })
            );
            // The pixel of the second image is darker.
            assert_eq!(&output[(2 * 5 + 3) * 4..][..4], &[255, 0, 0, 255]);
        }
    }

    #[test]
    fn honors_the_ignore_mask() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let b = solid(2, 2, [255, 255, 255, 255]);
        let mask = [1, 1, 0, 1];
        let options = CompareOptions {
            ignore_mask: Some(&mask),
            include_aa: true,
            ..CompareOptions::default()
        };
        let result = compare(a.as_ref(), b.as_ref(), None, &options).unwrap();
        assert_eq!(result.diff_pixels, 1);
    }

    #[test]
    fn rejects_bad_input() {
        let a = solid(2, 2, [0, 0, 0, 255]);
        let b = solid(2, 3, [0, 0, 0, 255]);
        assert!(matches!(
            compare(a.as_ref(), b.as_ref(), None, &CompareOptions::default()),
            Err(ImageError::SizeMismatch { .. })
        ));
        let options = CompareOptions {
            threshold: 2.0,
            ..CompareOptions::default()
        };
        assert!(matches!(
            compare(a.as_ref(), a.as_ref(), None, &options),
            Err(ImageError::InvalidArgument { .. })
        ));
        let mask = [0; 3];
        let options = CompareOptions {
            ignore_mask: Some(&mask),
            ..CompareOptions::default()
        };
        assert!(matches!(
            compare(a.as_ref(), a.as_ref(), None, &options),
            Err(ImageError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn windows_count_dense_differences() {
        let mut mask = vec![0u8; 8 * 8];
        // A 2x2 block of differences and one scattered difference.
        for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2), (6, 6)] {
            mask[y * 8 + x] = 1;
        }
        assert_eq!(max_window_count(&mask, 8, 8, 3, 1, 6), 4);
        assert_eq!(max_window_count(&mask, 8, 8, 1, 1, 6), 1);
        assert_eq!(max_window_count(&mask, 8, 8, 100, 1, 6), 5);
    }

    #[test]
    fn compares_encoded_files() {
        let a = solid(3, 3, [0, 0, 0, 255]);
        let b = solid(3, 3, [255, 255, 255, 255]);
        let png = |image: &RawImage| {
            encode(
                image.as_ref(),
                &EncodeOptions::Png(crate::png::PngEncodeOptions::default()),
            )
            .unwrap()
        };
        let a_png = png(&a);

        let same = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&a_png),
            &CompareImagesOptions::default(),
        )
        .unwrap();
        assert_eq!((same.result.width, same.result.diff_pixels), (3, 0));

        // Identical files skip the decode, but not the checks of the header.
        let mut limited = CompareImagesOptions::default();
        limited.decode.max_pixels = 8;
        let error = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&a_png),
            &limited,
        )
        .unwrap_err();
        assert_eq!(error.code(), "ERR_IMAGE_LIMIT");
        assert_eq!(error.input(), Some(CompareInput::A));
        assert!(error.to_string().starts_with("input a: "), "{error}");
        let mut other_format = CompareImagesOptions::default();
        other_format.decode.formats = Some(vec![crate::ImageFormat::Jpeg]);
        let error = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&a_png),
            &other_format,
        )
        .unwrap_err();
        assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");

        let options = CompareImagesOptions {
            diff: DiffOutput::Encoded(EncodeOptions::Png(Default::default())),
            ..CompareImagesOptions::default()
        };
        let different = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Raw(b.as_ref()),
            &options,
        )
        .unwrap();
        assert_eq!(different.result.diff_pixels, 9);
        let diff = decode(
            different.diff_encoded.as_deref().unwrap(),
            &DecodeOptions::default(),
        )
        .unwrap();
        assert!(diff.image.data().chunks(4).all(|p| p == [255, 0, 0, 255]));
    }

    #[test]
    fn returns_decoded_inputs() {
        let a = solid(3, 2, [0, 0, 0, 255]);
        let b = solid(3, 2, [255, 255, 255, 255]);
        let png = |image: &RawImage| {
            encode(
                image.as_ref(),
                &EncodeOptions::Png(crate::png::PngEncodeOptions::default()),
            )
            .unwrap()
        };
        let (a_png, b_png) = (png(&a), png(&b));
        let decoded = CompareImagesOptions {
            decoded: true,
            diff: DiffOutput::Raw,
            ..CompareImagesOptions::default()
        };

        let output = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&b_png),
            &decoded,
        )
        .unwrap();
        assert_eq!(output.result.diff_pixels, 6);
        assert!(output.diff_image.is_some());
        assert_eq!(output.decoded_a.as_ref(), Some(&a));
        assert_eq!(output.decoded_b.as_ref(), Some(&b));

        // A raw input is not copied into the result.
        let output = compare_images(
            ImageInput::Raw(a.as_ref()),
            ImageInput::Encoded(&b_png),
            &decoded,
        )
        .unwrap();
        assert_eq!(output.decoded_a, None);
        assert_eq!(output.decoded_b.as_ref(), Some(&b));

        // Byte-identical files are decoded when `decoded` is true.
        let output = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&a_png),
            &CompareImagesOptions {
                decoded: true,
                ..CompareImagesOptions::default()
            },
        )
        .unwrap();
        assert_eq!(output.result.diff_pixels, 0);
        assert_eq!(output.decoded_a.as_ref(), Some(&a));
        assert_eq!(output.decoded_b.as_ref(), Some(&a));

        // Without `decoded`, the result has no decoded inputs.
        let output = compare_images(
            ImageInput::Encoded(&a_png),
            ImageInput::Encoded(&b_png),
            &CompareImagesOptions::default(),
        )
        .unwrap();
        assert_eq!((output.decoded_a, output.decoded_b), (None, None));
    }

    /// A deterministic pseudo-random number generator for the tests.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u8 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 56) as u8
        }
    }

    #[test]
    fn yiq_bound_never_hides_a_difference() {
        for threshold in [0.01, 0.05, 0.1, 0.2, 0.5] {
            let options = CompareOptions {
                threshold,
                ..CompareOptions::default()
            };
            let mut pm7 = pixelmatch7::Pixelmatch7::new(&options);
            let mut pm6 = pixelmatch6::Pixelmatch6::new(&options);
            let mut within = 0;
            for base in [[128u8, 128, 128], [70, 180, 100]] {
                for dr in -40i16..=40 {
                    for dg in -40i16..=40 {
                        for db in -40i16..=40 {
                            let p1 = [base[0], base[1], base[2], 255];
                            let shift = |c: u8, d: i16| (i16::from(c) + d) as u8;
                            let p2 = [shift(p1[0], dr), shift(p1[1], dg), shift(p1[2], db), 255];
                            if p1 == p2 || !pm7.within_threshold(p1, p2) {
                                continue;
                            }
                            within += 1;
                            assert!(pm6.within_threshold(p1, p2));
                            assert_eq!(pm7.delta(&p1, &p2, 0), 0, "{p1:?} {p2:?} {threshold}");
                            assert_eq!(pm6.delta(&p1, &p2, 0), 0, "{p1:?} {p2:?} {threshold}");
                        }
                    }
                }
            }
            assert!(within > 0, "{threshold}");
        }
        // Semi-transparent colors use the exact metric.
        let pm7 = pixelmatch7::Pixelmatch7::new(&CompareOptions::default());
        assert!(!pm7.within_threshold([0, 0, 0, 254], [0, 0, 1, 254]));
    }

    #[test]
    fn bands_give_the_same_result() {
        let (width, height) = (37u32, 29u32);
        let mut rng = Lcg(1);
        // Blocks of solid colors, so that the anti-aliasing detector finds
        // pixels with siblings of the same color.
        let colors: Vec<[u8; 4]> = (0..64)
            .map(|_| [rng.next(), rng.next(), rng.next(), 255])
            .collect();
        let color = |x: u32, y: u32| colors[((y / 4) * 10 + x / 5) as usize % colors.len()];
        let a: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| color(x, y)))
            .collect();
        let mut b = a.clone();
        for (i, pixel) in b.chunks_mut(4).enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            match rng.next() % 8 {
                // A small change, often within the threshold.
                0 => pixel[0] = pixel[0].wrapping_add(rng.next() % 12),
                // A large change.
                1 => pixel[1] = pixel[1].wrapping_add(128),
                // A semi-transparent pixel.
                2 => pixel[3] = rng.next(),
                // The mean of the colors at the left and the right, as
                // anti-aliasing draws it.
                3 | 4 => {
                    let (l, r) = (
                        color(x.saturating_sub(1), y),
                        color((x + 1).min(width - 1), y),
                    );
                    for c in 0..3 {
                        pixel[c] = ((u16::from(l[c]) + u16::from(r[c])) / 2) as u8;
                    }
                }
                _ => {}
            }
        }
        let a = RawImage::new(width, height, PixelFormat::Rgba8, a).unwrap();
        let b = RawImage::new(width, height, PixelFormat::Rgba8, b).unwrap();
        let ignore: Vec<u8> = (0..width * height).map(|i| u8::from(i % 13 == 0)).collect();

        for algorithm in Algorithm::ALL {
            for diff_mask in [false, true] {
                for ignore_mask in [None, Some(ignore.as_slice())] {
                    let options = CompareOptions {
                        algorithm: *algorithm,
                        diff_mask,
                        window_size: Some(5),
                        ignore_mask,
                        ..CompareOptions::default()
                    };
                    let run = |band_rows| {
                        let mut output = vec![7u8; a.data().len()];
                        let result = compare_in_bands(
                            a.as_ref(),
                            b.as_ref(),
                            Some(&mut output),
                            &options,
                            band_rows,
                        )
                        .unwrap();
                        (result, output)
                    };
                    let expected = run(height as usize);
                    assert!(expected.0.diff_pixels > 0);
                    assert!(expected.0.antialiased_pixels > 0);
                    for band_rows in [1, 2, 7] {
                        assert_eq!(run(band_rows), expected, "{algorithm:?} {band_rows}");
                    }
                }
            }
        }
    }

    #[test]
    fn block_within_threshold_never_hides_a_difference() {
        let mut rng = Lcg(99);
        for threshold in [0.0, 0.05, 0.1, 0.3] {
            let options = CompareOptions {
                threshold,
                ..CompareOptions::default()
            };
            let pm6 = pixelmatch6::Pixelmatch6::new(&options);
            let pm7 = pixelmatch7::Pixelmatch7::new(&options);
            let pm8 = pixelmatch8::Pixelmatch8::new(&options);

            // Identical semi-transparent block must be skipped.
            let semi = [[10, 20, 30, 128]; SKIP_BLOCK];
            assert!(pm6.block_within_threshold(&semi, &semi));
            assert!(pm7.block_within_threshold(&semi, &semi));
            assert!(pm8.block_within_threshold(&semi, &semi));

            // Different semi-transparent pixel in block must not be skipped.
            let mut semi_diff = semi;
            semi_diff[7][0] = 11;
            assert!(!pm6.block_within_threshold(&semi, &semi_diff));
            assert!(!pm7.block_within_threshold(&semi, &semi_diff));
            assert!(!pm8.block_within_threshold(&semi, &semi_diff));

            // Random opaque blocks: whenever block_within_threshold returns true,
            // every pixel pair must be identical or within_threshold.
            for _ in 0..2000 {
                let mut b1 = [[0u8; 4]; SKIP_BLOCK];
                let mut b2 = [[0u8; 4]; SKIP_BLOCK];
                let base = [rng.next(), rng.next(), rng.next()];
                let spread = (rng.next() % 24) as i16;
                for i in 0..SKIP_BLOCK {
                    for c in 0..3 {
                        b1[i][c] = base[c].saturating_add(rng.next() % 8);
                        let d = (rng.next() as i16 % (spread * 2 + 1)) - spread;
                        b2[i][c] = (i16::from(b1[i][c]) + d).clamp(0, 255) as u8;
                    }
                    b1[i][3] = 255;
                    b2[i][3] = 255;
                }
                if pm6.block_within_threshold(&b1, &b2) {
                    for (&p1, &p2) in b1.iter().zip(&b2) {
                        assert!(p1 == p2 || pm6.within_threshold(p1, p2));
                    }
                }
                if pm7.block_within_threshold(&b1, &b2) {
                    for (&p1, &p2) in b1.iter().zip(&b2) {
                        assert!(p1 == p2 || pm7.within_threshold(p1, p2));
                    }
                }
                if pm8.block_within_threshold(&b1, &b2) {
                    for (&p1, &p2) in b1.iter().zip(&b2) {
                        assert!(p1 == p2 || pm8.within_threshold(p1, p2));
                    }
                }
            }
        }
    }
}
