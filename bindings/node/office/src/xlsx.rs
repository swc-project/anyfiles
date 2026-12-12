//! Native NAPI-RS bindings for XLSX reading, editing, writing, scanning, and streaming.

use std::sync::{Arc, Mutex};

use anyfiles::source::errno_name;
use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_office::xlsx::bridge::{
    BridgeRowScanner, BridgeSharedStringScanner, BridgeSheetScanner, BridgeStreamWriter,
    BridgeWorkbook, inspect_bytes, inspect_file,
};
use anyfiles_office::xlsx::bridge_codec::error_to_json;
use anyfiles_office::xlsx::error::{XlsxError, XlsxErrorCode};
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// Converts an [`XlsxError`] into a JS `Error` carrying the exact structured metadata
/// (`code`, `reason`, `sheet`, `address`, `requested`, `available`, and Node errno `code`/`path`
/// for I/O failures).
fn xlsx_err_to_napi(env: &Env, err: XlsxError, path: Option<&str>) -> Error {
    let build = || -> Result<Error> {
        if err.code == XlsxErrorCode::Io
            && let Some(io) = &err.io
        {
            let errno = errno_name(io);
            let msg = match (errno, path) {
                (Some(c), Some(p)) => format!("{c}: {io}, '{p}'"),
                (Some(c), None) => format!("{c}: {io}"),
                (None, Some(p)) => format!("{io}, '{p}'"),
                (None, None) => io.to_string(),
            };
            let mut obj = env.create_error(Error::from_reason(msg))?;
            obj.set_named_property("code", errno.unwrap_or("ERR_IO"))?;
            if let Some(p) = path {
                obj.set_named_property("path", p)?;
            }
            return Ok(Error::from_unknown_without_coercion(obj.to_unknown()));
        }

        let mut obj = env.create_error(Error::from_reason(err.message.clone()))?;
        obj.set_named_property("code", err.code.as_str())?;
        if let Some(reason) = err.reason {
            obj.set_named_property("reason", reason.as_str())?;
        }
        if let Some(sheet) = &err.sheet {
            obj.set_named_property("sheet", sheet.as_str())?;
        }
        if let Some(addr) = &err.address {
            obj.set_named_property("address", addr.as_str())?;
        }
        if let Some(req) = &err.requested {
            match req {
                anyfiles_office::xlsx::error::RequestedKey::Name(s) => {
                    obj.set_named_property("requested", s.as_str())?;
                }
                anyfiles_office::xlsx::error::RequestedKey::Index(i) => {
                    obj.set_named_property("requested", *i as f64)?;
                }
            }
        }
        if let Some(avail) = &err.available {
            obj.set_named_property("available", avail.clone())?;
        }
        obj.set_named_property("__xlsxErrorJson", error_to_json(&err))?;
        Ok(Error::from_unknown_without_coercion(obj.to_unknown()))
    };
    build().unwrap_or_else(|e| e)
}

