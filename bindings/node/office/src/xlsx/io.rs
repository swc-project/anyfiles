//! Open, inspect, and save NAPI-RS functions and async tasks for XLSX.

use std::sync::{Arc, Mutex};

use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_office::xlsx::bridge::{BridgeWorkbook, inspect_bytes, inspect_file};
use anyfiles_office::xlsx::error::{XlsxError, XlsxResult};
use napi::bindgen_prelude::*;
use napi_derive::napi;

use super::workbook::NativeXlsxWorkbook;
use super::{copy_read_input, xlsx_err_to_napi};

struct OpenBytesTask {
    bytes: XlsxResult<Vec<u8>>,
    options_json: Option<String>,
}

impl Task for OpenBytesTask {
    type Output = std::result::Result<BridgeWorkbook, XlsxError>;
    type JsValue = NativeXlsxWorkbook;

    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::replace(&mut self.bytes, Ok(Vec::new()));
        Ok(bytes.and_then(|bytes| BridgeWorkbook::open_bytes(bytes, self.options_json.as_deref())))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(NativeXlsxWorkbook::from_bridge)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenFileTask {
    path: String,
    options_json: Option<String>,
}

impl Task for OpenFileTask {
    type Output = std::result::Result<BridgeWorkbook, XlsxError>;
    type JsValue = NativeXlsxWorkbook;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(BridgeWorkbook::open_file(
            &self.path,
            self.options_json.as_deref(),
        ))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(NativeXlsxWorkbook::from_bridge)
            .map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

struct InspectBytesTask {
    bytes: XlsxResult<Vec<u8>>,
    options_json: Option<String>,
}

impl Task for InspectBytesTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::replace(&mut self.bytes, Ok(Vec::new()));
        Ok(bytes.and_then(|bytes| inspect_bytes(bytes, self.options_json.as_deref())))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct InspectFileTask {
    path: String,
    options_json: Option<String>,
}

impl Task for InspectFileTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(inspect_file(&self.path, self.options_json.as_deref()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

pub(super) struct SaveBytesTask {
    pub(super) wb: Arc<Mutex<BridgeWorkbook>>,
    pub(super) options_json: Option<String>,
}

impl Task for SaveBytesTask {
    type Output = std::result::Result<Vec<u8>, XlsxError>;
    type JsValue = Buffer;

    fn compute(&mut self) -> Result<Self::Output> {
        let guard = self
            .wb
            .lock()
            .map_err(|_| Error::from_reason("workbook lock poisoned"))?;
        Ok(guard.save_to_bytes(self.options_json.as_deref()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(Buffer::from)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

pub(super) struct SaveFileTask {
    pub(super) wb: Arc<Mutex<BridgeWorkbook>>,
    pub(super) path: String,
    pub(super) options_json: Option<String>,
}

impl Task for SaveFileTask {
    type Output = std::result::Result<(), XlsxError>;
    type JsValue = ();

    fn compute(&mut self) -> Result<Self::Output> {
        let guard = self
            .wb
            .lock()
            .map_err(|_| Error::from_reason("workbook lock poisoned"))?;
        Ok(guard.save_to_file(&self.path, self.options_json.as_deref()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

#[napi(catch_unwind)]
pub fn xlsx_open_bytes_sync(
    env: Env,
    bytes: &[u8],
    options_json: Option<String>,
) -> Result<NativeXlsxWorkbook> {
    copy_read_input(bytes, options_json.as_deref())
        .and_then(|bytes| BridgeWorkbook::open_bytes(bytes, options_json.as_deref()))
        .map(NativeXlsxWorkbook::from_bridge)
        .map_err(|e| xlsx_err_to_napi(&env, e, None))
}

#[napi(catch_unwind)]
pub fn xlsx_open_file_sync(
    env: Env,
    path: String,
    options_json: Option<String>,
) -> Result<NativeXlsxWorkbook> {
    BridgeWorkbook::open_file(&path, options_json.as_deref())
        .map(NativeXlsxWorkbook::from_bridge)
        .map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxWorkbook>")]
pub fn xlsx_open_bytes(bytes: &[u8], options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenBytesTask {
        bytes: copy_read_input(bytes, options_json.as_deref()),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxWorkbook>")]
pub fn xlsx_open_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenFileTask { path, options_json })
}

#[napi(catch_unwind)]
pub fn xlsx_inspect_bytes_sync(
    env: Env,
    bytes: &[u8],
    options_json: Option<String>,
) -> Result<String> {
    copy_read_input(bytes, options_json.as_deref())
        .and_then(|bytes| inspect_bytes(bytes, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_napi(&env, e, None))
}

#[napi(catch_unwind)]
pub fn xlsx_inspect_file_sync(
    env: Env,
    path: String,
    options_json: Option<String>,
) -> Result<String> {
    inspect_file(&path, options_json.as_deref()).map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
}

#[napi(catch_unwind, ts_return_type = "Promise<string>")]
pub fn xlsx_inspect_bytes(bytes: &[u8], options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(InspectBytesTask {
        bytes: copy_read_input(bytes, options_json.as_deref()),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<string>")]
pub fn xlsx_inspect_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(InspectFileTask { path, options_json })
}
