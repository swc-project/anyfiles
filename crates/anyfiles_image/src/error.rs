//! The error type of the image API.

use std::fmt;

use crate::ImageFormat;

/// An operation on an encoded image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operation {
    /// Read the header and the metadata.
    ReadInfo,
    /// Decode the pixels.
    Decode,
    /// Encode the pixels.
    Encode,
}

impl Operation {
    /// Returns a lowercase name of the operation for error messages.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadInfo => "read info",
            Self::Decode => "decode",
            Self::Encode => "encode",
        }
    }
}

/// The width and the height of an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Dimensions {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
}

impl fmt::Display for Dimensions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

/// One of the two inputs of a comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompareInput {
    /// The first input, `a`.
    A,
    /// The second input, `b`.
    B,
}

impl CompareInput {
    /// Returns the name of the argument: `"a"` or `"b"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }
}

/// An error of the image API.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImageError {
    /// The format is unknown, has no implementation of the operation, or is
    /// not in the list of allowed formats.
    UnsupportedFormat {
        /// The detected format, or `None` when the format is unknown.
        format: Option<ImageFormat>,
        /// The operation that failed.
        operation: Operation,
    },
    /// The data is not a valid file of its format.
    Decode {
        /// The format of the file.
        format: ImageFormat,
        /// A description of the problem.
        message: String,
    },
    /// The encoder cannot encode the image.
    Encode {
        /// The format of the output.
        format: ImageFormat,
        /// A description of the problem.
        message: String,
    },
    /// The image has more pixels than the limit allows.
    Limit {
        /// The format of the file.
        format: ImageFormat,
        /// The dimensions of the image.
        dimensions: Dimensions,
        /// The maximum number of pixels.
        max_pixels: u64,
    },
    /// The dimensions or the pixel data of a raw image are not valid.
    InvalidImage {
        /// A description of the problem.
        message: String,
    },
    /// Two images that must have the same dimensions have different
    /// dimensions.
    SizeMismatch {
        /// The dimensions of the first image.
        expected: Dimensions,
        /// The dimensions of the second image.
        actual: Dimensions,
    },
    /// An option has a value that is not valid.
    InvalidArgument {
        /// A description of the problem.
        message: String,
    },
    /// An error that one input of a comparison caused, for example a file
    /// that is not valid. [`code`](Self::code) and [`format`](Self::format)
    /// are the values of the inner error.
    Input {
        /// The input that caused the error.
        input: CompareInput,
        /// The error.
        error: Box<ImageError>,
    },
    /// An error that one image of a list of images caused, for example a
    /// file that is not valid. [`code`](Self::code) and
    /// [`format`](Self::format) are the values of the inner error.
    InImage {
        /// The position of the image in the list, from 0.
        index: usize,
        /// The error.
        error: Box<ImageError>,
    },
    /// An operation needs more memory than its limit, for example the
    /// tables of Wu's quantizer.
    MemoryLimit {
        /// A description of the problem.
        message: String,
    },
    /// The quality of a quantized image is less than the minimum.
    Quality {
        /// The quality that the result reached, from 0 to 100.
        quality: f64,
        /// The minimum quality, from 0 to 100.
        min: f64,
    },
}

