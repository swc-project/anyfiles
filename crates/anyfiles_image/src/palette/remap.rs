// Port of image-q 4.0.0 src/image/nearestColor.ts, src/image/array.ts,
// src/image/riemersma.ts, src/image/spaceFillingCurves/hilbertCurve.ts, and
// `Palette.getNearestColor` of src/utils/palette.ts (MIT, Copyright
// 2015-2018 Igor Bezkrovnyi).

//! Maps pixels to the colors of a palette, with or without dithering.

mod dither;
mod hilbert;
mod search;

use super::color::Color;
use super::distance::ColorDistance;
use super::sample::Sample;
use crate::error::{Float, ImageError};

use dither::{error_diffusion, kernel_entries, riemersma, riemersma_weights};
#[cfg(test)]
use hilbert::hilbert_curve;
use search::Searcher;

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

/// The largest `queue_size` of 'riemersma'. The queue and the weights take
/// 40 bytes for each entry whatever the size of the image, so a larger queue
/// could use all the memory of the process.
pub const MAX_QUEUE_SIZE: u32 = 1 << 20;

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
    /// The queue size of 'riemersma', from 2 to [`MAX_QUEUE_SIZE`].
    pub queue_size: u32,
    /// The error propagation of 'riemersma', a finite number of 0 or more.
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
/// than 2, or `propagation` is negative, NaN, or infinite. Fails with
/// [`ImageError::InvalidImage`] when the number of pixels is not
/// `width * height`.
///
/// Fails with [`ImageError::InvalidArgument`] too when `queue_size` is more
/// than [`MAX_QUEUE_SIZE`].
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
    if !(2..=MAX_QUEUE_SIZE).contains(&dither.queue_size) {
        return Err(ImageError::invalid_argument(format!(
            "queueSize must be from 2 to {MAX_QUEUE_SIZE}, not {}",
            dither.queue_size
        )));
    }
    // An infinite weight turns the zero errors of the queue into NaN.
    if !(dither.propagation >= 0.0 && dither.propagation.is_finite()) {
        return Err(ImageError::invalid_argument(format!(
            "propagation must be a finite number of 0 or more, not {}",
            Float(dither.propagation)
        )));
    }
    Ok(())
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

#[cfg(test)]
mod tests;
