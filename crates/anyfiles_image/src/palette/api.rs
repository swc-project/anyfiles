//! The functions of the palette API: presets, `extract_palette`,
//! `extract_swatches`, `apply_palette`, and `quantize`.

use super::algorithm::exact::{
    KeyMap, rgba_key, sort_by_population as sort_palette_by_population, stable_sort_u32,
};
use super::algorithm::{self, BuildInput, MmcqColorSpace, MmcqVariant, PaletteAlgorithm, pillow};
use super::color::{Color, PaletteColor};
use super::distance::ColorDistance;
use super::indexed::IndexedImage;
use super::quality::{mse, mse_from_quality, quality_from_mse};
use super::remap::{DitherKernel, DitherOptions, RemapOptions, remap};
use super::sample::{
    Filters, Posterize, Region, Sample, SampleOptions, posterize_and_clear, prepare, select,
    validate_posterize,
};
use super::swatch::{SwatchGenerator, SwatchSource, Swatches, select_swatches};
use crate::codec::{DecodeOptions, EncodeOptions, FormatDetails, Orientation, decode};
use crate::error::{Float, ImageError};
use crate::png::{PngColorType, PngEncodeColorType};
use crate::raw::{PixelFormat, RawImage, RawImageRef};

/// A preset sets the defaults of the other options so that the result is
/// the same as the result of a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Preset {
    /// colorthief 3.
    Colorthief3,
    /// colorthief 2.
    Colorthief2,
    /// colorthief 0.2.1 on PyPI.
    ColorthiefPy,
    /// node-vibrant 4.
    NodeVibrant,
    /// image-q 4.
    ImageQ,
    /// gifenc 1.
    Gifenc,
    /// Pillow `Image.quantize`.
    Pillow,
    /// colorgram.py.
    Colorgram,
    /// extcolors.
    Extcolors,
}

impl Preset {
    /// Every preset.
    pub const ALL: &'static [Self] = &[
        Self::Colorthief3,
        Self::Colorthief2,
        Self::ColorthiefPy,
        Self::NodeVibrant,
        Self::ImageQ,
        Self::Gifenc,
        Self::Pillow,
        Self::Colorgram,
        Self::Extcolors,
    ];

    /// Returns the stable identifier, for example `"node-vibrant"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Colorthief3 => "colorthief3",
            Self::Colorthief2 => "colorthief2",
            Self::ColorthiefPy => "colorthief-py",
            Self::NodeVibrant => "node-vibrant",
            Self::ImageQ => "image-q",
            Self::Gifenc => "gifenc",
            Self::Pillow => "pillow",
            Self::Colorgram => "colorgram",
            Self::Extcolors => "extcolors",
        }
    }

    /// Returns the preset with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    /// The defaults of the dithering, the distance, and `clear_transparent`
    /// of `apply_palette` and of the remap of `quantize`.
    fn remap_defaults(self) -> (DitherKernel, ColorDistance, Option<bool>) {
        match self {
            Self::ImageQ => (
                DitherKernel::FloydSteinberg,
                ColorDistance::EuclideanBt709,
                Some(false),
            ),
            Self::Gifenc => (DitherKernel::None, ColorDistance::Euclidean, Some(false)),
            Self::Pillow => (
                DitherKernel::FloydSteinberg,
                ColorDistance::Euclidean,
                Some(false),
            ),
            _ => (DitherKernel::None, ColorDistance::Euclidean, None),
        }
    }
}

/// The order of the palette of [`extract_palette`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PaletteSort {
    /// By population, largest first. Equal populations keep the order of the
    /// algorithm.
    #[default]
    Population,
    /// The order of the algorithm.
    None,
}

impl PaletteSort {
    /// Returns the stable identifier, `"population"` or `"none"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Population => "population",
            Self::None => "none",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Population, Self::None]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// The order of the palette of [`quantize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum QuantizeSort {
    /// The order of the algorithm.
    None,
    /// By population, largest first.
    Population,
    /// The colors with alpha below 255 first, then each group by population,
    /// as libimagequant.
    TransparentFirst,
}

impl QuantizeSort {
    /// Returns the stable identifier, for example `"transparent-first"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Population => "population",
            Self::TransparentFirst => "transparent-first",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::None, Self::Population, Self::TransparentFirst]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// What [`extract_palette`] does when no pixel passes the filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Fallback {
    /// Return no color.
    #[default]
    None,
    /// What colorthief 2.7 and 3 do: try again without the white filter,
    /// then also without the alpha filter; then return the rounded average
    /// of r, g, and b of every `step`-th pixel.
    Colorthief,
}

impl Fallback {
    /// Returns the stable identifier, `"none"` or `"colorthief"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Colorthief => "colorthief",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::None, Self::Colorthief]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// How [`quantize`] maps the pixels to the palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mapping {
    /// The nearest color.
    #[default]
    Nearest,
    /// The mapping of Pillow's median cut, maximum coverage, and octree;
    /// the nearest color for the other algorithms.
    Algorithm,
}

impl Mapping {
    /// Returns the stable identifier, `"nearest"` or `"algorithm"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Algorithm => "algorithm",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Nearest, Self::Algorithm]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// An input image of the palette functions.
#[derive(Clone, Copy, Debug)]
pub enum PaletteImage<'a> {
    /// A raw image, with the PNG color type of its file when it came from a
    /// decoder (`DecodedImage`). The preset 'pillow' uses alpha only for the
    /// color type 'rgba'.
    Raw {
        /// The pixels.
        image: RawImageRef<'a>,
        /// The PNG color type of the file of the image.
        png_color_type: Option<PngColorType>,
    },
    /// An encoded file in a format that [`decode`] supports.
    Encoded(&'a [u8]),
}

/// The sample options of the caller. `None` selects the default of the
/// preset, or of the function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleSettings {
    /// The region.
    pub region: Option<Region>,
    /// The downscale factor.
    pub downscale: Option<f64>,
    /// The maximum dimension.
    pub max_dimension: Option<u32>,
    /// The posterize step.
    pub posterize: Option<Posterize>,
    /// Clear the r, g, and b of pixels with alpha 0.
    pub clear_transparent: Option<bool>,
    /// The sample step.
    pub step: Option<u32>,
    /// The minimum alpha, from 0 to 256.
    pub min_alpha: Option<u16>,
    /// The white threshold.
    pub white_threshold: Option<u8>,
    /// The black threshold.
    pub black_threshold: Option<u8>,
    /// The minimum HSV saturation.
    pub min_saturation: Option<f64>,
}

/// The decode options of an input that is an encoded file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteDecode {
    /// The decode options. Their `orientation` is replaced by
    /// [`orientation`](Self::orientation).
    pub options: DecodeOptions,
    /// The orientation. `None` selects `Ignore` with a preset and `Apply`
    /// otherwise.
    pub orientation: Option<Orientation>,
}

