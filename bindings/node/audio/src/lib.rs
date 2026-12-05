//! Node.js binding for the audio family of `anyformat`.

#![deny(clippy::all)]

use anyformat::audio::AudioFormat;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp3"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<AudioFormat> for DetectedFormat {
    fn from(format: AudioFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the audio format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi]
pub fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::audio::detect(data).map(DetectedFormat::from)
}

/// Returns the identifiers of every format that `detect` can return.
#[napi]
pub fn supported_formats() -> Vec<&'static str> {
    AudioFormat::ALL
        .iter()
        .copied()
        .map(AudioFormat::as_str)
        .collect()
}
