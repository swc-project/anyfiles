//! Color quantization and palette extraction.
//!
//! The module builds palettes with the algorithms of image-q, colorthief,
//! node-vibrant, gifenc, Pillow, colorgram.py, and extcolors, selects named
//! swatches, and maps images to a palette.

pub(crate) mod algorithm;
mod api;
mod color;
mod distance;
pub(crate) mod fdlibm;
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
pub use api::{
    ApplyPaletteOptions, Fallback, MAX_COLORS, Mapping, PaletteDecode, PaletteImage,
    PaletteOptions, PaletteOutput, PaletteResult, PaletteSort, Preset, QualityOptions,
    QuantizeOptions, QuantizeSort, SampleSettings, SwatchOptions, apply_palette, extract_palette,
    extract_swatches, quantize,
};
pub use color::{Color, PaletteColor, WEB_PALETTE, hsl, proportions};
pub use distance::ColorDistance;
pub use indexed::{IndexedImage, remap_palette};
pub use quality::{mse_from_quality, quality_from_mse};
pub use remap::{DitherKernel, DitherOptions, MAX_QUEUE_SIZE, RemapOptions, nearest_color};
pub use sample::{FractionRect, Posterize, Region, Sample, SampleOptions};
pub use swatch::{
    Swatch, SwatchGenerator, SwatchRole, SwatchSource, SwatchTargets, Swatches, select_swatches,
};