/// The options of [`extract_palette`]. `None` selects the default of the
/// preset, or of the function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaletteOptions {
    /// Sets the defaults of the other options.
    pub preset: Option<Preset>,
    /// The number of colors, from 1.
    pub colors: Option<u32>,
    /// The algorithm.
    pub algorithm: Option<PaletteAlgorithm>,
    /// Quantize the alpha channel too.
    pub alpha: Option<bool>,
    /// The distance formula of the image-q algorithms.
    pub distance: Option<ColorDistance>,
    /// Colors that the palette must contain, first.
    pub fixed_colors: Vec<Color>,
    /// The k-means refinement of Pillow.
    pub kmeans: Option<u32>,
    /// The order of the palette.
    pub sort: Option<PaletteSort>,
    /// What to do when no pixel passes the filters.
    pub fallback: Option<Fallback>,
    /// The sample options.
    pub sample: SampleSettings,
    /// The decode options.
    pub decode: PaletteDecode,
}

/// The default of `colors` of `extract_palette`.
const DEFAULT_COLORS: u32 = 10;

/// The largest value of `colors`.
pub const MAX_COLORS: u32 = i32::MAX as u32;

/// The options after the preset and the defaults are applied.
#[derive(Clone, Debug)]
struct Resolved {
    colors: u32,
    algorithm: PaletteAlgorithm,
    alpha: bool,
    distance: ColorDistance,
    fixed_colors: Vec<Color>,
    kmeans: u32,
    fallback: Fallback,
    sample: SampleOptions,
}

/// The values that a preset sets.
#[derive(Clone, Copy, Debug, Default)]
struct PresetValues {
    algorithm: Option<PaletteAlgorithm>,
    colors: Option<u32>,
    alpha: Option<bool>,
    sort: Option<PaletteSort>,
    fallback: Option<Fallback>,
    distance: Option<ColorDistance>,
    step: Option<u32>,
    downscale: Option<f64>,
    min_alpha: Option<u16>,
    white_threshold: Option<u8>,
    clear_transparent: Option<bool>,
}

const fn mmcq(variant: MmcqVariant, color_space: MmcqColorSpace) -> PaletteAlgorithm {
    PaletteAlgorithm::Mmcq {
        variant,
        color_space,
    }
}

impl Preset {
    fn values(self) -> PresetValues {
        let colorthief = PresetValues {
            colors: Some(10),
            alpha: Some(false),
            sort: Some(PaletteSort::None),
            step: Some(10),
            min_alpha: Some(125),
            white_threshold: Some(250),
            ..PresetValues::default()
        };
        match self {
            Self::Colorthief3 => PresetValues {
                algorithm: Some(mmcq(MmcqVariant::Colorthief, MmcqColorSpace::Oklch)),
                fallback: Some(Fallback::Colorthief),
                ..colorthief
            },
            Self::Colorthief2 => PresetValues {
                algorithm: Some(mmcq(MmcqVariant::Colorthief, MmcqColorSpace::Rgb)),
                fallback: Some(Fallback::Colorthief),
                ..colorthief
            },
            Self::ColorthiefPy => PresetValues {
                algorithm: Some(mmcq(MmcqVariant::ColorthiefPy, MmcqColorSpace::Rgb)),
                ..colorthief
            },
            Self::NodeVibrant => PresetValues {
                algorithm: Some(mmcq(MmcqVariant::NodeVibrant, MmcqColorSpace::Rgb)),
                colors: Some(64),
                alpha: Some(false),
                sort: Some(PaletteSort::None),
                downscale: Some(5.0),
                min_alpha: Some(125),
                white_threshold: Some(250),
                ..PresetValues::default()
            },
            Self::ImageQ => PresetValues {
                algorithm: Some(PaletteAlgorithm::Wu { bits: 5 }),
                colors: Some(256),
                alpha: Some(true),
                sort: Some(PaletteSort::None),
                distance: Some(ColorDistance::EuclideanBt709),
                min_alpha: Some(0),
                clear_transparent: Some(false),
                ..PresetValues::default()
            },
            Self::Gifenc => PresetValues {
                algorithm: Some(PaletteAlgorithm::Pnn(algorithm::PnnOptions::default())),
                colors: Some(256),
                alpha: Some(false),
                sort: Some(PaletteSort::None),
                distance: Some(ColorDistance::Euclidean),
                min_alpha: Some(0),
                clear_transparent: Some(false),
                ..PresetValues::default()
            },
            // The algorithm and `alpha` of 'pillow' depend on the input.
            Self::Pillow => PresetValues {
                colors: Some(256),
                sort: Some(PaletteSort::None),
                min_alpha: Some(0),
                clear_transparent: Some(false),
                ..PresetValues::default()
            },
            Self::Colorgram => PresetValues {
                algorithm: Some(PaletteAlgorithm::Colorgram),
                colors: Some(12),
                alpha: Some(false),
                sort: Some(PaletteSort::Population),
                min_alpha: Some(0),
                ..PresetValues::default()
            },
            Self::Extcolors => PresetValues {
                algorithm: Some(PaletteAlgorithm::Extcolors { tolerance: 32.0 }),
                colors: Some(MAX_COLORS),
                alpha: Some(false),
                sort: Some(PaletteSort::Population),
                min_alpha: Some(1),
                ..PresetValues::default()
            },
        }
    }
}

/// A loaded input: its pixels and the PNG color type of its file.
struct Loaded<'a> {
    image: LoadedPixels<'a>,
    png_color_type: Option<PngColorType>,
}

enum LoadedPixels<'a> {
    Borrowed(RawImageRef<'a>),
    Owned(RawImage),
}

impl Loaded<'_> {
    fn image(&self) -> RawImageRef<'_> {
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

fn decode_options(decode: &PaletteDecode, preset: Option<Preset>) -> DecodeOptions {
    let mut options = decode.options.clone();
    options.orientation = decode.orientation.unwrap_or(if preset.is_some() {
        Orientation::Ignore
    } else {
        Orientation::Apply
    });
    options
}

fn load<'a>(image: PaletteImage<'a>, options: &DecodeOptions) -> Result<Loaded<'a>, ImageError> {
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

fn load_all<'a>(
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
enum Function {
    ExtractPalette,
    Quantize,
}

