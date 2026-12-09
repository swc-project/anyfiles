//! The error type of the video API.

use std::fmt;

use anyfiles::Format;

use crate::VideoFormat;

/// An error of the video API.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VideoError {
    /// The format is unknown, cannot be read, or is not in the list of
    /// allowed formats.
    UnsupportedFormat {
        /// The video format of the file, when it is a video file.
        format: Option<VideoFormat>,
        /// What `anyfiles::detect` found for the file, for example an MP3
        /// or a PNG file. `None` when the format is unknown.
        detected: Option<Format>,
    },
    /// A container header is not valid.
    Decode {
        /// The format of the file.
        format: VideoFormat,
        /// A description of the problem.
        message: String,
    },
    /// A header is larger than `max_header_bytes`, or the file has more
    /// streams, chapters, or tags than the limits allow.
    Limit {
        /// The format of the file.
        format: VideoFormat,
        /// A description of the limit.
        message: String,
    },
}

impl VideoError {
    /// Returns the stable error code that the Node.js binding uses, for
    /// example `"ERR_VIDEO_DECODE"`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedFormat { .. } => "ERR_UNSUPPORTED_FORMAT",
            Self::Decode { .. } => "ERR_VIDEO_DECODE",
            Self::Limit { .. } => "ERR_VIDEO_LIMIT",
        }
    }

    /// Returns the format that the error is about, when there is one.
    pub fn format(&self) -> Option<VideoFormat> {
        match self {
            Self::UnsupportedFormat { format, .. } => *format,
            Self::Decode { format, .. } | Self::Limit { format, .. } => Some(*format),
        }
    }

    /// Returns what `anyfiles::detect` found for a file that the function
    /// cannot read, or `None`.
    pub fn detected(&self) -> Option<Format> {
        match self {
            Self::UnsupportedFormat { detected, .. } => *detected,
            _ => None,
        }
    }

    pub(crate) fn decode(format: VideoFormat, message: impl Into<String>) -> Self {
        Self::Decode {
            format,
            message: message.into(),
        }
    }

    pub(crate) fn limit(format: VideoFormat, message: impl Into<String>) -> Self {
        Self::Limit {
            format,
            message: message.into(),
        }
    }
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat {
                format: None,
                detected: None,
            } => f.write_str("the data is not a file of a known video format"),
            Self::UnsupportedFormat {
                format: None,
                detected: Some(detected),
            } => write!(
                f,
                "the data is a {} file ({} family), not a video file",
                detected.as_str(),
                detected.family()
            ),
            Self::UnsupportedFormat {
                format: Some(format),
                ..
            } => write!(
                f,
                "cannot read the info of {format} files, or {format} is not an allowed format"
            ),
            Self::Decode { format, message } => write!(f, "invalid {format} file: {message}"),
            Self::Limit { format, message } => {
                write!(f, "the {format} file is too large: {message}")
            }
        }
    }
}

impl std::error::Error for VideoError {}
