//! Geometric operations on raw images: resize, crop, and the bounds of the
//! pixels with a minimum alpha.

pub(crate) mod jimp;

use fearless_simd::{Level, Simd};

use crate::error::{Dimensions, ImageError};
use crate::raw::{MAX_DIMENSION, PixelFormat, RawImage, RawImageRef, Rect, alloc_data};
use crate::simd::dispatch;

/// The resampling filter of [`resize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResizeFilter {
    /// Area average. Each channel of a target pixel, alpha too, is the mean
    /// of the source pixels that the target pixel covers, rounded half up.
    /// The channels are not premultiplied.
    ///
    /// The boundaries of the covered area are
    /// `floor(t * source / target)` and
    /// `max(start + 1, floor((t + 1) * source / target))`, calculated with
    /// `f64`. When the target is larger than the source, each target pixel
    /// takes one source pixel.
    #[default]
    Box,
    /// Nearest neighbor. A target pixel takes the source pixel at
    /// `floor((t + 0.5) * source / target)`, calculated with `f64`.
    Nearest,
    /// The default resizer of jimp 0.22 (`image.resize(w, h)` of
    /// `@jimp/plugin-resize` 0.22.12), which node-vibrant 4 uses. The result
    /// is bit-exact.
    ///
    /// The resizer runs two passes: first the width, then the height. A pass
    /// whose side does not change copies its input. A pass that makes its
    /// side smaller takes the area average: with `ratio = source / target`,
    /// each target pixel adds the source pixels that it covers, each with the
    /// covered fraction as its weight. r, g, and b are divided by the sum of
    /// the weights of the pixels whose alpha is not 0, so a fully transparent
    /// pixel adds no color (a target pixel with no such weight gets r, g, and
    /// b 0); the alpha is the weighted sum divided by `ratio`. A pass that
    /// makes its side larger interpolates linearly between two neighbors.
    /// The source position of a target pixel is the sum of `ratio` over the
    /// target pixels before it, minus 1/3. The pass copies the first source
    /// pixel while that position is less than 0, and the last source pixel
    /// when the position is at or after the last source pixel.
    ///
    /// As in jimp, the positions and the weights are `f64`, the sums and the
    /// result of the width pass are rounded to `f32` after each step, and the
    /// height pass rounds half up. When only the width changes, the result
    /// of the width pass is truncated, not rounded.
    Jimp,
}

impl ResizeFilter {
    /// Every filter.
    pub const ALL: &'static [Self] = &[Self::Box, Self::Nearest, Self::Jimp];

    /// Returns the stable identifier of the filter, for example `"box"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Nearest => "nearest",
            Self::Jimp => "jimp",
        }
    }

    /// Returns the filter with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// How [`resize`] uses the target width and height when both are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResizeFit {
    /// Use the width and the height. The aspect ratio can change.
    #[default]
    Fill,
    /// Keep the aspect ratio. The result is as large as possible, but not
    /// wider or higher than the target size.
    Inside,
    /// Keep the aspect ratio. The result is as small as possible, but not
    /// narrower or lower than the target size.
    Outside,
}

impl ResizeFit {
    /// Every value.
    pub const ALL: &'static [Self] = &[Self::Fill, Self::Inside, Self::Outside];

    /// Returns the stable identifier of the value, for example `"fill"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fill => "fill",
            Self::Inside => "inside",
            Self::Outside => "outside",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// Options of [`resize`].
///
/// Set the width, the height, or both. When only one is set, the other keeps
/// the aspect ratio of the source, and `fit` has no effect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResizeOptions {
    /// The target width, from 1 to [`MAX_DIMENSION`].
    pub width: Option<u32>,
    /// The target height, from 1 to [`MAX_DIMENSION`].
    pub height: Option<u32>,
    /// How to use the width and the height when both are set.
    pub fit: ResizeFit,
    /// The resampling filter.
    pub filter: ResizeFilter,
}

impl ResizeOptions {
    /// Makes options for the target size `width` x `height`, with the other
    /// fields at their defaults.
    pub fn new(width: Option<u32>, height: Option<u32>) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }
}

fn check_target(name: &str, value: Option<u32>) -> Result<Option<u64>, ImageError> {
    match value {
        Some(value) if !(1..=MAX_DIMENSION).contains(&value) => Err(ImageError::invalid_argument(
            format!("{name} must be an integer from 1 to {MAX_DIMENSION}, not {value}"),
        )),
        value => Ok(value.map(u64::from)),
    }
}

