//! The algorithms that build a palette.

pub(crate) mod colorgram;
pub(crate) mod exact;
pub(crate) mod extcolors;
pub(crate) mod imageq_sort;
pub(crate) mod mmcq;
pub(crate) mod neuquant;
pub(crate) mod oklch;
pub(crate) mod pillow;
pub(crate) mod pnn;
pub(crate) mod rgbquant;
pub(crate) mod wu;

use super::color::PaletteColor;
use super::distance::ColorDistance;
use super::sample::Sample;
use crate::error::ImageError;

/// The variant of the modified median cut quantizer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MmcqVariant {
    /// quantize 1.4.0, as colorthief 2.6 and later.
    #[default]
    Colorthief,
    /// quantize 1.2.0 (git) and 1.3.0, as colorthief 2.2.1 to 2.4.0 with an
    /// old lockfile.
    ColorthiefLegacy,
    /// colorthief 0.2.1 on PyPI.
    ColorthiefPy,
    /// The quantizer of node-vibrant 3.2 and 4.
    NodeVibrant,
}

impl MmcqVariant {
    /// Every variant.
    pub const ALL: &'static [Self] = &[
        Self::Colorthief,
        Self::ColorthiefLegacy,
        Self::ColorthiefPy,
        Self::NodeVibrant,
    ];

    /// Returns the stable identifier, for example `"colorthief-py"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Colorthief => "colorthief",
            Self::ColorthiefLegacy => "colorthief-legacy",
            Self::ColorthiefPy => "colorthief-py",
            Self::NodeVibrant => "node-vibrant",
        }
    }

    /// Returns the variant with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// The color space of the 'colorthief' MMCQ variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MmcqColorSpace {
    /// r, g, and b.
    #[default]
    Rgb,
    /// OKLCH, as colorthief 3 `colorSpace: 'oklch'`.
    Oklch,
}

impl MmcqColorSpace {
    /// Returns the stable identifier, `"rgb"` or `"oklch"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Oklch => "oklch",
        }
    }

    /// Returns the color space with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Rgb, Self::Oklch]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// The histogram of RgbQuant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RgbQuantHistogram {
    /// image-q `'min-pop'`.
    #[default]
    MinPop,
    /// image-q `'top-pop'`.
    TopPop,
}

impl RgbQuantHistogram {
    /// Returns the stable identifier, `"min-pop"` or `"top-pop"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MinPop => "min-pop",
            Self::TopPop => "top-pop",
        }
    }

    /// Returns the histogram with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::MinPop, Self::TopPop]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// The histogram bins of the pairwise nearest neighbor quantizer without
/// alpha.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PnnBins {
    /// gifenc `'rgb565'`.
    #[default]
    Rgb565,
    /// gifenc `'rgb444'`.
    Rgb444,
}

impl PnnBins {
    /// Returns the stable identifier, `"rgb565"` or `"rgb444"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgb565 => "rgb565",
            Self::Rgb444 => "rgb444",
        }
    }

    /// Returns the bins with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Rgb565, Self::Rgb444]
            .into_iter()
            .find(|value| value.as_str() == name)
    }
}

/// The options of the pairwise nearest neighbor quantizer, as gifenc
/// `quantize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PnnOptions {
    /// The bins without alpha. With alpha, the bins are always rgba4444.
    pub bins: PnnBins,
    /// Weight the bins by the square root of their counts.
    pub sqrt: bool,
    /// Only with alpha: an alpha at or below the threshold becomes 0, and a
    /// larger alpha becomes 255.
    pub one_bit_alpha: Option<u8>,
    /// Only with alpha: a palette color with alpha at or below this value
    /// becomes `clear_alpha_color` with alpha 0.
    pub clear_alpha_threshold: u8,
    /// Only with alpha: the r, g, and b of a cleared color.
    pub clear_alpha_color: u8,
}

impl Default for PnnOptions {
    fn default() -> Self {
        Self {
            bins: PnnBins::Rgb565,
            sqrt: true,
            one_bit_alpha: None,
            clear_alpha_threshold: 0,
            clear_alpha_color: 0,
        }
    }
}

