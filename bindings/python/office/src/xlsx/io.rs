//! Native PyO3 open and inspect functions for XLSX (GIL released).

use std::path::PathBuf;

use anyfiles_office::xlsx::bridge::{BridgeWorkbook, inspect_bytes, inspect_file};
use pyo3::prelude::*;

use super::workbook::NativeXlsxWorkbook;
use super::xlsx_err_to_py;

#[pyfunction]
pub(super) fn _xlsx_open_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<NativeXlsxWorkbook> {
    let owned = bytes.to_vec();
    let wb = py
        .detach(move || BridgeWorkbook::open_bytes(owned, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, None))?;
    Ok(NativeXlsxWorkbook::from_bridge(wb))
}

#[pyfunction]
pub(super) fn _xlsx_open_file(
    path: &Bound<'_, PyAny>,
    options_json: Option<String>,
) -> PyResult<NativeXlsxWorkbook> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    let wb = py
        .detach(move || BridgeWorkbook::open_file(&file, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))?;
    Ok(NativeXlsxWorkbook::from_bridge(wb))
}

#[pyfunction]
pub(super) fn _xlsx_inspect_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<String> {
    let owned = bytes.to_vec();
    py.detach(move || inspect_bytes(owned, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, None))
}

#[pyfunction]
pub(super) fn _xlsx_inspect_file(
    path: &Bound<'_, PyAny>,
    options_json: Option<String>,
) -> PyResult<String> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    py.detach(move || inspect_file(&file, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))
}
