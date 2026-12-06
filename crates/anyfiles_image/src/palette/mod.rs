//! Color quantization and palette extraction.
//!
//! The module builds palettes with the algorithms of image-q, colorthief,
//! node-vibrant, gifenc, Pillow, colorgram.py, and extcolors, selects named
//! swatches, and maps images to a palette.

// The functions of the palette API, which come in a later change, use the
// crate-private items of this module.
#![allow(dead_code)]

mod color;
mod indexed;
mod sample;
#[cfg(test)]
pub(crate) mod test_support;

pub use color::{Color, PaletteColor, WEB_PALETTE, hsl, proportions};
pub use indexed::{IndexedImage, remap_palette};
pub use sample::{FractionRect, Posterize, Region, Sample, SampleOptions};