impl ImageError {
    /// Returns the stable error code that the Node.js binding uses, for
    /// example `"ERR_IMAGE_DECODE"`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Input { error, .. } | Self::InImage { error, .. } => error.code(),
            Self::UnsupportedFormat { .. } => "ERR_UNSUPPORTED_FORMAT",
            Self::Decode { .. } => "ERR_IMAGE_DECODE",
            Self::Encode { .. } => "ERR_IMAGE_ENCODE",
            Self::Limit { .. } => "ERR_IMAGE_LIMIT",
            Self::InvalidImage { .. } => "ERR_INVALID_IMAGE",
            Self::SizeMismatch { .. } => "ERR_IMAGE_SIZE_MISMATCH",
            Self::InvalidArgument { .. } => "ERR_INVALID_ARG_VALUE",
            Self::MemoryLimit { .. } => "ERR_IMAGE_LIMIT",
            Self::Quality { .. } => "ERR_IMAGE_QUALITY",
        }
    }

    /// Returns the format that the error is about, when there is one.
    pub fn format(&self) -> Option<ImageFormat> {
        match self {
            Self::Input { error, .. } | Self::InImage { error, .. } => error.format(),
            Self::UnsupportedFormat { format, .. } => *format,
            Self::Decode { format, .. }
            | Self::Encode { format, .. }
            | Self::Limit { format, .. } => Some(*format),
            Self::InvalidImage { .. }
            | Self::SizeMismatch { .. }
            | Self::InvalidArgument { .. }
            | Self::MemoryLimit { .. }
            | Self::Quality { .. } => None,
        }
    }

    /// Returns the input of a comparison that caused the error, when the
    /// error is about one input.
    pub const fn input(&self) -> Option<CompareInput> {
        match self {
            Self::Input { input, .. } => Some(*input),
            _ => None,
        }
    }

    /// Returns the position of the image in a list of images that caused
    /// the error, when the error is about one image of a list.
    pub const fn index(&self) -> Option<usize> {
        match self {
            Self::InImage { index, .. } => Some(*index),
            _ => None,
        }
    }

    /// Returns the error without the input of a comparison and without the
    /// position of an image in a list.
    pub fn without_input(&self) -> &Self {
        match self {
            Self::Input { error, .. } | Self::InImage { error, .. } => error.without_input(),
            _ => self,
        }
    }

    pub(crate) fn in_image(self, index: usize) -> Self {
        Self::InImage {
            index,
            error: Box::new(self),
        }
    }

    pub(crate) fn in_input(self, input: CompareInput) -> Self {
        Self::Input {
            input,
            error: Box::new(self),
        }
    }

    pub(crate) fn invalid_argument(message: impl Into<String>) -> Self {
        Self::InvalidArgument {
            message: message.into(),
        }
    }

    pub(crate) fn invalid_image(message: impl Into<String>) -> Self {
        Self::InvalidImage {
            message: message.into(),
        }
    }
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat {
                format: None,
                operation,
            } => write!(f, "cannot {}: unknown image format", operation.as_str()),
            Self::UnsupportedFormat {
                format: Some(format),
                operation,
            } => write!(
                f,
                "cannot {}: the format {format} is not supported or not allowed",
                operation.as_str()
            ),
            Self::Decode { format, message } => write!(f, "invalid {format} file: {message}"),
            Self::Encode { format, message } => write!(f, "cannot encode {format}: {message}"),
            Self::Limit {
                format,
                dimensions,
                max_pixels,
            } => write!(
                f,
                "the {format} image is {dimensions}, which is more than {max_pixels} pixels"
            ),
            Self::InvalidImage { message } => write!(f, "invalid image: {message}"),
            Self::SizeMismatch { expected, actual } => write!(
                f,
                "the images have different dimensions: a is {expected}, b is {actual}"
            ),
            Self::InvalidArgument { message } => f.write_str(message),
            Self::Input { input, error } => write!(f, "input {}: {error}", input.as_str()),
            Self::InImage { index, error } => write!(f, "image {index}: {error}"),
            Self::MemoryLimit { message } => f.write_str(message),
            Self::Quality { quality, min } => write!(
                f,
                "the quality {} of the result is less than the minimum {}",
                format_f64_fixed2(*quality),
                format_f64(*min)
            ),
        }
    }
}

impl std::error::Error for ImageError {}

/// Formats a floating-point value for an error message without linking
/// `core::fmt::float`.
#[cold]
#[inline(never)]
pub(crate) fn format_f64(value: f64) -> String {
    use std::fmt::Write;
    if value.is_nan() {
        return "NaN".to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    let abs = value.abs();
    if abs == 0.0 {
        return format!("{sign}0");
    }
    if abs.fract() == 0.0 && abs < ((1u64 << 53) as f64) {
        return format!("{sign}{}", abs as u64);
    }
    let mut out = String::from(sign);
    let (mantissa, exp) = if (1e-4..1e9).contains(&abs) {
        (abs, None)
    } else {
        let mut m = abs;
        let mut e = 0i32;
        while m >= 10.0 {
            m /= 10.0;
            e += 1;
        }
        while m < 1.0 {
            m *= 10.0;
            e -= 1;
        }
        (m, Some(e))
    };
    const SCALE: u64 = 1_000_000_000;
    let scaled = (mantissa * SCALE as f64).round() as u64;
    let int_part = scaled / SCALE;
    let mut frac = scaled % SCALE;
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        let mut digits = 9usize;
        while frac.is_multiple_of(10) {
            frac /= 10;
            digits -= 1;
        }
        let _ = write!(out, ".{frac:0digits$}");
    }
    if let Some(e) = exp {
        let _ = write!(out, "e{e}");
    }
    out
}

/// Formats a floating-point value with 2 decimal places (`{value:.2}`) without
/// linking `core::fmt::float`.
#[cold]
#[inline(never)]
fn format_f64_fixed2(value: f64) -> String {
    if !value.is_finite() {
        return format_f64(value);
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let abs = value.abs();
    if abs >= 1e16 {
        return format_f64(value);
    }
    let scaled = (abs * 100.0).round_ties_even() as u64;
    format!("{sign}{}.{:02}", scaled / 100, scaled % 100)
}
