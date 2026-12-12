//! Format-independent entry points: read info, decode, and encode.

use std::io;
use std::path::Path;

use anyfiles::source::{ByteSource, FileSource, read_prefix, read_to};

use crate::error::{Dimensions, ImageError, Operation};
use crate::jpeg::{JpegDetails, JpegEncodeOptions};
use crate::palette::IndexedImage;
use crate::png::{PngDecodeOptions, PngDetails, PngEncodeOptions};
use crate::raw::{PixelFormat, RawImage, RawImageRef};
use crate::{ImageFormat, detect, detect_prefix_len};

/// Which operations are available for a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FormatSupport {
    /// The format.
    pub format: ImageFormat,
    /// `read_info` can read files of the format.
    pub read_info: bool,
    /// `decode` can decode files of the format.
    pub decode: bool,
    /// `encode` can encode files of the format.
    pub encode: bool,
}

/// Returns the operations that are available for `format`.
pub const fn format_support(format: ImageFormat) -> FormatSupport {
    let supported = matches!(format, ImageFormat::Png | ImageFormat::Jpeg);
    FormatSupport {
        format,
        read_info: supported
            || matches!(
                format,
                ImageFormat::Gif | ImageFormat::Webp | ImageFormat::Qoi
            ),
        decode: supported,
        encode: supported,
    }
}

/// The fields of [`ImageInfo`] that only one format has.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum FormatDetails {
    /// The fields of a PNG file.
    Png(PngDetails),
    /// The fields of a JPEG file.
    Jpeg(JpegDetails),
    /// Only the common fields are available.
    Other,
}

/// The header and the metadata of an encoded image.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ImageInfo {
    /// The format of the file.
    pub format: ImageFormat,
    /// The width that the file stores, before the orientation is applied.
    pub width: u32,
    /// The height that the file stores, before the orientation is applied.
    pub height: u32,
    /// The image has an alpha channel or a transparency flag.
    pub has_alpha: bool,
    /// The number of frames, pages, or sub-images. 1 for a still image.
    pub frame_count: u32,
    /// The EXIF orientation from 1 to 8. 1 when the file has no orientation.
    pub orientation: u8,
    /// The file contains an ICC profile.
    pub has_icc_profile: bool,
    /// The fields that only this format has.
    pub details: FormatDetails,
}

impl ImageInfo {
    /// The width and the height that the file stores.
    pub const fn dimensions(&self) -> Dimensions {
        Dimensions {
            width: self.width,
            height: self.height,
        }
    }
}

/// Options of [`read_info`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadInfoOptions {
    /// Accept only these formats. `None` accepts every format.
    pub formats: Option<Vec<ImageFormat>>,
}

/// What the decoder does with the EXIF orientation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Rotate and flip the pixels as the orientation tells, as browsers do.
    #[default]
    Apply,
    /// Return the pixels as the file stores them.
    Ignore,
}

impl Orientation {
    /// Every value.
    pub const ALL: &'static [Self] = &[Self::Apply, Self::Ignore];

    /// Returns the identifier of the value, for example `"apply"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Apply => "apply",
            Self::Ignore => "ignore",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "apply" => Some(Self::Apply),
            "ignore" => Some(Self::Ignore),
            _ => None,
        }
    }
}

/// The default value of [`DecodeOptions::max_pixels`]: 16384 * 16384.
pub const DEFAULT_MAX_PIXELS: u64 = 16384 * 16384;

/// Options of [`decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DecodeOptions {
    /// Accept only these formats. `None` accepts every format that has a
    /// decoder.
    pub formats: Option<Vec<ImageFormat>>,
    /// The maximum value of width * height.
    pub max_pixels: u64,
    /// What the decoder does with the EXIF orientation.
    pub orientation: Orientation,
    /// The pixel format of the output.
    pub pixel_format: PixelFormat,
    /// Options for PNG files.
    pub png: PngDecodeOptions,
}

impl Default for DecodeOptions {
    fn default() -> Self {
        Self {
            formats: None,
            max_pixels: DEFAULT_MAX_PIXELS,
            orientation: Orientation::Apply,
            pixel_format: PixelFormat::Rgba8,
            png: PngDecodeOptions::default(),
        }
    }
}

/// A decoded image and the metadata of its file.
#[derive(Clone, Debug, PartialEq)]
pub struct DecodedImage {
    /// The pixels.
    pub image: RawImage,
    /// The metadata of the file.
    pub info: ImageInfo,
}

/// Options of [`encode`]. The variant selects the output format.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EncodeOptions {
    /// Encode a PNG file.
    Png(PngEncodeOptions),
    /// Encode a JPEG file.
    Jpeg(JpegEncodeOptions),
}

