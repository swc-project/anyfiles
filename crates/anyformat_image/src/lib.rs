//! High-performance image format processing.
//!
//! The crate detects image formats, reads their metadata, decodes and
//! encodes them, compares images pixel by pixel, and resizes and crops
//! images.

#![deny(unsafe_code)]

mod codec;
pub mod compare;
mod error;
mod io;
mod orientation;
pub mod png;
mod raw;
mod transform;
mod zlib;

use anyformat_core::{isobmff::FileType, read_u16_le, read_u32_le, riff};

pub use codec::{
    DEFAULT_MAX_PIXELS, DecodeOptions, DecodedImage, EncodeOptions, FormatDetails, FormatSupport,
    ImageInfo, Orientation, ReadInfoOptions, decode, encode, format_support, read_info,
};
pub use error::{CompareInput, Dimensions, ImageError, Operation};
pub use io::{ImageInput, ImageOutput, LoadedImage, OutputImage};
pub use raw::{MAX_DIMENSION, PixelFormat, RawImage, RawImageRef, Rect};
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

    #[test]
    fn detects_formats() {
        let cases: &[(&[u8], ImageFormat)] = &[
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", ImageFormat::Png),
            (b"\xff\xd8\xff\xe0\0\x10JFIF\0", ImageFormat::Jpeg),
            (b"GIF89a\x01\0\x01\0", ImageFormat::Gif),
            (b"RIFF\x1a\0\0\0WEBPVP8L", ImageFormat::Webp),
            (b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf", ImageFormat::Avif),
            (b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic", ImageFormat::Heic),
            (b"\xff\x0a\xfa\x7f", ImageFormat::JpegXl),
            (JPEG_XL_CONTAINER, ImageFormat::JpegXl),
            (b"II*\0\x08\0\0\0", ImageFormat::Tiff),
            (b"MM\0+\0\x08\0\0", ImageFormat::Tiff),
            (
                b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
                ImageFormat::Bmp,
            ),
            (b"\0\0\x01\0\x01\0\x10\x10", ImageFormat::Ico),
            (b"qoif\0\0\0\x01\0\0\0\x01\x04\0", ImageFormat::Qoi),
        ];
        for (data, format) in cases {
            assert_eq!(detect(data), Some(*format), "{format}");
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
