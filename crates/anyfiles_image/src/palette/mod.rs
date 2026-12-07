//! Color quantization and palette extraction.
//!
//! The module builds palettes with the algorithms of image-q, colorthief,
//! node-vibrant, gifenc, Pillow, colorgram.py, and extcolors, selects named
//! swatches, and maps images to a palette.

// The functions of the palette API, which come in a later change, use the
// crate-private items of this module.
#![allow(dead_code)]

pub(crate) mod algorithm;
mod color;
mod distance;
mod fdlibm;
mod indexed;
mod quality;
mod remap;
mod sample;
mod swatch;
#[cfg(test)]
pub(crate) mod test_support;

pub use algorithm::{
    MmcqColorSpace, MmcqVariant, PaletteAlgorithm, PnnBins, PnnOptions, RgbQuantHistogram,
};
pub use color::{Color, PaletteColor, WEB_PALETTE, hsl, proportions};
pub use distance::ColorDistance;
pub use indexed::{IndexedImage, remap_palette};
pub use quality::{mse_from_quality, quality_from_mse};
pub use remap::{DitherKernel, DitherOptions, RemapOptions, nearest_color};
pub use sample::{FractionRect, Posterize, Region, Sample, SampleOptions};
pub use swatch::{
    Swatch, SwatchGenerator, SwatchRole, SwatchSource, SwatchTargets, Swatches, select_swatches,
};
