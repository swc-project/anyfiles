//! Native PyO3 `_NativeXlsxWorkbook` handle and methods.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyfiles_office::xlsx::bridge::BridgeWorkbook;
use anyfiles_office::xlsx::error::XlsxError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use super::{lock_err, xlsx_err_to_py};

#[pyclass(name = "_NativeXlsxWorkbook", module = "anyfiles_office._native")]
pub struct NativeXlsxWorkbook {
    inner: Arc<Mutex<BridgeWorkbook>>,
}

impl NativeXlsxWorkbook {
    pub(super) fn from_bridge(wb: BridgeWorkbook) -> Self {
        Self {
            inner: Arc::new(Mutex::new(wb)),
        }
    }

    fn with_wb<T>(
        &self,
        py: Python<'_>,
        f: impl FnOnce(&BridgeWorkbook) -> Result<T, XlsxError>,
    ) -> PyResult<T> {
        let guard = self.inner.lock().map_err(|_| lock_err())?;
        f(&guard).map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn with_wb_mut<T>(
        &self,
        py: Python<'_>,
        f: impl FnOnce(&mut BridgeWorkbook) -> Result<T, XlsxError>,
    ) -> PyResult<T> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        f(&mut guard).map_err(|e| xlsx_err_to_py(py, e, None))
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
        self.with_wb_mut(py, |wb| wb.set_date_system(ds))
    }

    fn set_active_tab(&self, py: Python<'_>, name: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_active_tab(name))
    }

    fn set_selected_tabs(&self, py: Python<'_>, names_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_selected_tabs(names_json))
    }

    fn set_view(&self, py: Python<'_>, view_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_view(view_json))
    }