fn resolve(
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
struct ImageSamples {
    prepared: Sample,
    selected: Sample,
}

fn sample_images(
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
fn opaque_samples(samples: &mut [Sample], alpha: bool) {
    if !alpha {
        for sample in samples {
            for pixel in &mut sample.pixels {
                pixel.a = 255;
            }
        }
    }
}

/// Builds the palette of `samples` with the fixed colors and k-means.
fn build_palette(
    options: &Resolved,
    samples: Vec<Sample>,
) -> Result<Vec<PaletteColor>, ImageError> {
    let mut samples = samples;
    opaque_samples(&mut samples, options.alpha);
    // The fixed colors count the samples that are equal to them, and these
    // samples are removed.
    let fixed = &options.fixed_colors;
    let mut fixed_population = vec![0u64; fixed.len()];
    if !fixed.is_empty() {
        for sample in &mut samples {
            let before = sample.pixels.len();
            sample
                .pixels
                .retain(|pixel| match fixed.iter().position(|f| f == pixel) {
                    Some(index) => {
                        fixed_population[index] += 1;
                        false
                    }
                    None => true,
                });
            if sample.pixels.len() != before {
                *sample = Sample::row(std::mem::take(&mut sample.pixels));
            }
        }
    }
    let total: usize = samples.iter().map(|sample| sample.pixels.len()).sum();
    let wanted = options.colors - u32::try_from(fixed.len()).unwrap_or(u32::MAX);
    let mut built = if total == 0 || wanted == 0 {
        Vec::new()
    } else {
        let input = BuildInput {
            images: &samples,
            colors: wanted,
            alpha: options.alpha,
            distance: options.distance,
        };
        match options.algorithm {
            PaletteAlgorithm::MedianCut if options.kmeans > 0 && fixed.is_empty() => {
                pillow::build_with_kmeans(&input, pillow::Method::MedianCut, options.kmeans)?
            }
            PaletteAlgorithm::MaxCoverage if options.kmeans > 0 && fixed.is_empty() => {
                pillow::build_with_kmeans(&input, pillow::Method::MaxCoverage, options.kmeans)?
            }
            _ => algorithm::build(&options.algorithm, &input)?,
        }
    };
    let mut palette: Vec<PaletteColor> = fixed
        .iter()
        .zip(&fixed_population)
        .map(|(color, population)| PaletteColor::new(*color, *population))
        .collect();
    palette.append(&mut built);
    let generic_kmeans = options.kmeans > 0
        && !matches!(options.algorithm, PaletteAlgorithm::Octree)
        && !(fixed.is_empty()
            && matches!(
                options.algorithm,
                PaletteAlgorithm::MedianCut | PaletteAlgorithm::MaxCoverage
            ));
    if generic_kmeans && !palette.is_empty() {
        let mut colors: Vec<Color> = palette.iter().map(|color| color.color).collect();
        let pixels: Vec<Color> = options
            .fixed_colors
            .iter()
            .zip(&fixed_population)
            .flat_map(|(color, population)| {
                std::iter::repeat_n(*color, usize::try_from(*population).unwrap_or(0))
            })
            .chain(
                samples
                    .iter()
                    .flat_map(|sample| sample.pixels.iter().copied()),
            )
            .collect();
        let populations = pillow::kmeans(&pixels, &mut colors, fixed.len(), options.kmeans);
        palette = colors
            .into_iter()
            .zip(populations)
            .map(|(color, population)| PaletteColor::new(color, population))
            .collect();
    }
    Ok(palette)
}

/// Sorts the colors after the first `fixed` colors by population, largest
/// first, with a stable sort.
fn sort_by_population(palette: &mut [PaletteColor], fixed: usize) {
    if let Some(rest) = palette.get_mut(fixed..) {
        sort_palette_by_population(rest);
    }
}

/// The colorthief fallback: the samples without the white filter, then also
/// without the alpha filter, or the average color.
fn colorthief_fallback(
    options: &Resolved,
    samples: &[ImageSamples],
) -> Result<Option<Vec<PaletteColor>>, ImageError> {
    let base = Filters::of(&options.sample);
    for filters in [
        Filters {
            white_threshold: 255,
            ..base
        },
        Filters {
            white_threshold: 255,
            min_alpha: 0,
            ..base
        },
    ] {
        let selected: Vec<Sample> = samples
            .iter()
            .map(|sample| select(&sample.prepared, options.sample.step, &filters))
            .collect();
        if selected.iter().any(|sample| !sample.pixels.is_empty()) {
            return build_palette(options, selected).map(Some);
        }
    }
    // The rounded average of r, g, and b of every `step`-th pixel.
    let (mut r, mut g, mut b, mut count) = (0f64, 0f64, 0f64, 0u64);
    for sample in samples {
        for pixel in sample
            .prepared
            .pixels
            .iter()
            .step_by(options.sample.step as usize)
        {
            r += f64::from(pixel.r);
            g += f64::from(pixel.g);
            b += f64::from(pixel.b);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(None);
    }
    let count = count as f64;
    let average = |sum: f64| js_round(sum / count).clamp(0.0, 255.0) as u8;
    let mean = Color::rgb(average(r), average(g), average(b));
    let mut palette = build_palette(options, Vec::new())?;
    if let Some(entry) = palette.iter_mut().find(|entry| entry.color == mean) {
        entry.population = 1;
    } else if palette.len() < options.colors as usize {
        palette.push(PaletteColor::new(mean, 1));
    }
    Ok(Some(palette))
}

/// JavaScript `Math.round`: halves round up.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// Builds a palette from one image or from several images. Returns an empty
/// palette when no pixel passes the filters (with the fallback 'none').
pub fn extract_palette(
    images: &[PaletteImage<'_>],
    options: &PaletteOptions,
) -> Result<Vec<PaletteColor>, ImageError> {
    let loaded = load_all(images, &decode_options(&options.decode, options.preset))?;
    let resolved = resolve(options, Function::ExtractPalette, &loaded, false)?;
    let samples = sample_images(&loaded, &resolved.sample)?;
    let selected: Vec<Sample> = samples
        .iter()
        .map(|sample| sample.selected.clone())
        .collect();
    let empty = selected.iter().all(|sample| sample.pixels.is_empty());
    let mut palette = if empty && resolved.fallback == Fallback::Colorthief {
        colorthief_fallback(&resolved, &samples)?.unwrap_or_default()
    } else if empty {
        Vec::new()
    } else {
        build_palette(&resolved, selected)?
    };
    let preset_sort = options.preset.and_then(|preset| preset.values().sort);
    if options.sort.or(preset_sort).unwrap_or_default() == PaletteSort::Population {
        sort_by_population(&mut palette, resolved.fixed_colors.len());
    }
    Ok(palette)
}

/// The options of [`extract_swatches`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwatchOptions {
    /// The palette options. Without a preset, the preset of the generator
    /// applies: 'node-vibrant', or 'colorthief3' with 16 colors.
    pub palette: PaletteOptions,
    /// The generator.
    pub generator: SwatchGenerator,
}

/// Builds a palette and selects the swatches.
pub fn extract_swatches(
    images: &[PaletteImage<'_>],
    options: &SwatchOptions,
) -> Result<Swatches, ImageError> {
    let mut palette_options = options.palette.clone();
    if palette_options.preset.is_none() {
        match options.generator {
            SwatchGenerator::NodeVibrant(_) => palette_options.preset = Some(Preset::NodeVibrant),
            SwatchGenerator::Colorthief3 => {
                palette_options.preset = Some(Preset::Colorthief3);
                palette_options.colors = palette_options.colors.or(Some(16));
            }
        }
    }
    let palette = extract_palette(images, &palette_options)?;
    let sources: Vec<SwatchSource> = palette
        .iter()
        .map(|color| SwatchSource {
            r: f64::from(color.color.r),
            g: f64::from(color.color.g),
            b: f64::from(color.color.b),
            population: color.population as f64,
        })
        .collect();
    select_swatches(&sources, &options.generator)
}

/// The output of [`apply_palette`] and [`quantize`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub enum PaletteOutput {
    /// An indexed image.
    #[default]
    Indexed,
    /// A raw RGBA image.
    Raw,
    /// An encoded file. A PNG file is indexed in palette order unless its
    /// color type is set.
    Encoded(EncodeOptions),
}

impl PaletteOutput {
    /// Returns true when the output needs a palette of 256 or fewer colors.
    fn needs_indexed(&self) -> bool {
        match self {
            Self::Indexed => true,
            Self::Raw => false,
            Self::Encoded(EncodeOptions::Png(png)) => {
                matches!(png.color_type, None | Some(PngEncodeColorType::Indexed))
            }
            Self::Encoded(_) => false,
        }
    }
}

/// The result of [`apply_palette`] and [`quantize`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum PaletteResult {
    /// An indexed image.
    Indexed(IndexedImage),
    /// A raw RGBA image.
    Raw(RawImage),
    /// An encoded file.
    Encoded(Vec<u8>),
}

/// The options of [`apply_palette`]. `None` selects the default of the
/// preset, or of the function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApplyPaletteOptions {
    /// Sets the defaults of `dither`, `distance`, `clear_transparent`, and
    /// the orientation.
    pub preset: Option<Preset>,
    /// The dithering.
    pub dither: Option<DitherOptions>,
    /// The distance formula.
    pub distance: Option<ColorDistance>,
    /// Map the pixels with alpha 0 to the color nearest `(0, 0, 0, 0)`.
    pub clear_transparent: Option<bool>,
    /// The posterize step before the remap.
    pub posterize: Option<Posterize>,
    /// The decode options.
    pub decode: PaletteDecode,
    /// The output.
    pub output: PaletteOutput,
}

fn check_palette(palette: &[Color], output: &PaletteOutput) -> Result<(), ImageError> {
    if palette.is_empty() {
        return Err(ImageError::invalid_argument(
            "palette must have at least one color",
        ));
    }
    if output.needs_indexed() && palette.len() > 256 {
        return Err(ImageError::invalid_argument(format!(
            "palette has {} colors; an indexed output takes at most 256",
            palette.len()
        )));
    }
    Ok(())
}

/// Makes the output of a remapped image. `indices` has one palette index for
/// each pixel.
fn write_output(
    width: u32,
    height: u32,
    palette: &[Color],
    indices: &[u32],
    quality: Option<f64>,
    output: &PaletteOutput,
) -> Result<PaletteResult, ImageError> {
    let mut populations = vec![0u64; palette.len()];
    for index in indices {
        if let Some(population) = populations.get_mut(*index as usize) {
            *population += 1;
        }
    }
    if output.needs_indexed() {
        let colors = palette
            .iter()
            .zip(populations)
            .map(|(color, population)| PaletteColor::new(*color, population))
            .collect();
        let data = indices.iter().map(|index| *index as u8).collect();
        let image = IndexedImage::from_parts(width, height, colors, data, quality);
        return match output {
            PaletteOutput::Encoded(options) => {
                crate::codec::encode_indexed(&image, options).map(PaletteResult::Encoded)
            }
            _ => Ok(PaletteResult::Indexed(image)),
        };
    }
    let mut data = Vec::new();
    data.try_reserve_exact(indices.len() * 4).map_err(|_| {
        ImageError::invalid_image(format!("cannot allocate a {width}x{height} image"))
    })?;
    for index in indices {
        let color = palette.get(*index as usize).copied().unwrap_or_default();
        data.extend_from_slice(&color.to_rgba());
    }
    let image = RawImage::new(width, height, PixelFormat::Rgba8, data)?;
    match output {
        PaletteOutput::Encoded(options) => {
            crate::codec::encode(image.as_ref(), options).map(PaletteResult::Encoded)
        }
        _ => Ok(PaletteResult::Raw(image)),
    }
}

/// Maps each pixel of an image to a color of `palette`, and keeps the order
/// of `palette`.
pub fn apply_palette(
    image: PaletteImage<'_>,
    palette: &[Color],
    options: &ApplyPaletteOptions,
) -> Result<PaletteResult, ImageError> {
    check_palette(palette, &options.output)?;
    let posterize = options.posterize.unwrap_or_default();
    validate_posterize(&posterize)?;
    let (kernel, distance, clear) = options.preset.map_or(
        (DitherKernel::None, ColorDistance::Euclidean, None),
        Preset::remap_defaults,
    );
    let dither = options.dither.unwrap_or(DitherOptions::kernel(kernel));
    let distance = options.distance.unwrap_or(distance);
    let clear_transparent = options
        .clear_transparent
        .or(clear)
        .unwrap_or_else(|| palette.iter().any(|color| color.a < 255));
    let loaded = load(image, &decode_options(&options.decode, options.preset))?;
    let mut pixels = Sample::from_image(loaded.image());
    posterize_and_clear(&mut pixels.pixels, &posterize, clear_transparent);
    let remap_options = RemapOptions {
        dither,
        distance,
        clear_transparent,
    };
    let indices = remap(&pixels, palette, &remap_options)?;
    write_output(
        pixels.width,
        pixels.height,
        palette,
        &indices,
        None,
        &options.output,
    )
}

/// The quality limits of [`quantize`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualityOptions {
    /// Fail when the quality of the result is less than this value, from 0
    /// to 100.
    pub min: f64,
    /// Use the fewest colors whose quality reaches this value, from 0 to
    /// 100.
    pub target: f64,
}

