//! Native NAPI-RS `NativeXlsxWorkbook` handle and methods.

use std::sync::{Arc, Mutex, MutexGuard};

use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_office::xlsx::bridge::BridgeWorkbook;
use anyfiles_office::xlsx::error::XlsxError;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use super::io::{SaveBytesTask, SaveFileTask};
use super::xlsx_err_to_napi;

#[napi]
pub struct NativeXlsxWorkbook {
    inner: Arc<Mutex<BridgeWorkbook>>,
}

impl Default for NativeXlsxWorkbook {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeXlsxWorkbook {
    pub(super) fn from_bridge(wb: BridgeWorkbook) -> Self {
        Self {
            inner: Arc::new(Mutex::new(wb)),
        }
    }

    fn lock_wb(&self) -> Result<MutexGuard<'_, BridgeWorkbook>> {
        self.inner
            .lock()
            .map_err(|_| Error::from_reason("workbook lock poisoned"))
    }

    fn with_wb<T>(
        &self,
        env: &Env,
        f: impl FnOnce(&BridgeWorkbook) -> std::result::Result<T, XlsxError>,
    ) -> Result<T> {
        let guard = self.lock_wb()?;
        f(&guard).map_err(|e| xlsx_err_to_napi(env, e, None))
    }

    fn with_wb_mut<T>(
        &self,
        env: &Env,
        f: impl FnOnce(&mut BridgeWorkbook) -> std::result::Result<T, XlsxError>,
    ) -> Result<T> {
        let mut guard = self.lock_wb()?;
        f(&mut guard).map_err(|e| xlsx_err_to_napi(env, e, None))
    }
}

#[napi]
impl NativeXlsxWorkbook {
    #[napi(constructor, catch_unwind)]
    pub fn new() -> Self {
        Self::from_bridge(BridgeWorkbook::new())
    }

    #[napi(catch_unwind)]
    pub fn get_meta_json(&self) -> Result<String> {
        Ok(self.lock_wb()?.get_meta_json())
    }

