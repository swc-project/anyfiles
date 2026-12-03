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

use crate::codec::{DecodeOptions, EncodeOptions, ReadInfoOptions, decode, encode, read_info};
use crate::error::ImageError;
use crate::raw::{PixelFormat, RawImage, RawImageRef};

use rayon::prelude::*;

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

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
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

/// The parts of a pixelmatch version that differ from the other versions.
trait Metric {
    /// Returns 0 when the colors at `pos` match. Otherwise returns 1, or -1
    /// when the pixel of `img2` is darker. Called only for pixels whose bytes
    /// differ.
    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8;

    /// The brightness difference between the center pixel at `center` and
    /// its neighbor at `neighbor`, for the anti-aliasing detector.
    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64;

    /// The gray value of an unchanged pixel in the diff image.
    fn gray(img: &[u8], pos: usize, alpha: f64) -> f64;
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
            "ignoreMask must have {pixels} bytes (one for each pixel), not {}",
            mask.len()
        )));
    }
    Ok(())
}

fn validate_options(options: &CompareOptions<'_>) -> Result<(), ImageError> {
    if !(0.0..=1.0).contains(&options.threshold) {
        return Err(ImageError::invalid_argument(format!(
            "threshold must be from 0 to 1, not {}",
            options.threshold
        )));
    }
    if !(0.0..=1.0).contains(&options.alpha) {
        return Err(ImageError::invalid_argument(format!(
            "alpha must be from 0 to 1, not {}",
            options.alpha
        )));
    }
    if options.window_size == Some(0) {
        return Err(ImageError::invalid_argument("windowSize must be 1 or more"));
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
    validate(a, b, output.as_deref(), options)?;
    match options.algorithm {
        Algorithm::Pixelmatch8 => run(a, b, output, options, pixelmatch8::Pixelmatch8::new),
        Algorithm::Pixelmatch7 => run(a, b, output, options, pixelmatch7::Pixelmatch7::new),
        Algorithm::Pixelmatch6 => run(a, b, output, options, pixelmatch6::Pixelmatch6::new),
    }
}

fn draw(output: &mut [u8], pos: usize, [r, g, b]: [u8; 3]) {
    output[pos..pos + 4].copy_from_slice(&[r, g, b, 255]);
}

/// Draws the gray background of one row. Screenshots have long runs of one
/// color, so the function reuses the value of the previous pixel when the
/// pixel is the same.
fn draw_gray_row<M: Metric>(output: &mut [u8], row: &[u8], alpha: f64) {
    let mut previous: Option<([u8; 4], [u8; 4])> = None;
    for (out, pixel) in output
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(row.as_chunks::<4>().0)
    {
        *out = match previous {
            Some((last, value)) if last == *pixel => value,
            _ => {
                let gray = js::to_uint8(M::gray(pixel, 0, alpha));
                let value = [gray, gray, gray, 255];
                previous = Some((*pixel, value));
                value
            }
        };
    }
}

/// The number of pixels in one band of rows. Each band runs as one task
/// on the thread pool.
const BAND_PIXELS: usize = 1 << 14;

/// The inputs that every band reads.
struct Shared<'a, 'o> {
    img1: &'a [u8],
    img2: &'a [u8],
    p1: &'a [[u8; 4]],
    p2: &'a [[u8; 4]],
    width: usize,
    height: usize,
    options: &'a CompareOptions<'o>,
    alt_color: [u8; 3],
}

/// The counts and the diff extent of one band.
struct BandResult {
    diff_pixels: u64,
    antialiased_pixels: u64,
    /// The first and the last row with a different pixel.
    rows: Option<(usize, usize)>,
    min_x: usize,
    max_x: usize,
}

impl Default for BandResult {
    fn default() -> Self {
        Self {
            diff_pixels: 0,
            antialiased_pixels: 0,
            rows: None,
            min_x: usize::MAX,
            max_x: 0,
        }
    }
}

impl BandResult {
    fn merge(mut self, other: Self) -> Self {
        self.diff_pixels += other.diff_pixels;
        self.antialiased_pixels += other.antialiased_pixels;
        self.rows = match (self.rows, other.rows) {
            (Some((first, last)), Some((other_first, other_last))) => {
                Some((first.min(other_first), last.max(other_last)))
            }
            (rows, None) | (None, rows) => rows,
        };
        self.min_x = self.min_x.min(other.min_x);
        self.max_x = self.max_x.max(other.max_x);
        self
    }
}

/// One band of rows and the parts of the output and of the window mask
/// that belong to it.
struct Band<'b> {
    first_row: usize,
    rows: usize,
    output: Option<&'b mut [u8]>,
    mask: Option<&'b mut [u8]>,
}

