// Ports of colorthief 3.5.0 src/region.ts (`validateRegion`,
// `regionToPixelRect`) and src/pipeline.ts (`createPixelArray`) (MIT,
// Copyright (c) 2015 Lokesh Dhakar), gifenc 1.0.3 src/palettize.js
// (`prequantize`) (MIT, Copyright (c) 2017 Matt DesLauriers), and
// @vibrant/image 4.0.4 src/index.ts (`scaleDown`) (MIT, Copyright (c) 2015
// Jari Zwarts, Copyright (c) 2015 AKFish).

//! The pixels that the palette functions sample.

use super::color::Color;
use crate::error::{Float, ImageError};
use crate::raw::{RawImageRef, Rect};
use crate::transform::jimp::{self, js_round};

/// A rectangle as fractions of the width and the height of an image, from 0
/// to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FractionRect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

/// The region of an image to sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Region {
    /// A rectangle in pixels. The part outside the image is cut off.
    Pixels(Rect),
    /// A rectangle as fractions, converted as colorthief 3
    /// `regionToPixelRect` does.
    Fraction(FractionRect),
}

/// The posterize step: round the channels to multiples of a step, as gifenc
/// `prequantize`, but clamped to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Posterize {
    /// The step of r, g, and b, from 1. 1 makes no change.
    pub rgb: u8,
    /// The step of the alpha, from 1. 1 makes no change.
    pub alpha: u8,
    /// After the alpha step: an alpha at or below this threshold becomes 0,
    /// and a larger alpha becomes 255. `None` makes no change.
    pub one_bit_alpha: Option<u8>,
}

impl Default for Posterize {
    fn default() -> Self {
        Self {
            rgb: 1,
            alpha: 1,
            one_bit_alpha: None,
        }
    }
}

impl Posterize {
    /// Returns true when the step changes no pixel.
    pub fn is_identity(&self) -> bool {
        self.rgb <= 1 && self.alpha <= 1 && self.one_bit_alpha.is_none()
    }
}

/// The steps that select and change the pixels before the palette is built.
/// The steps run in the order of the fields.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleOptions {
    /// Step 1: Sample only this region. `None` samples the whole image.
    pub region: Option<Region>,
    /// Step 2: Resize the region with the jimp 0.22 resizer
    /// ([`ResizeFilter::Jimp`](crate::ResizeFilter::Jimp)) to
    /// `round(w * (1 / downscale)) || 1` by `round(h * (1 / downscale)) || 1`,
    /// with JavaScript `Math.round` in `f64`, as node-vibrant `scaleDown`.
    /// 1 or less (also 0 and negative values) does not resize. NaN and
    /// infinities fail.
    pub downscale: f64,
    /// Step 2: When greater than 0 and smaller than the long side, resize so
    /// that the long side is this number: `ratio = max_dimension / long`,
    /// then `round(w * ratio) || 1` by `round(h * ratio) || 1`. When greater
    /// than 0, `downscale` is ignored, as in node-vibrant.
    pub max_dimension: u32,
    /// Step 3: Round the channels to multiples of a step.
    pub posterize: Posterize,
    /// Step 4: Treat every pixel with alpha 0 as `(0, 0, 0, 0)`.
    pub clear_transparent: bool,
    /// Step 5: Sample every `step`-th pixel in row-major order, from 1.
    pub step: u32,
    /// Step 6: Skip a pixel whose alpha is less than this value, from 0 to 256.
    pub min_alpha: u16,
    /// Step 6: Skip a pixel whose r, g, and b are all greater than this value.
    pub white_threshold: u8,
    /// Step 6: Skip a pixel whose r, g, and b are all less than this value.
    pub black_threshold: u8,
    /// Step 6: Skip a pixel whose HSV saturation is less than this value, from 0
    /// to 1.
    pub min_saturation: f64,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            region: None,
            downscale: 1.0,
            max_dimension: 0,
            posterize: Posterize::default(),
            clear_transparent: false,
            step: 1,
            min_alpha: 0,
            white_threshold: 255,
            black_threshold: 0,
            min_saturation: 0.0,
        }
    }
}

/// Pixels in row-major order with a width and a height. The pixels of an
/// image after the steps 1 to 4 of [`SampleOptions`] have the shape of the
/// (resized) region. When the steps 5 and 6 leave out pixels, the samples
/// are one row: the width is the number of samples and the height is 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
    /// `width * height` pixels.
    pub pixels: Vec<Color>,
}