    #[napi(catch_unwind)]
    pub fn set_date_system(&self, env: Env, ds: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_date_system(&ds))
    }

    #[napi(catch_unwind)]
    pub fn set_active_tab(&self, env: Env, name: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_active_tab(&name))
    }

    #[napi(catch_unwind)]
    pub fn set_selected_tabs(&self, env: Env, names_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_selected_tabs(&names_json))
    }

    #[napi(catch_unwind)]
    pub fn set_view(&self, env: Env, view_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_view(&view_json))
    }

    #[napi(catch_unwind)]
    pub fn set_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_properties(&props_json))
    }

    #[napi(catch_unwind)]
    pub fn set_extended_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_extended_properties(&props_json))
    }

    #[napi(catch_unwind)]
    pub fn set_custom_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_custom_properties(&props_json))
    }

    #[napi(catch_unwind)]
    pub fn set_protection(&self, env: Env, prot_json: Option<String>) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_protection(prot_json.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn set_privacy(&self, privacy: bool) -> Result<()> {
        self.lock_wb()?.set_privacy(privacy);
        Ok(())
    }

    #[napi(catch_unwind)]
    pub fn set_calculation(&self, env: Env, calc_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_calculation(&calc_json))
    }

    #[napi(catch_unwind)]
    pub fn get_theme(&self) -> Result<Option<Uint8Array>> {
        Ok(self.lock_wb()?.get_theme().map(Uint8Array::from))
    }

    #[napi(catch_unwind)]
    pub fn set_theme(&self, data: Option<&[u8]>) -> Result<()> {
        self.lock_wb()?.set_theme(data.map(|d| d.to_vec()));
        Ok(())
    }

    #[napi(catch_unwind)]
    pub fn apply_theme(&self, env: Env, preset: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.apply_theme(&preset))
    }

    #[napi(catch_unwind)]
    pub fn set_default_style(&self, env: Env, style_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_default_style(&style_json))
    }

    #[napi(catch_unwind)]
    pub fn set_named_styles(&self, env: Env, map_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_named_styles(&map_json))
    }

    #[napi(catch_unwind)]
    pub fn resolve_sheet(&self, env: Env, key_json: String, exact_name: bool) -> Result<u32> {
        self.with_wb(&env, |wb| wb.resolve_sheet(&key_json, exact_name))
    }

    #[napi(catch_unwind)]
    pub fn sheet_by_id(&self, env: Env, id: u32) -> Result<u32> {
        self.with_wb(&env, |wb| wb.sheet_by_id(id))
    }

    #[napi(catch_unwind)]
    pub fn add_sheet(&self, env: Env, name: String, collision: Option<String>) -> Result<u32> {
        self.with_wb_mut(&env, |wb| wb.add_sheet(&name, collision.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn remove_sheet(&self, env: Env, name: String) -> Result<u32> {
        self.with_wb_mut(&env, |wb| wb.remove_sheet(&name))
    }

    #[napi(catch_unwind)]
    pub fn move_sheet(&self, env: Env, name: String, index: u32) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.move_sheet(&name, index as usize))
    }

    #[napi(catch_unwind)]
    pub fn copy_sheet_same(&self, env: Env, source_sheet_id: u32, new_name: String) -> Result<u32> {
        self.with_wb_mut(&env, |wb| wb.copy_sheet_same(source_sheet_id, &new_name))
    }

    #[napi(catch_unwind)]
    pub fn copy_sheet_from(
        &self,
        env: Env,
        source_wb: &NativeXlsxWorkbook,
        source_sheet_id: u32,
        new_name: String,
    ) -> Result<u32> {
        if Arc::ptr_eq(&self.inner, &source_wb.inner) {
            return self.copy_sheet_same(env, source_sheet_id, new_name);
        }
        let src = source_wb.lock_wb()?;
        let mut dst = self.lock_wb()?;
        dst.copy_sheet_from(&src, source_sheet_id, &new_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn add_chart_sheet(&self, env: Env, name: String, chart_json: String) -> Result<u32> {
        self.with_wb_mut(&env, |wb| wb.add_chart_sheet(&name, &chart_json))
    }

    #[napi(catch_unwind)]
    pub fn get_chart_sheet(&self, env: Env, name: String) -> Result<String> {
        self.with_wb(&env, |wb| wb.get_chart_sheet(&name))
    }

    #[napi(catch_unwind)]
    pub fn set_chart_sheet_name(&self, env: Env, sheet_id: u32, new_name: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_chart_sheet_name(sheet_id, &new_name))
    }

    #[napi(catch_unwind)]
    pub fn set_chart_sheet_chart(&self, env: Env, sheet_id: u32, chart_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.set_chart_sheet_chart(sheet_id, &chart_json))
    }

    #[napi(catch_unwind)]
    pub fn put_name(&self, env: Env, def_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.put_name(&def_json))
    }

    #[napi(catch_unwind)]
    pub fn delete_name(&self, name: String, sheet: Option<String>) -> Result<()> {
        self.lock_wb()?.delete_name(&name, sheet.as_deref());
        Ok(())
    }

    #[napi(catch_unwind)]
    pub fn define_name(&self, env: Env, name: String, formula: Option<String>) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.define_name(&name, formula.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn names_at(&self, env: Env, sheet: String, addr_json: String) -> Result<String> {
        self.with_wb(&env, |wb| wb.names_at(&sheet, &addr_json))
    }

    // ---- Worksheet methods ----

    #[napi(catch_unwind)]
    pub fn sheet_meta(&self, env: Env, sheet_id: u32) -> Result<String> {
        self.with_wb(&env, |wb| wb.sheet_meta(sheet_id))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_name(&self, env: Env, sheet_id: u32, new_name: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_name(sheet_id, &new_name))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_visibility(&self, env: Env, sheet_id: u32, vis: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_visibility(sheet_id, &vis))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_declared_range(
        &self,
        env: Env,
        sheet_id: u32,
        range: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_set_declared_range(sheet_id, range.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_master(&self, env: Env, sheet_id: u32, addr_json: String) -> Result<String> {
        self.with_wb(&env, |wb| wb.sheet_master(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        proj_json: Option<String>,
    ) -> Result<String> {
        self.with_wb(&env, |wb| {
            wb.sheet_get(sheet_id, &addr_json, proj_json.as_deref(), true)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_set(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        val_json: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set(sheet_id, &addr_json, &val_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_stored_cell(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.with_wb(&env, |wb| wb.sheet_stored_cell(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_stored_cell(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        cell_json: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_set_stored_cell(sheet_id, &addr_json, cell_json.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_cells(&self, env: Env, sheet_id: u32, range: Option<String>) -> Result<String> {
        self.with_wb(&env, |wb| wb.sheet_cells(sheet_id, range.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn sheet_formula_references(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Vec<String>> {
        self.with_wb(&env, |wb| wb.sheet_formula_references(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_formula_group(
        &self,
        env: Env,
        sheet_id: u32,
        group_json: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_formula_group(sheet_id, &group_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_rows(&self, env: Env, sheet_id: u32, opts_json: Option<String>) -> Result<String> {
        self.with_wb(&env, |wb| {
            wb.sheet_rows(sheet_id, opts_json.as_deref(), true)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_sparse_rows(
        &self,
        env: Env,
        sheet_id: u32,
        opts_json: Option<String>,
    ) -> Result<String> {
        self.with_wb(&env, |wb| {
            wb.sheet_sparse_rows(sheet_id, opts_json.as_deref(), true)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_matrix(
        &self,
        env: Env,
        sheet_id: u32,
        proj_json: Option<String>,
    ) -> Result<String> {
        self.with_wb(&env, |wb| {
            wb.sheet_matrix(sheet_id, proj_json.as_deref(), true)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_records(
        &self,
        env: Env,
        sheet_id: u32,
        opts_json: Option<String>,
    ) -> Result<String> {
        self.with_wb(&env, |wb| {
            wb.sheet_records(sheet_id, opts_json.as_deref(), true)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_formula_list(
        &self,
        env: Env,
        sheet_id: u32,
        range: Option<String>,
        constants: bool,
        temporals_display: bool,
    ) -> Result<Vec<String>> {
        self.with_wb(&env, |wb| {
            wb.sheet_formula_list(sheet_id, range.as_deref(), constants, temporals_display)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_write_rows(
        &self,
        env: Env,
        sheet_id: u32,
        start_json: String,
        rows_json: String,
        coercion_json: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_write_rows(sheet_id, &start_json, &rows_json, coercion_json.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_append_rows(
        &self,
        env: Env,
        sheet_id: u32,
        rows_json: String,
        coercion_json: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_append_rows(sheet_id, &rows_json, coercion_json.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_replace_rows(&self, env: Env, sheet_id: u32, rows_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_replace_rows(sheet_id, &rows_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_style(&self, env: Env, sheet_id: u32, addr_json: String) -> Result<String> {
        self.with_wb(&env, |wb| wb.sheet_get_style(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_style(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        patch_json: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_style(sheet_id, &range, &patch_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_style_name(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        name: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_style_name(sheet_id, &range, &name))
    }

    #[napi(catch_unwind)]
    pub fn sheet_merge(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        covered: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_merge(sheet_id, &range, covered.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_unmerge(&self, env: Env, sheet_id: u32, range: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_unmerge(sheet_id, &range))
    }

    #[napi(catch_unwind)]
    pub fn sheet_axis(&self, env: Env, sheet_id: u32, axis: String, index: u32) -> Result<String> {
        self.with_wb(&env, |wb| wb.sheet_axis(sheet_id, &axis, index))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_axis(
        &self,
        env: Env,
        sheet_id: u32,
        axis: String,
        first: u32,
        last: u32,
        patch_json: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_set_axis(sheet_id, &axis, first, last, &patch_json)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_layout(&self, env: Env, sheet_id: u32, patch_json: String) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_set_layout(sheet_id, &patch_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_autofit(
        &self,
        env: Env,
        sheet_id: u32,
        first: u32,
        last: u32,
        max_pixels: Option<f64>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_autofit(sheet_id, first, last, max_pixels)
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_link(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.with_wb(&env, |wb| wb.sheet_get_link(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_link(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        link_json: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_set_link(sheet_id, &addr_json, link_json.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_note(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.with_wb(&env, |wb| wb.sheet_get_note(sheet_id, &addr_json))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_note(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        note_json: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_set_note(sheet_id, &addr_json, note_json.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_put_object(
        &self,
        env: Env,
        sheet_id: u32,
        obj_json: String,
        binary_data: Option<&[u8]>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_put_object(sheet_id, &obj_json, binary_data.map(|d| d.to_vec()))
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_remove_object(
        &self,
        env: Env,
        sheet_id: u32,
        kind: String,
        name: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.sheet_remove_object(sheet_id, &kind, &name))
    }

    #[napi(catch_unwind)]
    pub fn sheet_edit_table(
        &self,
        env: Env,
        sheet_id: u32,
        name: String,
        axis: String,
        edit_json: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_edit_table(sheet_id, &name, &axis, &edit_json)
        })
    }

    #[napi(catch_unwind)]
    #[allow(clippy::too_many_arguments)]
    pub fn sheet_splice(
        &self,
        env: Env,
        sheet_id: u32,
        axis: String,
        first: u32,
        delete_count: u32,
        insert_count: u32,
        inherit: Option<String>,
        references: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_splice(
                sheet_id,
                &axis,
                first,
                delete_count,
                insert_count,
                inherit.as_deref(),
                references.as_deref(),
            )
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_splice_cells(
        &self,
        env: Env,
        sheet_id: u32,
        start_json: String,
        delete_count: u32,
        values_json: String,
        references: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_splice_cells(
                sheet_id,
                &start_json,
                delete_count,
                &values_json,
                references.as_deref(),
            )
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_copy_range(
        &self,
        env: Env,
        sheet_id: u32,
        source: String,
        target_json: String,
        formulas: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_copy_range(sheet_id, &source, &target_json, formulas.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn sheet_move_range(
        &self,
        env: Env,
        sheet_id: u32,
        source: String,
        target_json: String,
        formulas: Option<String>,
        external_references: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.sheet_move_range(
                sheet_id,
                &source,
                &target_json,
                formulas.as_deref(),
                external_references.as_deref(),
            )
        })
    }

    // ---- XlsxXml escape hatch ----

    #[napi(catch_unwind)]
    pub fn xml_resolve_book(&self, env: Env, part: Option<String>) -> Result<String> {
        self.with_wb_mut(&env, |wb| wb.xml_resolve_book(part.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn xml_resolve_sheet(
        &self,
        env: Env,
        sheet_id: u32,
        kind: Option<String>,
        key: Option<String>,
    ) -> Result<String> {
        self.with_wb_mut(&env, |wb| {
            wb.xml_resolve_sheet(sheet_id, kind.as_deref(), key.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn xml_read(&self, env: Env, target_json: String, path: String) -> Result<Option<String>> {
        self.with_wb_mut(&env, |wb| wb.xml_read(&target_json, &path))
    }

    #[napi(catch_unwind)]
    pub fn xml_nodes(&self, env: Env, target_json: String, path: String) -> Result<Vec<String>> {
        self.with_wb_mut(&env, |wb| wb.xml_nodes(&target_json, &path))
    }

    #[napi(catch_unwind)]
    pub fn xml_set(
        &self,
        env: Env,
        target_json: String,
        path: String,
        value: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.xml_set(&target_json, &path, value.as_deref()))
    }

    #[napi(catch_unwind)]
    pub fn xml_append(
        &self,
        env: Env,
        target_json: String,
        parent: String,
        xml: String,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| wb.xml_append(&target_json, &parent, &xml))
    }

    #[napi(catch_unwind)]
    pub fn xml_replace(
        &self,
        env: Env,
        target_json: String,
        path: String,
        xml: Option<String>,
    ) -> Result<()> {
        self.with_wb_mut(&env, |wb| {
            wb.xml_replace(&target_json, &path, xml.as_deref())
        })
    }

    #[napi(catch_unwind)]
    pub fn xml_related(&self, env: Env, target_json: String, id: String) -> Result<String> {
        self.with_wb_mut(&env, |wb| wb.xml_related(&target_json, &id))
    }

    #[napi(catch_unwind)]
    pub fn xml_attach(
        &self,
        env: Env,
        target_json: String,
        rel_type: String,
        media_type: String,
        data: &[u8],
    ) -> Result<String> {
        self.with_wb_mut(&env, |wb| {
            wb.xml_attach(&target_json, &rel_type, &media_type, data.to_vec())
        })
    }

    // ---- Save Sync & Async ----

    #[napi(catch_unwind)]
    pub fn save_bytes_sync(&self, env: Env, options_json: Option<String>) -> Result<Buffer> {
        let bytes = self.with_wb(&env, |wb| wb.save_to_bytes(options_json.as_deref()))?;
        Ok(Buffer::from(bytes))
    }

    #[napi(catch_unwind)]
    pub fn save_file_sync(
        &self,
        env: Env,
        path: String,
        options_json: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .save_to_file(&path, options_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, Some(&path)))
    }

    #[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
    pub fn save_bytes(&self, options_json: Option<String>) -> AsyncTask<PanicSafe> {
        async_task(SaveBytesTask {
            wb: Arc::clone(&self.inner),
            options_json,
        })
    }

    #[napi(catch_unwind, ts_return_type = "Promise<void>")]
    pub fn save_file(&self, path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
        async_task(SaveFileTask {
            wb: Arc::clone(&self.inner),
            path,
            options_json,
        })
    }
}
