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
mod tests {
    use super::*;

    /// A small pseudo-random generator, so that the tests need no dependency.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }

        fn image(&mut self, width: u32, height: u32) -> RawImage {
            let data = (0..width * height * 4).map(|_| self.next() as u8).collect();
            RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
        }
    }

    /// The reference of the box filter, as JavaScript writes it.
    fn reference_box(image: RawImageRef<'_>, width: u32, height: u32) -> Vec<u8> {
        let (sw, sh) = (image.width() as usize, image.height() as usize);
        let (tw, th) = (width as usize, height as usize);
        let source = image.data();
        let x_ratio = sw as f64 / tw as f64;
        let y_ratio = sh as f64 / th as f64;
        let mut target = vec![0u8; tw * th * 4];
        for ty in 0..th {
            let y0 = (ty as f64 * y_ratio).floor() as usize;
            let y1 = sh.min((y0 + 1).max(((ty + 1) as f64 * y_ratio).floor() as usize));
            for tx in 0..tw {
                let x0 = (tx as f64 * x_ratio).floor() as usize;
                let x1 = sw.min((x0 + 1).max(((tx + 1) as f64 * x_ratio).floor() as usize));
                let mut sum = [0f64; 4];
                let mut count = 0f64;
                for y in y0..y1 {
                    for x in x0..x1 {
                        for c in 0..4 {
                            sum[c] += f64::from(source[(y * sw + x) * 4 + c]);
                        }
                        count += 1.0;
                    }
                }
                for c in 0..4 {
                    // Math.round: half up.
                    target[(ty * tw + tx) * 4 + c] = (sum[c] / count + 0.5).floor() as u8;
                }
            }
        }
        target
    }

    fn reference_alpha_bounds(image: RawImageRef<'_>, min_alpha: u8) -> Option<Rect> {
        let (width, height) = (image.width() as i64, image.height() as i64);
        let (mut left, mut top, mut right, mut bottom) = (width, height, -1, -1);
        for y in 0..height {
            for x in 0..width {
                if image.data()[((y * width + x) * 4 + 3) as usize] < min_alpha {
                    continue;
                }
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
        (right >= 0).then(|| Rect {
            x: left as u32,
            y: top as u32,
            width: (right - left + 1) as u32,
            height: (bottom - top + 1) as u32,
        })
    }

    fn sized(width: u32, height: u32) -> ResizeOptions {
        ResizeOptions::new(Some(width), Some(height))
    }

    #[test]
    fn box_matches_the_reference() {
        let mut rng = Lcg(1);
        let sizes = [
            // Integer ratios, non-integer ratios, a ratio of 1, upscaling,
            // and one side up while the other side goes down.
            ((8, 6), (4, 3)),
            ((8, 7), (4, 3)),
            ((9, 6), (4, 3)),
            ((131_074, 2), (65_537, 1)),
            ((2, 131_074), (1, 65_537)),
            ((12, 9), (3, 3)),
            ((17, 13), (5, 4)),
            ((10, 7), (3, 6)),
            ((9, 9), (9, 9)),
            ((7, 5), (7, 2)),
            ((3, 2), (8, 7)),
            ((5, 4), (13, 11)),
            ((16, 3), (6, 9)),
            ((1, 1), (3, 2)),
            ((31, 1), (1, 1)),
        ];
        for ((sw, sh), (tw, th)) in sizes {
            let image = rng.image(sw, sh);
            let resized = resize(image.as_ref(), &sized(tw, th)).unwrap();
            assert_eq!(
                resized.dimensions(),
                Dimensions {
                    width: tw,
                    height: th
                }
            );
            assert_eq!(
                resized.data(),
                reference_box(image.as_ref(), tw, th),
                "{sw}x{sh} -> {tw}x{th}"
            );
        }
        for _ in 0..200 {
            let (sw, sh) = (1 + rng.next() % 40, 1 + rng.next() % 40);
            let (tw, th) = (1 + rng.next() % 40, 1 + rng.next() % 40);
            let image = rng.image(sw, sh);
            let resized = resize(image.as_ref(), &sized(tw, th)).unwrap();
            assert_eq!(
                resized.data(),
                reference_box(image.as_ref(), tw, th),
                "{sw}x{sh} -> {tw}x{th}"
            );
        }
    }

    #[test]
    fn box_sums_do_not_depend_on_the_integer_type() {
        // Images with very many rows use 64-bit column sums. Check that path
        // with small images.
        let mut rng = Lcg(6);
        for _ in 0..50 {
            let (sw, sh) = (1 + rng.next() % 30, 1 + rng.next() % 30);
            let (tw, th) = (1 + rng.next() % 30, 1 + rng.next() % 30);
            let image = rng.image(sw, sh);
            let (xs, ys) = (box_spans(sw, tw), box_spans(sh, th));
            let (mut narrow, mut wide) = (Vec::new(), Vec::new());
            box_sums_u32(image.as_ref(), &xs, &ys, &mut narrow);
            box_sums_u64(image.as_ref(), &xs, &ys, &mut wide);
            assert_eq!(narrow, wide);
            assert_eq!(wide, reference_box(image.as_ref(), tw, th));
        }
    }

    #[test]
    fn box_rounds_half_up() {
        // The mean of 0 and 1 is 0.5, which rounds to 1.
        let image = RawImage::new(2, 1, PixelFormat::Rgba8, vec![0, 0, 0, 0, 1, 1, 1, 1]).unwrap();
        let resized = resize(image.as_ref(), &sized(1, 1)).unwrap();
        assert_eq!(resized.data(), [1, 1, 1, 1]);

        // The four-pixel average rounds each channel independently, including alpha.
        let image = RawImage::new(
            2,
            2,
            PixelFormat::Rgba8,
            vec![0, 0, 255, 0, 1, 1, 255, 0, 0, 1, 255, 0, 0, 0, 254, 2],
        )
        .unwrap();
        let resized = resize(image.as_ref(), &sized(1, 1)).unwrap();
        assert_eq!(resized.data(), [0, 1, 255, 1]);

        // Check the 40-bit reciprocal formula at boundary counts and remainders.
        for count in [1u32, 2, 3, 4, 7, 255, 256, 1023, 65534, 65535] {
            let recip = (1u64 << 40).div_ceil(u64::from(count));
            let half = count >> 1;
            let exact =
                |s: u32| ((2 * u64::from(s) + u64::from(count)) / (2 * u64::from(count))) as u8;
            for q in [0u32, 1, 127, 254, 255] {
                for r in [0, half.saturating_sub(1), half, count - 1] {
                    let s = q * count + r;
                    if s <= 255 * count {
                        let fast = ((u64::from(s + half) * recip) >> 40) as u8;
                        assert_eq!(fast, exact(s), "count={count} s={s}");
                    }
                }
            }
        }
    }

    #[test]
    fn nearest_takes_the_center_pixel() {
        let image = RawImage::new(4, 1, PixelFormat::Rgba8, (0..16).collect::<Vec<u8>>()).unwrap();
        let options = ResizeOptions {
            filter: ResizeFilter::Nearest,
            ..sized(2, 1)
        };
        let resized = resize(image.as_ref(), &options).unwrap();
        // Centers 1 and 3.
        assert_eq!(resized.data(), [4, 5, 6, 7, 12, 13, 14, 15]);
        let options = ResizeOptions {
            filter: ResizeFilter::Nearest,
            ..sized(8, 1)
        };
        let resized = resize(image.as_ref(), &options).unwrap();
        let firsts: Vec<u8> = resized.data().chunks(4).map(|p| p[0]).collect();
        assert_eq!(firsts, [0, 0, 4, 4, 8, 8, 12, 12]);
    }

    #[test]
    fn jimp_filter_uses_the_jimp_resizer() {
        let image = Lcg(7).image(23, 17);
        for (width, height) in [(5, 4), (40, 30), (23, 3), (7, 17), (50, 2)] {
            let options = ResizeOptions {
                filter: ResizeFilter::Jimp,
                ..sized(width, height)
            };
            let resized = resize(image.as_ref(), &options).unwrap();
            assert_eq!(
                resized.data(),
                jimp::resize(image.data(), 23, 17, width, height).unwrap()
            );
        }
        assert_eq!(ResizeFilter::from_name("jimp"), Some(ResizeFilter::Jimp));
    }

    #[test]
    fn same_size_copies_the_pixels() {
        let image = Lcg(2).image(5, 3);
        for filter in ResizeFilter::ALL {
            let options = ResizeOptions {
                filter: *filter,
                ..sized(5, 3)
            };
            assert_eq!(resize(image.as_ref(), &options).unwrap(), image);
        }
    }

    #[test]
    fn calculates_the_target_size() {
        let source = Dimensions {
            width: 2880,
            height: 1800,
        };
        let size = |width, height, fit| {
            let options = ResizeOptions {
                fit,
                ..ResizeOptions::new(width, height)
            };
            resize_dimensions(source, &options).map(|d| (d.width, d.height))
        };
        assert_eq!(
            size(Some(1440), Some(900), ResizeFit::Fill),
            Ok((1440, 900))
        );
        assert_eq!(size(Some(100), Some(100), ResizeFit::Fill), Ok((100, 100)));
        assert_eq!(size(Some(768), None, ResizeFit::Fill), Ok((768, 480)));
        assert_eq!(size(None, Some(480), ResizeFit::Inside), Ok((768, 480)));
        assert_eq!(
            size(Some(768), Some(768), ResizeFit::Inside),
            Ok((768, 480))
        );
        assert_eq!(
            size(Some(768), Some(768), ResizeFit::Outside),
            Ok((1229, 768))
        );
        assert_eq!(
            size(Some(100), Some(1000), ResizeFit::Inside),
            Ok((100, 63))
        );
        // 1 x 1000 to the width 1: the height is 1000. 1000 x 1 to the width
        // 1: the height rounds to 0, so it is 1.
        let thin = |width, height| {
            resize_dimensions(
                Dimensions { width, height },
                &ResizeOptions::new(Some(1), None),
            )
            .map(|d| (d.width, d.height))
        };
        assert_eq!(thin(1, 1000), Ok((1, 1000)));
        assert_eq!(thin(1000, 1), Ok((1, 1)));
        // Round half up: 3 * 1 / 2 = 1.5.
        assert_eq!(
            resize_dimensions(
                Dimensions {
                    width: 2,
                    height: 3
                },
                &ResizeOptions::new(Some(1), None)
            ),
            Ok(Dimensions {
                width: 1,
                height: 2
            })
        );
    }

    #[test]
    fn rejects_zero_source_dimensions() {
        let size = |width, height, options: ResizeOptions| {
            resize_dimensions(Dimensions { width, height }, &options)
        };
        for options in [
            ResizeOptions::new(Some(10), None),
            ResizeOptions::new(None, Some(10)),
            ResizeOptions::new(Some(10), Some(10)),
        ] {
            for (width, height) in [(0, 100), (100, 0), (0, 0)] {
                let error = size(width, height, options.clone()).unwrap_err();
                assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE");
            }
        }
        // A nonzero source keeps its result.
        assert_eq!(
            size(1, 100, ResizeOptions::new(Some(10), None)),
            Ok(Dimensions {
                width: 10,
                height: 1000
            })
        );
    }

    #[test]
    fn rejects_bad_sizes() {
        let image = Lcg(3).image(2, 2);
        let error = |options: ResizeOptions| resize(image.as_ref(), &options).unwrap_err();
        assert!(matches!(
            error(ResizeOptions::default()),
            ImageError::InvalidArgument { .. }
        ));
        assert!(matches!(
            error(ResizeOptions::new(Some(0), None)),
            ImageError::InvalidArgument { .. }
        ));
        assert!(matches!(
            error(ResizeOptions::new(Some(MAX_DIMENSION + 1), Some(1))),
            ImageError::InvalidArgument { .. }
        ));
        // The kept aspect ratio makes the height too large.
        let tall = RawImage::new(1, 2, PixelFormat::Rgba8, vec![0; 8]).unwrap();
        assert!(matches!(
            resize(
                tall.as_ref(),
                &ResizeOptions::new(Some(MAX_DIMENSION), None)
            ),
            Err(ImageError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn crops() {
        let image = Lcg(4).image(5, 4);
        let rect = Rect {
            x: 1,
            y: 2,
            width: 3,
            height: 2,
        };
        let cropped = crop(image.as_ref(), rect).unwrap();
        assert_eq!(
            cropped.dimensions(),
            Dimensions {
                width: 3,
                height: 2
            }
        );
        for y in 0..2 {
            for x in 0..3 {
                let at = |data: &[u8], width: usize, x: usize, y: usize| {
                    data[(y * width + x) * 4..][..4].to_vec()
                };
                assert_eq!(
                    at(cropped.data(), 3, x, y),
                    at(image.data(), 5, x + 1, y + 2)
                );
            }
        }
        let full = Rect {
            x: 0,
            y: 0,
            width: 5,
            height: 4,
        };
        assert_eq!(crop(image.as_ref(), full).unwrap(), image);
        for bad in [
            Rect { width: 0, ..rect },
            Rect { height: 0, ..rect },
            Rect { x: 3, ..rect },
            Rect { y: 3, ..rect },
            Rect {
                x: u32::MAX,
                ..rect
            },
        ] {
            assert!(matches!(
                crop(image.as_ref(), bad),
                Err(ImageError::InvalidArgument { .. })
            ));
        }
    }

    #[test]
    fn alpha_bounds_match_the_reference() {
        let mut rng = Lcg(5);
        for _ in 0..300 {
            let (width, height) = (1 + rng.next() % 12, 1 + rng.next() % 12);
            let mut image = rng.image(width, height);
            // Make most pixels transparent, so that the bounds vary.
            let density = rng.next() % 64;
            for pixel in image.data_mut().chunks_mut(4) {
                if rng.next() % 64 >= density {
                    pixel[3] = (rng.next() % 200) as u8;
                }
            }
            for min_alpha in [0, 1, 128, 200, 255] {
                assert_eq!(
                    alpha_bounds(image.as_ref(), min_alpha),
                    reference_alpha_bounds(image.as_ref(), min_alpha),
                    "{width}x{height} {min_alpha}"
                );
            }
        }
    }

    #[test]
    fn alpha_bounds_match_the_reference_in_wide_images() {
        // Widths over `ALPHA_BLOCK`, with few visible pixels, so that the
        // edges fall in different blocks and in the remainder.
        let mut rng = Lcg(11);
        for _ in 0..300 {
            let (width, height) = (1 + rng.next() % 140, 1 + rng.next() % 6);
            let mut image = RawImage::zeroed(width, height, PixelFormat::Rgba8).unwrap();
            let visible = rng.next() % 4;
            for _ in 0..visible {
                let x = rng.next() % width;
                let y = rng.next() % height;
                image.data_mut()[((y * width + x) * 4 + 3) as usize] = (rng.next() % 256) as u8;
            }
            for min_alpha in [0, 1, 128, 255] {
                assert_eq!(
                    alpha_bounds(image.as_ref(), min_alpha),
                    reference_alpha_bounds(image.as_ref(), min_alpha),
                    "{width}x{height} {min_alpha}"
                );
            }
        }
    }

    #[test]
    fn alpha_bounds_of_special_images() {
        let transparent = RawImage::zeroed(4, 3, PixelFormat::Rgba8).unwrap();
        assert_eq!(alpha_bounds(transparent.as_ref(), 255), None);
        assert_eq!(alpha_bounds(transparent.as_ref(), 1), None);
        let full = Rect {
            x: 0,
            y: 0,
            width: 4,
            height: 3,
        };
        assert_eq!(alpha_bounds(transparent.as_ref(), 0), Some(full));
        let opaque = RawImage::new(4, 3, PixelFormat::Rgba8, vec![255; 48]).unwrap();
        assert_eq!(alpha_bounds(opaque.as_ref(), 255), Some(full));
        let mut one = transparent.clone();
        one.data_mut()[(2 * 4 + 1) * 4 + 3] = 255;
        assert_eq!(
            alpha_bounds(one.as_ref(), 255),
            Some(Rect {
                x: 1,
                y: 2,
                width: 1,
                height: 1
            })
        );
    }
}