/// The algorithm that builds a palette.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum PaletteAlgorithm {
    /// Xiaolin Wu's quantizer, as image-q `WuQuant`, with the significant
    /// bits of each channel (1 to 8).
    Wu {
        /// The significant bits.
        bits: u8,
    },
    /// Modified median cut.
    Mmcq {
        /// The variant.
        variant: MmcqVariant,
        /// The color space of the 'colorthief' variant.
        color_space: MmcqColorSpace,
    },
    /// NeuQuant, as image-q `NeuQuant`.
    NeuQuant,
    /// NeuQuant with floating point, as image-q `NeuQuantFloat`.
    NeuQuantFloat,
    /// RgbQuant, as image-q `RGBQuant`.
    RgbQuant {
        /// The histogram.
        histogram: RgbQuantHistogram,
    },
    /// Pairwise nearest neighbor, as gifenc `quantize`.
    Pnn(PnnOptions),
    /// Pillow median cut.
    MedianCut,
    /// Pillow maximum coverage.
    MaxCoverage,
    /// Pillow fast octree.
    Octree,
    /// The exact colors, as Pillow `getcolors`.
    Exact,
    /// colorgram.py 1.2.0.
    Colorgram,
    /// extcolors 1.0.0 with a CIE76 tolerance from 0 to 100.
    Extcolors {
        /// The tolerance.
        tolerance: f64,
    },
}

impl Default for PaletteAlgorithm {
    fn default() -> Self {
        Self::Wu { bits: 5 }
    }
}

impl PaletteAlgorithm {
    /// Returns the stable name of the algorithm, for example `"wu"`.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Wu { .. } => "wu",
            Self::Mmcq { .. } => "mmcq",
            Self::NeuQuant => "neuquant",
            Self::NeuQuantFloat => "neuquant-float",
            Self::RgbQuant { .. } => "rgbquant",
            Self::Pnn(_) => "pnn",
            Self::MedianCut => "median-cut",
            Self::MaxCoverage => "max-coverage",
            Self::Octree => "octree",
            Self::Exact => "exact",
            Self::Colorgram => "colorgram",
            Self::Extcolors { .. } => "extcolors",
        }
    }

    /// Returns true when the algorithm can quantize the alpha channel.
    pub const fn supports_alpha(&self) -> bool {
        matches!(
            self,
            Self::Wu { .. }
                | Self::NeuQuant
                | Self::NeuQuantFloat
                | Self::RgbQuant { .. }
                | Self::Pnn(_)
                | Self::Octree
                | Self::Exact
        )
    }
}

/// The input of an algorithm.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BuildInput<'a> {
    /// The samples of each image. Without alpha, every sample has alpha 255.
    pub(crate) images: &'a [Sample],
    /// The number of colors to build, from 1. The caller checks the limit
    /// of the algorithm.
    pub(crate) colors: u32,
    /// Quantize the alpha channel too.
    pub(crate) alpha: bool,
    /// The distance formula of 'wu', 'neuquant', 'neuquant-float', and
    /// 'rgbquant'.
    pub(crate) distance: ColorDistance,
}

/// The work of [`build_cached`] that does not depend on the number of
/// colors, kept between builds of the same samples.
#[derive(Default)]
pub(crate) struct BuildCache {
    wu: Option<wu::Prepared>,
}

/// [`build`], with the work in `cache` that does not depend on the number of
/// colors. Each build with the same `cache` must have the same samples; only
/// the number of colors can change. The result is the result of [`build`].
pub(crate) fn build_cached(
    algorithm: &PaletteAlgorithm,
    input: &BuildInput<'_>,
    cache: &mut BuildCache,
) -> Result<Vec<PaletteColor>, ImageError> {
    match *algorithm {
        PaletteAlgorithm::Wu { bits } => wu::build_with(input, bits, &mut cache.wu),
        _ => build(algorithm, input),
    }
}

/// Builds a palette with `algorithm`. Returns the colors in the order of the
/// algorithm, with the population that the algorithm gives each color.
pub(crate) fn build(
    algorithm: &PaletteAlgorithm,
    input: &BuildInput<'_>,
) -> Result<Vec<PaletteColor>, ImageError> {
    match *algorithm {
        PaletteAlgorithm::Wu { bits } => wu::build(input, bits),
        PaletteAlgorithm::Mmcq {
            variant,
            color_space,
        } => mmcq::build(input, variant, color_space),
        PaletteAlgorithm::NeuQuant => neuquant::build(input, false),
        PaletteAlgorithm::NeuQuantFloat => neuquant::build(input, true),
        PaletteAlgorithm::RgbQuant { histogram } => rgbquant::build(input, histogram),
        PaletteAlgorithm::Pnn(options) => pnn::build(input, &options),
        PaletteAlgorithm::MedianCut => pillow::build(input, pillow::Method::MedianCut),
        PaletteAlgorithm::MaxCoverage => pillow::build(input, pillow::Method::MaxCoverage),
        PaletteAlgorithm::Octree => pillow::build(input, pillow::Method::Octree),
        PaletteAlgorithm::Exact => exact::build(input),
        PaletteAlgorithm::Colorgram => colorgram::build(input),
        PaletteAlgorithm::Extcolors { tolerance } => extcolors::build(input, tolerance),
    }
}
