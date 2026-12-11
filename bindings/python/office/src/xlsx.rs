//! Native PyO3 bindings for XLSX reading, editing, writing, scanning, and streaming.
//!
//! Releases the GIL via `py.detach(...)` on file I/O, parsing, serialization, and scan batches.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyfiles_office::xlsx::bridge::{
    BridgeRowScanner, BridgeSharedStringScanner, BridgeSheetScanner, BridgeStreamWriter,
    BridgeWorkbook, inspect_bytes, inspect_file,
};
use anyfiles_office::xlsx::bridge_codec::error_to_json;
use anyfiles_office::xlsx::error::{XlsxError, XlsxErrorCode};
use pyo3::exceptions::{PyKeyError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;

/// Converts an [`XlsxError`] into a Python exception:
/// - I/O errors become the matching `OSError` subclass (`FileNotFoundError`, etc.) with `filename`.
/// - Lookup errors become `anyfiles_office._types.XlsxLookupError(KeyError)` (falling back to `KeyError`).
/// - Data/invalid/unsupported/limit/value errors become `anyfiles_office._types.XlsxDataError(ValueError)`.
fn xlsx_err_to_py(py: Python<'_>, mut err: XlsxError, path: Option<&Bound<'_, PyAny>>) -> PyErr {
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

fn lock_err() -> PyErr {
    PyRuntimeError::new_err("workbook or scanner lock poisoned")
}

// ---------------------------------------------------------------------------
// Native Workbook Handle

#[pyclass(name = "_NativeXlsxWorkbook", module = "anyfiles_office._native")]
pub struct NativeXlsxWorkbook {
    inner: Arc<Mutex<BridgeWorkbook>>,
}

impl NativeXlsxWorkbook {
    fn from_bridge(wb: BridgeWorkbook) -> Self {
        Self {
            inner: Arc::new(Mutex::new(wb)),
        }
    }
}

#[pymethods]
impl NativeXlsxWorkbook {
    #[new]
    fn new() -> Self {
        Self::from_bridge(BridgeWorkbook::new())
    }

    fn get_meta_json(&self) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        Ok(guard.get_meta_json())
    }

    fn set_date_system(&self, py: Python<'_>, ds: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_date_system(ds)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_active_tab(&self, py: Python<'_>, name: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_active_tab(name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_selected_tabs(&self, py: Python<'_>, names_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_selected_tabs(names_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_view(&self, py: Python<'_>, view_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_view(view_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_properties(props_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_extended_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_extended_properties(props_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_custom_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_custom_properties(props_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_protection(&self, py: Python<'_>, prot_json: Option<&str>) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_protection(prot_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_privacy(&self, privacy: bool) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard.set_privacy(privacy);
        Ok(())
    }

    fn set_calculation(&self, py: Python<'_>, calc_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_calculation(calc_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn get_theme<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyBytes>>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        Ok(guard.get_theme().map(|b| PyBytes::new(py, &b)))
    }

    fn set_theme(&self, data: Option<&[u8]>) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard.set_theme(data.map(|d| d.to_vec()));
        Ok(())
    }

    fn apply_theme(&self, py: Python<'_>, preset: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .apply_theme(preset)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_default_style(&self, py: Python<'_>, style_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_default_style(style_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_named_styles(&self, py: Python<'_>, map_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_named_styles(map_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn resolve_sheet(&self, py: Python<'_>, key_json: &str, exact_name: bool) -> PyResult<u32> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .resolve_sheet(key_json, exact_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_by_id(&self, py: Python<'_>, id: u32) -> PyResult<u32> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_by_id(id)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn add_sheet(&self, py: Python<'_>, name: &str, collision: Option<&str>) -> PyResult<u32> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .add_sheet(name, collision)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn remove_sheet(&self, py: Python<'_>, name: &str) -> PyResult<u32> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .remove_sheet(name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn move_sheet(&self, py: Python<'_>, name: &str, index: usize) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .move_sheet(name, index)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn copy_sheet_from(
        &self,
        py: Python<'_>,
        source_wb: &NativeXlsxWorkbook,
        source_sheet_id: u32,
        new_name: &str,
    ) -> PyResult<u32> {
        if Arc::ptr_eq(&self.inner, &source_wb.inner) {
            let mut guard = self.inner.lock().map_err(|_| lock_err())?;
            return guard
                .copy_sheet_same(source_sheet_id, new_name)
                .map_err(|e| xlsx_err_to_py(py, e, None));
        }
        let src = source_wb.inner.lock().map_err(|_| lock_err())?;
        let mut dst = self.inner.lock().map_err(|_| lock_err())?;
        dst.copy_sheet_from(&src, source_sheet_id, new_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn add_chart_sheet(&self, py: Python<'_>, name: &str, chart_json: &str) -> PyResult<u32> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .add_chart_sheet(name, chart_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn get_chart_sheet(&self, py: Python<'_>, name: &str) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .get_chart_sheet(name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_chart_sheet_name(&self, py: Python<'_>, sheet_id: u32, new_name: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_chart_sheet_name(sheet_id, new_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn set_chart_sheet_chart(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        chart_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .set_chart_sheet_chart(sheet_id, chart_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn put_name(&self, py: Python<'_>, def_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .put_name(def_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn delete_name(&self, name: &str, sheet: Option<&str>) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard.delete_name(name, sheet);
        Ok(())
    }

    fn define_name(&self, py: Python<'_>, name: &str, formula: Option<&str>) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .define_name(name, formula)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn names_at(&self, py: Python<'_>, sheet: &str, addr_json: &str) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .names_at(sheet, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    // ---- Worksheet operations ----

    fn sheet_meta(&self, py: Python<'_>, sheet_id: u32) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_meta(sheet_id)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_name(&self, py: Python<'_>, sheet_id: u32, new_name: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_name(sheet_id, new_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_visibility(&self, py: Python<'_>, sheet_id: u32, vis: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_visibility(sheet_id, vis)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_declared_range(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_declared_range(sheet_id, range)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_master(&self, py: Python<'_>, sheet_id: u32, addr_json: &str) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_master(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_get(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        proj_json: Option<&str>,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_get(sheet_id, addr_json, proj_json, false)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        val_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set(sheet_id, addr_json, val_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_stored_cell(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_stored_cell(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_stored_cell(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        cell_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_stored_cell(sheet_id, addr_json, cell_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_cells(&self, py: Python<'_>, sheet_id: u32, range: Option<&str>) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_cells(sheet_id, range)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_formula_references(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Vec<String>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_formula_references(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_formula_group(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        group_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_formula_group(sheet_id, group_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_rows(sheet_id, opts_json, false)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_sparse_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_sparse_rows(sheet_id, opts_json, false)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_matrix(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        proj_json: Option<&str>,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_matrix(sheet_id, proj_json, false)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_records(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_records(sheet_id, opts_json, false)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_formula_list(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: Option<&str>,
        constants: bool,
        temporals_display: bool,
    ) -> PyResult<Vec<String>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_formula_list(sheet_id, range, constants, temporals_display)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_write_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        start_json: &str,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_write_rows(sheet_id, start_json, rows_json, coercion_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_append_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_append_rows(sheet_id, rows_json, coercion_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_replace_rows(&self, py: Python<'_>, sheet_id: u32, rows_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_replace_rows(sheet_id, rows_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_get_style(&self, py: Python<'_>, sheet_id: u32, addr_json: &str) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_get_style(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_style(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        patch_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_style(sheet_id, range, patch_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_style_name(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        name: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_style_name(sheet_id, range, name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_merge(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        covered: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_merge(sheet_id, range, covered)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_unmerge(&self, py: Python<'_>, sheet_id: u32, range: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_unmerge(sheet_id, range)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_axis(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        axis: &str,
        index: u32,
    ) -> PyResult<String> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_axis(sheet_id, axis, index)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_axis(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        axis: &str,
        first: u32,
        last: u32,
        patch_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_axis(sheet_id, axis, first, last, patch_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_layout(&self, py: Python<'_>, sheet_id: u32, patch_json: &str) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_layout(sheet_id, patch_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_autofit(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        first: u32,
        last: u32,
        max_pixels: Option<f64>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_autofit(sheet_id, first, last, max_pixels)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_get_link(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_get_link(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_link(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        link_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_link(sheet_id, addr_json, link_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_get_note(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_get_note(sheet_id, addr_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_set_note(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        note_json: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_set_note(sheet_id, addr_json, note_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_put_object(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        obj_json: &str,
        binary_data: Option<&[u8]>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_put_object(sheet_id, obj_json, binary_data.map(|d| d.to_vec()))
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_remove_object(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        kind: &str,
        name: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_remove_object(sheet_id, kind, name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_edit_table(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        name: &str,
        axis: &str,
        edit_json: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_edit_table(sheet_id, name, axis, edit_json)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    #[allow(clippy::too_many_arguments)]
    fn sheet_splice(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        axis: &str,
        first: u32,
        delete_count: u32,
        insert_count: u32,
        inherit: Option<&str>,
        references: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_splice(
                sheet_id,
                axis,
                first,
                delete_count,
                insert_count,
                inherit,
                references,
            )
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_splice_cells(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        start_json: &str,
        delete_count: u32,
        values_json: &str,
        references: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_splice_cells(sheet_id, start_json, delete_count, values_json, references)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_copy_range(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        source: &str,
        target_json: &str,
        formulas: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_copy_range(sheet_id, source, target_json, formulas)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn sheet_move_range(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        source: &str,
        target_json: &str,
        formulas: Option<&str>,
        external_references: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .sheet_move_range(sheet_id, source, target_json, formulas, external_references)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    // ---- XlsxXml escape hatch ----

    fn xml_resolve_book(&self, py: Python<'_>, part: Option<&str>) -> PyResult<String> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_resolve_book(part)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_resolve_sheet(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        kind: Option<&str>,
        key: Option<&str>,
    ) -> PyResult<String> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_resolve_sheet(sheet_id, kind, key)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_read(&self, py: Python<'_>, target_json: &str, path: &str) -> PyResult<Option<String>> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_read(target_json, path)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_nodes(&self, py: Python<'_>, target_json: &str, path: &str) -> PyResult<Vec<String>> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_nodes(target_json, path)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_set(
        &self,
        py: Python<'_>,
        target_json: &str,
        path: &str,
        value: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_set(target_json, path, value)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_append(
        &self,
        py: Python<'_>,
        target_json: &str,
        parent: &str,
        xml: &str,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_append(target_json, parent, xml)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_replace(
        &self,
        py: Python<'_>,
        target_json: &str,
        path: &str,
        xml: Option<&str>,
    ) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_replace(target_json, path, xml)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_related(&self, py: Python<'_>, target_json: &str, id: &str) -> PyResult<String> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_related(target_json, id)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn xml_attach(
        &self,
        py: Python<'_>,
        target_json: &str,
        rel_type: &str,
        media_type: &str,
        data: &[u8],
    ) -> PyResult<String> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard
            .xml_attach(target_json, rel_type, media_type, data.to_vec())
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    // ---- Save (GIL released) ----

    fn save_bytes<'py>(
        &self,
        py: Python<'py>,
        options_json: Option<String>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let wb = Arc::clone(&self.inner);
        let bytes = py
            .detach(move || {
                let guard = wb
                    .lock()
                    .map_err(|_| XlsxError::value("workbook lock poisoned"))?;
                guard.save_to_bytes(options_json.as_deref())
            })
            .map_err(|e| xlsx_err_to_py(py, e, None))?;
        Ok(PyBytes::new(py, &bytes))
    }

    fn save_file(&self, path: &Bound<'_, PyAny>, options_json: Option<String>) -> PyResult<()> {
        let py = path.py();
        let file: PathBuf = path.extract()?;
        let wb = Arc::clone(&self.inner);
        py.detach(move || {
            let guard = wb
                .lock()
                .map_err(|_| XlsxError::value("workbook lock poisoned"))?;
            guard.save_to_file(&file, options_json.as_deref())
        })
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))
    }
}

// ---------------------------------------------------------------------------
// Native Open & Inspect Functions (GIL released)

#[pyfunction]
fn _xlsx_open_bytes(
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
fn _xlsx_open_file(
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
fn _xlsx_inspect_bytes(
    py: Python<'_>,
    bytes: &[u8],
    options_json: Option<String>,
) -> PyResult<String> {
    let owned = bytes.to_vec();
    py.detach(move || inspect_bytes(owned, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, None))
}

#[pyfunction]
fn _xlsx_inspect_file(path: &Bound<'_, PyAny>, options_json: Option<String>) -> PyResult<String> {
    let py = path.py();
    let file: PathBuf = path.extract()?;
    py.detach(move || inspect_file(&file, options_json.as_deref()))
        .map_err(|e| xlsx_err_to_py(py, e, Some(path)))
}

// ---------------------------------------------------------------------------
// Native Streaming Scanners (GIL released on batch pulls)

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
fn _xlsx_scan_sst_bytes(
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
fn _xlsx_scan_sst_file(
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
fn _xlsx_scan_rows_bytes(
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
fn _xlsx_scan_rows_file(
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
            guard.collect_records(opts_json.as_deref())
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
fn _xlsx_scan_sheets_bytes(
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
fn _xlsx_scan_sheets_file(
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

// ---------------------------------------------------------------------------
// Native Streaming Writer (GIL released on finish)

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
