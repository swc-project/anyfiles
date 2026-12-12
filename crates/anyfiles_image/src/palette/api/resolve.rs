//! Option resolution, validation, image loading, and pixel sampling.

use crate::codec::{DecodeOptions, FormatDetails, Orientation, decode};
use crate::error::{Float, ImageError};
use crate::palette::algorithm::{self, MmcqColorSpace, MmcqVariant, PaletteAlgorithm};
use crate::palette::color::Color;
use crate::palette::distance::ColorDistance;
use crate::palette::sample::{Filters, Sample, SampleOptions, prepare, select};
use crate::png::PngColorType;
use crate::raw::{PixelFormat, RawImage, RawImageRef};

use super::options::{
    DEFAULT_COLORS, Fallback, MAX_COLORS, PaletteDecode, PaletteImage, PaletteOptions, Preset,
};

/// The options after the preset and the defaults are applied.
#[derive(Clone, Debug)]
pub(super) struct Resolved {
    pub(super) colors: u32,
    pub(super) algorithm: PaletteAlgorithm,
    pub(super) alpha: bool,
    pub(super) distance: ColorDistance,
    pub(super) fixed_colors: Vec<Color>,
    pub(super) kmeans: u32,
    pub(super) fallback: Fallback,
    pub(super) sample: SampleOptions,
}

/// A loaded input: its pixels and the PNG color type of its file.
pub(super) struct Loaded<'a> {
    image: LoadedPixels<'a>,
    png_color_type: Option<PngColorType>,
}

enum LoadedPixels<'a> {
    Borrowed(RawImageRef<'a>),
    Owned(RawImage),
}

impl Loaded<'_> {
    pub(super) fn image(&self) -> RawImageRef<'_> {
        match &self.image {
            LoadedPixels::Borrowed(image) => *image,
            LoadedPixels::Owned(image) => image.as_ref(),
        }
    }

    /// Returns true when the file is a PNG file with the color type RGBA
    /// (Pillow mode RGBA).
    fn is_rgba_file(&self) -> bool {
        self.png_color_type == Some(PngColorType::Rgba)
    }
}

pub(super) fn decode_options(decode: &PaletteDecode, preset: Option<Preset>) -> DecodeOptions {
    let mut options = decode.options.clone();
    options.orientation = decode.orientation.unwrap_or(if preset.is_some() {
        Orientation::Ignore
    } else {
        Orientation::Apply
    });
    options
}

pub(super) fn load<'a>(
    image: PaletteImage<'a>,
    options: &DecodeOptions,
) -> Result<Loaded<'a>, ImageError> {
    match image {
        PaletteImage::Raw {
            image,
            png_color_type,
        } => {
            if image.pixel_format() != PixelFormat::Rgba8 {
                return Err(ImageError::invalid_image(
                    "the palette functions need an rgba8 image",
                ));
            }
            Ok(Loaded {
                image: LoadedPixels::Borrowed(image),
                png_color_type,
            })
        }
        PaletteImage::Encoded(data) => {
            let decoded = decode(data, options)?;
            let png_color_type = match &decoded.info.details {
                FormatDetails::Png(details) => Some(details.color_type),
                _ => None,
            };
            Ok(Loaded {
                image: LoadedPixels::Owned(decoded.image),
                png_color_type,
            })
        }
    }
}

pub(super) fn load_all<'a>(
    images: &[PaletteImage<'a>],
    options: &DecodeOptions,
) -> Result<Vec<Loaded<'a>>, ImageError> {
    if images.is_empty() {
        return Err(ImageError::invalid_argument(
            "images must have at least one image",
        ));
    }
    let mut loaded = Vec::with_capacity(images.len());
    for (index, &image) in images.iter().enumerate() {
        loaded.push(load(image, options).map_err(|error| error.in_image(index))?);
    }
    Ok(loaded)
}

