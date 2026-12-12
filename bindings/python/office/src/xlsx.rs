//! Native PyO3 bindings for XLSX reading, editing, writing, scanning, and streaming.
//!
//! Releases the GIL via `py.detach(...)` on file I/O, parsing, serialization, and scan batches.

mod io;
mod scanners;
mod stream_writer;
mod workbook;

use anyfiles_office::xlsx::bridge_codec::error_to_json;
use anyfiles_office::xlsx::error::{XlsxError, XlsxErrorCode};
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;

use io::{_xlsx_inspect_bytes, _xlsx_inspect_file, _xlsx_open_bytes, _xlsx_open_file};
use scanners::{
    _xlsx_scan_rows_bytes, _xlsx_scan_rows_file, _xlsx_scan_sheets_bytes, _xlsx_scan_sheets_file,
    _xlsx_scan_sst_bytes, _xlsx_scan_sst_file, NativeXlsxRowScanner, NativeXlsxSharedStringScanner,
    NativeXlsxSheetScanner,
};
use stream_writer::NativeXlsxStreamWriter;
use workbook::NativeXlsxWorkbook;

/// Converts an [`XlsxError`] into a Python exception:
/// - I/O errors become the matching `OSError` subclass (`FileNotFoundError`, etc.) with `filename`.
/// - Lookup errors become `anyfiles_office._types.XlsxLookupError(KeyError)` (falling back to `KeyError`).
/// - Data/invalid/unsupported/limit/value errors become `anyfiles_office._types.XlsxDataError(ValueError)`.
pub(super) fn xlsx_err_to_py(
    py: Python<'_>,
    mut err: XlsxError,
    path: Option<&Bound<'_, PyAny>>,
) -> PyErr {
    if err.code == XlsxErrorCode::Io
        && let Some(io_err) = err.io.take()
    {
        if let Some(p) = path {
            return crate::io_error(io_err, p);
        }
        return PyErr::from(io_err);
    }

    let json_payload = error_to_json(&err);
    if let Ok(mod_types) = py.import("anyfiles_office._types")
        && let Ok(maker) = mod_types.getattr("_make_xlsx_error")
        && let Ok(exc_obj) = maker.call1((json_payload.as_str(),))
    {
        return PyErr::from_value(exc_obj);
    }

    if err.code == XlsxErrorCode::Lookup {
        PyKeyError::new_err(err.message.clone())
    } else {
        PyValueError::new_err(err.message.clone())
    }
}

pub(super) fn lock_err() -> PyErr {
    PyRuntimeError::new_err("workbook or scanner lock poisoned")
}

/// Registers all native XLSX classes and functions on `_native`.
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<NativeXlsxWorkbook>()?;
    m.add_class::<NativeXlsxSharedStringScanner>()?;
    m.add_class::<NativeXlsxRowScanner>()?;
    m.add_class::<NativeXlsxSheetScanner>()?;
    m.add_class::<NativeXlsxStreamWriter>()?;
    m.add_function(wrap_pyfunction!(_xlsx_open_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_open_file, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_inspect_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_inspect_file, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_sst_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_sst_file, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_rows_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_rows_file, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_sheets_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(_xlsx_scan_sheets_file, m)?)?;
    Ok(())
}