/// Returns `round(value * numerator / denominator)`, rounded half up, and at
/// least 1.
fn scale(value: u64, numerator: u64, denominator: u64) -> u64 {
    let value = u128::from(value) * u128::from(numerator);
    let denominator = u128::from(denominator);
    ((2 * value + denominator) / (2 * denominator)).max(1) as u64
}

/// Returns the size of the result of [`resize`] for an image of the size
/// `source`.
///
/// A side that keeps the aspect ratio is `round(source_side * scale)`,
/// rounded half up, and at least 1.
///
/// Returns an error when a side of `source` is 0.
pub fn resize_dimensions(
    source: Dimensions,
    options: &ResizeOptions,
) -> Result<Dimensions, ImageError> {
    let width = check_target("width", options.width)?;
    let height = check_target("height", options.height)?;
    if source.width == 0 || source.height == 0 {
        return Err(ImageError::invalid_argument(format!(
            "the source dimensions {source} are not valid; each side must be at least 1"
        )));
    }
    let (sw, sh) = (u64::from(source.width), u64::from(source.height));
    let (width, height) = match (width, height) {
        (None, None) => {
            return Err(ImageError::invalid_argument(
                "set the width, the height, or both",
            ));
        }
        (Some(width), None) => (width, scale(sh, width, sw)),
        (None, Some(height)) => (scale(sw, height, sh), height),
        (Some(width), Some(height)) => {
            // Compare width / sw with height / sh without division.
            let width_scale_is_smaller =
                u128::from(width) * u128::from(sh) <= u128::from(height) * u128::from(sw);
            let use_width = match options.fit {
                ResizeFit::Fill => {
                    return Ok(Dimensions {
                        width: width as u32,
                        height: height as u32,
                    });
                }
                ResizeFit::Inside => width_scale_is_smaller,
                ResizeFit::Outside => !width_scale_is_smaller,
            };
            if use_width {
                (width, scale(sh, width, sw))
            } else {
                (scale(sw, height, sh), height)
            }
        }
    };
    let max = u64::from(MAX_DIMENSION);
    if width > max || height > max {
        return Err(ImageError::invalid_argument(format!(
            "the result of the resize is {width}x{height}; each side must be from 1 to {MAX_DIMENSION}"
        )));
    }
    Ok(Dimensions {
        width: width as u32,
        height: height as u32,
    })
}

/// Resizes an image with the filter of `options`.
///
/// An image that already has the target size gives a copy of its pixels.
pub fn resize(image: RawImageRef<'_>, options: &ResizeOptions) -> Result<RawImage, ImageError> {
    let PixelFormat::Rgba8 = image.pixel_format();
    let target = resize_dimensions(image.dimensions(), options)?;
    if target == image.dimensions() {
        return Ok(image.to_owned());
    }
    let data = match options.filter {
        ResizeFilter::Box | ResizeFilter::Nearest => {
            let mut data = alloc_data(target.width, target.height, PixelFormat::Rgba8)?;
            if options.filter == ResizeFilter::Box {
                resize_box(image, target, &mut data);
            } else {
                resize_nearest(image, target, &mut data);
            }
            data
        }
        ResizeFilter::Jimp => {
            // Check the size before the resizer allocates its buffers.
            crate::raw::data_len(target.width, target.height, PixelFormat::Rgba8)?;
            jimp::resize(
                image.data(),
                image.width(),
                image.height(),
                target.width,
                target.height,
            )?
        }
    };
    RawImage::new(target.width, target.height, PixelFormat::Rgba8, data)
}

/// Returns the source range `start..end` that each target index covers, as
/// the box filter defines it.
fn box_spans(source: u32, target: u32) -> Vec<(usize, usize)> {
    let ratio = f64::from(source) / f64::from(target);
    let source = source as usize;
    (0..target)
        .map(|t| {
            let start = ((f64::from(t) * ratio).floor() as usize).min(source - 1);
            let end = ((f64::from(t) + 1.0) * ratio).floor() as usize;
            (start, end.max(start + 1).min(source))
        })
        .collect()
}

