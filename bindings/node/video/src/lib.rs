//! Node.js binding for the video family of `anyformat`.

#![deny(clippy::all)]

use anyformat::video::VideoFormat;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp4"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<VideoFormat> for DetectedFormat {
    fn from(format: VideoFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the video format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi]
pub fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::video::detect(data).map(DetectedFormat::from)
}

/// Returns the identifiers of every format that `detect` can return.
#[napi]
pub fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
}