// ---------------------------------------------------------------------------
// Native Workbook Handle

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
    fn from_bridge(wb: BridgeWorkbook) -> Self {
        Self {
            inner: Arc::new(Mutex::new(wb)),
        }
    }

    fn lock_wb(&self) -> Result<std::sync::MutexGuard<'_, BridgeWorkbook>> {
        self.inner
            .lock()
            .map_err(|_| Error::from_reason("workbook lock poisoned"))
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
        self.lock_wb()?
            .set_date_system(&ds)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_active_tab(&self, env: Env, name: String) -> Result<()> {
        self.lock_wb()?
            .set_active_tab(&name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_selected_tabs(&self, env: Env, names_json: String) -> Result<()> {
        self.lock_wb()?
            .set_selected_tabs(&names_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_view(&self, env: Env, view_json: String) -> Result<()> {
        self.lock_wb()?
            .set_view(&view_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.lock_wb()?
            .set_properties(&props_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_extended_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.lock_wb()?
            .set_extended_properties(&props_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_custom_properties(&self, env: Env, props_json: String) -> Result<()> {
        self.lock_wb()?
            .set_custom_properties(&props_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_protection(&self, env: Env, prot_json: Option<String>) -> Result<()> {
        self.lock_wb()?
            .set_protection(prot_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_privacy(&self, privacy: bool) -> Result<()> {
        self.lock_wb()?.set_privacy(privacy);
        Ok(())
    }

    #[napi(catch_unwind)]
    pub fn set_calculation(&self, env: Env, calc_json: String) -> Result<()> {
        self.lock_wb()?
            .set_calculation(&calc_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .apply_theme(&preset)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_default_style(&self, env: Env, style_json: String) -> Result<()> {
        self.lock_wb()?
            .set_default_style(&style_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_named_styles(&self, env: Env, map_json: String) -> Result<()> {
        self.lock_wb()?
            .set_named_styles(&map_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn resolve_sheet(&self, env: Env, key_json: String, exact_name: bool) -> Result<u32> {
        self.lock_wb()?
            .resolve_sheet(&key_json, exact_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_by_id(&self, env: Env, id: u32) -> Result<u32> {
        self.lock_wb()?
            .sheet_by_id(id)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn add_sheet(&self, env: Env, name: String, collision: Option<String>) -> Result<u32> {
        self.lock_wb()?
            .add_sheet(&name, collision.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn remove_sheet(&self, env: Env, name: String) -> Result<u32> {
        self.lock_wb()?
            .remove_sheet(&name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn move_sheet(&self, env: Env, name: String, index: u32) -> Result<()> {
        self.lock_wb()?
            .move_sheet(&name, index as usize)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn copy_sheet_same(&self, env: Env, source_sheet_id: u32, new_name: String) -> Result<u32> {
        self.lock_wb()?
            .copy_sheet_same(source_sheet_id, &new_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .add_chart_sheet(&name, &chart_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn get_chart_sheet(&self, env: Env, name: String) -> Result<String> {
        self.lock_wb()?
            .get_chart_sheet(&name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_chart_sheet_name(&self, env: Env, sheet_id: u32, new_name: String) -> Result<()> {
        self.lock_wb()?
            .set_chart_sheet_name(sheet_id, &new_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn set_chart_sheet_chart(&self, env: Env, sheet_id: u32, chart_json: String) -> Result<()> {
        self.lock_wb()?
            .set_chart_sheet_chart(sheet_id, &chart_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn put_name(&self, env: Env, def_json: String) -> Result<()> {
        self.lock_wb()?
            .put_name(&def_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn delete_name(&self, name: String, sheet: Option<String>) -> Result<()> {
        self.lock_wb()?.delete_name(&name, sheet.as_deref());
        Ok(())
    }

    #[napi(catch_unwind)]
    pub fn define_name(&self, env: Env, name: String, formula: Option<String>) -> Result<()> {
        self.lock_wb()?
            .define_name(&name, formula.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn names_at(&self, env: Env, sheet: String, addr_json: String) -> Result<String> {
        self.lock_wb()?
            .names_at(&sheet, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    // ---- Worksheet methods ----

    #[napi(catch_unwind)]
    pub fn sheet_meta(&self, env: Env, sheet_id: u32) -> Result<String> {
        self.lock_wb()?
            .sheet_meta(sheet_id)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_name(&self, env: Env, sheet_id: u32, new_name: String) -> Result<()> {
        self.lock_wb()?
            .sheet_set_name(sheet_id, &new_name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_visibility(&self, env: Env, sheet_id: u32, vis: String) -> Result<()> {
        self.lock_wb()?
            .sheet_set_visibility(sheet_id, &vis)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_declared_range(
        &self,
        env: Env,
        sheet_id: u32,
        range: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_declared_range(sheet_id, range.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_master(&self, env: Env, sheet_id: u32, addr_json: String) -> Result<String> {
        self.lock_wb()?
            .sheet_master(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        proj_json: Option<String>,
    ) -> Result<String> {
        self.lock_wb()?
            .sheet_get(sheet_id, &addr_json, proj_json.as_deref(), true)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        val_json: String,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set(sheet_id, &addr_json, &val_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_stored_cell(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.lock_wb()?
            .sheet_stored_cell(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_stored_cell(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        cell_json: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_stored_cell(sheet_id, &addr_json, cell_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_cells(&self, env: Env, sheet_id: u32, range: Option<String>) -> Result<String> {
        self.lock_wb()?
            .sheet_cells(sheet_id, range.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_formula_references(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Vec<String>> {
        self.lock_wb()?
            .sheet_formula_references(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_formula_group(
        &self,
        env: Env,
        sheet_id: u32,
        group_json: String,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_formula_group(sheet_id, &group_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_rows(&self, env: Env, sheet_id: u32, opts_json: Option<String>) -> Result<String> {
        self.lock_wb()?
            .sheet_rows(sheet_id, opts_json.as_deref(), true)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_sparse_rows(
        &self,
        env: Env,
        sheet_id: u32,
        opts_json: Option<String>,
    ) -> Result<String> {
        self.lock_wb()?
            .sheet_sparse_rows(sheet_id, opts_json.as_deref(), true)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_matrix(
        &self,
        env: Env,
        sheet_id: u32,
        proj_json: Option<String>,
    ) -> Result<String> {
        self.lock_wb()?
            .sheet_matrix(sheet_id, proj_json.as_deref(), true)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_records(
        &self,
        env: Env,
        sheet_id: u32,
        opts_json: Option<String>,
    ) -> Result<String> {
        self.lock_wb()?
            .sheet_records(sheet_id, opts_json.as_deref(), true)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_formula_list(sheet_id, range.as_deref(), constants, temporals_display)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_write_rows(sheet_id, &start_json, &rows_json, coercion_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_append_rows(
        &self,
        env: Env,
        sheet_id: u32,
        rows_json: String,
        coercion_json: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_append_rows(sheet_id, &rows_json, coercion_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_replace_rows(&self, env: Env, sheet_id: u32, rows_json: String) -> Result<()> {
        self.lock_wb()?
            .sheet_replace_rows(sheet_id, &rows_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_style(&self, env: Env, sheet_id: u32, addr_json: String) -> Result<String> {
        self.lock_wb()?
            .sheet_get_style(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_style(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        patch_json: String,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_style(sheet_id, &range, &patch_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_style_name(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        name: String,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_style_name(sheet_id, &range, &name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_merge(
        &self,
        env: Env,
        sheet_id: u32,
        range: String,
        covered: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_merge(sheet_id, &range, covered.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_unmerge(&self, env: Env, sheet_id: u32, range: String) -> Result<()> {
        self.lock_wb()?
            .sheet_unmerge(sheet_id, &range)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_axis(&self, env: Env, sheet_id: u32, axis: String, index: u32) -> Result<String> {
        self.lock_wb()?
            .sheet_axis(sheet_id, &axis, index)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_set_axis(sheet_id, &axis, first, last, &patch_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_layout(&self, env: Env, sheet_id: u32, patch_json: String) -> Result<()> {
        self.lock_wb()?
            .sheet_set_layout(sheet_id, &patch_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_autofit(sheet_id, first, last, max_pixels)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_link(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.lock_wb()?
            .sheet_get_link(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_link(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        link_json: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_link(sheet_id, &addr_json, link_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_get_note(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
    ) -> Result<Option<String>> {
        self.lock_wb()?
            .sheet_get_note(sheet_id, &addr_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_set_note(
        &self,
        env: Env,
        sheet_id: u32,
        addr_json: String,
        note_json: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_set_note(sheet_id, &addr_json, note_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_put_object(
        &self,
        env: Env,
        sheet_id: u32,
        obj_json: String,
        binary_data: Option<&[u8]>,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_put_object(sheet_id, &obj_json, binary_data.map(|d| d.to_vec()))
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn sheet_remove_object(
        &self,
        env: Env,
        sheet_id: u32,
        kind: String,
        name: String,
    ) -> Result<()> {
        self.lock_wb()?
            .sheet_remove_object(sheet_id, &kind, &name)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_edit_table(sheet_id, &name, &axis, &edit_json)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_splice(
                sheet_id,
                &axis,
                first,
                delete_count,
                insert_count,
                inherit.as_deref(),
                references.as_deref(),
            )
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_splice_cells(
                sheet_id,
                &start_json,
                delete_count,
                &values_json,
                references.as_deref(),
            )
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_copy_range(sheet_id, &source, &target_json, formulas.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .sheet_move_range(
                sheet_id,
                &source,
                &target_json,
                formulas.as_deref(),
                external_references.as_deref(),
            )
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    // ---- XlsxXml escape hatch ----

    #[napi(catch_unwind)]
    pub fn xml_resolve_book(&self, env: Env, part: Option<String>) -> Result<String> {
        self.lock_wb()?
            .xml_resolve_book(part.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_resolve_sheet(
        &self,
        env: Env,
        sheet_id: u32,
        kind: Option<String>,
        key: Option<String>,
    ) -> Result<String> {
        self.lock_wb()?
            .xml_resolve_sheet(sheet_id, kind.as_deref(), key.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_read(&self, env: Env, target_json: String, path: String) -> Result<Option<String>> {
        self.lock_wb()?
            .xml_read(&target_json, &path)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_nodes(&self, env: Env, target_json: String, path: String) -> Result<Vec<String>> {
        self.lock_wb()?
            .xml_nodes(&target_json, &path)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_set(
        &self,
        env: Env,
        target_json: String,
        path: String,
        value: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .xml_set(&target_json, &path, value.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_append(
        &self,
        env: Env,
        target_json: String,
        parent: String,
        xml: String,
    ) -> Result<()> {
        self.lock_wb()?
            .xml_append(&target_json, &parent, &xml)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_replace(
        &self,
        env: Env,
        target_json: String,
        path: String,
        xml: Option<String>,
    ) -> Result<()> {
        self.lock_wb()?
            .xml_replace(&target_json, &path, xml.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    #[napi(catch_unwind)]
    pub fn xml_related(&self, env: Env, target_json: String, id: String) -> Result<String> {
        self.lock_wb()?
            .xml_related(&target_json, &id)
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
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
        self.lock_wb()?
            .xml_attach(&target_json, &rel_type, &media_type, data.to_vec())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))
    }

    // ---- Save Sync & Async ----

    #[napi(catch_unwind)]
    pub fn save_bytes_sync(&self, env: Env, options_json: Option<String>) -> Result<Buffer> {
        let bytes = self
            .lock_wb()?
            .save_to_bytes(options_json.as_deref())
            .map_err(|e| xlsx_err_to_napi(&env, e, None))?;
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

// ---------------------------------------------------------------------------
// Async Tasks for Open / Inspect / Save

struct OpenBytesTask {
    bytes: Vec<u8>,
    options_json: Option<String>,
}
impl Task for OpenBytesTask {
    type Output = std::result::Result<BridgeWorkbook, XlsxError>;
    type JsValue = NativeXlsxWorkbook;
    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::take(&mut self.bytes);
        Ok(BridgeWorkbook::open_bytes(
            bytes,
            self.options_json.as_deref(),
        ))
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
    bytes: Vec<u8>,
    options_json: Option<String>,
}
impl Task for InspectBytesTask {
    type Output = std::result::Result<String, XlsxError>;
    type JsValue = String;
    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::take(&mut self.bytes);
        Ok(inspect_bytes(bytes, self.options_json.as_deref()))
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

struct SaveBytesTask {
    wb: Arc<Mutex<BridgeWorkbook>>,
    options_json: Option<String>,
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

struct SaveFileTask {
    wb: Arc<Mutex<BridgeWorkbook>>,
    path: String,
    options_json: Option<String>,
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
    BridgeWorkbook::open_bytes(bytes.to_vec(), options_json.as_deref())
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
        bytes: bytes.to_vec(),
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
    inspect_bytes(bytes.to_vec(), options_json.as_deref())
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
        bytes: bytes.to_vec(),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<string>")]
pub fn xlsx_inspect_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(InspectFileTask { path, options_json })
}

// ---------------------------------------------------------------------------
// Native Streaming Scanners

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
    bytes: Vec<u8>,
    options_json: Option<String>,
}
impl Task for OpenSstBytesTask {
    type Output = std::result::Result<BridgeSharedStringScanner, XlsxError>;
    type JsValue = NativeXlsxSharedStringScanner;
    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::take(&mut self.bytes);
        Ok(BridgeSharedStringScanner::open_bytes(
            bytes,
            self.options_json.as_deref(),
        ))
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
    BridgeSharedStringScanner::open_bytes(bytes.to_vec(), options_json.as_deref())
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
        bytes: bytes.to_vec(),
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

// ---- Row Scanner ----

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
    bytes: Vec<u8>,
    options_json: Option<String>,
}
impl Task for OpenRowBytesTask {
    type Output = std::result::Result<BridgeRowScanner, XlsxError>;
    type JsValue = NativeXlsxRowScanner;
    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::take(&mut self.bytes);
        Ok(BridgeRowScanner::open_bytes(
            bytes,
            self.options_json.as_deref(),
            true,
        ))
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
    BridgeRowScanner::open_bytes(bytes.to_vec(), options_json.as_deref(), true)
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
        bytes: bytes.to_vec(),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxRowScanner>")]
pub fn xlsx_scan_rows_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenRowFileTask { path, options_json })
}

// ---- Sheet Scanner ----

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
            .collect_records(opts_json.as_deref())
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
        Ok(guard.collect_records(self.opts_json.as_deref()))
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
    bytes: Vec<u8>,
    options_json: Option<String>,
}
impl Task for OpenSheetBytesTask {
    type Output = std::result::Result<BridgeSheetScanner, XlsxError>;
    type JsValue = NativeXlsxSheetScanner;
    fn compute(&mut self) -> Result<Self::Output> {
        let bytes = std::mem::take(&mut self.bytes);
        Ok(BridgeSheetScanner::open_bytes(
            bytes,
            self.options_json.as_deref(),
            true,
        ))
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
    BridgeSheetScanner::open_bytes(bytes.to_vec(), options_json.as_deref(), true)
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
        bytes: bytes.to_vec(),
        options_json,
    })
}

#[napi(catch_unwind, ts_return_type = "Promise<NativeXlsxSheetScanner>")]
pub fn xlsx_scan_sheets_file(path: String, options_json: Option<String>) -> AsyncTask<PanicSafe> {
    async_task(OpenSheetFileTask { path, options_json })
}

// ---------------------------------------------------------------------------
// Native Streaming Writer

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