/// Returns `round(sum / count)`, rounded half up, for counts whose numerator
/// may exceed `u32::MAX`.
#[cold]
#[inline(never)]
fn mean_u64(sum: [u64; 4], count: u64) -> [u8; 4] {
    let half = count >> 1;
    sum.map(|s| ((s + half) / count) as u8)
}

/// Computes one resized output row from 32-bit column sums.
fn finish_row_u32(
    columns: &[[u32; 4]],
    x_spans: &[(usize, usize)],
    rows: u32,
    out: &mut [[u8; 4]],
) {
    let mut cached_count = 0u32;
    let mut cached_recip = 0u64;
    for (dst, &(x0, x1)) in out.iter_mut().zip(x_spans) {
        let mut sum = [0u32; 4];
        for column in &columns[x0..x1] {
            for (total, &value) in sum.iter_mut().zip(column) {
                *total += value;
            }
        }
        let count = rows * (x1 - x0) as u32;
        let half = count >> 1;
        if count <= u32::from(u16::MAX) {
            // For `1 <= count <= 65535` and `s <= 255 * count`,
            // `((s + count/2) * ceil(2^40 / count)) >> 40` equals
            // `(s + count/2) / count` exactly without per-channel division.
            if count != cached_count {
                cached_count = count;
                cached_recip = (1u64 << 40).div_ceil(u64::from(count));
            }
            *dst = sum.map(|s| ((u64::from(s + half) * cached_recip) >> 40) as u8);
        } else {
            *dst = sum.map(|s| ((s + half) / count) as u8);
        }
    }
}

fn resize_box(image: RawImageRef<'_>, target: Dimensions, out: &mut Vec<u8>) {
    if image.width() == 2 * target.width && image.height() == 2 * target.height {
        resize_box_half(image, out);
        return;
    }

    let x_spans = box_spans(image.width(), target.width);
    let y_spans = box_spans(image.height(), target.height);
    let max_rows = y_spans
        .iter()
        .map(|(start, end)| end - start)
        .max()
        .unwrap_or(1) as u64;
    let max_cols = x_spans
        .iter()
        .map(|(start, end)| end - start)
        .max()
        .unwrap_or(1) as u64;
    // 32-bit sums fit whenever `max_rows * max_cols * 255 + count / 2 <= u32::MAX`.
    if max_rows.saturating_mul(max_cols) <= u64::from(u32::MAX / 256) {
        box_sums_u32(image, &x_spans, &y_spans, out);
    } else {
        box_sums_u64(image, &x_spans, &y_spans, out);
    }
}

/// Averages each 2x2 block directly when both sides shrink by exactly half.
fn resize_box_half(image: RawImageRef<'_>, out: &mut Vec<u8>) {
    let width = image.width() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    for rows in pixels.chunks_exact(2 * width) {
        let (top, bottom) = rows.split_at(width);
        for ([top_left, top_right], [bottom_left, bottom_right]) in
            top.as_chunks::<2>().0.iter().zip(bottom.as_chunks::<2>().0)
        {
            let pixel: [u8; 4] = std::array::from_fn(|channel| {
                let sum = u16::from(top_left[channel])
                    + u16::from(top_right[channel])
                    + u16::from(bottom_left[channel])
                    + u16::from(bottom_right[channel]);
                ((sum + 2) / 4) as u8
            });
            out.extend_from_slice(&pixel);
        }
    }
}

/// Sums source rows into 32-bit column accumulators. `dispatch!` compiles this
/// loop for each SIMD level of the CPU.
#[inline(always)]
fn accumulate_rows_u32<S: Simd>(
    _simd: S,
    rows: &[[u8; 4]],
    width: usize,
    columns: &mut [[u32; 4]],
) {
    columns.fill([0; 4]);
    for row in rows.chunks_exact(width) {
        for (sum, pixel) in columns.iter_mut().zip(row) {
            for (channel, value) in sum.iter_mut().zip(pixel) {
                *channel += u32::from(*value);
            }
        }
    }
}

/// Fast path of [`resize_box`] using 32-bit column and pixel sums.
fn box_sums_u32(
    image: RawImageRef<'_>,
    x_spans: &[(usize, usize)],
    y_spans: &[(usize, usize)],
    out: &mut Vec<u8>,
) {
    let source_width = image.width() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    let mut columns = vec![[0u32; 4]; source_width];
    let mut row_buf = vec![[0u8; 4]; x_spans.len()];
    let mut current_rows = None;
    let level = Level::new();
    for &(y0, y1) in y_spans {
        if current_rows != Some((y0, y1)) {
            current_rows = Some((y0, y1));
            let rows = &pixels[y0 * source_width..y1 * source_width];
            dispatch!(level, simd => accumulate_rows_u32(simd, rows, source_width, &mut columns));
            finish_row_u32(&columns, x_spans, (y1 - y0) as u32, &mut row_buf);
        }
        out.extend_from_slice(row_buf.as_flattened());
    }
}