    fn set_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_properties(props_json))
    }

    fn set_extended_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_extended_properties(props_json))
    }

    fn set_custom_properties(&self, py: Python<'_>, props_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_custom_properties(props_json))
    }

    fn set_protection(&self, py: Python<'_>, prot_json: Option<&str>) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_protection(prot_json))
    }

    fn set_privacy(&self, privacy: bool) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard.set_privacy(privacy);
        Ok(())
    }

    fn set_calculation(&self, py: Python<'_>, calc_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_calculation(calc_json))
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
        self.with_wb_mut(py, |wb| wb.apply_theme(preset))
    }

    fn set_default_style(&self, py: Python<'_>, style_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_default_style(style_json))
    }

    fn set_named_styles(&self, py: Python<'_>, map_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_named_styles(map_json))
    }

    fn resolve_sheet(&self, py: Python<'_>, key_json: &str, exact_name: bool) -> PyResult<u32> {
        self.with_wb(py, |wb| wb.resolve_sheet(key_json, exact_name))
    }

    fn sheet_by_id(&self, py: Python<'_>, id: u32) -> PyResult<u32> {
        self.with_wb(py, |wb| wb.sheet_by_id(id))
    }

    fn add_sheet(&self, py: Python<'_>, name: &str, collision: Option<&str>) -> PyResult<u32> {
        self.with_wb_mut(py, |wb| wb.add_sheet(name, collision))
    }

    fn remove_sheet(&self, py: Python<'_>, name: &str) -> PyResult<u32> {
        self.with_wb_mut(py, |wb| wb.remove_sheet(name))
    }

    fn move_sheet(&self, py: Python<'_>, name: &str, index: usize) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.move_sheet(name, index))
    }

    fn copy_sheet_from(
        &self,
        py: Python<'_>,
        source_wb: &NativeXlsxWorkbook,
        source_sheet_id: u32,
        new_name: &str,
    ) -> PyResult<u32> {
        if Arc::ptr_eq(&self.inner, &source_wb.inner) {
            return self.with_wb_mut(py, |wb| wb.copy_sheet_same(source_sheet_id, new_name));
        }
        // Lock the two workbooks in a fixed order (by address). Two threads that copy in
        // opposite directions would otherwise each hold the lock that the other one wants.
        let (src, mut dst) = if Arc::as_ptr(&source_wb.inner) < Arc::as_ptr(&self.inner) {
            let src = source_wb.inner.lock().map_err(|_| lock_err())?;
            let dst = self.inner.lock().map_err(|_| lock_err())?;
            (src, dst)
        } else {
            let dst = self.inner.lock().map_err(|_| lock_err())?;
            let src = source_wb.inner.lock().map_err(|_| lock_err())?;
            (src, dst)
        };
        dst.copy_sheet_from(&src, source_sheet_id, new_name)
            .map_err(|e| xlsx_err_to_py(py, e, None))
    }

    fn add_chart_sheet(&self, py: Python<'_>, name: &str, chart_json: &str) -> PyResult<u32> {
        self.with_wb_mut(py, |wb| wb.add_chart_sheet(name, chart_json))
    }

    fn get_chart_sheet(&self, py: Python<'_>, name: &str) -> PyResult<String> {
        self.with_wb(py, |wb| wb.get_chart_sheet(name))
    }

    fn set_chart_sheet_name(&self, py: Python<'_>, sheet_id: u32, new_name: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_chart_sheet_name(sheet_id, new_name))
    }

    fn set_chart_sheet_chart(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        chart_json: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.set_chart_sheet_chart(sheet_id, chart_json))
    }

    fn put_name(&self, py: Python<'_>, def_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.put_name(def_json))
    }

    fn delete_name(&self, name: &str, sheet: Option<&str>) -> PyResult<()> {
        let mut guard = self.inner.lock().map_err(|_| lock_err())?;
        guard.delete_name(name, sheet);
        Ok(())
    }

    fn define_name(&self, py: Python<'_>, name: &str, formula: Option<&str>) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.define_name(name, formula))
    }

    fn names_at(&self, py: Python<'_>, sheet: &str, addr_json: &str) -> PyResult<String> {
        self.with_wb(py, |wb| wb.names_at(sheet, addr_json))
    }

    // ---- Worksheet operations ----

    fn sheet_meta(&self, py: Python<'_>, sheet_id: u32) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_meta(sheet_id))
    }

    fn sheet_set_name(&self, py: Python<'_>, sheet_id: u32, new_name: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_name(sheet_id, new_name))
    }

    fn sheet_set_visibility(&self, py: Python<'_>, sheet_id: u32, vis: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_visibility(sheet_id, vis))
    }

    fn sheet_set_declared_range(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_declared_range(sheet_id, range))
    }

    fn sheet_master(&self, py: Python<'_>, sheet_id: u32, addr_json: &str) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_master(sheet_id, addr_json))
    }

    fn sheet_get(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        proj_json: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_get(sheet_id, addr_json, proj_json, false))
    }

    fn sheet_set(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        val_json: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set(sheet_id, addr_json, val_json))
    }

    fn sheet_stored_cell(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        self.with_wb(py, |wb| wb.sheet_stored_cell(sheet_id, addr_json))
    }

    fn sheet_set_stored_cell(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        cell_json: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_set_stored_cell(sheet_id, addr_json, cell_json)
        })
    }

    fn sheet_cells(&self, py: Python<'_>, sheet_id: u32, range: Option<&str>) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_cells(sheet_id, range))
    }

    fn sheet_formula_references(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Vec<String>> {
        self.with_wb(py, |wb| wb.sheet_formula_references(sheet_id, addr_json))
    }

    fn sheet_set_formula_group(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        group_json: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_formula_group(sheet_id, group_json))
    }

    fn sheet_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_rows(sheet_id, opts_json, false))
    }

    fn sheet_sparse_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_sparse_rows(sheet_id, opts_json, false))
    }

    fn sheet_matrix(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        proj_json: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_matrix(sheet_id, proj_json, false))
    }

    fn sheet_records(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        opts_json: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_records(sheet_id, opts_json, false))
    }

    fn sheet_formula_list(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: Option<&str>,
        constants: bool,
        temporals_display: bool,
    ) -> PyResult<Vec<String>> {
        self.with_wb(py, |wb| {
            wb.sheet_formula_list(sheet_id, range, constants, temporals_display)
        })
    }

    fn sheet_write_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        start_json: &str,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_write_rows(sheet_id, start_json, rows_json, coercion_json)
        })
    }

    fn sheet_append_rows(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_append_rows(sheet_id, rows_json, coercion_json)
        })
    }

    fn sheet_replace_rows(&self, py: Python<'_>, sheet_id: u32, rows_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_replace_rows(sheet_id, rows_json))
    }

    fn sheet_get_style(&self, py: Python<'_>, sheet_id: u32, addr_json: &str) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_get_style(sheet_id, addr_json))
    }

    fn sheet_set_style(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        patch_json: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_style(sheet_id, range, patch_json))
    }

    fn sheet_set_style_name(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        name: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_style_name(sheet_id, range, name))
    }

    fn sheet_merge(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        range: &str,
        covered: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_merge(sheet_id, range, covered))
    }

    fn sheet_unmerge(&self, py: Python<'_>, sheet_id: u32, range: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_unmerge(sheet_id, range))
    }

    fn sheet_axis(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        axis: &str,
        index: u32,
    ) -> PyResult<String> {
        self.with_wb(py, |wb| wb.sheet_axis(sheet_id, axis, index))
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
        self.with_wb_mut(py, |wb| {
            wb.sheet_set_axis(sheet_id, axis, first, last, patch_json)
        })
    }

    fn sheet_set_layout(&self, py: Python<'_>, sheet_id: u32, patch_json: &str) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_layout(sheet_id, patch_json))
    }

    fn sheet_autofit(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        first: u32,
        last: u32,
        max_pixels: Option<f64>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_autofit(sheet_id, first, last, max_pixels))
    }

    fn sheet_get_link(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        self.with_wb(py, |wb| wb.sheet_get_link(sheet_id, addr_json))
    }

    fn sheet_set_link(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        link_json: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_link(sheet_id, addr_json, link_json))
    }

    fn sheet_get_note(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
    ) -> PyResult<Option<String>> {
        self.with_wb(py, |wb| wb.sheet_get_note(sheet_id, addr_json))
    }

    fn sheet_set_note(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        addr_json: &str,
        note_json: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_set_note(sheet_id, addr_json, note_json))
    }

    fn sheet_put_object(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        obj_json: &str,
        binary_data: Option<&[u8]>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_put_object(sheet_id, obj_json, binary_data.map(|d| d.to_vec()))
        })
    }

    fn sheet_remove_object(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        kind: &str,
        name: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.sheet_remove_object(sheet_id, kind, name))
    }

    fn sheet_edit_table(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        name: &str,
        axis: &str,
        edit_json: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_edit_table(sheet_id, name, axis, edit_json)
        })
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
        self.with_wb_mut(py, |wb| {
            wb.sheet_splice(
                sheet_id,
                axis,
                first,
                delete_count,
                insert_count,
                inherit,
                references,
            )
        })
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
        self.with_wb_mut(py, |wb| {
            wb.sheet_splice_cells(sheet_id, start_json, delete_count, values_json, references)
        })
    }

    fn sheet_copy_range(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        source: &str,
        target_json: &str,
        formulas: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| {
            wb.sheet_copy_range(sheet_id, source, target_json, formulas)
        })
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
        self.with_wb_mut(py, |wb| {
            wb.sheet_move_range(sheet_id, source, target_json, formulas, external_references)
        })
    }

    // ---- XlsxXml escape hatch ----

    fn xml_resolve_book(&self, py: Python<'_>, part: Option<&str>) -> PyResult<String> {
        self.with_wb_mut(py, |wb| wb.xml_resolve_book(part))
    }

    fn xml_resolve_sheet(
        &self,
        py: Python<'_>,
        sheet_id: u32,
        kind: Option<&str>,
        key: Option<&str>,
    ) -> PyResult<String> {
        self.with_wb_mut(py, |wb| wb.xml_resolve_sheet(sheet_id, kind, key))
    }

    fn xml_read(&self, py: Python<'_>, target_json: &str, path: &str) -> PyResult<Option<String>> {
        self.with_wb_mut(py, |wb| wb.xml_read(target_json, path))
    }

    fn xml_nodes(&self, py: Python<'_>, target_json: &str, path: &str) -> PyResult<Vec<String>> {
        self.with_wb_mut(py, |wb| wb.xml_nodes(target_json, path))
    }

    fn xml_set(
        &self,
        py: Python<'_>,
        target_json: &str,
        path: &str,
        value: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.xml_set(target_json, path, value))
    }

    fn xml_append(
        &self,
        py: Python<'_>,
        target_json: &str,
        parent: &str,
        xml: &str,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.xml_append(target_json, parent, xml))
    }

    fn xml_replace(
        &self,
        py: Python<'_>,
        target_json: &str,
        path: &str,
        xml: Option<&str>,
    ) -> PyResult<()> {
        self.with_wb_mut(py, |wb| wb.xml_replace(target_json, path, xml))
    }

    fn xml_related(&self, py: Python<'_>, target_json: &str, id: &str) -> PyResult<String> {
        self.with_wb_mut(py, |wb| wb.xml_related(target_json, id))
    }

    fn xml_attach(
        &self,
        py: Python<'_>,
        target_json: &str,
        rel_type: &str,
        media_type: &str,
        data: &[u8],
    ) -> PyResult<String> {
        self.with_wb_mut(py, |wb| {
            wb.xml_attach(target_json, rel_type, media_type, data.to_vec())
        })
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
