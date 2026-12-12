//! High-performance image format processing.
//!
//! The crate reads PNG, JPEG, GIF, WebP, and QOI metadata, decodes and encodes
//! PNG and JPEG images, compares images pixel by pixel, calculates the structural
//! similarity (SSIM) of images, resizes and crops images, and computes
//! perceptual hashes. The `anyfiles` crate detects image formats
//! (`anyfiles::image`) and defines [`ImageFormat`].

#![deny(unsafe_code)]

mod codec;
mod color;
pub mod compare;
mod error;
pub mod hash;
mod headers;
mod io;
pub mod jpeg;
mod orientation;
pub mod palette;
mod par;
pub mod png;
mod raw;
mod simd;
pub mod ssim;
mod transform;
mod zlib;

use anyfiles::image::{ImageFormat, detect, detect_prefix_len};

pub use codec::{
    DEFAULT_MAX_PIXELS, DecodeOptions, DecodedImage, EncodeOptions, FormatDetails, FormatSupport,
    ImageInfo, Orientation, ReadInfoOptions, decode, decode_file, decode_source, encode,
    encode_indexed, format_support, read_info, read_info_file, read_info_source,
};
pub use error::{CompareInput, Dimensions, ImageError, Operation};
pub use io::{ImageInput, ImageOutput, LoadedImage, OutputImage};
pub use raw::{MAX_DIMENSION, PixelFormat, RawImage, RawImageRef, Rect};
pub use transform::{
    ResizeFilter, ResizeFit, ResizeOptions, alpha_bounds, crop, resize, resize_dimensions,
};

#[cfg(test)]
mod tests {
    use std::io;

    use anyfiles::source::{ByteSource, CountingSource, MAX_PREFIX_LEN};

    use super::*;

    /// A large input whose bytes after `prefix` are zeros.
    struct ZeroPadded {
        prefix: Vec<u8>,
        len: u64,
    }

    impl ByteSource for ZeroPadded {
        fn len(&self) -> u64 {
            self.len
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let n = usize::try_from(self.len.saturating_sub(offset))
                .unwrap_or(usize::MAX)
                .min(buf.len());
            for (i, byte) in buf[..n].iter_mut().enumerate() {
                *byte = usize::try_from(offset)
                    .ok()
                    .and_then(|offset| self.prefix.get(offset + i))
                    .copied()
                    .unwrap_or(0);
            }
            Ok(n)
        }
    }

    /// The bytes of a small PNG file before its first `IDAT` chunk.
    fn png_before_idat() -> Vec<u8> {
        let image = RawImage::new(3, 2, PixelFormat::Rgba8, vec![7; 24]).unwrap();
        let options = EncodeOptions::Png(png::PngEncodeOptions::default());
        let mut data = encode(image.as_ref(), &options).unwrap();
        let idat = data
            .windows(4)
            .position(|window| window == b"IDAT")
            .unwrap();
        data.truncate(idat - 4);
        data
    }

    #[test]
    fn limits_reads_of_png_chunks() {
        // An ancillary chunk of 2 GiB before the image data, in a 4 GiB input.
        let mut prefix = png_before_idat();
        prefix.extend_from_slice(&0x8000_0000u32.to_be_bytes());
        prefix.extend_from_slice(b"teSt");
        let mut source = CountingSource::new(ZeroPadded {
            prefix,
            len: 4 << 30,
        });
        let result = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert!(
            matches!(result, Err(ImageError::Decode { .. })),
            "{result:?}"
        );
        assert!(source.end() <= MAX_PREFIX_LEN as u64, "{}", source.end());

        // A chunk that ends before the limit is read.
        let mut prefix = png_before_idat();
        let len = prefix.len();
        prefix.extend_from_slice(&1000u32.to_be_bytes());
        prefix.extend_from_slice(b"teSt");
        let mut source = CountingSource::new(ZeroPadded {
            prefix,
            len: 4 << 30,
        });
        // The zeros after the chunk are a chunk with an invalid type, so the
        // result is an error.
        let result = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert!(result.is_err());
        assert_eq!(source.end(), (len + 8 + 1000 + 4 + 8) as u64);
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

    #[test]
    fn decode_source_rejects_formats_before_the_whole_read() {
        let gif = b"GIF89a\x01\0\x01\0".to_vec();
        let mut source = CountingSource::new(ZeroPadded {
            prefix: gif,
            len: 4 << 30,
        });
        let result = decode_source(&mut source, &DecodeOptions::default()).unwrap();
        assert_eq!(
            result,
            Err(ImageError::UnsupportedFormat {
                format: Some(ImageFormat::Gif),
                operation: Operation::Decode,
            })
        );
        assert!(source.end() <= 64, "{}", source.end());

        let mut source = CountingSource::new(ZeroPadded {
            prefix: png_before_idat(),
            len: 4 << 30,
        });
        let options = DecodeOptions {
            formats: Some(vec![ImageFormat::Jpeg]),
            ..DecodeOptions::default()
        };
        let result = decode_source(&mut source, &options).unwrap();
        assert_eq!(
            result,
            Err(ImageError::UnsupportedFormat {
                format: Some(ImageFormat::Png),
                operation: Operation::Decode,
            })
        );
        assert!(source.end() <= 64, "{}", source.end());
    }

    #[test]
    fn decode_source_checks_the_pixel_limit_before_the_whole_read() {
        let image = RawImage::new(3, 2, PixelFormat::Rgba8, vec![7; 24]).unwrap();
        for options in [
            EncodeOptions::Png(png::PngEncodeOptions::default()),
            EncodeOptions::Jpeg(jpeg::JpegEncodeOptions::default()),
        ] {
            let data = encode(image.as_ref(), &options).unwrap();
            // The bytes of the file, and zeros to 64 MiB.
            let mut source = CountingSource::new(ZeroPadded {
                prefix: data.clone(),
                len: 64 << 20,
            });
            let limited = DecodeOptions {
                max_pixels: 5,
                ..DecodeOptions::default()
            };
            let result = decode_source(&mut source, &limited).unwrap();
            assert_eq!(result, decode(&data, &limited));
            assert!(
                matches!(result, Err(ImageError::Limit { max_pixels: 5, .. })),
                "{result:?}"
            );
            assert!(source.end() <= data.len() as u64, "{}", source.end());

            // An image in the limit gives the result of `decode`.
            let in_limit = DecodeOptions {
                max_pixels: 6,
                ..DecodeOptions::default()
            };
            let result = decode_source(&mut data.as_slice(), &in_limit).unwrap();
            assert_eq!(result, decode(&data, &in_limit));
            assert!(result.is_ok());
        }
    }
}