/// The default algorithm and `alpha` of the preset 'pillow'.
fn pillow_defaults(
    algorithm: Option<PaletteAlgorithm>,
    alpha: Option<bool>,
    loaded: &[Loaded<'_>],
) -> (PaletteAlgorithm, bool) {
    let rgba = loaded.iter().all(Loaded::is_rgba_file);
    match (algorithm, alpha) {
        (Some(algorithm), Some(alpha)) => (algorithm, alpha),
        (Some(algorithm), None) => (algorithm, rgba && algorithm.supports_alpha()),
        (None, Some(true)) => (PaletteAlgorithm::Octree, true),
        (None, Some(false)) => (PaletteAlgorithm::MedianCut, false),
        (None, None) if rgba => (PaletteAlgorithm::Octree, true),
        (None, None) => (PaletteAlgorithm::MedianCut, false),
    }
}

/// The function whose options are resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Function {
    ExtractPalette,
    Quantize,
}

pub(super) fn resolve(
    options: &PaletteOptions,
    function: Function,
    loaded: &[Loaded<'_>],
    mapping_algorithm: bool,
) -> Result<Resolved, ImageError> {
    let preset = options.preset.map(Preset::values).unwrap_or_default();
    let (algorithm, alpha) = if options.preset == Some(Preset::Pillow) {
        pillow_defaults(options.algorithm, options.alpha, loaded)
    } else {
        let algorithm = options.algorithm.or(preset.algorithm).unwrap_or_default();
        let alpha = options.alpha.or(preset.alpha).unwrap_or(match function {
            Function::ExtractPalette => false,
            Function::Quantize => algorithm.supports_alpha(),
        });
        (algorithm, alpha)
    };
    let default_colors = match function {
        Function::ExtractPalette => DEFAULT_COLORS,
        Function::Quantize => 256,
    };
    let colors = options
        .colors
        .or(preset.colors)
        .unwrap_or(default_colors)
        .min(MAX_COLORS);
    let sample_settings = &options.sample;
    let default_min_alpha = if alpha || mapping_algorithm { 0 } else { 125 };
    let sample = SampleOptions {
        region: sample_settings.region,
        downscale: sample_settings
            .downscale
            .or(preset.downscale)
            .unwrap_or(1.0),
        max_dimension: sample_settings.max_dimension.unwrap_or(0),
        posterize: sample_settings.posterize.unwrap_or_default(),
        clear_transparent: sample_settings
            .clear_transparent
            .or(preset.clear_transparent)
            .unwrap_or(alpha),
        step: sample_settings.step.or(preset.step).unwrap_or(1),
        min_alpha: sample_settings
            .min_alpha
            .or(preset.min_alpha)
            .unwrap_or(default_min_alpha),
        white_threshold: sample_settings
            .white_threshold
            .or(preset.white_threshold)
            .unwrap_or(255),
        black_threshold: sample_settings.black_threshold.unwrap_or(0),
        min_saturation: sample_settings.min_saturation.unwrap_or(0.0),
    };
    let resolved = Resolved {
        colors,
        algorithm,
        alpha,
        distance: options.distance.or(preset.distance).unwrap_or_default(),
        fixed_colors: options
            .fixed_colors
            .iter()
            .map(|color| if alpha { *color } else { color.opaque() })
            .collect(),
        kmeans: options.kmeans.unwrap_or(0),
        fallback: options.fallback.or(preset.fallback).unwrap_or_default(),
        sample,
    };
    validate(&resolved)?;
    Ok(resolved)
}

/// The bytes of the tables of Wu's quantizer.
fn wu_table_bytes(bits: u8, alpha: bool) -> u64 {
    let side = (1u64 << bits) + 1;
    let cells = side * side * side * if alpha { 1u64 << bits } else { 1 };
    cells * 48
}

/// The largest size of the tables of Wu's quantizer: 4 GiB.
const WU_TABLE_LIMIT: u64 = 4 << 30;

fn validate(options: &Resolved) -> Result<(), ImageError> {
    let algorithm = &options.algorithm;
    let colors = options.colors;
    if colors < 1 {
        return Err(ImageError::invalid_argument(
            "colors must be an integer of 1 or more, not 0",
        ));
    }
    if options.alpha && !algorithm.supports_alpha() {
        return Err(ImageError::invalid_argument(format!(
            "the algorithm '{}' does not support alpha: pass alpha: false",
            algorithm.name()
        )));
    }
    let limit = match algorithm {
        PaletteAlgorithm::Mmcq { .. } if colors < 2 => {
            return Err(ImageError::invalid_argument(format!(
                "colors must be from 2 to 256 for 'mmcq', not {colors}"
            )));
        }
        PaletteAlgorithm::Mmcq { .. }
        | PaletteAlgorithm::MedianCut
        | PaletteAlgorithm::MaxCoverage
        | PaletteAlgorithm::Octree => Some(256),
        PaletteAlgorithm::NeuQuant
        | PaletteAlgorithm::NeuQuantFloat
        | PaletteAlgorithm::RgbQuant { .. } => Some(65536),
        _ => None,
    };
    if let Some(limit) = limit
        && colors > limit
    {
        return Err(ImageError::invalid_argument(format!(
            "colors must be at most {limit} for '{}', not {colors}",
            algorithm.name()
        )));
    }
    match algorithm {
        PaletteAlgorithm::Wu { bits } => {
            if !(1..=8).contains(bits) {
                return Err(ImageError::invalid_argument(format!(
                    "bits must be from 1 to 8, not {bits}"
                )));
            }
            let bytes = wu_table_bytes(*bits, options.alpha);
            if bytes > WU_TABLE_LIMIT {
                return Err(ImageError::MemoryLimit {
                    message: format!(
                        "the tables of 'wu' with {bits} bits{} need {bytes} bytes, more than {WU_TABLE_LIMIT}",
                        if options.alpha { " and alpha" } else { "" }
                    ),
                });
            }
        }
        PaletteAlgorithm::Mmcq {
            variant,
            color_space,
        } => {
            if *color_space == MmcqColorSpace::Oklch && *variant != MmcqVariant::Colorthief {
                return Err(ImageError::invalid_argument(
                    "colorSpace 'oklch' needs the variant 'colorthief'",
                ));
            }
        }
        PaletteAlgorithm::Pnn(pnn) => {
            if options.alpha {
                if pnn.bins == algorithm::PnnBins::Rgb444 {
                    return Err(ImageError::invalid_argument(
                        "bins 'rgb444' does not apply with alpha: the bins are always 'rgba4444'",
                    ));
                }
            } else if pnn.one_bit_alpha.is_some()
                || pnn.clear_alpha_threshold != 0
                || pnn.clear_alpha_color != 0
            {
                return Err(ImageError::invalid_argument(
                    "oneBitAlpha, clearAlphaThreshold, and clearAlphaColor of 'pnn' need alpha: true",
                ));
            }
        }
        PaletteAlgorithm::Extcolors { tolerance } if !(0.0..=100.0).contains(tolerance) => {
            return Err(ImageError::invalid_argument(format!(
                "tolerance must be from 0 to 100, not {}",
                Float(*tolerance)
            )));
        }
        _ => {}
    }
    if options.fixed_colors.len() > colors as usize {
        return Err(ImageError::invalid_argument(format!(
            "fixedColors has {} colors, more than colors ({colors})",
            options.fixed_colors.len()
        )));
    }
    options.sample.validate()
}

/// The samples of one image: the pixels after the steps 1 to 4, and the
/// selected samples.
pub(super) struct ImageSamples {
    pub(super) prepared: Sample,
    pub(super) selected: Sample,
}

pub(super) fn sample_images(
    loaded: &[Loaded<'_>],
    options: &SampleOptions,
) -> Result<Vec<ImageSamples>, ImageError> {
    let filters = Filters::of(options);
    let mut samples = Vec::with_capacity(loaded.len());
    for (index, image) in loaded.iter().enumerate() {
        let prepared = prepare(image.image(), options).map_err(|error| error.in_image(index))?;
        let selected = select(&prepared, options.step, &filters);
        samples.push(ImageSamples { prepared, selected });
    }
    Ok(samples)
}

/// Returns the samples with alpha 255 when the palette has no alpha.
pub(super) fn opaque_samples(samples: &mut [Sample], alpha: bool) {
    if !alpha {
        for sample in samples {
            for pixel in &mut sample.pixels {
                pixel.a = 255;
            }
        }
    }
}