impl Default for QualityOptions {
    fn default() -> Self {
        Self {
            min: 0.0,
            target: 100.0,
        }
    }
}

/// The options of [`quantize`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuantizeOptions {
    /// The palette options. `sort` and `fallback` are not used.
    pub palette: PaletteOptions,
    /// The order of the palette.
    pub sort: Option<QuantizeSort>,
    /// The dithering of the remap.
    pub dither: Option<DitherOptions>,
    /// The mapping.
    pub mapping: Option<Mapping>,
    /// The quality limits. `None` reports no quality.
    pub quality: Option<QualityOptions>,
    /// The output.
    pub output: PaletteOutput,
}

/// Returns the options that conflict with the mapping 'algorithm'.
fn mapping_conflict(options: &QuantizeOptions, dither: &DitherOptions) -> Option<&'static str> {
    let sample = &options.palette.sample;
    if dither.kernel != DitherKernel::None {
        Some("dither")
    } else if matches!(sample.region, Some(Region::Pixels(_))) {
        Some("region")
    } else if matches!(sample.region, Some(Region::Fraction(_))) {
        Some("regionFraction")
    } else if sample.downscale.is_some_and(|value| value > 1.0) {
        Some("downscale")
    } else if sample.max_dimension.is_some_and(|value| value > 0) {
        Some("maxDimension")
    } else if sample.step.is_some_and(|value| value > 1) {
        Some("step")
    } else if sample.min_alpha.is_some_and(|value| value > 0) {
        Some("minAlpha")
    } else if sample.white_threshold.is_some_and(|value| value < 255) {
        Some("whiteThreshold")
    } else if sample.black_threshold.is_some_and(|value| value > 0) {
        Some("blackThreshold")
    } else if sample.min_saturation.is_some_and(|value| value > 0.0) {
        Some("minSaturation")
    } else if !options.palette.fixed_colors.is_empty() {
        Some("fixedColors")
    } else {
        None
    }
}

