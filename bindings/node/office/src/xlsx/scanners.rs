//! Native NAPI-RS streaming scanners for XLSX shared strings, rows, and sheets.

use std::sync::{Arc, Mutex};

use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_office::xlsx::bridge::{
    BridgeRowScanner, BridgeSharedStringScanner, BridgeSheetScanner,
};
use anyfiles_office::xlsx::error::{XlsxError, XlsxResult};
use napi::bindgen_prelude::*;
use napi_derive::napi;

use super::{copy_read_input, copy_scan_input, xlsx_err_to_napi};

// ---------------------------------------------------------------------------
// Shared String Scanner

#[napi]
pub struct NativeXlsxSharedStringScanner {
    inner: Arc<Mutex<BridgeSharedStringScanner>>,
}

#[napi]
impl NativeXlsxSharedStringScanner {
    #[napi(catch_unwind)]
    pub fn next_batch_sync(&self, env: Env, max_items: u32) -> Result<String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .next_batch(max_items as usize)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<string>")]
    pub fn next_batch(&self, max_items: u32) -> AsyncTask<PanicSafe> {
        async_task(SstBatchTask {
            scanner: Arc::clone(&self.inner),
            max_items: max_items as usize,
        })
    }

    #[napi(catch_unwind)]
    pub fn close(&self) -> Result<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

struct SstBatchTask {
    scanner: Arc<Mutex<BridgeSharedStringScanner>>,
    max_items: usize,
}

impl Task for SstBatchTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.next_batch(self.max_items))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenSstBytesTask {
    bytes: XlsxResult<Vec<u8>>,
    options_json: Option<String>,
}

impl Task for OpenSstBytesTask {
    type Output = std::result::Result<BridgeSharedStringScanner, XlsxError>;
    type JsValue = NativeXlsxSharedStringScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::replace(&mut self.bytes, Ok(Vec::new()));
        Ok(bytes.and_then(|bytes| {
            BridgeSharedStringScanner::open_bytes(bytes, self.options_json.as_deref())
        }))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxSharedStringScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenSstFileTask {
    path: String,
    options_json: Option<String>,
}

impl Task for OpenSstFileTask {
    type Output = std::result::Result<BridgeSharedStringScanner, XlsxError>;
    type JsValue = NativeXlsxSharedStringScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(BridgeSharedStringScanner::open_file(
            &self.path,
            self.options_json.as_deref(),
        ))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxSharedStringScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

#[napi(catch_unwind)]
pub fn xlsx_scan_sst_bytes_sync(
    env: Env,
    bytes: &[u8],
    options_json: Option<String>,
) -> Result<NativeXlsxSharedStringScanner> {
    copy_read_input(bytes, options_json.as_deref())
        .and_then(|bytes| BridgeSharedStringScanner::open_bytes(bytes, options_json.as_deref()))
        .map(|inner| NativeXlsxSharedStringScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, None))
}

#[napi(catch_unwind)]
pub fn xlsx_scan_sst_file_sync(
    env: Env,
    path: String,
    options_json: Option<String>,
) -> Result<NativeXlsxSharedStringScanner> {
    BridgeSharedStringScanner::open_file(&path, options_json.as_deref())
        .map(|inner| NativeXlsxSharedStringScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
}

#[napi(
    catch_unwind,
    ts_return_type = "Promise<NativeXlsxSharedStringScanner>"
)]
pub fn xlsx_scan_sst_bytes(bytes: &[u8], options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenSstBytesTask {
        bytes: copy_read_input(bytes, options_json.as_deref()),
        options_json,
    })
}

#[napi(
    catch_unwind,
    ts_return_type = "Promise<NativeXlsxSharedStringScanner>"
)]
pub fn xlsx_scan_sst_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenSstFileTask { path, options_json })
}

// ---------------------------------------------------------------------------
// Row Scanner

#[napi]
pub struct NativeXlsxRowScanner {
    inner: Arc<Mutex<BridgeRowScanner>>,
}

