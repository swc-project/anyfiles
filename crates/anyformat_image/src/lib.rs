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

use anyformat::image::{ImageFormat, detect};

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
