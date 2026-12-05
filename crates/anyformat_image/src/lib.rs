//! High-performance image format processing.
//!
//! The crate detects image formats, reads their metadata, decodes and
//! encodes them, compares images pixel by pixel, and resizes and crops
//! images.
//!
//! The default `processing` feature enables everything except [`detect`]
//! and [`ImageFormat`]. Without it, the crate only detects formats and has no
//! dependencies other than `anyformat_core`.

#![deny(unsafe_code)]

#[cfg(feature = "processing")]
mod codec;
#[cfg(feature = "processing")]
pub mod compare;
#[cfg(feature = "processing")]
mod error;
#[cfg(feature = "processing")]
mod io;
#[cfg(feature = "processing")]
mod orientation;
#[cfg(feature = "processing")]
pub mod png;
#[cfg(feature = "processing")]
mod raw;
#[cfg(feature = "processing")]
mod transform;
#[cfg(feature = "processing")]
mod zlib;

use anyformat_core::{isobmff::FileType, read_u16_le, read_u32_le, riff};

#[cfg(feature = "processing")]
pub use codec::{
    DEFAULT_MAX_PIXELS, DecodeOptions, DecodedImage, EncodeOptions, FormatDetails, FormatSupport,
    ImageInfo, Orientation, ReadInfoOptions, decode, encode, format_support, read_info,
};
#[cfg(feature = "processing")]
pub use error::{CompareInput, Dimensions, ImageError, Operation};
#[cfg(feature = "processing")]
pub use io::{ImageInput, ImageOutput, LoadedImage, OutputImage};
#[cfg(feature = "processing")]
pub use raw::{MAX_DIMENSION, PixelFormat, RawImage, RawImageRef, Rect};
#[cfg(feature = "processing")]
pub use transform::{
    ResizeFilter, ResizeFit, ResizeOptions, alpha_bounds, crop, resize, resize_dimensions,
};

anyformat_core::define_formats! {
    /// An image format that [`detect`] can identify.
    pub enum ImageFormat {
        /// Portable Network Graphics.
        Png => ("png", "image/png", ["png"]),
        /// JPEG (JFIF or Exif).
        Jpeg => ("jpeg", "image/jpeg", ["jpg", "jpeg"]),
        /// Graphics Interchange Format.
        Gif => ("gif", "image/gif", ["gif"]),
        /// WebP.
        Webp => ("webp", "image/webp", ["webp"]),
        /// AV1 Image File Format.
        Avif => ("avif", "image/avif", ["avif"]),
        /// High Efficiency Image File Format with HEVC coding.
        Heic => ("heic", "image/heic", ["heic", "heif"]),
        /// JPEG XL, as a bare codestream or in an ISO BMFF container.
        JpegXl => ("jxl", "image/jxl", ["jxl"]),
        /// Tagged Image File Format, including BigTIFF.
        Tiff => ("tiff", "image/tiff", ["tiff", "tif"]),
        /// Windows bitmap.
        Bmp => ("bmp", "image/bmp", ["bmp"]),
        /// Windows icon.
        Ico => ("ico", "image/vnd.microsoft.icon", ["ico"]),
        /// Quite OK Image Format.
        Qoi => ("qoi", "image/qoi", ["qoi"]),
    }
}

const JPEG_XL_CONTAINER: &[u8] = b"\x00\x00\x00\x0cJXL \x0d\x0a\x87\x0a";
const HEIC_BRANDS: [[u8; 4]; 6] = [*b"heic", *b"heix", *b"heim", *b"heis", *b"hevc", *b"hevx"];
const BMP_DIB_HEADER_SIZES: [u32; 7] = [12, 40, 52, 56, 64, 108, 124];

/// Identifies the image format of `data` from its leading bytes.
///
/// Only the first bytes of a file are needed; 64 bytes are enough for every
/// supported format.
pub fn detect(data: &[u8]) -> Option<ImageFormat> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(ImageFormat::Png);
    }
    if data.starts_with(b"\xff\xd8\xff") {
        return Some(ImageFormat::Jpeg);
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if riff::form_type(data) == Some(*b"WEBP") {
        return Some(ImageFormat::Webp);
    }
    if data.starts_with(b"\xff\x0a") || data.starts_with(JPEG_XL_CONTAINER) {
        return Some(ImageFormat::JpegXl);
    }
    if let Some(ftyp) = FileType::parse(data) {
        if ftyp.has_brand(b"avif") || ftyp.has_brand(b"avis") {
            return Some(ImageFormat::Avif);
        }
        if HEIC_BRANDS.iter().any(|brand| ftyp.has_brand(brand)) {
            return Some(ImageFormat::Heic);
        }
        return None;
    }
    if data.starts_with(b"II*\0")
        || data.starts_with(b"MM\0*")
        || data.starts_with(b"II+\0")
        || data.starts_with(b"MM\0+")
    {
        return Some(ImageFormat::Tiff);
    }
    if data.starts_with(b"qoif") {
        return Some(ImageFormat::Qoi);
    }
    if data.starts_with(b"BM")
        && read_u32_le(data, 14).is_some_and(|size| BMP_DIB_HEADER_SIZES.contains(&size))
    {
        return Some(ImageFormat::Bmp);
    }
    if data.starts_with(b"\0\0\x01\0") && read_u16_le(data, 4).is_some_and(|count| count > 0) {
        return Some(ImageFormat::Ico);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("detect_cases.rs");

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
        }
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"BM"), None);
        assert_eq!(detect(b"\0\0\x01\0\0\0"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypisom\0\0\0\0isomiso2"), None);
        assert_eq!(detect(b"%PDF-1.7"), None);
    }
}