/// Scalar 64-bit fallback for images where a target pixel covers more than
/// `u32::MAX / 256` source pixels.
#[cold]
#[inline(never)]
fn box_sums_u64(
    image: RawImageRef<'_>,
    x_spans: &[(usize, usize)],
    y_spans: &[(usize, usize)],
    out: &mut Vec<u8>,
) {
    let source_width = image.width() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    let mut columns = vec![[0u64; 4]; source_width];
    let mut row_buf = vec![[0u8; 4]; x_spans.len()];
    let mut current_rows = None;
    for &(y0, y1) in y_spans {
        if current_rows != Some((y0, y1)) {
            current_rows = Some((y0, y1));
            columns.fill([0; 4]);
            for row in pixels[y0 * source_width..y1 * source_width].chunks_exact(source_width) {
                for (sum, pixel) in columns.iter_mut().zip(row) {
                    for (channel, value) in sum.iter_mut().zip(pixel) {
                        *channel += u64::from(*value);
                    }
                }
            }
            let rows = (y1 - y0) as u64;
            for (dst, &(x0, x1)) in row_buf.iter_mut().zip(x_spans) {
                let mut sum = [0u64; 4];
                for column in &columns[x0..x1] {
                    for (total, &value) in sum.iter_mut().zip(column) {
                        *total += value;
                    }
                }
                *dst = mean_u64(sum, rows * (x1 - x0) as u64);
            }
        }
        out.extend_from_slice(row_buf.as_flattened());
    }
}

fn nearest_indices(source: u32, target: u32) -> Vec<usize> {
    let ratio = f64::from(source) / f64::from(target);
    let last = source as usize - 1;
    (0..target)
        .map(|t| (((f64::from(t) + 0.5) * ratio).floor() as usize).min(last))
        .collect()
}

fn resize_nearest(image: RawImageRef<'_>, target: Dimensions, out: &mut Vec<u8>) {
    let source_width = image.width() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    let xs = nearest_indices(image.width(), target.width);
    for y in nearest_indices(image.height(), target.height) {
        let row = &pixels[y * source_width..(y + 1) * source_width];
        for &x in &xs {
            out.extend_from_slice(&row[x]);
        }
    }
}

/// Copies the pixels in `rect` to a new image.
///
/// The rectangle must have a width and a height of 1 or more, and must be
/// inside the image.
pub fn crop(image: RawImageRef<'_>, rect: Rect) -> Result<RawImage, ImageError> {
    let PixelFormat::Rgba8 = image.pixel_format();
    let inside = |start: u32, len: u32, size: u32| {
        len >= 1 && u64::from(start) + u64::from(len) <= u64::from(size)
    };
    if !inside(rect.x, rect.width, image.width()) || !inside(rect.y, rect.height, image.height()) {
        return Err(ImageError::invalid_argument(format!(
            "the rectangle x={}, y={}, width={}, height={} is not inside the {} image; \
             the width and the height must be 1 or more",
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            image.dimensions()
        )));
    }
    let mut data = alloc_data(rect.width, rect.height, PixelFormat::Rgba8)?;
    let bpp = PixelFormat::Rgba8.bytes_per_pixel();
    let stride = image.width() as usize * bpp;
    let start = rect.x as usize * bpp;
    let len = rect.width as usize * bpp;
    for row in image
        .data()
        .chunks_exact(stride)
        .skip(rect.y as usize)
        .take(rect.height as usize)
    {
        data.extend_from_slice(&row[start..start + len]);
    }
    RawImage::new(rect.width, rect.height, PixelFormat::Rgba8, data)
}

/// Returns the smallest rectangle that contains every pixel whose alpha is
/// `min_alpha` or more. Returns `None` when there is no such pixel.
///
/// With `min_alpha` 0, the result is the full image.
pub fn alpha_bounds(image: RawImageRef<'_>, min_alpha: u8) -> Option<Rect> {
    let PixelFormat::Rgba8 = image.pixel_format();
    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    dispatch!(Level::new(), simd => alpha_bounds_with(simd, pixels, width, height, min_alpha))
}

