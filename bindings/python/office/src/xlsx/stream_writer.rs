//! Native PyO3 streaming writer for XLSX workbooks (GIL released on finish).

use std::sync::{Arc, Mutex};

use anyfiles_office::xlsx::bridge::BridgeStreamWriter;
use anyfiles_office::xlsx::error::XlsxError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use super::{lock_err, xlsx_err_to_py};

#[pyclass(name = "_NativeXlsxStreamWriter", module = "anyfiles_office._native")]
pub struct NativeXlsxStreamWriter {
    inner: Arc<Mutex<BridgeStreamWriter>>,
}

#[pymethods]
impl NativeXlsxStreamWriter {
    #[new]
    fn new(py: Python<'_>, options_json: Option<&str>) -> PyResult<Self> {
        let inner =
            BridgeStreamWriter::new(options_json).map_err(|e| xlsx_err_to_py(py, e, None))?;
        Ok(Self {
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    fn declare_sheet(&self, py: Python<'_>, sheet_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .declare_sheet(sheet_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn declare_chart_sheet(&self, py: Python<'_>, chart_sheet_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .declare_chart_sheet(chart_sheet_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn push_rows(&self, py: Python<'_>, sheet_name: &str, rows_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .push_rows(sheet_name, rows_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn last_row_of(&self, py: Python<'_>, sheet_name: &str) -> PyResult<u32> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .last_row_of(sheet_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn finish_sheet(
        &self,
        py: Python<'_>,
        sheet_name: &str,
        end_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .finish_sheet(sheet_name, end_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn finish_bytes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let wr = Arc::clone(&self.inner);
        let bytes = py
            .detach(move || {
                let mut guard = wr
                    .lock()
                    .map_err(|_| XlsxError::value("stream writer lock poisoned"))?;
                guard.finish_to_bytes()
            })
            .map_err(|e| xlsx_err_to_py(py, e, None))?;
        Ok(PyBytes::new(py, &bytes))
    }
}
