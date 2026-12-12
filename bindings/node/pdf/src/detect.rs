//! PDF header detection and version detection bindings.

use std::io;

use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::runtime::io_error;

/// The number of leading bytes that `isPdf` and `detectVersion` read. The
/// public API uses it for `isPdfStream` and does not export it.
#[napi]
pub const HEADER_PREFIX_LEN: u32 = anyfiles::pdf::HEADER_PREFIX_LEN as u32;

/// Copies the leading bytes of `data` that `isPdf` and `detectVersion` read.
fn header_prefix(data: &[u8]) -> Vec<u8> {
    let len = anyfiles::pdf::detect_prefix_len(data).min(data.len());
    data[..len].to_vec()
}

/// Returns `true` when `data` starts with a PDF file header.
#[napi(catch_unwind)]
pub fn is_pdf_sync(data: &[u8]) -> bool {
    anyfiles::pdf::detect(data).is_some()
}

pub struct IsPdfTask {
    prefix: Vec<u8>,
}

impl Task for IsPdfTask {
    type Output = bool;
    type JsValue = bool;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::pdf::detect(&self.prefix).is_some())
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

/// Returns `true` when `data` starts with a PDF file header, on the thread
/// pool. Copies only the first 1031 bytes, so the caller can change `data`
/// after the call.
#[napi(catch_unwind, ts_return_type = "Promise<boolean>")]
pub fn is_pdf(data: &[u8]) -> AsyncTask<PanicSafe> {
    async_task(IsPdfTask {
        prefix: header_prefix(data),
    })
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`.
///
/// Returns `null` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[napi(catch_unwind)]
pub fn detect_version_sync(data: &[u8]) -> Option<String> {
    anyfiles::pdf::detect_version(data).map(|version| version.to_string())
}

pub struct DetectVersionTask {
    prefix: Vec<u8>,
}

impl Task for DetectVersionTask {
    type Output = Option<anyfiles::pdf::PdfVersion>;
    type JsValue = Option<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::pdf::detect_version(&self.prefix))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(|version| version.to_string()))
    }
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`, on
/// the thread pool. Copies only the first 1031 bytes, so the caller can
/// change `data` after the call.
///
/// Returns `null` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[napi(catch_unwind, ts_return_type = "Promise<string | null>")]
pub fn detect_version(data: &[u8]) -> AsyncTask<PanicSafe> {
    async_task(DetectVersionTask {
        prefix: header_prefix(data),
    })
}

/// Returns `true` when the file at `path` starts with a PDF file header.
/// Reads only the first 1031 bytes.
#[napi(catch_unwind)]
pub fn is_pdf_file_sync(env: Env, path: String) -> Result<bool> {
    anyfiles::pdf::detect_file(&path)
        .map(|format| format.is_some())
        .map_err(|error| io_error(&env, error, &path))
}

pub struct IsPdfFileTask {
    path: String,
}

impl Task for IsPdfFileTask {
    type Output = io::Result<bool>;
    type JsValue = bool;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::pdf::detect_file(&self.path).map(|format| format.is_some()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Returns `true` when the file at `path` starts with a PDF file header, on
/// the thread pool. Reads only the first 1031 bytes.
#[napi(catch_unwind, ts_return_type = "Promise<boolean>")]
pub fn is_pdf_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(IsPdfFileTask { path })
}

/// Reads the version, for example `"1.7"`, from the PDF header of the file at
/// `path`. Reads only the first 1031 bytes.
///
/// Returns `null` when the first 1024 bytes of the file do not contain a PDF
/// header.
#[napi(catch_unwind)]
pub fn detect_version_file_sync(env: Env, path: String) -> Result<Option<String>> {
    anyfiles::pdf::detect_version_file(&path)
        .map(|version| version.map(|version| version.to_string()))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectVersionFileTask {
    path: String,
}

impl Task for DetectVersionFileTask {
    type Output = io::Result<Option<anyfiles::pdf::PdfVersion>>;
    type JsValue = Option<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::pdf::detect_version_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|version| version.map(|version| version.to_string()))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Reads the version, for example `"1.7"`, from the PDF header of the file at
/// `path`, on the thread pool. Reads only the first 1031 bytes.
///
/// Returns `null` when the first 1024 bytes of the file do not contain a PDF
/// header.
#[napi(catch_unwind, ts_return_type = "Promise<string | null>")]
pub fn detect_version_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(DetectVersionFileTask { path })
}
