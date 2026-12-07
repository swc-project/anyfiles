//! Geometric operations on raw images: resize, crop, and the bounds of the
//! pixels with a minimum alpha.

use fearless_simd::{Level, Simd, dispatch};

use crate::error::{Dimensions, ImageError};
use crate::raw::{MAX_DIMENSION, PixelFormat, RawImage, RawImageRef, Rect, alloc_data};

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
}

impl ResizeFilter {
    /// Every filter.
    pub const ALL: &'static [Self] = &[Self::Box, Self::Nearest];

    /// Returns the stable identifier of the filter, for example `"box"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Nearest => "nearest",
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
pub fn resize_dimensions(
    source: Dimensions,
    options: &ResizeOptions,
) -> Result<Dimensions, ImageError> {
    let width = check_target("width", options.width)?;
    let height = check_target("height", options.height)?;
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
    let mut data = alloc_data(target.width, target.height, PixelFormat::Rgba8)?;
    match options.filter {
        ResizeFilter::Box => resize_box(image, target, &mut data),
        ResizeFilter::Nearest => resize_nearest(image, target, &mut data),
    }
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

/// Returns `round(sum / count)`, rounded half up.
#[inline]
fn mean(sum: u64, count: u64) -> u8 {
    let numerator = 2 * sum + count;
    let denominator = 2 * count;
    // A 32-bit division is faster on many processors.
    if numerator <= u64::from(u32::MAX) {
        (numerator as u32 / denominator as u32) as u8
    } else {
        (numerator / denominator) as u8
    }
}

fn resize_box(image: RawImageRef<'_>, target: Dimensions, out: &mut Vec<u8>) {
    let x_spans = box_spans(image.width(), target.width);
    let y_spans = box_spans(image.height(), target.height);
    let rows = y_spans.iter().map(|(start, end)| end - start).max();
    // 32-bit column sums are faster. They fit unless a target row covers
    // more than `u32::MAX / 255` source rows. Only an image with more than
    // 16 million rows needs 64-bit column sums, so that code is compiled
    // only for the baseline SIMD level.
    if rows.unwrap_or(1) as u64 * 255 <= u64::from(u32::MAX) {
        dispatch!(Level::new(), simd => box_sums::<_, u32>(simd, image, &x_spans, &y_spans, out));
    } else {
        dispatch!(Level::baseline(), simd => box_sums::<_, u64>(simd, image, &x_spans, &y_spans, out));
    }
}

/// The sums of [`resize_box`]. `dispatch!` compiles the function for each
/// SIMD level of the CPU, and the compiler vectorizes the loops. `T` is the
/// type of the column sums. The sums of each target pixel are 64-bit. The
/// sums are integers, so the results are the same on each level.
#[inline(always)]
fn box_sums<S: Simd, T>(
    _simd: S,
    image: RawImageRef<'_>,
    x_spans: &[(usize, usize)],
    y_spans: &[(usize, usize)],
    out: &mut Vec<u8>,
) where
    T: Copy + Default + From<u8> + Into<u64> + std::ops::AddAssign,
{
    let source_width = image.width() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    // The sum of each channel of each source column over the rows of the
    // current target row.
    let mut columns = vec![[T::default(); 4]; source_width];
    let mut current_rows = None;
    for &(y0, y1) in y_spans {
        if current_rows != Some((y0, y1)) {
            current_rows = Some((y0, y1));
            columns.fill([T::default(); 4]);
            for row in pixels[y0 * source_width..y1 * source_width].chunks_exact(source_width) {
                for (sum, pixel) in columns.iter_mut().zip(row) {
                    for (channel, value) in sum.iter_mut().zip(pixel) {
                        *channel += T::from(*value);
                    }
                }
            }
        }
        let rows = (y1 - y0) as u64;
        for &(x0, x1) in x_spans {
            let mut sum = [0u64; 4];
            for column in &columns[x0..x1] {
                for (total, value) in sum.iter_mut().zip(column) {
                    *total += (*value).into();
                }
            }
            let count = rows * (x1 - x0) as u64;
            out.extend(sum.map(|total| mean(total, count)));
        }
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
    if min_alpha == 0 {
        return Some(Rect {
            x: 0,
            y: 0,
            width: image.width(),
            height: image.height(),
        });
    }
    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixels = image.data().as_chunks::<4>().0;
    dispatch!(Level::new(), simd => alpha_bounds_with(simd, pixels, width, height, min_alpha))
}

/// The number of RGBA pixels scanned in one SIMD block of [`alpha_bounds`].
const ALPHA_BLOCK: usize = 32;

/// The largest alpha byte in a block of [`ALPHA_BLOCK`] RGBA pixels. A block
/// has a matching pixel if and only if this maximum is at least `min_alpha`.
#[inline(always)]
fn block_max_alpha(block: &[[u8; 4]; ALPHA_BLOCK]) -> u8 {
    let mut max = 0u8;
    for pixel in block {
        max = max.max(pixel[3]);
    }
    max
}

/// Returns the index of the first pixel in `row` with `alpha >= min_alpha`.
#[inline(always)]
fn first_alpha(row: &[[u8; 4]], min_alpha: u8) -> Option<usize> {
    let (blocks, rest) = row.as_chunks::<ALPHA_BLOCK>();
    for (index, block) in blocks.iter().enumerate() {
        if block_max_alpha(block) >= min_alpha {
            let offset = block
                .iter()
                .position(|pixel| pixel[3] >= min_alpha)
                .expect("block maximum is at least min_alpha");
            return Some(index * ALPHA_BLOCK + offset);
        }
    }
    let offset = rest.iter().position(|pixel| pixel[3] >= min_alpha)?;
    Some(blocks.len() * ALPHA_BLOCK + offset)
}

/// Returns the index of the last pixel in `row` with `alpha >= min_alpha`.
#[inline(always)]
fn last_alpha(row: &[[u8; 4]], min_alpha: u8) -> Option<usize> {
    let (rest, blocks) = row.as_rchunks::<ALPHA_BLOCK>();
    for (rev_index, block) in blocks.iter().enumerate().rev() {
        if block_max_alpha(block) >= min_alpha {
            let offset = block
                .iter()
                .rposition(|pixel| pixel[3] >= min_alpha)
                .expect("block maximum is at least min_alpha");
            return Some(rest.len() + rev_index * ALPHA_BLOCK + offset);
        }
    }
    rest.iter().rposition(|pixel| pixel[3] >= min_alpha)
}

/// The body of [`alpha_bounds`]. `dispatch!` compiles the block maximum loop
/// for each SIMD level of the CPU.
#[inline(always)]
fn alpha_bounds_with<S: Simd>(
    _simd: S,
    pixels: &[[u8; 4]],
    width: usize,
    height: usize,
    min_alpha: u8,
) -> Option<Rect> {
    let row_at = |y: usize| &pixels[y * width..(y + 1) * width];

    let mut top = None;
    let mut left = 0;
    for y in 0..height {
        if let Some(x) = first_alpha(row_at(y), min_alpha) {
            top = Some(y);
            left = x;
            break;
        }
    }
    let top = top?;
    let mut right = left
        + last_alpha(&row_at(top)[left..], min_alpha)
            .expect("the top row already has a matching pixel at left");

    let mut bottom = top;
    for y in (top + 1..height).rev() {
        let row = row_at(y);
        if let Some(x) = last_alpha(row, min_alpha) {
            bottom = y;
            if x > right {
                right = x;
            }
            if left > 0
                && let Some(x) = first_alpha(&row[..left], min_alpha)
            {
                left = x;
            }
            break;
        }
    }

    // The remaining rows can only move the edges outward, so check only the
    // pixels outside the current edges.
    for y in top + 1..bottom {
        if left == 0 && right + 1 == width {
            break;
        }
        let row = row_at(y);
        if left > 0
            && let Some(x) = first_alpha(&row[..left], min_alpha)
        {
            left = x;
        }
        if right + 1 < width
            && let Some(x) = last_alpha(&row[right + 1..], min_alpha)
        {
            right += 1 + x;
        }
    }

    Some(Rect {
        x: left as u32,
        y: top as u32,
        width: (right - left + 1) as u32,
        height: (bottom - top + 1) as u32,
    })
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
            dispatch!(Level::new(), simd => box_sums::<_, u32>(simd, image.as_ref(), &xs, &ys, &mut narrow));
            dispatch!(Level::new(), simd => box_sums::<_, u64>(simd, image.as_ref(), &xs, &ys, &mut wide));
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
        // Also test widths around and above the 32-pixel SIMD block size.
        for (width, height) in [(31, 5), (32, 5), (33, 5), (64, 8), (97, 11), (130, 9)] {
            let mut image = RawImage::zeroed(width, height, PixelFormat::Rgba8).unwrap();
            for _ in 0..8 {
                let x = (rng.next() % width) as usize;
                let y = (rng.next() % height) as usize;
                image.data_mut()[(y * width as usize + x) * 4 + 3] = (rng.next() % 256) as u8;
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