impl EncodeOptions {
    /// The output format.
    pub const fn format(&self) -> ImageFormat {
        match self {
            Self::Png(_) => ImageFormat::Png,
            Self::Jpeg(_) => ImageFormat::Jpeg,
        }
    }
}

fn select_format(
    data: &[u8],
    formats: Option<&[ImageFormat]>,
    operation: Operation,
) -> Result<ImageFormat, ImageError> {
    let format = detect(data).ok_or(ImageError::UnsupportedFormat {
        format: None,
        operation,
    })?;
    let support = format_support(format);
    let available = match operation {
        Operation::ReadInfo => support.read_info,
        Operation::Decode => support.decode,
        Operation::Encode => support.encode,
    };
    let allowed = formats.is_none_or(|formats| formats.contains(&format));
    if !available || !allowed {
        return Err(ImageError::UnsupportedFormat {
            format: Some(format),
            operation,
        });
    }
    Ok(format)
}

/// Parses the header and the metadata of an encoded image. Does not
/// decompress the pixel data.
pub fn read_info(data: &[u8], options: &ReadInfoOptions) -> Result<ImageInfo, ImageError> {
    match select_format(data, options.formats.as_deref(), Operation::ReadInfo)? {
        ImageFormat::Png => crate::png::read_info(data),
        ImageFormat::Jpeg => crate::jpeg::read_info(data),
        format @ (ImageFormat::Gif | ImageFormat::Webp | ImageFormat::Qoi) => {
            crate::headers::read(&mut &*data, format, data, u64::MAX).unwrap_or_else(|e| {
                Err(ImageError::Decode {
                    format,
                    message: e.to_string(),
                })
            })
        }
        format => Err(ImageError::UnsupportedFormat {
            format: Some(format),
            operation: Operation::ReadInfo,
        }),
    }
}

/// Parses the header and the metadata of the image in `source`, as
/// [`read_info`] does on the bytes of the whole input.
///
/// Reads only the ranges that [`read_info`] needs. For PNG, the function
/// stops at the header of the first `IDAT` chunk. For JPEG, it stops at the
/// end of the header of the first scan (`SOS`). GIF and WebP require a scan
/// of the block headers to count frames. Reads at most 16 MiB in total.
/// More metadata than this gives a decode error.
/// The outer result has the I/O errors, and the inner result has the errors
/// of [`read_info`].
pub fn read_info_source<S: ByteSource + ?Sized>(
    source: &mut S,
    options: &ReadInfoOptions,
) -> io::Result<Result<ImageInfo, ImageError>> {
    let mut data = read_prefix(source, detect_prefix_len)?;
    // Read the headers only for a format that `read_info` accepts.
    match select_format(&data, options.formats.as_deref(), Operation::ReadInfo) {
        Ok(format @ (ImageFormat::Gif | ImageFormat::Webp | ImageFormat::Qoi)) => {
            let budget = anyfiles::source::MAX_PREFIX_LEN.saturating_sub(data.len());
            return crate::headers::read(source, format, &data, budget as u64);
        }
        Ok(ImageFormat::Png) => crate::png::read_to_image_data(source, &mut data)?,
        Ok(ImageFormat::Jpeg) => crate::jpeg::read_to_scan(source, &mut data)?,
        _ => {}
    }
    Ok(read_info(&data, options))
}

/// Parses the header and the metadata of the image in the file at `path`.
/// See [`read_info_source`].
pub fn read_info_file(
    path: impl AsRef<Path>,
    options: &ReadInfoOptions,
) -> io::Result<Result<ImageInfo, ImageError>> {
    read_info_source(&mut FileSource::open(path)?, options)
}

/// Reads the header of an encoded image and makes the checks of [`decode`]
/// that need only the header: the allowed formats, a decoder for the
/// format, and the pixel limit.
pub(crate) fn read_decode_header(
    data: &[u8],
    options: &DecodeOptions,
) -> Result<ImageInfo, ImageError> {
    let format = select_format(data, options.formats.as_deref(), Operation::Decode)?;
    let info = match format {
        ImageFormat::Png => crate::png::read_header(data, options.png.check_crc),
        _ => read_info(
            data,
            &ReadInfoOptions {
                formats: options.formats.clone(),
            },
        ),
    }?;
    if u64::from(info.width) * u64::from(info.height) > options.max_pixels {
        return Err(ImageError::Limit {
            format: info.format,
            dimensions: info.dimensions(),
            max_pixels: options.max_pixels,
        });
    }
    Ok(info)
}

