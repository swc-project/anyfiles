//! Node.js binding for the video family of `anyfiles`.

#![deny(clippy::all)]

use std::io;

use anyfiles::source::errno_name;
use anyfiles::video::VideoFormat;
use anyfiles_malloc as _;
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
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
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::video::detect(data).map(DetectedFormat::from)
}

pub struct DetectTask {
    prefix: Vec<u8>,
}

impl Task for DetectTask {
    type Output = Option<VideoFormat>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::video::detect(&self.prefix))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFormat::from))
    }
}

/// Identifies the video format of `data` from its leading bytes, on the
/// thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
/// for, so the caller can change `data` after the call.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect(data: &[u8]) -> AsyncTask<PanicSafe> {
    let len = anyfiles::video::detect_prefix_len(data).min(data.len());
    async_task(DetectTask {
        prefix: data[..len].to_vec(),
    })
}

/// Returns the identifiers of every format that `detect` can return.
#[napi(catch_unwind)]
pub fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyfiles::video::detect_prefix_len(data)).unwrap_or(u32::MAX)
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

/// Identifies the video format of the file at `path`. Reads only the leading
/// bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(env: Env, path: String) -> Result<Option<DetectedFormat>> {
    anyfiles::video::detect_file(&path)
        .map(|format| format.map(DetectedFormat::from))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectFileTask {
    path: String,
}

impl Task for DetectFileTask {
    type Output = io::Result<Option<VideoFormat>>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::video::detect_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|format| format.map(DetectedFormat::from))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Identifies the video format of the file at `path` on the thread pool.
/// Reads only the leading bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(DetectFileTask { path })
}

fn movie_result(
    env: &Env,
    result: io::Result<anyfiles_video::VideoInfo>,
    path: Option<&str>,
) -> Result<String> {
    let info = result.map_err(|error| {
        if let Some(path) = path
            && !matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Unsupported
            )
        {
            return io_error(env, error, path);
        }
        Error::from_reason(error.to_string())
    })?;
    serde_json::to_string(&info).map_err(|e| Error::from_reason(e.to_string()))
}

pub enum MovieTask {
    Bytes(Vec<u8>),
    File(String),
}
impl Task for MovieTask {
    type Output = io::Result<anyfiles_video::VideoInfo>;
    type JsValue = String;
    fn compute(&mut self) -> Result<Self::Output> {
        Ok(match self {
            Self::Bytes(data) => anyfiles_video::read_info(&mut data.as_slice()),
            Self::File(path) => anyfiles_video::read_info_file(path),
        })
    }
    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<String> {
        movie_result(
            &env,
            output,
            match self {
                Self::File(path) => Some(path),
                Self::Bytes(_) => None,
            },
        )
    }
}
#[napi(catch_unwind, ts_return_type = "Promise<string>")]
pub fn movie(data: &[u8]) -> AsyncTask<PanicSafe> {
    async_task(MovieTask::Bytes(data.to_vec()))
}
#[napi(catch_unwind)]
pub fn movie_sync(env: Env, mut data: &[u8]) -> Result<String> {
    movie_result(&env, anyfiles_video::read_info(&mut data), None)
}
#[napi(catch_unwind, ts_return_type = "Promise<string>")]
pub fn movie_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(MovieTask::File(path))
}
#[napi(catch_unwind)]
pub fn movie_file_sync(env: Env, path: String) -> Result<String> {
    movie_result(&env, anyfiles_video::read_info_file(&path), Some(&path))
}
