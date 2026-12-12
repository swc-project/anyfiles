//! The functions of the palette API: presets, `extract_palette`,
//! `extract_swatches`, `apply_palette`, and `quantize`.

mod extract;
mod options;
mod quantize;
mod resolve;

pub use extract::{extract_palette, extract_swatches};
pub use options::{
    ApplyPaletteOptions, Fallback, MAX_COLORS, Mapping, PaletteDecode, PaletteImage,
    PaletteOptions, PaletteOutput, PaletteResult, PaletteSort, Preset, QualityOptions,
    QuantizeOptions, QuantizeSort, SampleSettings, SwatchOptions,
};
pub use quantize::{apply_palette, quantize};

#[cfg(test)]
mod tests;
