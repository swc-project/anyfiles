//! High-performance image format processing.
//!
//! The crate reads the metadata of images, decodes and encodes them,
//! compares images pixel by pixel, and resizes and crops images. The
//! `anyformat` crate detects image formats (`anyformat::image`) and defines
//! [`ImageFormat`].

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

use anyformat::image::{ImageFormat, detect, detect_prefix_len};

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

#[cfg(test)]
mod tests {
    use anyformat::source::CountingSource;

    use super::*;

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
}
