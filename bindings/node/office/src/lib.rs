//! Node.js binding for the office family of `anyformat`.

#![deny(clippy::all)]

use anyformat::office::OfficeFormat;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"docx"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<OfficeFormat> for DetectedFormat {
    fn from(format: OfficeFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the office document format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi]
pub fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::office::detect(data).map(DetectedFormat::from)
}

/// Returns the identifiers of every format that `detect` can return.
#[napi]
pub fn supported_formats() -> Vec<&'static str> {
    OfficeFormat::ALL
        .iter()
        .copied()
        .map(OfficeFormat::as_str)
        .collect()
}