/// The code of [`alpha_bounds`]. `dispatch!` compiles it for each SIMD level
/// of the CPU.
///
/// Each of [`last_alpha`] and [`first_alpha`] appears once in the body so
/// every SIMD level compiles only one copy of each vectorized scanner.
#[inline(always)]
fn alpha_bounds_with<S: Simd>(
    _simd: S,
    pixels: &[[u8; 4]],
    width: usize,
    height: usize,
    min_alpha: u8,
) -> Option<Rect> {
    // Pass 1 (bottom-up): find the bottom row and tighten the exclusive right
    // edge. Before `bottom` is found, `right == 0`, so `&row[right..]` scans
    // the full row.
    let mut bottom = None;
    let mut right = 0usize;
    for y in (0..height).rev() {
        let row = &pixels[y * width..(y + 1) * width];
        if let Some(dx) = last_alpha(&row[right..], min_alpha) {
            if bottom.is_none() {
                bottom = Some(y);
            }
            right += dx + 1;
            if right == width {
                break;
            }
        }
    }
    let bottom = bottom?;

    // Pass 2 (top-down through `bottom`): find the top row and tighten the
    // left edge. Every matching pixel has `x < right`, so starting at
    // `left = right` covers all matching pixels on the top row.
    let mut top = None;
    let mut left = right;
    for y in 0..=bottom {
        let row = &pixels[y * width..(y + 1) * width];
        if let Some(x) = first_alpha(&row[..left], min_alpha) {
            if top.is_none() {
                top = Some(y);
            }
            left = x;
            if left == 0 {
                break;
            }
        }
    }
    let top = top?;

    Some(Rect {
        x: left as u32,
        y: top as u32,
        width: (right - left) as u32,
        height: (bottom - top + 1) as u32,
    })
}

/// The number of pixels that [`first_alpha`] and [`last_alpha`] check in one
/// step (64 bytes: one cache line, one AVX-512 vector, two AVX2 vectors).
const ALPHA_BLOCK: usize = 16;

/// Returns the largest alpha of `pixels`. The loop has no early exit, so the
/// compiler vectorizes it.
#[inline(always)]
fn max_alpha(pixels: &[[u8; 4]]) -> u8 {
    // Compare whole 32-bit pixels with the other channels masked out, so
    // that the compiler loads full vectors and needs no shuffles.
    let max = pixels.iter().fold(0u32, |max, pixel| {
        max.max(u32::from_le_bytes(*pixel) & 0xff00_0000)
    });
    (max >> 24) as u8
}

/// Returns the index of the first pixel of `pixels` whose alpha is
/// `min_alpha` or more. Skips each block of pixels with no such pixel with a
/// vectorized check.
#[inline(always)]
fn first_alpha(pixels: &[[u8; 4]], min_alpha: u8) -> Option<usize> {
    let matches = |pixel: &[u8; 4]| pixel[3] >= min_alpha;
    let (blocks, rest) = pixels.as_chunks::<ALPHA_BLOCK>();
    for (index, block) in blocks.iter().enumerate() {
        if max_alpha(block) >= min_alpha {
            return block
                .iter()
                .position(matches)
                .map(|x| index * ALPHA_BLOCK + x);
        }
    }
    rest.iter()
        .position(matches)
        .map(|x| blocks.len() * ALPHA_BLOCK + x)
}

/// Returns the index of the last pixel of `pixels` whose alpha is
/// `min_alpha` or more. Skips each block of pixels with no such pixel with a
/// vectorized check.
#[inline(always)]
fn last_alpha(pixels: &[[u8; 4]], min_alpha: u8) -> Option<usize> {
    let matches = |pixel: &[u8; 4]| pixel[3] >= min_alpha;
    let (rest, blocks) = pixels.as_rchunks::<ALPHA_BLOCK>();
    for (index, block) in blocks.iter().enumerate().rev() {
        if max_alpha(block) >= min_alpha {
            return block
                .iter()
                .rposition(matches)
                .map(|x| rest.len() + index * ALPHA_BLOCK + x);
        }
    }
    rest.iter().rposition(matches)
}

#[cfg(test)]
mod tests;
