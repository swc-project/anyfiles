//! The inputs and outputs of the functions that take an image and make an
//! image: a raw image or an encoded file.

use crate::codec::{DecodeOptions, EncodeOptions, decode, encode};
use crate::error::{CompareInput, ImageError};
use crate::parallel::join;
use crate::raw::{RawImage, RawImageRef};

/// An input image: a raw image or an encoded file.
#[derive(Clone, Copy, Debug)]
pub enum ImageInput<'a> {
    /// A raw image.
    Raw(RawImageRef<'a>),
    /// An encoded file in any format that [`decode`] supports.
    Encoded(&'a [u8]),
}

impl<'a> ImageInput<'a> {
    /// Returns the pixels of the input. Decodes an encoded file with
    /// `options`, and borrows a raw image.
    pub fn load(self, options: &DecodeOptions) -> Result<LoadedImage<'a>, ImageError> {
        match self {
            Self::Raw(image) => Ok(LoadedImage::Borrowed(image)),
            Self::Encoded(data) => Ok(LoadedImage::Owned(decode(data, options)?.image)),
        }
    }

    /// Returns the pixels of the two inputs of a comparison, `a` and `b`.
    /// Decodes the encoded files in parallel. An error says which input it
    /// comes from.
    pub fn load_pair(
        a: Self,
        b: Self,
        options: &DecodeOptions,
    ) -> Result<(LoadedImage<'a>, LoadedImage<'a>), ImageError> {
        let (a, b) = join(|| a.load(options), || b.load(options));
        let a = a.map_err(|error| error.in_input(CompareInput::A))?;
        let b = b.map_err(|error| error.in_input(CompareInput::B))?;
        Ok((a, b))
    }
}

/// The pixels of an [`ImageInput`].
#[derive(Clone, Debug)]
pub enum LoadedImage<'a> {
    /// The raw image of the input.
    Borrowed(RawImageRef<'a>),
    /// The decoded pixels of an encoded file.
    Owned(RawImage),
}

impl LoadedImage<'_> {
    /// Borrows the image.
    pub fn image(&self) -> RawImageRef<'_> {
        match self {
            Self::Borrowed(image) => *image,
            Self::Owned(image) => image.as_ref(),
        }
    }
}

/// The output of a function that makes an image.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageOutput {
    /// A raw image.
    #[default]
    Raw,
    /// An encoded file.
    Encoded(EncodeOptions),
}

impl ImageOutput {
    /// Makes the output from an image. Encodes the image when the output is
    /// an encoded file.
    pub fn write(&self, image: RawImage) -> Result<OutputImage, ImageError> {
        match self {
            Self::Raw => Ok(OutputImage::Raw(image)),
            Self::Encoded(options) => Ok(OutputImage::Encoded(encode(image.as_ref(), options)?)),
        }
    }
}

/// An image that a function made, in the form that [`ImageOutput`] selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputImage {
    /// A raw image.
    Raw(RawImage),
    /// An encoded file.
    Encoded(Vec<u8>),
}