impl Sample {
    /// Returns a sample of one row.
    pub fn row(pixels: Vec<Color>) -> Self {
        Self {
            width: u32::try_from(pixels.len()).unwrap_or(u32::MAX),
            height: u32::from(!pixels.is_empty()),
            pixels,
        }
    }

    /// Returns the pixels of a raw image.
    pub fn from_image(image: RawImageRef<'_>) -> Self {
        Self {
            width: image.width(),
            height: image.height(),
            pixels: image
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| Color::from_rgba(*pixel))
                .collect(),
        }
    }
}

impl SampleOptions {
    /// Checks the values of the options that do not depend on the image.
    pub(crate) fn validate(&self) -> Result<(), ImageError> {
        if !self.downscale.is_finite() {
            return Err(ImageError::invalid_argument(format!(
                "downscale must be a finite number, not {}",
                Float(self.downscale)
            )));
        }
        validate_posterize(&self.posterize)?;
        if self.step < 1 {
            return Err(ImageError::invalid_argument(
                "step must be an integer of 1 or more, not 0",
            ));
        }
        if self.min_alpha > 256 {
            return Err(ImageError::invalid_argument(format!(
                "minAlpha must be from 0 to 256, not {}",
                self.min_alpha
            )));
        }
        if !(0.0..=1.0).contains(&self.min_saturation) {
            return Err(ImageError::invalid_argument(format!(
                "minSaturation must be from 0 to 1, not {}",
                Float(self.min_saturation)
            )));
        }
        if let Some(Region::Fraction(rect)) = self.region {
            validate_fraction(rect)?;
        }
        Ok(())
    }
}

/// Checks the steps of `posterize`: each must be 1 or more.
pub(crate) fn validate_posterize(posterize: &Posterize) -> Result<(), ImageError> {
    for (name, step) in [("rgb", posterize.rgb), ("alpha", posterize.alpha)] {
        if step < 1 {
            return Err(ImageError::invalid_argument(format!(
                "posterize.{name} must be an integer from 1 to 255, not 0"
            )));
        }
    }
    Ok(())
}

/// colorthief `checkFraction`.
fn check_fraction(value: f64, name: &str) -> Result<f64, ImageError> {
    if !value.is_finite() {
        return Err(ImageError::invalid_argument(format!(
            "regionFraction.{name} must be a finite number between 0 and 1, not {}",
            Float(value)
        )));
    }
    if !(0.0..=1.0).contains(&value) {
        return Err(ImageError::invalid_argument(format!(
            "regionFraction.{name} must be between 0 and 1, not {}; the values are \
             fractions of the image size, not pixels",
            Float(value)
        )));
    }
    Ok(value)
}

/// colorthief `validateRegion`: checks the rectangle and clamps it to the
/// image.
fn validate_fraction(rect: FractionRect) -> Result<FractionRect, ImageError> {
    let x = check_fraction(rect.x, "x")?;
    let y = check_fraction(rect.y, "y")?;
    let width = check_fraction(rect.width, "width")?;
    let height = check_fraction(rect.height, "height")?;
    if width <= 0.0 || height <= 0.0 {
        return Err(ImageError::invalid_argument(format!(
            "regionFraction.width and regionFraction.height must be greater than 0, not \
             {} and {}",
            Float(width),
            Float(height)
        )));
    }
    let clamped_width = width.min(1.0 - x);
    let clamped_height = height.min(1.0 - y);
    if clamped_width <= 0.0 || clamped_height <= 0.0 {
        return Err(ImageError::invalid_argument(format!(
            "regionFraction is outside the image: x={}, y={} leaves no area to sample",
            Float(x),
            Float(y)
        )));
    }
    Ok(FractionRect {
        x,
        y,
        width: clamped_width,
        height: clamped_height,
    })
}

/// colorthief `regionToPixelRect`: converts a fraction rectangle to pixels
/// of an image of `width` x `height`.
fn fraction_to_pixels(rect: FractionRect, width: u32, height: u32) -> Result<Rect, ImageError> {
    let FractionRect {
        x,
        y,
        width: w,
        height: h,
    } = validate_fraction(rect)?;
    let (width, height) = (f64::from(width), f64::from(height));
    let left = js_round(x * width).max(0.0).min((width - 1.0).max(0.0));
    let top = js_round(y * height).max(0.0).min((height - 1.0).max(0.0));
    let rect_width = js_round(w * width).max(1.0).min(width - left);
    let rect_height = js_round(h * height).max(1.0).min(height - top);
    // Each value is an integer from 0 to the size of the image.
    Ok(Rect {
        x: left as u32,
        y: top as u32,
        width: rect_width as u32,
        height: rect_height as u32,
    })
}

