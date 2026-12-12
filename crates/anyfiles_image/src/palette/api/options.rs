//! Public options, presets, and output types for the palette API.

use crate::codec::{DecodeOptions, EncodeOptions, Orientation};
use crate::palette::algorithm::{self, MmcqColorSpace, MmcqVariant, PaletteAlgorithm};
use crate::palette::color::Color;
use crate::palette::distance::ColorDistance;
use crate::palette::indexed::IndexedImage;
use crate::palette::remap::{DitherKernel, DitherOptions};
use crate::palette::sample::{Posterize, Region};
use crate::palette::swatch::SwatchGenerator;
use crate::png::{PngColorType, PngEncodeColorType};
use crate::raw::{RawImage, RawImageRef};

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
    pub(super) fn remap_defaults(self) -> (DitherKernel, ColorDistance, Option<bool>) {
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

/// The order of the palette of [`super::extract_palette`].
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

/// The order of the palette of [`super::quantize`].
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

/// What [`super::extract_palette`] does when no pixel passes the filters.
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

/// How [`super::quantize`] maps the pixels to the palette.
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

/// The options of [`super::extract_palette`]. `None` selects the default of the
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
pub(super) const DEFAULT_COLORS: u32 = 10;

/// The largest value of `colors`.
pub const MAX_COLORS: u32 = i32::MAX as u32;

/// The values that a preset sets.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PresetValues {
    pub(super) algorithm: Option<PaletteAlgorithm>,
    pub(super) colors: Option<u32>,
    pub(super) alpha: Option<bool>,
    pub(super) sort: Option<PaletteSort>,
    pub(super) fallback: Option<Fallback>,
    pub(super) distance: Option<ColorDistance>,
    pub(super) step: Option<u32>,
    pub(super) downscale: Option<f64>,
    pub(super) min_alpha: Option<u16>,
    pub(super) white_threshold: Option<u8>,
    pub(super) clear_transparent: Option<bool>,
}

const fn mmcq(variant: MmcqVariant, color_space: MmcqColorSpace) -> PaletteAlgorithm {
    PaletteAlgorithm::Mmcq {
        variant,
        color_space,
    }
}

impl Preset {
    pub(super) fn values(self) -> PresetValues {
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

/// The options of [`super::extract_swatches`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwatchOptions {
    /// The palette options. Without a preset, the preset of the generator
    /// applies: 'node-vibrant', or 'colorthief3' with 16 colors.
    pub palette: PaletteOptions,
    /// The generator.
    pub generator: SwatchGenerator,
}

/// The output of [`super::apply_palette`] and [`super::quantize`].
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
    pub(super) fn needs_indexed(&self) -> bool {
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

/// The result of [`super::apply_palette`] and [`super::quantize`].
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

/// The options of [`super::apply_palette`]. `None` selects the default of the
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

/// The quality limits of [`super::quantize`].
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

/// The options of [`super::quantize`].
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