#[napi]
impl NativeXlsxRowScanner {
    #[napi(catch_unwind)]
    pub fn next_batch_sync(&self, env: Env, max_rows: u32) -> Result<String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .next_batch(max_rows as usize)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<string>")]
    pub fn next_batch(&self, max_rows: u32) -> AsyncTask<PanicSafe> {
        async_task(RowBatchTask {
            scanner: Arc::clone(&self.inner),
            max_rows: max_rows as usize,
        })
    }

    #[napi(catch_unwind)]
    pub fn close(&self) -> Result<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

struct RowBatchTask {
    scanner: Arc<Mutex<BridgeRowScanner>>,
    max_rows: usize,
}

impl Task for RowBatchTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.next_batch(self.max_rows))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenRowBytesTask {
    bytes: XlsxResult<Vec<u8>>,
    options_json: Option<String>,
}

impl Task for OpenRowBytesTask {
    type Output = std::result::Result<BridgeRowScanner, XlsxError>;
    type JsValue = NativeXlsxRowScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::replace(&mut self.bytes, Ok(Vec::new()));
        Ok(bytes.and_then(|bytes| {
            BridgeRowScanner::open_bytes(bytes, self.options_json.as_deref(), true)
        }))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxRowScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenRowFileTask {
    path: String,
    options_json: Option<String>,
}

impl Task for OpenRowFileTask {
    type Output = std::result::Result<BridgeRowScanner, XlsxError>;
    type JsValue = NativeXlsxRowScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(BridgeRowScanner::open_file(
            &self.path,
            self.options_json.as_deref(),
            true,
        ))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxRowScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

#[napi(catch_unwind)]
pub fn xlsx_scan_rows_bytes_sync(
    env: Env,
    bytes: &[u8],
    options_json: Option<String>,
) -> Result<NativeXlsxRowScanner> {
    copy_scan_input(bytes, options_json.as_deref())
        .and_then(|bytes| BridgeRowScanner::open_bytes(bytes, options_json.as_deref(), true))
        .map(|inner| NativeXlsxRowScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, None))
}

#[napi(catch_unwind)]
pub fn xlsx_scan_rows_file_sync(
    env: Env,
    path: String,
    options_json: Option<String>,
) -> Result<NativeXlsxRowScanner> {
    BridgeRowScanner::open_file(&path, options_json.as_deref(), true)
        .map(|inner| NativeXlsxRowScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxRowScanner>")]
pub fn xlsx_scan_rows_bytes(bytes: &[u8], options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenRowBytesTask {
        bytes: copy_scan_input(bytes, options_json.as_deref()),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxRowScanner>")]
pub fn xlsx_scan_rows_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenRowFileTask { path, options_json })
}

// ---------------------------------------------------------------------------
// Sheet Scanner

#[napi]
pub struct NativeXlsxSheetScanner {
    inner: Arc<Mutex<BridgeSheetScanner>>,
}

#[napi]
impl NativeXlsxSheetScanner {
    #[napi(catch_unwind)]
    pub fn next_sheet_sync(&self, env: Env) -> Result<Option<String>> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .next_sheet()
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<string | null>")]
    pub fn next_sheet(&self) -> AsyncTask<PanicSafe> {
        async_task(NextSheetTask {
            scanner: Arc::clone(&self.inner),
        })
    }

    #[napi(catch_unwind)]
    pub fn next_row_batch_sync(&self, env: Env, max_rows: u32) -> Result<String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .next_row_batch(max_rows as usize)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<string>")]
    pub fn next_row_batch(&self, max_rows: u32) -> AsyncTask<PanicSafe> {
        async_task(SheetRowBatchTask {
            scanner: Arc::clone(&self.inner),
            max_rows: max_rows as usize,
        })
    }

    #[napi(catch_unwind)]
    pub fn collect_records_sync(&self, env: Env, opts_json: Option<String>) -> Result<String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .next_record_batch(opts_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<string>")]
    pub fn collect_records(&self, opts_json: Option<String>) -> AsyncTask<PanicSafe> {
        async_task(SheetRecordsTask {
            scanner: Arc::clone(&self.inner),
            opts_json,
        })
    }

    #[napi(catch_unwind)]
    pub fn take_merge_ranges_sync(&self, env: Env) -> Result<Vec<String>> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        guard
            .take_merge_ranges()
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<Array<string>>")]
    pub fn take_merge_ranges(&self) -> AsyncTask<PanicSafe> {
        async_task(SheetMergesTask {
            scanner: Arc::clone(&self.inner),
        })
    }

    #[napi(catch_unwind)]
    pub fn close(&self) -> Result<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

struct NextSheetTask {
    scanner: Arc<Mutex<BridgeSheetScanner>>,
}

impl Task for NextSheetTask {
    type Output = std::result::Result<Option<String>, XlsxError>;
    type JsValue = Option<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.next_sheet())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct SheetRowBatchTask {
    scanner: Arc<Mutex<BridgeSheetScanner>>,
    max_rows: usize,
}

impl Task for SheetRowBatchTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.next_row_batch(self.max_rows))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct SheetRecordsTask {
    scanner: Arc<Mutex<BridgeSheetScanner>>,
    opts_json: Option<String>,
}

impl Task for SheetRecordsTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.next_record_batch(self.opts_json.as_deref()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct SheetMergesTask {
    scanner: Arc<Mutex<BridgeSheetScanner>>,
}

impl Task for SheetMergesTask {
    type Output = std::result::Result<Vec<String>, XlsxError>;
    type JsValue = Vec<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        let mut guard = self
            .scanner
            .lock()
            .map_err(|_| Error::from_reason("scanner lock poisoned"))?;
        Ok(guard.take_merge_ranges())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenSheetBytesTask {
    bytes: XlsxResult<Vec<u8>>,
    options_json: Option<String>,
}

impl Task for OpenSheetBytesTask {
    type Output = std::result::Result<BridgeSheetScanner, XlsxError>;
    type JsValue = NativeXlsxSheetScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::replace(&mut self.bytes, Ok(Vec::new()));
        Ok(bytes.and_then(|bytes| {
            BridgeSheetScanner::open_bytes(bytes, self.options_json.as_deref(), true)
        }))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxSheetScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }
}

struct OpenSheetFileTask {
    path: String,
    options_json: Option<String>,
}

impl Task for OpenSheetFileTask {
    type Output = std::result::Result<BridgeSheetScanner, XlsxError>;
    type JsValue = NativeXlsxSheetScanner;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(BridgeSheetScanner::open_file(
            &self.path,
            self.options_json.as_deref(),
            true,
        ))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|inner| NativeXlsxSheetScanner {
                inner: Arc::new(Mutex::new(inner)),
            })
            .map_err(|e| xlsx_err_to_napi(&env, e, Some(&self.path)))
    }
}

#[napi(catch_unwind)]
pub fn xlsx_scan_sheets_bytes_sync(
    env: Env,
    bytes: &[u8],
    options_json: Option<String>,
) -> Result<NativeXlsxSheetScanner> {
    copy_scan_input(bytes, options_json.as_deref())
        .and_then(|bytes| BridgeSheetScanner::open_bytes(bytes, options_json.as_deref(), true))
        .map(|inner| NativeXlsxSheetScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, None))
}

#[napi(catch_unwind)]
pub fn xlsx_scan_sheets_file_sync(
    env: Env,
    path: String,
    options_json: Option<String>,
) -> Result<NativeXlsxSheetScanner> {
    BridgeSheetScanner::open_file(&path, options_json.as_deref(), true)
        .map(|inner| NativeXlsxSheetScanner {
            inner: Arc::new(Mutex::new(inner)),
        })
        .map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxSheetScanner>")]
pub fn xlsx_scan_sheets_bytes(bytes: &[u8], options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenSheetBytesTask {
        bytes: copy_scan_input(bytes, options_json.as_deref()),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxSheetScanner>")]
pub fn xlsx_scan_sheets_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenSheetFileTask { path, options_json })
}