/// Returns the part of `rect` inside an image of `width` x `height`, or an
/// error when no pixel is inside.
fn clip(rect: Rect, width: u32, height: u32) -> Result<Rect, ImageError> {
    let right = (u64::from(rect.x) + u64::from(rect.width)).min(u64::from(width));
    let bottom = (u64::from(rect.y) + u64::from(rect.height)).min(u64::from(height));
    if u64::from(rect.x) >= right || u64::from(rect.y) >= bottom {
        return Err(ImageError::invalid_argument(format!(
            "the region x={}, y={}, width={}, height={} has no pixel inside the {width}x{height} \
             image",
            rect.x, rect.y, rect.width, rect.height
        )));
    }
    // Both differences are at most the width or the height.
    Ok(Rect {
        x: rect.x,
        y: rect.y,
        width: (right - u64::from(rect.x)) as u32,
        height: (bottom - u64::from(rect.y)) as u32,
    })
}

/// Returns the size of the resized region, as node-vibrant `scaleDown` and
/// `Jimp.resize` compute it, or `None` when the region is not resized.
fn scaled_size(width: u32, height: u32, options: &SampleOptions) -> Option<(u32, u32)> {
    let ratio = if options.max_dimension > 0 {
        let max_side = width.max(height);
        if max_side > options.max_dimension {
            f64::from(options.max_dimension) / f64::from(max_side)
        } else {
            1.0
        }
    } else if options.downscale > 1.0 {
        1.0 / options.downscale
    } else {
        // node-vibrant does not resize for a ratio of 1 or more. This also
        // covers a `downscale` of 0 or less.
        1.0
    };
    if ratio >= 1.0 {
        return None;
    }
    // `Math.round(w) || 1`. The ratio is less than 1, so the result is not
    // larger than the side.
    let side = |value: u32| (js_round(f64::from(value) * ratio) as u32).max(1);
    Some((side(width), side(height)))
}

/// Runs the steps 1 to 4 of `options` (region, resize, posterize, and
/// clear) on an image.
pub(crate) fn prepare(
    image: RawImageRef<'_>,
    options: &SampleOptions,
) -> Result<Sample, ImageError> {
    options.validate()?;
    let (image_width, image_height) = (image.width(), image.height());
    let rect = match options.region {
        None => Rect {
            x: 0,
            y: 0,
            width: image_width,
            height: image_height,
        },
        Some(Region::Pixels(rect)) => clip(rect, image_width, image_height)?,
        Some(Region::Fraction(rect)) => fraction_to_pixels(rect, image_width, image_height)?,
    };
    let stride = image_width as usize * 4;
    let rows = image
        .data()
        .chunks_exact(stride)
        .skip(rect.y as usize)
        .take(rect.height as usize);
    let (start, len) = (rect.x as usize * 4, rect.width as usize * 4);
    let mut sample = match scaled_size(rect.width, rect.height, options) {
        Some((width, height)) => {
            let cropped: std::borrow::Cow<'_, [u8]> =
                if rect.width == image_width && rect.height == image_height {
                    image.data().into()
                } else {
                    rows.flat_map(|row| row.get(start..start + len).unwrap_or_default())
                        .copied()
                        .collect::<Vec<u8>>()
                        .into()
                };
            let data = jimp::resize(&cropped, rect.width, rect.height, width, height)?;
            Sample {
                width,
                height,
                pixels: data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|pixel| Color::from_rgba(*pixel))
                    .collect(),
            }
        }
        None => Sample {
            width: rect.width,
            height: rect.height,
            pixels: rows
                .flat_map(|row| {
                    row.get(start..start + len)
                        .unwrap_or_default()
                        .as_chunks::<4>()
                        .0
                })
                .map(|pixel| Color::from_rgba(*pixel))
                .collect(),
        },
    };
    posterize_and_clear(
        &mut sample.pixels,
        &options.posterize,
        options.clear_transparent,
    );
    Ok(sample)
}

