//! Node.js binding for `anyformat`.

#![deny(clippy::all)]

use anyformat::{Family, Format};
use napi::{Error, Result, Status};
use napi_derive::napi;

/// A file format identified by `detect`, with its family.
#[napi(object)]
pub struct DetectedFile {
    /// The family of the format, for example `"image"`.
    pub family: String,
    /// The identifier of the format in its family, for example `"png"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
    /// The usual file extensions of the format, without a dot. The first
    /// extension is the most common one.
    pub extensions: Vec<String>,
}

impl From<Format> for DetectedFile {
    fn from(format: Format) -> Self {
        Self {
            family: format.family().as_str().to_owned(),
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
            extensions: format
                .extensions()
                .iter()
                .map(|&extension| extension.to_owned())
                .collect(),
        }
    }
}

/// Identifies the format of `data` from its leading bytes. Tries the
/// families in the order image, video, audio, font, pdf, office, and returns
/// the first match.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi]
pub fn detect(data: &[u8], families: Option<Vec<String>>) -> Result<Option<DetectedFile>> {
    let format = match families {
        None => anyformat::detect(data),
        Some(names) => {
            let families = names
                .iter()
                .map(|name| name.parse::<Family>())
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|error| Error::new(Status::InvalidArg, error.to_string()))?;
            anyformat::detect_in(data, &families)
        }
    };
    Ok(format.map(DetectedFile::from))
}

/// Returns every format that `detect` can return.
#[napi]
pub fn list_supported_formats() -> Vec<DetectedFile> {
    anyformat::supported_formats()
        .into_iter()
        .map(DetectedFile::from)
        .collect()
}