fn run<M: Metric>(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&mut [u8]>,
    options: &CompareOptions<'_>,
    new_metric: fn(&CompareOptions<'_>) -> M,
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
        alt_color: options.diff_color_alt.unwrap_or(options.diff_color),
    };

    // 0: same or ignored, 1: different, 2: anti-aliased.
    let mut mask = options.window_size.map(|_| vec![0u8; len]);
    let band_rows = (BAND_PIXELS / width.max(1)).max(1);
    let mut outputs = output.map(|output| output.chunks_mut(band_rows * width * 4));
    let mut masks = mask.as_mut().map(|mask| mask.chunks_mut(band_rows * width));
    let bands: Vec<Band<'_>> = (0..height)
        .step_by(band_rows)
        .map(|first_row| Band {
            first_row,
            rows: band_rows.min(height - first_row),
            output: outputs.as_mut().and_then(Iterator::next),
            mask: masks.as_mut().and_then(Iterator::next),
        })
        .collect();

    let total = if bands.len() > 1 {
        bands
            .into_par_iter()
            .map_init(
                || new_metric(options),
                |metric, band| compare_band(&shared, band, metric),
            )
            .reduce(BandResult::default, BandResult::merge)
    } else {
        let mut metric = new_metric(options);
        bands
            .into_iter()
            .map(|band| compare_band(&shared, band, &mut metric))
            .fold(BandResult::default(), BandResult::merge)
    };

    let mut result = CompareResult {
        width: a.width(),
        height: a.height(),
        diff_pixels: total.diff_pixels,
        antialiased_pixels: total.antialiased_pixels,
        window_diff_pixels: options.window_size.map(|_| 0),
        diff_bounds: None,
    };
    if let Some((first_diff_y, last_diff_y)) = total.rows {
        result.diff_bounds = Some(Rect {
            x: total.min_x as u32,
            y: first_diff_y as u32,
            width: (total.max_x - total.min_x + 1) as u32,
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

/// Compares the rows of one band. The result is the same as the pixel loop
/// of pixelmatch: the function first draws the gray background of every
/// pixel of a row, then draws over the pixels that differ.
fn compare_band<M: Metric>(
    shared: &Shared<'_, '_>,
    mut band: Band<'_>,
    metric: &mut M,
) -> BandResult {
    let Shared {
        img1,
        img2,
        p1,
        p2,
        width,
        height,
        options,
        alt_color,
    } = *shared;
    let row_bytes = width * 4;
    let mut result = BandResult::default();

    for row in 0..band.rows {
        let y = band.first_row + row;
        let start = y * width;
        let row_output = band
            .output
            .as_deref_mut()
            .map(|output| &mut output[row * row_bytes..(row + 1) * row_bytes]);
        if let Some(row_output) = row_output
            && !options.diff_mask
        {
            draw_gray_row::<M>(
                row_output,
                &img1[start * 4..(start + width) * 4],
                options.alpha,
            );
        }
        if p1[start..start + width] == p2[start..start + width] {
            continue;
        }

        for x in 0..width {
            let i = start + x;
            if p1[i] == p2[i] || options.ignore_mask.is_some_and(|mask| mask[i] != 0) {
                continue;
            }
            let pos = i * 4;
            let delta = metric.delta(img1, img2, pos);
            if delta == 0 {
                continue;
            }
            let band_pos = (row * width + x) * 4;
            let excluded_aa = !options.include_aa
                && (antialiased(metric, img1, x, y, width, height, p1, p2)
                    || antialiased(metric, img2, x, y, width, height, p2, p1));
            if excluded_aa {
                if let Some(output) = band.output.as_deref_mut()
                    && !options.diff_mask
                {
                    draw(output, band_pos, options.aa_color);
                }
                if let Some(mask) = band.mask.as_deref_mut() {
                    mask[band_pos / 4] = 2;
                }
                result.antialiased_pixels += 1;
            } else {
                if let Some(output) = band.output.as_deref_mut() {
                    let color = if delta < 0 {
                        alt_color
                    } else {
                        options.diff_color
                    };
                    draw(output, band_pos, color);
                }
                if let Some(mask) = band.mask.as_deref_mut() {
                    mask[band_pos / 4] = 1;
                }
                result.rows = Some(result.rows.map_or((y, y), |(first, _)| (first, y)));
                result.min_x = result.min_x.min(x);
                result.max_x = result.max_x.max(x);
                result.diff_pixels += 1;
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

    for y in first_diff_y..=y_end {
        let row_start = y * width;
        if y >= n {
            let leaving_start = (y - n) * width;
            for x in 0..width {
                let d = i16::from(mask[row_start + x] & 1) - i16::from(mask[leaving_start + x] & 1);
                col_sum[x] = col_sum[x].wrapping_add_signed(d);
                band_total += i64::from(d);
            }
        } else {
            for x in 0..width {
                let e = mask[row_start + x] & 1;
                col_sum[x] = col_sum[x].wrapping_add(u16::from(e));
                band_total += i64::from(e);
            }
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

/// Checks if a pixel is likely a part of anti-aliasing, based on
/// "Anti-aliased Pixel and Intensity Slope Detector" by V. Vysniauskas, 2009.
#[allow(clippy::too_many_arguments)]
fn antialiased<M: Metric>(
    metric: &M,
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

/// An input of [`compare_images`]: a raw image or an encoded file.
#[derive(Clone, Copy, Debug)]
pub enum ImageInput<'a> {
    /// A raw image.
    Raw(RawImageRef<'a>),
    /// An encoded file in any format that [`decode`] supports.
    Encoded(&'a [u8]),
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
}

enum Loaded<'a> {
    Borrowed(RawImageRef<'a>),
    Owned(RawImage),
}

impl Loaded<'_> {
    fn image(&self) -> RawImageRef<'_> {
        match self {
            Self::Borrowed(image) => *image,
            Self::Owned(image) => image.as_ref(),
        }
    }
}

fn load<'a>(input: ImageInput<'a>, options: &DecodeOptions) -> Result<Loaded<'a>, ImageError> {
    match input {
        ImageInput::Raw(image) => Ok(Loaded::Borrowed(image)),
        ImageInput::Encoded(data) => Ok(Loaded::Owned(decode(data, options)?.image)),
    }
}

/// Compares two images that are raw images or encoded files. Decodes the
/// encoded files, compares the pixels, and makes the diff output.
///
/// When both inputs are encoded files, the function decodes them in
/// parallel. When they are byte-identical and there is no diff output, the
/// function reads only the header of one file.
pub fn compare_images(
    a: ImageInput<'_>,
    b: ImageInput<'_>,
    options: &CompareImagesOptions<'_>,
) -> Result<CompareImagesResult, ImageError> {
    if let (ImageInput::Encoded(a), ImageInput::Encoded(b), DiffOutput::None) =
        (a, b, &options.diff)
        && a == b
    {
        let info_options = ReadInfoOptions {
            formats: options.decode.formats.clone(),
        };
        let info = read_info(a, &info_options)?;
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
        });
    }

    // Decode the two inputs on two threads when both are encoded files.
    let (a, b) = match (a, b) {
        (ImageInput::Encoded(_), ImageInput::Encoded(_)) => {
            rayon::join(|| load(a, &options.decode), || load(b, &options.decode))
        }
        _ => (load(a, &options.decode), load(b, &options.decode)),
    };
    let (a, b) = (a?, b?);
    let (a, b) = (a.image(), b.image());
    let mut diff = match options.diff {
        DiffOutput::None => None,
        DiffOutput::Raw | DiffOutput::Encoded(_) => {
            Some(RawImage::zeroed(a.width(), a.height(), PixelFormat::Rgba8)?)
        }
    };
    let result = compare(
        a,
        b,
        diff.as_mut().map(RawImage::data_mut),
        &options.compare,
    )?;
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
