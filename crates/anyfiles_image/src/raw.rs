//! Decoded images in memory.

use crate::error::{Dimensions, ImageError};

/// The largest width or height of an image.
pub const MAX_DIMENSION: u32 = i32::MAX as u32;

/// The layout of the pixels of a raw image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelFormat {
    /// 8-bit RGBA, non-premultiplied, row-major, with no padding
    /// between rows.
    #[default]
    Rgba8,
}

impl PixelFormat {
    /// Every pixel format.
    pub const ALL: &'static [PixelFormat] = &[PixelFormat::Rgba8];

    /// Returns the stable lowercase identifier of the pixel format, for
    /// example `"rgba8"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba8 => "rgba8",
        }
    }

    /// Returns the pixel format with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|format| format.as_str() == name)
    }

    /// Returns the number of bytes of one pixel.
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8 => 4,
        }
    }
}

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// Returns the length in bytes of the pixel data of an image.
pub(crate) fn data_len(
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
) -> Result<usize, ImageError> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(ImageError::invalid_image(format!(
            "the dimensions {width}x{height} are not valid; each must be from 1 to {MAX_DIMENSION}"
        )));
    }
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(pixel_format.bytes_per_pixel()))
        .ok_or_else(|| {
            ImageError::invalid_image(format!("the image {width}x{height} is too large"))
        })
}

/// Makes an empty vector with space for the pixel data of an image. Returns
/// an error, and does not abort, when the memory is not available.
pub(crate) fn alloc_data(
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
) -> Result<Vec<u8>, ImageError> {
    let len = data_len(width, height, pixel_format)?;
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|_| {
        ImageError::invalid_image(format!(
            "cannot allocate {len} bytes for a {width}x{height} image"
        ))
    })?;
    Ok(data)
}

fn check_data(
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    len: usize,
) -> Result<(), ImageError> {
    let expected = data_len(width, height, pixel_format)?;
    if len != expected {
        return Err(ImageError::invalid_image(format!(
            "the data of a {width}x{height} {} image must have {expected} bytes, not {len}",
            pixel_format.as_str()
        )));
    }
    Ok(())
}

/// An owned raw image: pixels in memory, not an encoded file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawImage {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Vec<u8>,
}

impl RawImage {
    /// Makes a raw image. Checks the dimensions and the length of `data`.
    pub fn new(
        width: u32,
        height: u32,
        pixel_format: PixelFormat,
        data: Vec<u8>,
    ) -> Result<Self, ImageError> {
        check_data(width, height, pixel_format, data.len())?;
        Ok(Self {
            width,
            height,
            pixel_format,
            data,
        })
    }

    /// Makes an image with all bytes set to zero (transparent black for
    /// `Rgba8`). Returns an error, and does not abort, when the memory is not
    /// available.
    pub fn zeroed(width: u32, height: u32, pixel_format: PixelFormat) -> Result<Self, ImageError> {
        let len = data_len(width, height, pixel_format)?;
        let mut data = alloc_data(width, height, pixel_format)?;
        data.resize(len, 0);
        Ok(Self {
            width,
            height,
            pixel_format,
            data,
        })
    }

    /// The width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The width and the height.
    pub const fn dimensions(&self) -> Dimensions {
        Dimensions {
            width: self.width,
            height: self.height,
        }
    }

    /// The layout of the pixels.
    pub const fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }

    /// The pixel data.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The pixel data, for changes in place.
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Returns the pixel data and drops the other fields.
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }

    /// Borrows the image.
    pub fn as_ref(&self) -> RawImageRef<'_> {
        RawImageRef {
            width: self.width,
            height: self.height,
            pixel_format: self.pixel_format,
            data: &self.data,
        }
    }
}

/// A borrowed raw image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawImageRef<'a> {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: &'a [u8],
}

impl<'a> RawImageRef<'a> {
    /// Borrows pixel data as a raw image. Checks the dimensions and the
    /// length of `data`.
    pub fn new(
        width: u32,
        height: u32,
        pixel_format: PixelFormat,
        data: &'a [u8],
    ) -> Result<Self, ImageError> {
        check_data(width, height, pixel_format, data.len())?;
        Ok(Self {
            width,
            height,
            pixel_format,
            data,
        })
    }

    /// The width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The width and the height.
    pub const fn dimensions(&self) -> Dimensions {
        Dimensions {
            width: self.width,
            height: self.height,
        }
    }

    /// The layout of the pixels.
    pub const fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }

    /// The pixel data.
    pub const fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Copies the image.
    pub fn to_owned(&self) -> RawImage {
        RawImage {
            width: self.width,
            height: self.height,
            pixel_format: self.pixel_format,
            data: self.data.to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_data_length() {
        assert!(RawImageRef::new(2, 2, PixelFormat::Rgba8, &[0; 16]).is_ok());
        assert!(matches!(
            RawImageRef::new(2, 2, PixelFormat::Rgba8, &[0; 15]),
            Err(ImageError::InvalidImage { .. })
        ));
        assert!(matches!(
            RawImage::new(0, 2, PixelFormat::Rgba8, Vec::new()),
            Err(ImageError::InvalidImage { .. })
        ));
        assert!(matches!(
            RawImage::zeroed(MAX_DIMENSION + 1, 1, PixelFormat::Rgba8),
            Err(ImageError::InvalidImage { .. })
        ));
    }

    #[test]
    fn makes_zeroed_images() {
        let image = RawImage::zeroed(3, 2, PixelFormat::Rgba8).unwrap();
        assert_eq!(
            image.dimensions(),
            Dimensions {
                width: 3,
                height: 2
            }
        );
        assert_eq!(image.data(), &[0; 24]);
        // The memory cannot be allocated: the size is larger than
        // `isize::MAX` bytes.
        assert!(matches!(
            RawImage::zeroed(MAX_DIMENSION, MAX_DIMENSION, PixelFormat::Rgba8),
            Err(ImageError::InvalidImage { .. })
        ));
    }

    #[test]
    fn names_pixel_formats() {
        assert_eq!(PixelFormat::from_name("rgba8"), Some(PixelFormat::Rgba8));
        assert_eq!(PixelFormat::from_name("rgb8"), None);
    }
}