/// gifenc `roundStep`, clamped to 255: `min(255, round(value / step) *
/// step)`, rounded half up. A step of 1 or less makes no change.
fn round_step(value: u8, step: u8) -> u8 {
    if step <= 1 {
        return value;
    }
    let (value, step) = (u32::from(value), u32::from(step));
    // `Math.round(value / step)`: `value / step` is never closer than
    // `1 / (2 * step)` to a tie that it is not, so the integer form is exact.
    let rounded = (2 * value + step) / (2 * step) * step;
    rounded.min(255) as u8
}

/// Runs the steps 3 and 4 of `options` (posterize and clear) on pixels in
/// place. `applyPalette` uses this before the remap.
///
/// The posterize step is gifenc `prequantize`, clamped to 255: first the
/// alpha step, then `one_bit_alpha`, then the steps of r, g, and b. A step of
/// 0 acts as 1; [`validate_posterize`] rejects it.
pub(crate) fn posterize_and_clear(
    pixels: &mut [Color],
    posterize: &Posterize,
    clear_transparent: bool,
) {
    if posterize.is_identity() {
        if clear_transparent {
            for pixel in pixels.iter_mut().filter(|pixel| pixel.a == 0) {
                *pixel = Color::TRANSPARENT;
            }
        }
        return;
    }
    let rgb: [u8; 256] = std::array::from_fn(|v| round_step(v as u8, posterize.rgb));
    let alpha: [u8; 256] = std::array::from_fn(|v| {
        let a = round_step(v as u8, posterize.alpha);
        match posterize.one_bit_alpha {
            Some(threshold) if a <= threshold => 0,
            Some(_) => 255,
            None => a,
        }
    });
    for pixel in pixels {
        let a = alpha[usize::from(pixel.a)];
        *pixel = if clear_transparent && a == 0 {
            Color::TRANSPARENT
        } else {
            Color::new(
                rgb[usize::from(pixel.r)],
                rgb[usize::from(pixel.g)],
                rgb[usize::from(pixel.b)],
                a,
            )
        };
    }
}

/// The filters of the step 6.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Filters {
    pub(crate) min_alpha: u16,
    pub(crate) white_threshold: u8,
    pub(crate) black_threshold: u8,
    pub(crate) min_saturation: f64,
}

impl Filters {
    /// Returns the filters of `options`.
    pub(crate) fn of(options: &SampleOptions) -> Self {
        Self {
            min_alpha: options.min_alpha,
            white_threshold: options.white_threshold,
            black_threshold: options.black_threshold,
            min_saturation: options.min_saturation,
        }
    }

    /// Returns true when the filters keep every pixel.
    pub(crate) fn keep_all(&self) -> bool {
        self.min_alpha == 0
            && self.white_threshold == 255
            && self.black_threshold == 0
            && self.min_saturation <= 0.0
    }

    /// Returns true when the filters keep `pixel`.
    ///
    /// The tests of colorthief 3.5 `createPixelArray`: `a < minAlpha` skips
    /// the pixel; r, g, and b all `> whiteThreshold` skip it; and with a
    /// `minSaturation` above 0, `max(r, g, b) == 0` or
    /// `(max - min) / max < minSaturation` skips it. r, g, and b all
    /// `< blackThreshold` also skip it.
    pub(crate) fn keeps(&self, pixel: Color) -> bool {
        let Color { r, g, b, a } = pixel;
        if u16::from(a) < self.min_alpha {
            return false;
        }
        let white = self.white_threshold;
        if r > white && g > white && b > white {
            return false;
        }
        let black = self.black_threshold;
        if r < black && g < black && b < black {
            return false;
        }
        if self.min_saturation > 0.0 {
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            if max == 0 || f64::from(max - min) / f64::from(max) < self.min_saturation {
                return false;
            }
        }
        true
    }
}

/// Runs the steps 5 and 6 (`step` and the filters) on prepared pixels.
/// Returns `image` itself (as a clone) when `step` is 1 and the filters keep
/// every pixel, so that the algorithms that use the shape of the image see
/// it; otherwise returns one row of the kept pixels.
///
/// A `step` of 0 acts as 1; [`SampleOptions::validate`] rejects it.
pub(crate) fn select(image: &Sample, step: u32, filters: &Filters) -> Sample {
    let step = step.max(1);
    if step == 1 && filters.keep_all() {
        return image.clone();
    }
    let step = usize::try_from(step).unwrap_or(usize::MAX);
    Sample::row(
        image
            .pixels
            .iter()
            .step_by(step)
            .copied()
            .filter(|pixel| filters.keeps(*pixel))
            .collect(),
    )
}

#[cfg(test)]
mod tests;