fn check_quality(quality: &QualityOptions) -> Result<(), ImageError> {
    for (name, value) in [("min", quality.min), ("target", quality.target)] {
        if !(0.0..=100.0).contains(&value) {
            return Err(ImageError::invalid_argument(format!(
                "quality.{name} must be from 0 to 100, not {}",
                Float(value)
            )));
        }
    }
    if quality.min > quality.target {
        return Err(ImageError::invalid_argument(format!(
            "quality.min ({}) must not be greater than quality.target ({})",
            Float(quality.min),
            Float(quality.target)
        )));
    }
    Ok(())
}

/// The distinct colors of `pixels` that are not equal to a fixed color, in
/// the order of first appearance. Returns `None` when there are more than
/// `limit`.
fn distinct_colors(pixels: &[Color], fixed: &[Color], limit: usize) -> Option<Vec<Color>> {
    let mut seen: KeyMap<u32, u32> = KeyMap::default();
    let mut colors = Vec::new();
    for pixel in pixels {
        if fixed.contains(pixel) || seen.insert(rgba_key(*pixel), 0).is_some() {
            continue;
        }
        colors.push(*pixel);
        if colors.len() > limit {
            return None;
        }
    }
    Some(colors)
}

/// The nearest-color indices of `pixels` without dithering.
fn nearest_indices(
    pixels: &Sample,
    palette: &[Color],
    distance: ColorDistance,
    clear_transparent: bool,
) -> Result<Vec<u32>, ImageError> {
    remap(
        pixels,
        palette,
        &RemapOptions {
            dither: DitherOptions::default(),
            distance,
            clear_transparent,
        },
    )
}

/// Selects a Pillow palette by the error of the indices Pillow returns.
fn search_pillow_palette(
    pixels: &Sample,
    options: &Resolved,
    method: pillow::Method,
    target_mse: f64,
) -> Result<(Vec<PaletteColor>, Vec<u32>), ImageError> {
    let mut image = pixels.clone();
    opaque_samples(std::slice::from_mut(&mut image), options.alpha);
    let quantize = |colors| {
        let (palette, indices) =
            pillow::quantize(&image, method, colors, options.alpha, options.kmeans)?;
        Ok::<_, ImageError>((
            palette,
            indices.into_iter().map(u32::from).collect::<Vec<_>>(),
        ))
    };
    let mut best = quantize(options.colors)?;
    if target_mse <= 0.0 || best.0.len() <= 1 {
        return Ok(best);
    }
    let goal = target_mse * 2.0 / 3.0;
    // Median cut can return fewer colors than requested. Maximum coverage
    // and octree return the requested count for a nonempty image.
    for count in 1..options.colors {
        let candidate = quantize(count)?;
        if candidate.0.len() < best.0.len()
            && mse(&pixels.pixels, &colors_of(&candidate.0), &candidate.1) <= goal
        {
            best = candidate;
            if method != pillow::Method::MedianCut || best.0.len() == 1 {
                break;
            }
        }
    }
    Ok(best)
}

/// Reduces the colors of an image: builds a palette and maps the pixels to
/// it, with one decode.
pub fn quantize(
    image: PaletteImage<'_>,
    options: &QuantizeOptions,
) -> Result<PaletteResult, ImageError> {
    let palette_options = &options.palette;
    let preset = palette_options.preset;
    if let Some(quality) = &options.quality {
        check_quality(quality)?;
    }
    let loaded = vec![load(
        image,
        &decode_options(&palette_options.decode, preset),
    )?];
    let (kernel, _, _) = preset.map_or(
        (DitherKernel::None, ColorDistance::Euclidean, None),
        Preset::remap_defaults,
    );
    let dither = options
        .dither
        .unwrap_or(DitherOptions::kernel(match preset {
            // The preset 'pillow' dithers only in `apply_palette`.
            Some(Preset::Pillow) => DitherKernel::None,
            _ => kernel,
        }));
    // The mapping.
    let preset_mapping = (preset == Some(Preset::Pillow)).then_some(Mapping::Algorithm);
    let mut mapping = options.mapping.or(preset_mapping).unwrap_or_default();
    if mapping == Mapping::Algorithm
        && let Some(conflict) = mapping_conflict(options, &dither)
    {
        if options.mapping == Some(Mapping::Algorithm) {
            return Err(ImageError::invalid_argument(format!(
                "mapping 'algorithm' cannot be used with {conflict}"
            )));
        }
        mapping = Mapping::Nearest;
    }
    let resolved = resolve(
        palette_options,
        Function::Quantize,
        &loaded,
        mapping == Mapping::Algorithm,
    )?;
    let colors_limit_indexed = options.output.needs_indexed();
    if colors_limit_indexed && resolved.colors > 256 {
        return Err(ImageError::invalid_argument(format!(
            "colors must be at most 256 for an indexed output, not {}",
            resolved.colors
        )));
    }
    let samples = sample_images(&loaded, &resolved.sample)?;
    // Every pixel of the image is mapped, after posterize and clear.
    let mut pixels = Sample::from_image(loaded[0].image());
    posterize_and_clear(
        &mut pixels.pixels,
        &resolved.sample.posterize,
        resolved.sample.clear_transparent,
    );
    let pillow_method = match resolved.algorithm {
        PaletteAlgorithm::MedianCut => Some(pillow::Method::MedianCut),
        PaletteAlgorithm::MaxCoverage => Some(pillow::Method::MaxCoverage),
        PaletteAlgorithm::Octree => Some(pillow::Method::Octree),
        _ => None,
    };
    let clear = resolved.sample.clear_transparent;
    let distance = resolved.distance;
    let quality_options = options.quality.unwrap_or_default();
    let target_mse = mse_from_quality(quality_options.target);
    // The palette, and the indices when the algorithm maps the pixels.
    let (mut palette, mut indices): (Vec<PaletteColor>, Option<Vec<u32>>) =
        if let (Mapping::Algorithm, Some(method)) = (mapping, pillow_method) {
            let (palette, indices) = search_pillow_palette(&pixels, &resolved, method, target_mse)?;
            (palette, Some(indices))
        } else {
            let pass_through = if preset.is_none() && quality_options.target >= 100.0 {
                let mut keyed = pixels.pixels.clone();
                if !resolved.alpha {
                    for pixel in &mut keyed {
                        pixel.a = 255;
                    }
                }
                let limit = resolved.colors as usize - resolved.fixed_colors.len();
                distinct_colors(&keyed, &resolved.fixed_colors, limit)
            } else {
                None
            };
            let palette = match pass_through {
                Some(colors) => resolved
                    .fixed_colors
                    .iter()
                    .chain(&colors)
                    .map(|color| PaletteColor::new(*color, 0))
                    .collect(),
                None => {
                    let selected: Vec<Sample> = samples
                        .iter()
                        .map(|sample| sample.selected.clone())
                        .collect();
                    let empty = selected.iter().all(|sample| sample.pixels.is_empty());
                    if empty {
                        build_palette(&resolved, Vec::new())?
                    } else {
                        search_palette(&resolved, &selected, &pixels, target_mse)?
                    }
                }
            };
            (palette, None)
        };
    if palette.is_empty() {
        palette.push(PaletteColor::new(
            if resolved.alpha {
                Color::TRANSPARENT
            } else {
                Color::rgb(0, 0, 0)
            },
            0,
        ));
    }
    // The order of the palette.
    let sort = options.sort.unwrap_or(if preset.is_some() {
        QuantizeSort::None
    } else {
        QuantizeSort::TransparentFirst
    });
    let fixed = if indices.is_some() {
        0
    } else {
        resolved.fixed_colors.len()
    };
    if sort != QuantizeSort::None {
        // Count the populations of the result first when the algorithm did
        // not map the pixels.
        let counts = match &indices {
            Some(indices) => count_indices(indices, palette.len()),
            None => count_indices(
                &nearest_indices(&pixels, &colors_of(&palette), distance, clear)?,
                palette.len(),
            ),
        };
        let mut order: Vec<u32> = (0..palette.len()).map(|i| i as u32).collect();
        if let Some(rest) = order.get_mut(fixed..) {
            stable_sort_u32(rest, &mut |a, b| {
                let key = |i: u32| {
                    let i = i as usize;
                    let transparent = sort == QuantizeSort::TransparentFirst
                        && palette.get(i).is_some_and(|color| color.color.a < 255);
                    (
                        !transparent,
                        std::cmp::Reverse(counts.get(i).copied().unwrap_or(0)),
                    )
                };
                key(a).cmp(&key(b))
            });
        }
        let mut new_index = vec![0u32; palette.len()];
        for (new, &old) in order.iter().enumerate() {
            new_index[old as usize] = new as u32;
        }
        palette = order.iter().map(|&old| palette[old as usize]).collect();
        if let Some(indices) = &mut indices {
            for index in indices.iter_mut() {
                *index = new_index.get(*index as usize).copied().unwrap_or(0);
            }
        }
    }
    let colors = colors_of(&palette);
    // The quality of the nearest colors without dithering.
    let quality = match options.quality {
        Some(quality_options) => {
            let nearest = nearest_indices(&pixels, &colors, distance, clear)?;
            let quality = quality_from_mse(mse(&pixels.pixels, &colors, &nearest));
            if quality < quality_options.min {
                return Err(ImageError::Quality {
                    quality,
                    min: quality_options.min,
                });
            }
            Some(quality)
        }
        None => None,
    };
    let indices = match indices {
        Some(indices) => indices,
        None => remap(
            &pixels,
            &colors,
            &RemapOptions {
                dither,
                distance,
                clear_transparent: clear,
            },
        )?,
    };
    write_output(
        pixels.width,
        pixels.height,
        &colors,
        &indices,
        quality,
        &options.output,
    )
}

