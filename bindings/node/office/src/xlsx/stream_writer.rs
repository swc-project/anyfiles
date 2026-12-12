//! Native NAPI-RS streaming writer for XLSX workbooks.

use std::sync::{Arc, Mutex};

use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_office::xlsx::bridge::BridgeStreamWriter;
use anyfiles_office::xlsx::error::XlsxError;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use super::xlsx_err_to_napi;

#[napi]
pub struct NativeXlsxStreamWriter {
    inner: Arc<Mutex<BridgeStreamWriter>>,
}

#[napi]
impl NativeXlsxStreamWriter {
    #[napi(constructor, catch_unwind)]
    pub fn new(env: Env, options_json: Option<String>) -> Result<Self> {
        let inner = BridgeStreamWriter::new(options_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))?;
        Ok(Self {
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    #[napi(catch_unwind)]
    pub fn declare_sheet(&self, env: Env, sheet_json: String) -> Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .declare_sheet(&sheet_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn declare_chart_sheet(&self, env: Env, chart_sheet_json: String) -> Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .declare_chart_sheet(&chart_sheet_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn push_rows(&self, env: Env, sheet_name: String, rows_json: String) -> Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .push_rows(&sheet_name, &rows_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn last_row_of(&self, env: Env, sheet_name: String) -> Result<u32> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .last_row_of(&sheet_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn finish_sheet(
        &self,
        env: Env,
        sheet_name: String,
        end_json: Option<String>,
    ) -> Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .finish_sheet(&sheet_name, end_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn finish_bytes_sync(&self, env: Env) -> Result<Buffer> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        guard
            .finish_to_bytes()
            .map(Buffer::from)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
    pub fn finish_bytes(&self) -> AsyncTask<PanicSafe> {
        async_task(FinishStreamTask {
            writer: Arc::clone(&self.inner),
        })
    }
}

struct FinishStreamTask {
    writer: Arc<Mutex<BridgeStreamWriter>>,
}

impl Task for FinishStreamTask {
    type Output = std::result::Result<Vec<u8>, XlsxError>;
    type JsValue = Buffer;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .writer
            .lock()
            .map_err(|_| Error::from_reason("stream writer lock poisoned"))?;
        Ok(guard.finish_to_bytes())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(Buffer::from)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}
