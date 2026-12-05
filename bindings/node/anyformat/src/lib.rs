//! Node.js binding for `anyformat`.

#![deny(clippy::all)]

use anyformat::{Family, Format};
use napi::bindgen_prelude::{AsyncTask, Env, Error, Result, Status, Task};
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

/// Converts the family names of the `families` argument.
fn parse_families(names: Option<Vec<String>>) -> Result<Vec<Family>> {
    match names {
        None => Ok(Family::ALL.to_vec()),
        Some(names) => names
            .iter()
            .map(|name| name.parse::<Family>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::new(Status::InvalidArg, error.to_string())),
    }
}

/// Identifies the format of `data` from its leading bytes. Tries the
/// families in the order image, video, audio, font, pdf, office, and returns
/// the first match.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi]
pub fn detect_sync(data: &[u8], families: Option<Vec<String>>) -> Result<Option<DetectedFile>> {
    let families = parse_families(families)?;
    Ok(anyformat::detect_in(data, &families).map(DetectedFile::from))
}

pub struct DetectTask {
    prefix: Vec<u8>,
    families: Vec<Family>,
}

impl Task for DetectTask {
    type Output = Option<Format>;
    type JsValue = Option<DetectedFile>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyformat::detect_in(&self.prefix, &self.families))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFile::from))
    }
}

/// Identifies the format of `data` from its leading bytes, on the thread
/// pool. Tries the families in the order image, video, audio, font, pdf,
/// office, and returns the first match. Copies only the leading bytes that
/// the families need, so the caller can change `data` after the call.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi(ts_return_type = "Promise<DetectedFile | null>")]
pub fn detect(data: &[u8], families: Option<Vec<String>>) -> Result<AsyncTask<DetectTask>> {
    let families = parse_families(families)?;
    let len = families
        .iter()
        .map(|family| family.detect_prefix_len(data))
        .max()
        .unwrap_or(0)
        .min(data.len());
    Ok(AsyncTask::new(DetectTask {
        prefix: data[..len].to_vec(),
        families,
    }))
}

/// Returns every format that `detect` can return.
#[napi]
pub fn list_supported_formats() -> Vec<DetectedFile> {
    anyformat::supported_formats()
        .into_iter()
        .map(DetectedFile::from)
        .collect()
}
