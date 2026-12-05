//! Node.js binding for the font family of `anyformat`.

#![deny(clippy::all)]

use anyformat::font::FontFormat;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"woff2"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<FontFormat> for DetectedFormat {
    fn from(format: FontFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the font format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi]
pub fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::font::detect(data).map(DetectedFormat::from)
}

/// Returns the identifiers of every format that `detect` can return.
#[napi]
pub fn supported_formats() -> Vec<&'static str> {
    FontFormat::ALL
        .iter()
        .copied()
        .map(FontFormat::as_str)
        .collect()
}
