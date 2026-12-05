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

use std::path::Path;

use anyformat_core::source::{ByteSource, FileSource, MAX_PREFIX_LEN, read_prefix};
use anyformat_core::{isobmff::FileType, read_fourcc, read_u16_le, read_u32_be, read_u32_le, riff};

pub use codec::{
    DEFAULT_MAX_PIXELS, DecodeOptions, DecodedImage, EncodeOptions, FormatDetails, FormatSupport,
    ImageInfo, Orientation, ReadInfoOptions, decode, encode, format_support, read_info,
    read_info_file, read_info_source,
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
        Png => ("png", "image/png"),
        /// JPEG (JFIF or Exif).
        Jpeg => ("jpeg", "image/jpeg"),
        /// Graphics Interchange Format.
        Gif => ("gif", "image/gif"),
        /// WebP.
        Webp => ("webp", "image/webp"),
        /// AV1 Image File Format.
        Avif => ("avif", "image/avif"),
        /// High Efficiency Image File Format with HEVC coding.
        Heic => ("heic", "image/heic"),
        /// JPEG XL, as a bare codestream or in an ISO BMFF container.
        JpegXl => ("jxl", "image/jxl"),
        /// Tagged Image File Format, including BigTIFF.
        Tiff => ("tiff", "image/tiff"),
        /// Windows bitmap.
        Bmp => ("bmp", "image/bmp"),
        /// Windows icon.
        Ico => ("ico", "image/vnd.microsoft.icon"),
        /// Quite OK Image Format.
        Qoi => ("qoi", "image/qoi"),
    }
}

const JPEG_XL_CONTAINER: &[u8] = b"\x00\x00\x00\x0cJXL \x0d\x0a\x87\x0a";
const HEIC_BRANDS: [[u8; 4]; 6] = [*b"heic", *b"heix", *b"heim", *b"heis", *b"hevc", *b"hevx"];
const BMP_DIB_HEADER_SIZES: [u32; 7] = [12, 40, 52, 56, 64, 108, 124];

/// The number of leading bytes that [`detect`] needs for a file without an
/// `ftyp` box.
const DETECT_PREFIX_LEN: usize = 64;

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value can grow when more bytes are available.
///
/// The value is 64 bytes, or the size of the `ftyp` box when `data` starts
/// with a longer `ftyp` box. The maximum value is 16 MiB.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    let ftyp_len = match (read_u32_be(data, 0), read_fourcc(data, 4)) {
        (Some(size), Some(box_type)) if &box_type == b"ftyp" => {
            usize::try_from(size).unwrap_or(usize::MAX)
        }
        _ => 0,
    };
    ftyp_len.clamp(DETECT_PREFIX_LEN, MAX_PREFIX_LEN)
}

/// Identifies the image format of `source`. Reads only the leading bytes that
/// [`detect_prefix_len`] asks for.
pub fn detect_source<S: ByteSource + ?Sized>(
    source: &mut S,
) -> std::io::Result<Option<ImageFormat>> {
    Ok(detect(&read_prefix(source, detect_prefix_len)?))
}

/// Identifies the image format of the file at `path`. Reads only the leading
/// bytes that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> std::io::Result<Option<ImageFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Identifies the image format of `data` from its leading bytes.
///
/// The first 64 bytes of a file are enough for most files. A file that
/// starts with an `ftyp` box (AVIF and HEIC) needs the whole box. See
/// [`detect_prefix_len`].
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
    use anyformat_core::source::CountingSource;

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
            assert_eq!(detect_source(&mut &data[..]).unwrap(), Some(*format));
        }
    }

    #[test]
    fn reads_whole_ftyp_box() {
        // `avif` is the 20th compatible brand.
        let mut data = b"\0\0\0\x60ftypmif1\0\0\0\0".to_vec();
        for _ in 0..19 {
            data.extend_from_slice(b"mif1");
        }
        data.extend_from_slice(b"avif");
        assert_eq!(data.len(), 0x60);
        data.resize(4096, 0);
        assert_eq!(detect_prefix_len(&data[..8]), 96);
        assert_eq!(detect_prefix_len(&data), 96);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(ImageFormat::Avif));
        assert_eq!(source.end(), 96);
        assert_eq!(detect(&data[..64]), None);

        // A size that is larger than the limit.
        assert_eq!(
            detect_prefix_len(b"\xff\xff\xff\xffftypmif1"),
            anyformat_core::source::MAX_PREFIX_LEN
        );
    }

    #[test]
    fn reads_only_the_prefix() {
        let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        data.resize(100_000, 0);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(ImageFormat::Png));
        assert_eq!(source.bytes_read(), 64);
    }

    #[test]
    fn reads_info_until_invalid_chunk() {
        let image = RawImage::new(3, 2, PixelFormat::Rgba8, vec![7; 24]).unwrap();
        let options = EncodeOptions::Png(png::PngEncodeOptions::default());
        let mut data = encode(image.as_ref(), &options).unwrap();
        let idat = data
            .windows(4)
            .position(|window| window == b"IDAT")
            .unwrap();
        // Zeros in place of the IDAT chunk: a chunk with an invalid type.
        data.truncate(idat - 4);
        data.resize(1 << 20, 0);
        let expected = read_info(&data, &ReadInfoOptions::default());
        let mut source = CountingSource::new(data.as_slice());
        let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        assert!(source.end() <= 64.max(idat as u64 + 4));
    }

    /// A 4 GiB sparse file whose first bytes are a PNG signature and an IHDR
    /// chunk. Windows does not make a sparse file with `set_len`.
    #[cfg(unix)]
    #[test]
    fn detects_large_sparse_file() {
        use std::io::Write;

        use anyformat_core::source::FileSource;

        let path =
            std::env::temp_dir().join(format!("anyformat-image-sparse-{}.png", std::process::id()));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0")
            .unwrap();
        file.set_len(4 << 30).unwrap();
        drop(file);

        let result = FileSource::open(&path).and_then(|file| {
            let mut source = CountingSource::new(file);
            let format = detect_source(&mut source)?;
            Ok((format, source.bytes_read()))
        });
        let by_path = detect_file(&path);
        std::fs::remove_file(&path).unwrap();
        let (format, bytes_read) = result.unwrap();
        assert_eq!(format, Some(ImageFormat::Png));
        assert!(bytes_read <= 64, "{bytes_read}");
        assert_eq!(by_path.unwrap(), Some(ImageFormat::Png));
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
