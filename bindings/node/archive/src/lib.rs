//! Node.js binding for the archive family of `anyfiles`.

#![deny(clippy::all)]

pub mod positioned;
pub mod processing;
pub mod scan;

use std::io;

use anyfiles::archive::ArchiveFormat;
use anyfiles::source::errno_name;
use anyfiles_malloc as _;
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"zip"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<ArchiveFormat> for DetectedFormat {
    fn from(format: ArchiveFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the archive format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::archive::detect(data).map(DetectedFormat::from)
}

pub enum DetectTask {
    Prefix(Vec<u8>),
    Detected(Option<ArchiveFormat>),
}

impl Task for DetectTask {
    type Output = Option<ArchiveFormat>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(match self {
            Self::Prefix(prefix) => anyfiles::archive::detect(prefix),
            Self::Detected(format) => *format,
        })
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFormat::from))
    }
}

/// Identifies the archive format of `data`. Copies the prefix for
/// the thread pool. Checks the XLSX central directory before returning
/// when a ZIP data descriptor stops prefix detection.///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect(data: &[u8]) -> AsyncTask<PanicSafe> {
    let len = anyfiles::archive::detect_prefix_len(data).min(data.len());
    let prefix = &data[..len];
    let task = if len < data.len() && anyfiles::office::needs_zip_directory(prefix) {
        DetectTask::Detected(anyfiles::archive::detect(data))
    } else {
        DetectTask::Prefix(prefix.to_vec())
    };
    async_task(task)
}

/// Returns the identifiers of every format that `detect` can return.
#[napi(catch_unwind)]
pub fn supported_formats() -> Vec<&'static str> {
    ArchiveFormat::ALL
        .iter()
        .copied()
        .map(ArchiveFormat::as_str)
        .collect()
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyfiles::archive::detect_prefix_len(data)).unwrap_or(u32::MAX)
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

/// Identifies the archive format of the file at `path`. Reads the prefix and may check the ZIP central directory.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(env: Env, path: String) -> Result<Option<DetectedFormat>> {
    anyfiles::archive::detect_file(&path)
        .map(|format| format.map(DetectedFormat::from))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectFileTask {
    path: String,
}

impl Task for DetectFileTask {
    type Output = io::Result<Option<ArchiveFormat>>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::archive::detect_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|format| format.map(DetectedFormat::from))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Identifies the archive format of the file at `path` on the thread pool.
/// Reads the prefix and may check the ZIP central directory.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(DetectFileTask { path })
}