/// Decodes an encoded image. Detects the format with [`detect`].
pub fn decode(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError> {
    match select_format(data, options.formats.as_deref(), Operation::Decode)? {
        ImageFormat::Png => crate::png::decode(data, options),
        ImageFormat::Jpeg => crate::jpeg::decode(data, options),
        format => Err(ImageError::UnsupportedFormat {
            format: Some(format),
            operation: Operation::Decode,
        }),
    }
}

/// Decodes the image in `source`, as [`decode`] does on the bytes of the
/// whole input.
///
/// Reads the leading bytes that [`detect`] needs first. When the format is
/// not recognized, has no decoder, or is not in `options.formats`, the
/// function returns the error of [`decode`] and does not read the rest of the
/// input. Then it reads the headers, as [`read_info_source`] does. When the
/// image has more pixels than `options.max_pixels`, the function returns the
/// limit error of [`decode`] and does not read the rest of the input. It also
/// returns a JPEG header error early if the prefix is enough to establish
/// the error. The outer result has the I/O errors, and the inner result has
/// the errors of [`decode`].
pub fn decode_source<S: ByteSource + ?Sized>(
    source: &mut S,
    options: &DecodeOptions,
) -> io::Result<Result<DecodedImage, ImageError>> {
    let mut data = read_prefix(source, detect_prefix_len)?;
    match select_format(&data, options.formats.as_deref(), Operation::Decode) {
        Ok(ImageFormat::Png) => {
            crate::png::read_to_image_data(source, &mut data)?;
            if let Err(error @ ImageError::Limit { .. }) = read_decode_header(&data, options) {
                return Ok(Err(error));
            }
        }
        Ok(ImageFormat::Jpeg) => {
            crate::jpeg::read_to_scan(source, &mut data)?;
            let more_data = (data.len() as u64) < source.len();
            if let Err(error) = crate::jpeg::check_decode_header(&data, options, more_data) {
                return Ok(Err(error));
            }
        }
        Ok(_) => {}
        Err(error) => return Ok(Err(error)),
    }
    let Ok(len) = usize::try_from(source.len()) else {
        return Err(io::Error::from(io::ErrorKind::FileTooLarge));
    };
    read_to(source, &mut data, len)?;
    Ok(decode(&data, options))
}

/// Decodes the image in the file at `path`. See [`decode_source`].
pub fn decode_file(
    path: impl AsRef<Path>,
    options: &DecodeOptions,
) -> io::Result<Result<DecodedImage, ImageError>> {
    decode_source(&mut FileSource::open(path)?, options)
}

/// Encodes a raw image in the format that `options` selects.
pub fn encode(image: RawImageRef<'_>, options: &EncodeOptions) -> Result<Vec<u8>, ImageError> {
    match options {
        EncodeOptions::Png(options) => crate::png::encode(image, options),
        EncodeOptions::Jpeg(options) => crate::jpeg::encode(image, options),
    }
}

/// Encodes an indexed image in the format that `options` selects.
///
/// A PNG file is indexed by default
/// ([`PngEncodeColorType::Indexed`](crate::png::PngEncodeColorType::Indexed)) and
/// keeps the palette and its order; another PNG color type and the other
/// formats encode the RGBA pixels, as [`encode`] does.
pub fn encode_indexed(
    image: &IndexedImage,
    options: &EncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    match options {
        EncodeOptions::Png(options) => crate::png::encode_indexed(image, options),
        _ => encode(image.to_raw()?.as_ref(), options),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsupported_formats() {
        let gif = b"GIF89a\x01\0\x01\0";
        assert_eq!(
            decode(gif, &DecodeOptions::default()),
            Err(ImageError::UnsupportedFormat {
                format: Some(ImageFormat::Gif),
                operation: Operation::Decode,
            })
        );
        assert_eq!(
            read_info(b"plain text", &ReadInfoOptions::default()),
            Err(ImageError::UnsupportedFormat {
                format: None,
                operation: Operation::ReadInfo,
            })
        );
    }

    #[test]
    fn honors_the_format_list() {
        let png = b"\x89PNG\r\n\x1a\n";
        let options = DecodeOptions {
            formats: Some(vec![ImageFormat::Jpeg]),
            ..DecodeOptions::default()
        };
        assert_eq!(
            decode(png, &options),
            Err(ImageError::UnsupportedFormat {
                format: Some(ImageFormat::Png),
                operation: Operation::Decode,
            })
        );
    }

    #[test]
    fn reports_format_support() {
        assert!(format_support(ImageFormat::Png).decode);
        assert!(format_support(ImageFormat::Jpeg).decode);
        assert!(format_support(ImageFormat::Jpeg).encode);
        assert!(!format_support(ImageFormat::Gif).decode);
    }
}
