//! PNG: options, metadata, and the codec.
//!
//! The decoder converts pixels to RGBA8 with the rules of `PNG.sync.read` of
//! the npm package pngjs, so that the two give byte-identical pixels.

mod decode;
mod encode;
mod filter;

use ::png::ColorType;

use self::filter::{FilterMode, RowFilter};
use crate::codec::{FormatDetails, ImageInfo};

pub(crate) use self::decode::{decode, read_header, read_info, read_to_image_data};
pub(crate) use self::encode::{encode, encode_indexed};

/// The color type of a PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngColorType {
    /// Grayscale.
    Gray,
    /// Grayscale with alpha.
    GrayAlpha,
    /// Truecolor.
    Rgb,
    /// Truecolor with alpha.
    Rgba,
    /// Indexed color with a palette.
    Indexed,
}

impl PngColorType {
    /// Returns the stable identifier of the color type, for example
    /// `"gray-alpha"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::GrayAlpha => "gray-alpha",
            Self::Rgb => "rgb",
            Self::Rgba => "rgba",
            Self::Indexed => "indexed",
        }
    }

    const fn from_png(color_type: ColorType) -> Self {
        match color_type {
            ColorType::Grayscale => Self::Gray,
            ColorType::GrayscaleAlpha => Self::GrayAlpha,
            ColorType::Rgb => Self::Rgb,
            ColorType::Rgba => Self::Rgba,
            ColorType::Indexed => Self::Indexed,
        }
    }
}

/// The fields of [`ImageInfo`] that only PNG files have.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PngDetails {
    /// The bit depth of each sample: 1, 2, 4, 8, or 16.
    pub bit_depth: u8,
    /// The color type of the file.
    pub color_type: PngColorType,
    /// The file uses Adam7 interlacing.
    pub interlaced: bool,
    /// The value of the `gAMA` chunk, or `None` when the file has no `gAMA`
    /// chunk.
    pub gamma: Option<f64>,
}

/// Decode options for PNG files.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PngDecodeOptions {
    /// Verify the CRC of each chunk. Default: `true`.
    pub check_crc: bool,
}

impl Default for PngDecodeOptions {
    fn default() -> Self {
        Self { check_crc: true }
    }
}

/// The color type of an encoded PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngEncodeColorType {
    /// Truecolor with alpha. Keeps every pixel.
    Rgba,
    /// Truecolor. Blends each pixel with the background.
    Rgb,
    /// Grayscale. Blends each pixel with the background, then uses
    /// `trunc((r + g + b) / 3)`.
    Gray,
    /// Grayscale with alpha. Uses `trunc((r + g + b) / 3)`.
    GrayAlpha,
    /// The first of gray, indexed, gray with alpha, RGB, and RGBA that keeps
    /// every pixel. The file is not always smaller than with RGBA.
    Auto,
    /// Indexed color: a `PLTE` chunk, and a `tRNS` chunk when a palette color
    /// has an alpha below 255. The `tRNS` chunk ends at the last palette
    /// color with an alpha below 255. Each pixel has 1, 2, 4, or 8 bits, by
    /// the palette size (2, 4, 16, or 256 colors at most). An indexed image
    /// keeps its palette in its order. For a raw image, the palette has the
    /// colors in the order of their first pixel, and an image with more than
    /// 256 colors fails with [`ImageError::Encode`].
    Indexed,
}

impl PngEncodeColorType {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::Rgba,
        Self::Rgb,
        Self::Gray,
        Self::GrayAlpha,
        Self::Auto,
        Self::Indexed,
    ];

    /// Returns the stable identifier of the value, for example `"rgba"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba => "rgba",
            Self::Rgb => "rgb",
            Self::Gray => "gray",
            Self::GrayAlpha => "gray-alpha",
            Self::Auto => "auto",
            Self::Indexed => "indexed",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// The compression level of an encoded PNG file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngCompression {
    /// No compression, and no filter by default.
    None,
    /// zlib level 1, and the `Up` filter by default.
    Fastest,
    /// zlib level 3.
    Fast,
    /// zlib level 6.
    #[default]
    Balanced,
    /// zlib level 9.
    High,
}

impl PngCompression {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::None,
        Self::Fastest,
        Self::Fast,
        Self::Balanced,
        Self::High,
    ];

    /// Returns the stable identifier of the value, for example `"balanced"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fastest => "fastest",
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    /// The zlib compression level.
    const fn zlib_level(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Fastest => 1,
            Self::Fast => 3,
            Self::Balanced => 6,
            Self::High => 9,
        }
    }

    /// The filter mode when the options do not select a filter.
    const fn default_filter(self) -> FilterMode {
        match self {
            // Filters do not make stored data smaller.
            Self::None => FilterMode::Fixed(RowFilter::None),
            Self::Fastest => FilterMode::Fixed(RowFilter::Up),
            Self::Fast | Self::Balanced | Self::High => FilterMode::Adaptive,
        }
    }
}

/// The scanline filter of an encoded PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngFilter {
    /// Select a filter for each row.
    Adaptive,
    /// No filter.
    None,
    /// The `Sub` filter.
    Sub,
    /// The `Up` filter.
    Up,
    /// The `Average` filter.
    Average,
    /// The `Paeth` filter.
    Paeth,
}

impl PngFilter {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::Adaptive,
        Self::None,
        Self::Sub,
        Self::Up,
        Self::Average,
        Self::Paeth,
    ];

    /// Returns the stable identifier of the value, for example `"paeth"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::None => "none",
            Self::Sub => "sub",
            Self::Up => "up",
            Self::Average => "average",
            Self::Paeth => "paeth",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    const fn mode(self) -> FilterMode {
        match self {
            Self::Adaptive => FilterMode::Adaptive,
            Self::None => FilterMode::Fixed(RowFilter::None),
            Self::Sub => FilterMode::Fixed(RowFilter::Sub),
            Self::Up => FilterMode::Fixed(RowFilter::Up),
            Self::Average => FilterMode::Fixed(RowFilter::Average),
            Self::Paeth => FilterMode::Fixed(RowFilter::Paeth),
        }
    }
}

/// Encode options for PNG files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PngEncodeOptions {
    /// The color type of the file. `None` (the default) selects
    /// [`PngEncodeColorType::Indexed`] for an [`IndexedImage`] and
    /// [`PngEncodeColorType::Rgba`] for a raw image.
    pub color_type: Option<PngEncodeColorType>,
    /// The compression level. Default: `Balanced`.
    pub compression: PngCompression,
    /// The scanline filter. `None` selects the filter that suits the
    /// compression level.
    pub filter: Option<PngFilter>,
    /// The background color for a color type without alpha. Default: white.
    pub background: Option<[u8; 3]>,
}

impl ImageInfo {
    /// The PNG fields, when the file is a PNG file.
    pub fn png(&self) -> Option<&PngDetails> {
        match &self.details {
            FormatDetails::Png(details) => Some(details),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
