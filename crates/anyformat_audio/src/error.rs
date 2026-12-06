//! The error type of the audio API.

use std::fmt;

use crate::AudioFormat;

/// An error of the audio API.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AudioError {
    /// The format is unknown, has no implementation of the operation, or is
    /// not in the list of allowed formats.
    UnsupportedFormat {
        /// The detected format, or `None` when the format is unknown.
        format: Option<AudioFormat>,
    },
    /// The data is not a valid file of its format.
    Decode {
        /// The format of the file.
        format: AudioFormat,
        /// A description of the problem.
        message: String,
    },
    /// A tag or a picture is larger than the limit allows.
    Limit {
        /// The format of the file.
        format: AudioFormat,
        /// The size of the tag or the picture in bytes.
        size: u64,
        /// The maximum size in bytes.
        max_tag_bytes: u64,
    },
}

impl AudioError {
    /// Returns the stable error code that the Node.js binding uses, for
    /// example `"ERR_AUDIO_DECODE"`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedFormat { .. } => "ERR_UNSUPPORTED_FORMAT",
            Self::Decode { .. } => "ERR_AUDIO_DECODE",
            Self::Limit { .. } => "ERR_AUDIO_LIMIT",
        }
    }

    /// Returns the format that the error is about, when there is one.
    pub fn format(&self) -> Option<AudioFormat> {
        match self {
            Self::UnsupportedFormat { format } => *format,
            Self::Decode { format, .. } | Self::Limit { format, .. } => Some(*format),
        }
    }

    pub(crate) fn decode(format: AudioFormat, message: impl Into<String>) -> Self {
        Self::Decode {
            format,
            message: message.into(),
        }
    }
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat { format: None } => {
                f.write_str("the data is not a file of a known audio format")
            }
            Self::UnsupportedFormat {
                format: Some(format),
            } => write!(
                f,
                "cannot read the info of {format} files, or {format} is not an allowed format"
            ),
            Self::Decode { format, message } => write!(f, "invalid {format} file: {message}"),
            Self::Limit {
                format,
                size,
                max_tag_bytes,
            } => write!(
                f,
                "the {format} file has a tag or a picture of {size} bytes, more than the limit of \
                 {max_tag_bytes} bytes"
            ),
        }
    }
}

impl std::error::Error for AudioError {}