fn colors_of(palette: &[PaletteColor]) -> Vec<Color> {
    palette.iter().map(|color| color.color).collect()
}

fn count_indices(indices: &[u32], len: usize) -> Vec<u64> {
    let mut counts = vec![0u64; len];
    for index in indices {
        if let Some(count) = counts.get_mut(*index as usize) {
            *count += 1;
        }
    }
    counts
}

/// Builds the palette of `quantize`: with `colors` colors, or the fewest
/// colors whose MSE is at most 2/3 of the MSE of the target.
fn search_palette(
    options: &Resolved,
    selected: &[Sample],
    pixels: &Sample,
    target_mse: f64,
) -> Result<Vec<PaletteColor>, ImageError> {
    let full = build_palette(options, selected.to_vec())?;
    if target_mse <= 0.0 {
        return Ok(full);
    }
    let goal = target_mse * 2.0 / 3.0;
    let error_of = |palette: &[PaletteColor]| -> Result<f64, ImageError> {
        let colors = colors_of(palette);
        if colors.is_empty() {
            return Ok(f64::INFINITY);
        }
        let indices = nearest_indices(
            pixels,
            &colors,
            options.distance,
            options.sample.clear_transparent,
        )?;
        Ok(mse(&pixels.pixels, &colors, &indices))
    };
    if error_of(&full)? > goal {
        return Ok(full);
    }
    let fixed = u32::try_from(options.fixed_colors.len()).unwrap_or(u32::MAX);
    let mut low = 2u32.max(fixed + 1).min(options.colors);
    let mut high = options.colors;
    let mut best = full;
    while low < high {
        let middle = low + (high - low) / 2;
        let candidate = build_palette(
            &Resolved {
                colors: middle,
                ..options.clone()
            },
            selected.to_vec(),
        )?;
        if error_of(&candidate)? <= goal {
            best = candidate;
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::swatch::SwatchRole;
    use crate::palette::test_support::{Kind, test_image};
    use crate::png::PngEncodeOptions;

    fn raw(sample: &Sample) -> RawImage {
        let data = sample.pixels.iter().flat_map(|c| c.to_rgba()).collect();
        RawImage::new(sample.width, sample.height, PixelFormat::Rgba8, data).unwrap()
    }

    fn png(sample: &Sample) -> Vec<u8> {
        let options = EncodeOptions::Png(PngEncodeOptions::default());
        crate::codec::encode(raw(sample).as_ref(), &options).unwrap()
    }

    fn input(image: &RawImage) -> PaletteImage<'_> {
        PaletteImage::Raw {
            image: image.as_ref(),
            png_color_type: None,
        }
    }

    fn fnv(bytes: &[u8]) -> u32 {
        bytes.iter().fold(0x811c_9dc5u32, |hash, byte| {
            (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
        })
    }

    fn colors(palette: &[PaletteColor]) -> Vec<[u8; 4]> {
        palette.iter().map(|color| color.color.to_rgba()).collect()
    }

    fn preset(preset: Preset) -> PaletteOptions {
        PaletteOptions {
            preset: Some(preset),
            ..PaletteOptions::default()
        }
    }

    #[test]
    fn node_vibrant_swatches_match() {
        // `api.mjs`: node-vibrant 4.0.4 `Vibrant.from(png).getPalette()`.
        let file = png(&test_image(7, 120, 90, Kind::Photo));
        let swatches =
            extract_swatches(&[PaletteImage::Encoded(&file)], &SwatchOptions::default()).unwrap();
        let expected = [
            (SwatchRole::Vibrant, [228, 32, 112], 18.0),
            (SwatchRole::DarkVibrant, [144, 14, 90], 15.0),
            (SwatchRole::LightVibrant, [241, 81, 161], 6.0),
            (SwatchRole::Muted, [151, 93, 162], 13.0),
            (SwatchRole::DarkMuted, [108, 79, 82], 17.0),
            (SwatchRole::LightMuted, [178, 204, 166], 4.0),
        ];
        for (role, rgb, population) in expected {
            let swatch = swatches[role.index()].as_ref().unwrap();
            assert_eq!([swatch.r, swatch.g, swatch.b], rgb, "{role:?}");
            assert_eq!(swatch.population, population, "{role:?}");
        }
    }

    #[test]
    fn image_q_preset_matches() {
        // `api.mjs`: image-q 4.0.0 Wu, EuclideanBT709, and Floyd-Steinberg.
        let image = raw(&test_image(11, 64, 48, Kind::Alpha));
        let mut options = QuantizeOptions {
            palette: preset(Preset::ImageQ),
            ..QuantizeOptions::default()
        };
        options.palette.colors = Some(16);
        let PaletteResult::Indexed(indexed) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        assert_eq!(
            &colors(indexed.palette())[..4],
            [
                [90, 30, 35, 40],
                [255, 222, 158, 32],
                [238, 216, 202, 243],
                [67, 179, 51, 237]
            ]
        );
        let rgba: Vec<u8> = indexed
            .data()
            .iter()
            .flat_map(|index| indexed.palette()[usize::from(*index)].color.to_rgba())
            .collect();
        assert_eq!(fnv(&rgba), 3_966_375_527);
    }

    #[test]
    fn gifenc_preset_matches() {
        // `api.mjs`: gifenc 1.0.3 `quantize(data, 32)`.
        let image = raw(&test_image(12, 64, 48, Kind::Photo));
        let mut options = preset(Preset::Gifenc);
        options.colors = Some(32);
        let palette = extract_palette(&[input(&image)], &options).unwrap();
        assert_eq!(palette.len(), 32);
        assert_eq!(
            &colors(&palette)[..3],
            [[17, 53, 29, 255], [15, 91, 51, 255], [22, 122, 76, 255]]
        );
    }

    #[test]
    fn gifenc_weights_colors_but_counts_each_pixel() {
        let black = Color::rgb(0, 0, 0);
        let first = raw(&Sample::row(vec![black; 4]));
        let second = raw(&Sample::row(vec![
            Color::rgb(16, 0, 0),
            Color::rgb(240, 0, 0),
        ]));
        let mut options = preset(Preset::Gifenc);
        options.colors = Some(2);
        let palette = extract_palette(&[input(&first), input(&second)], &options).unwrap();
        assert_eq!(
            palette,
            [
                PaletteColor::new(Color::rgb(5, 0, 0), 5),
                PaletteColor::new(Color::rgb(240, 0, 0), 1),
            ]
        );
    }

    #[test]
    fn gifenc_preserves_fractional_cost_alpha_pairs() {
        let image = raw(&Sample::row(vec![
            Color::new(0, 0, 0, 16),
            Color::new(1, 0, 0, 32),
            Color::new(0, 0, 0, 48),
            Color::new(0, 0, 0, 48),
        ]));
        let mut options = preset(Preset::Gifenc);
        options.colors = Some(2);
        options.alpha = Some(true);
        assert_eq!(
            extract_palette(&[input(&image)], &options).unwrap(),
            [
                PaletteColor::new(Color::new(1, 0, 0, 24), 2),
                PaletteColor::new(Color::new(0, 0, 0, 48), 2),
            ]
        );
    }

    #[test]
    fn fixed_colors_come_first() {
        let image = raw(&test_image(1, 32, 32, Kind::FewColors));
        let pixels = Sample::from_image(image.as_ref());
        let first = pixels.pixels[0];
        let count = pixels.pixels.iter().filter(|c| **c == first).count() as u64;
        let options = PaletteOptions {
            colors: Some(4),
            fixed_colors: vec![Color::rgb(1, 2, 3), first],
            ..PaletteOptions::default()
        };
        let palette = extract_palette(&[input(&image)], &options).unwrap();
        assert_eq!(palette.len(), 4);
        assert_eq!(palette[0], PaletteColor::new(Color::rgb(1, 2, 3), 0));
        assert_eq!(palette[1], PaletteColor::new(first, count));
        assert!(palette[2].population >= palette[3].population);
        assert!(!palette[2..].iter().any(|color| color.color == first));
    }

    #[test]
    fn colorthief_fallback_averages_the_pixels() {
        let white = RawImage::new(
            2,
            1,
            PixelFormat::Rgba8,
            vec![255, 255, 255, 0, 252, 254, 255, 0],
        )
        .unwrap();
        // The white filter and then the alpha filter are dropped.
        let palette = extract_palette(&[input(&white)], &preset(Preset::Colorthief2)).unwrap();
        assert_eq!(colors(&palette), [[255, 255, 255, 255]]);
        let mut options = preset(Preset::Colorthief2);
        options.fallback = Some(Fallback::None);
        assert!(
            extract_palette(&[input(&white)], &options)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn colorthief_average_keeps_fixed_colors_first() {
        let image = raw(&Sample::row(vec![Color::rgb(0, 0, 0); 4]));
        let fixed = vec![Color::rgb(255, 0, 0), Color::rgb(0, 255, 0)];
        let options = PaletteOptions {
            colors: Some(3),
            fixed_colors: fixed,
            fallback: Some(Fallback::Colorthief),
            sample: SampleSettings {
                black_threshold: Some(1),
                ..Default::default()
            },
            ..Default::default()
        };
        let palette = extract_palette(&[input(&image)], &options).unwrap();
        assert_eq!(
            colors(&palette),
            [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 0, 255]]
        );
    }

    #[test]
    fn quantize_empty_selection_keeps_fixed_colors_first() {
        let image = raw(&Sample::row(vec![Color::rgb(128, 128, 128); 4]));
        let palette = PaletteOptions {
            fixed_colors: vec![Color::rgb(255, 0, 0), Color::rgb(0, 255, 0)],
            sample: SampleSettings {
                min_saturation: Some(0.1),
                ..Default::default()
            },
            ..Default::default()
        };
        let PaletteResult::Indexed(result) = quantize(
            input(&image),
            &QuantizeOptions {
                palette,
                quality: Some(QualityOptions {
                    min: 0.0,
                    target: 50.0,
                }),
                ..Default::default()
            },
        )
        .unwrap() else {
            panic!("indexed output");
        };
        assert_eq!(
            colors(result.palette()),
            [[255, 0, 0, 255], [0, 255, 0, 255]]
        );
        assert!(
            result
                .data()
                .iter()
                .all(|&index| usize::from(index) < result.palette().len())
        );
    }

    #[test]
    fn pillow_preset_uses_octree_for_rgba_files() {
        let sample = test_image(3, 40, 30, Kind::Alpha);
        let file = png(&sample);
        let options = preset(Preset::Pillow);
        let from_file = extract_palette(&[PaletteImage::Encoded(&file)], &options).unwrap();
        assert!(from_file.iter().any(|color| color.color.a < 255));
        // A raw image has no color type: median cut without alpha.
        let image = raw(&sample);
        let from_raw = extract_palette(&[input(&image)], &options).unwrap();
        assert!(from_raw.iter().all(|color| color.color.a == 255));
    }

    #[test]
    fn pillow_algorithm_mapping_uses_the_smallest_palette_meeting_the_goal() {
        let image = raw(&Sample::row(vec![
            Color::rgb(110, 110, 110),
            Color::rgb(112, 112, 112),
        ]));
        let mut options = QuantizeOptions {
            palette: preset(Preset::Pillow),
            quality: Some(QualityOptions {
                min: 0.0,
                target: 80.0,
            }),
            ..Default::default()
        };
        options.palette.colors = Some(2);
        let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        assert_eq!(colors(result.palette()), [[111, 111, 111, 255]]);
        assert_eq!(result.data(), [0, 0]);
        let quality = result.quality().unwrap();
        assert!((80.0..100.0).contains(&quality));

        options.palette.colors = Some(1);
        options.quality = Some(QualityOptions {
            min: 100.0,
            target: 100.0,
        });
        let error = quantize(input(&image), &options).unwrap_err();
        assert_eq!(error.code(), "ERR_IMAGE_QUALITY");
    }

    #[test]
    fn pillow_fixed_size_methods_choose_the_first_qualifying_count() {
        let mut pixels = vec![Color::rgb(0, 0, 0); 15];
        pixels.push(Color::rgb(255, 255, 255));
        let image = raw(&Sample::row(pixels));
        for algorithm in [PaletteAlgorithm::MaxCoverage, PaletteAlgorithm::Octree] {
            let options = QuantizeOptions {
                palette: PaletteOptions {
                    algorithm: Some(algorithm),
                    colors: Some(256),
                    ..preset(Preset::Pillow)
                },
                quality: Some(QualityOptions {
                    min: 0.0,
                    target: 0.1,
                }),
                ..Default::default()
            };
            let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
                panic!("indexed output");
            };
            assert_eq!(result.palette().len(), 2, "{algorithm:?}");
        }
    }

    #[test]
    fn quantize_keeps_few_colors() {
        let image = raw(&test_image(2, 24, 24, Kind::FewColors));
        let options = QuantizeOptions {
            palette: PaletteOptions {
                colors: Some(16),
                ..PaletteOptions::default()
            },
            ..QuantizeOptions::default()
        };
        let PaletteResult::Indexed(first) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        let decoded = first.to_raw().unwrap();
        assert_eq!(decoded, image);
        // A second run gives the same result.
        let PaletteResult::Indexed(second) = quantize(input(&decoded), &options).unwrap() else {
            panic!("indexed output");
        };
        assert_eq!(first, second);
    }

    #[test]
    fn quantize_reports_quality() {
        let image = raw(&test_image(4, 48, 32, Kind::Photo));
        let mut options = QuantizeOptions {
            quality: Some(QualityOptions {
                min: 0.0,
                target: 50.0,
            }),
            ..QuantizeOptions::default()
        };
        let PaletteResult::Indexed(result) = quantize(input(&image), &options).unwrap() else {
            panic!("indexed output");
        };
        let quality = result.quality().unwrap();
        assert!(quality >= 50.0, "{quality}");
        assert!(result.palette().len() < 256);
        options.quality = Some(QualityOptions {
            min: 99.9,
            target: 100.0,
        });
        options.palette.colors = Some(2);
        let error = quantize(input(&image), &options).unwrap_err();
        assert_eq!(error.code(), "ERR_IMAGE_QUALITY");
    }

    #[test]
    fn searches_below_a_large_palette_cap() {
        let data = (0..32)
            .flat_map(|y| (0..32).flat_map(move |x| [8 * x, 8 * y, 8 * (x ^ y), 255]))
            .collect();
        let image = RawImage::new(32, 32, PixelFormat::Rgba8, data).unwrap();
        let options = QuantizeOptions {
            palette: PaletteOptions {
                colors: Some(65_536),
                algorithm: Some(PaletteAlgorithm::Wu { bits: 5 }),
                ..PaletteOptions::default()
            },
            quality: Some(QualityOptions {
                min: 35.0,
                target: 40.0,
            }),
            output: PaletteOutput::Raw,
            ..QuantizeOptions::default()
        };
        let PaletteResult::Raw(result) = quantize(input(&image), &options).unwrap() else {
            panic!("expected raw output");
        };
        let colors: std::collections::HashSet<_> =
            result.data().as_chunks::<4>().0.iter().collect();
        assert!(colors.len() <= 221, "{}", colors.len());
        let mse: f64 = result
            .data()
            .iter()
            .zip(image.data())
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum::<f64>()
            / (6.0 * 32.0 * 32.0);
        assert!(mse <= mse_from_quality(40.0) * 2.0 / 3.0, "{mse}");
    }

    #[test]
    fn mapping_conflicts() {
        let image = raw(&test_image(5, 16, 16, Kind::Photo));
        let mut options = QuantizeOptions {
            mapping: Some(Mapping::Algorithm),
            dither: Some(DitherOptions::kernel(DitherKernel::FloydSteinberg)),
            ..QuantizeOptions::default()
        };
        options.palette.algorithm = Some(PaletteAlgorithm::MedianCut);
        let error = quantize(input(&image), &options).unwrap_err();
        assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE");
        // The preset gives way.
        options.mapping = None;
        options.palette.preset = Some(Preset::Pillow);
        assert!(quantize(input(&image), &options).is_ok());
    }

    #[test]
    fn errors() {
        let image = raw(&test_image(6, 8, 8, Kind::Photo));
        let options = PaletteOptions::default();
        assert_eq!(
            extract_palette(&[], &options).unwrap_err().code(),
            "ERR_INVALID_ARG_VALUE"
        );
        let error =
            extract_palette(&[input(&image), PaletteImage::Encoded(b"x")], &options).unwrap_err();
        assert_eq!(error.index(), Some(1));
        let mut wu = PaletteOptions {
            algorithm: Some(PaletteAlgorithm::Wu { bits: 7 }),
            alpha: Some(true),
            ..PaletteOptions::default()
        };
        assert_eq!(
            extract_palette(&[input(&image)], &wu).unwrap_err().code(),
            "ERR_IMAGE_LIMIT"
        );
        wu.alpha = Some(false);
        assert!(extract_palette(&[input(&image)], &wu).is_ok());
        let mmcq = PaletteOptions {
            algorithm: Some(PaletteAlgorithm::Mmcq {
                variant: MmcqVariant::Colorthief,
                color_space: MmcqColorSpace::Rgb,
            }),
            colors: Some(1),
            ..PaletteOptions::default()
        };
        assert!(extract_palette(&[input(&image)], &mmcq).is_err());
        let quantize_options = QuantizeOptions {
            palette: PaletteOptions {
                colors: Some(300),
                ..PaletteOptions::default()
            },
            ..QuantizeOptions::default()
        };
        assert!(quantize(input(&image), &quantize_options).is_err());
    }

    #[test]
    fn apply_palette_clears_transparent_pixels() {
        let image =
            RawImage::new(2, 1, PixelFormat::Rgba8, vec![250, 0, 0, 0, 250, 0, 0, 255]).unwrap();
        let palette = [Color::rgb(255, 0, 0), Color::TRANSPARENT];
        let result =
            apply_palette(input(&image), &palette, &ApplyPaletteOptions::default()).unwrap();
        let PaletteResult::Indexed(indexed) = result else {
            panic!("indexed output");
        };
        assert_eq!(indexed.data(), [1, 0]);
        let options = ApplyPaletteOptions {
            output: PaletteOutput::Raw,
            ..ApplyPaletteOptions::default()
        };
        let PaletteResult::Raw(raw) = apply_palette(input(&image), &palette, &options).unwrap()
        else {
            panic!("raw output");
        };
        assert_eq!(raw.data(), [0, 0, 0, 0, 255, 0, 0, 255]);
    }
}
