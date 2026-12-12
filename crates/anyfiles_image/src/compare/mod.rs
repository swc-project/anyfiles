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

mod analysis;
mod engine;
mod js;
mod pixelmatch6;
mod pixelmatch7;
mod pixelmatch8;

pub use crate::io::ImageInput;
pub use crate::raw::Rect;

use crate::codec::{DecodeOptions, EncodeOptions, encode, read_decode_header};
use crate::error::{CompareInput, Float, ImageError};
use crate::io::LoadedImage;
use crate::par;
use crate::raw::{PixelFormat, RawImage, RawImageRef};

#[cfg(test)]
use engine::gray_byte;
use engine::{BAND_PIXELS, run};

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

fn validate_options(options: &CompareOptions<'_>) -> Result<(), ImageError> {
    if !(0.0..=1.0).contains(&options.threshold) {
        return Err(ImageError::invalid_argument(format!(
            "threshold must be from 0 to 1, not {}",
            Float(options.threshold)
        )));
    }
    if !(0.0..=1.0).contains(&options.alpha) {
        return Err(ImageError::invalid_argument(format!(
            "alpha must be from 0 to 1, not {}",
            Float(options.alpha)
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
mod tests;
