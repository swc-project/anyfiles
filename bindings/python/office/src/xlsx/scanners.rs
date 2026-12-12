//! Native PyO3 streaming scanners for XLSX shared strings, rows, and sheets (GIL released).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyfiles_office::xlsx::bridge::{
    BridgeRowScanner, BridgeSharedStringScanner, BridgeSheetScanner,
};
use anyfiles_office::xlsx::error::XlsxError;
use pyo3::prelude::*;

use super::xlsx_err_to_py;

#[pyclass(
    name = "_NativeXlsxSharedStringScanner",
    module = "anyfiles_office._native"
)]
pub struct NativeXlsxSharedStringScanner {
    inner: Arc<Mutex<BridgeSharedStringScanner>>,
}

#[pymethods]
impl NativeXlsxSharedStringScanner {
    fn next_batch(&self, py: Python<'_>, max_items: usize) -> PyResult<String> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.next_batch(max_items)
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn close(&self) -> PyResult<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

#[pyfunction]
pub(super) fn _xlsx_scan_sst_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<NativeXlsxSharedStringScanner> {
    let owned = bytes.to_vec();
    let inner = py
        .detach(move || BridgeSharedStringScanner::open_bytes(owned, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, None))?;
    Ok(NativeXlsxSharedStringScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}

#[pyfunction]
pub(super) fn _xlsx_scan_sst_file(
    path: &Bound<'_, PyAny>,
    options_json: Option<String>,
) -> PyResult<NativeXlsxSharedStringScanner> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    let inner = py
        .detach(move || BridgeSharedStringScanner::open_file(&file, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))?;
    Ok(NativeXlsxSharedStringScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}

#[pyclass(name = "_NativeXlsxRowScanner", module = "anyfiles_office._native")]
pub struct NativeXlsxRowScanner {
    inner: Arc<Mutex<BridgeRowScanner>>,
}

#[pymethods]
impl NativeXlsxRowScanner {
    fn next_batch(&self, py: Python<'_>, max_rows: usize) -> PyResult<String> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.next_batch(max_rows)
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn close(&self) -> PyResult<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

#[pyfunction]
pub(super) fn _xlsx_scan_rows_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<NativeXlsxRowScanner> {
    let owned = bytes.to_vec();
    let inner = py
        .detach(move || BridgeRowScanner::open_bytes(owned, options_json.as_deref(), false))
        .map_err(|e| xlsx_err_to_py(py, e, None))?;
    Ok(NativeXlsxRowScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}

#[pyfunction]
pub(super) fn _xlsx_scan_rows_file(
    path: &Bound<'_, PyAny>,
    options_json: Option<String>,
) -> PyResult<NativeXlsxRowScanner> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    let inner = py
        .detach(move || BridgeRowScanner::open_file(&file, options_json.as_deref(), false))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))?;
    Ok(NativeXlsxRowScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}

#[pyclass(name = "_NativeXlsxSheetScanner", module = "anyfiles_office._native")]
pub struct NativeXlsxSheetScanner {
    inner: Arc<Mutex<BridgeSheetScanner>>,
}

#[pymethods]
impl NativeXlsxSheetScanner {
    fn next_sheet(&self, py: Python<'_>) -> PyResult<Option<String>> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.next_sheet()
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn next_row_batch(&self, py: Python<'_>, max_rows: usize) -> PyResult<String> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.next_row_batch(max_rows)
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn collect_records(&self, py: Python<'_>, opts_json: Option<String>) -> PyResult<String> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.next_record_batch(opts_json.as_deref())
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn take_merge_ranges(&self, py: Python<'_>) -> PyResult<Vec<String>> {
        let sc = Arc::clone(&self.inner);
        py.detach(move || {
            let mut guard = sc
                .lock()
                .map_err(|_| XlsxError::value("scanner lock poisoned"))?;
            guard.take_merge_ranges()
        })
        .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn close(&self) -> PyResult<()> {
        if let Ok(mut guard) = self.inner.lock() {
            guard.close();
        }
        Ok(())
    }
}

#[pyfunction]
pub(super) fn _xlsx_scan_sheets_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<NativeXlsxSheetScanner> {
    let owned = bytes.to_vec();
    let inner = py
        .detach(move || BridgeSheetScanner::open_bytes(owned, options_json.as_deref(), false))
        .map_err(|e| xlsx_err_to_py(py, e, None))?;
    Ok(NativeXlsxSheetScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}

#[pyfunction]
pub(super) fn _xlsx_scan_sheets_file(
    path: &Bound<'_, PyAny>,
    options_json: Option<String>,
) -> PyResult<NativeXlsxSheetScanner> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    let inner = py
        .detach(move || BridgeSheetScanner::open_file(&file, options_json.as_deref(), false))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))?;
    Ok(NativeXlsxSheetScanner {
        inner: Arc::new(Mutex::new(inner)),
    })
}
