//! Node.js binding for `anyfiles`.

#![deny(clippy::all)]

use std::io;

use anyfiles::source::errno_name;
use anyfiles::{Family, Format};
use anyfiles_malloc as _;
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::{AsyncTask, Env, Error, JsObjectValue, JsValue, Result, Status, Task};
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
/// families in the order image, video, audio, font, archive, pdf, office,
/// and returns the first match.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8], families: Option<Vec<String>>) -> Result<Option<DetectedFile>> {
    let families = parse_families(families)?;
    Ok(anyfiles::detect_in(data, &families).map(DetectedFile::from))
}

pub struct DetectTask {
    data: Vec<u8>,
    families: Vec<Family>,
}

impl Task for DetectTask {
    type Output = Option<Format>;
    type JsValue = Option<DetectedFile>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::detect_in(&self.data, &self.families))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFile::from))
    }
}

/// Makes the task of `detect`. Copies the bytes that the thread pool needs.
/// The task does the whole detection, including a check of the ZIP central
/// directory, so that no detection work runs on the calling thread.
fn detect_task(data: &[u8], families: Vec<Family>) -> DetectTask {
    let len = families
        .iter()
        .map(|family| family.detect_prefix_len(data))
        .max()
        .unwrap_or(0)
        .min(data.len());
    let prefix = &data[..len];
    let needs_directory = len < data.len()
        && (families.contains(&Family::Office) || families.contains(&Family::Archive))
        && anyfiles::office::needs_zip_directory(prefix);
    DetectTask {
        data: if needs_directory { data } else { prefix }.to_vec(),
        families,
    }
}

/// Identifies the format of `data` from its leading bytes, on the thread
/// pool. Tries the families in the order image, video, audio, font, archive,
/// pdf, office, and returns the first match. Copies the prefix for the
/// thread pool. When a ZIP data descriptor stops prefix detection, copies the
/// whole input, so that the thread pool can check the central directory.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFile | null>")]
pub fn detect(data: &[u8], families: Option<Vec<String>>) -> Result<AsyncTask<PanicSafe>> {
    let families = parse_families(families)?;
    let task = detect_task(data, families);
    Ok(async_task(task))
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input: the largest value of the families. The value can grow
/// when more bytes are available. The maximum value is 16 MiB.
///
/// `families` limits the count to these families. The value is 0 when
/// `families` is empty.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8], families: Option<Vec<String>>) -> Result<u32> {
    let families = parse_families(families)?;
    let len = anyfiles::detect_prefix_len_in(data, &families);
    Ok(u32::try_from(len).unwrap_or(u32::MAX))
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`. The
/// `code` is the Node.js errno name, for example `ENOENT`, or `ERR_IO` when
/// the error has no such name.
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code.unwrap_or("ERR_IO"))?;
        object.set_named_property("path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

/// Identifies the format of the file at `path`. Reads the prefix and may check the ZIP central directory.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(
    env: Env,
    path: String,
    families: Option<Vec<String>>,
) -> Result<Option<DetectedFile>> {
    let families = parse_families(families)?;
    anyfiles::detect_file_in(&path, &families)
        .map(|format| format.map(DetectedFile::from))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectFileTask {
    path: String,
    families: Vec<Family>,
}

impl Task for DetectFileTask {
    type Output = io::Result<Option<Format>>;
    type JsValue = Option<DetectedFile>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::detect_file_in(&self.path, &self.families))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|format| format.map(DetectedFile::from))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Identifies the format of the file at `path` on the thread pool. Reads
/// only the leading bytes that `detectPrefixLenSync` asks for.
///
/// `families` limits the detection to these families. Returns `null` when
/// the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFile | null>")]
pub fn detect_file(path: String, families: Option<Vec<String>>) -> Result<AsyncTask<PanicSafe>> {
    let families = parse_families(families)?;
    Ok(async_task(DetectFileTask { path, families }))
}

/// Returns every format that `detect` can return.
#[napi(catch_unwind)]
pub fn list_supported_formats() -> Vec<DetectedFile> {
    anyfiles::supported_formats()
        .into_iter()
        .map(DetectedFile::from)
        .collect()
}
