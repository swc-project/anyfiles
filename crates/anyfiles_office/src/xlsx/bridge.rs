//! High-level stateful bridge handles shared by the Node.js and Python bindings.
//!
//! Every public method takes or returns canonical JSON payloads (decoded/encoded via
//! [`crate::xlsx::bridge_codec`]) plus raw byte buffers for binary payloads, so Node.js and
//! Python expose identical behavior, validation, and structured error metadata.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value as Json, json};

use crate::ooxml::ZipSource;
use crate::xlsx::address::CellRange;
use crate::xlsx::bridge_codec::*;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::scan::{PackageSharedStringScanner, XlsxRowScanner, XlsxSheetScanner};
use crate::xlsx::stream::StreamWorkbookBuilder;
use crate::xlsx::types::{SheetVisibility, XlsxRowWrite, XlsxSheetEnd};
use crate::xlsx::workbook::XlsxWorkbook;

/// Inspects an XLSX byte buffer without inflating worksheet XML.
pub fn inspect_bytes(bytes: Vec<u8>, options_json: Option<&str>) -> XlsxResult<String> {
    let opts = decode_read_options(options_json)?;
    let info = XlsxWorkbook::inspect(ZipSource::from_bytes(bytes), opts.limits)?;
    Ok(encode_info(&info).to_string())
}

/// Inspects an XLSX file on disk without inflating worksheet XML.
pub fn inspect_file(path: impl AsRef<Path>, options_json: Option<&str>) -> XlsxResult<String> {
    let opts = decode_read_options(options_json)?;
    let src = ZipSource::from_path(path)?;
    let info = XlsxWorkbook::inspect(src, opts.limits)?;
    Ok(encode_info(&info).to_string())
}

/// Stateful editable workbook handle for host language bindings.
pub struct BridgeWorkbook {
    /// Underlying workbook model.
    pub inner: XlsxWorkbook,
}

impl Default for BridgeWorkbook {
    fn default() -> Self {
        Self::new()
    }
}

impl BridgeWorkbook {
    /// Creates a new empty editable workbook.
    pub fn new() -> Self {
        Self {
            inner: XlsxWorkbook::new(),
        }
    }

    /// Opens a workbook from raw XLSX bytes.
    pub fn open_bytes(bytes: Vec<u8>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let inner = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &opts)?;
        Ok(Self { inner })
    }

    /// Opens a workbook from a filesystem path.
    pub fn open_file(path: impl AsRef<Path>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let src = ZipSource::from_path(path)?;
        let inner = XlsxWorkbook::open(src, &opts)?;
        Ok(Self { inner })
    }

    /// Serializes an independent XLSX snapshot to bytes.
    pub fn save_to_bytes(&self, options_json: Option<&str>) -> XlsxResult<Vec<u8>> {
        let opts = decode_write_options(options_json)?;
        self.inner.save_to_bytes(&opts)
    }

    /// Atomically writes an independent XLSX snapshot to `path`.
    pub fn save_to_file(
        &self,
        path: impl AsRef<Path>,
        options_json: Option<&str>,
    ) -> XlsxResult<()> {
        let opts = decode_write_options(options_json)?;
        self.inner.save_to_file(path, &opts)
    }

    /// Returns a complete JSON snapshot of workbook-level metadata & properties.
    pub fn get_meta_json(&self) -> String {
        let mut cprops = Map::new();
        for (k, v) in &self.inner.custom_properties {
            cprops.insert(k.clone(), encode_custom_prop(v));
        }
        let mut nstyles = Map::new();
        for (k, v) in self.inner.styles.named_styles() {
            nstyles.insert(k.clone(), encode_style(&v));
        }
        let custom_fmts: Vec<Json> = self
            .inner
            .styles
            .custom_num_fmts
            .iter()
            .map(|(id, code)| json!([id, code]))
            .collect();
        let names = self.inner.global_names_map();
        json!({
            "tabs": self.inner.tab_descriptors().iter().map(encode_tab).collect::<Vec<_>>(),
            "activeTab": self.inner.active_tab,
            "selectedTabs": self.inner.selected_tabs,
            "dateSystem": self.inner.date_system.as_str(),
            "indexedColors": self.inner.styles.indexed_colors(),
            "customNumberFormats": custom_fmts,
            "view": encode_book_view(&self.inner.view),
            "properties": encode_core_props(&self.inner.properties),
            "extendedProperties": encode_ext_props(&self.inner.extended_properties),
            "customProperties": Json::Object(cprops),
            "protection": self.inner.protection.as_ref().map(encode_wb_protection),
            "privacy": self.inner.privacy,
            "calculation": encode_calculation(&self.inner.calculation),
            "calculationChain": self.inner.calculation_chain.iter().map(encode_chain_entry).collect::<Vec<_>>(),
            "defaultStyle": encode_style(&self.inner.styles.default_style()),
            "namedStyles": Json::Object(nstyles),
            "definedNames": self.inner.defined_names.iter().map(encode_defined_name).collect::<Vec<_>>(),
            "names": names,
            "hasTheme": self.inner.theme.is_some(),
        })
        .to_string()
    }

    /// Sets workbook date system (`"1900"` or `"1904"`).
    pub fn set_date_system(&mut self, ds: &str) -> XlsxResult<()> {
        self.inner.set_date_system(decode_date_system(ds)?)
    }

    /// Sets `activeTab`.
    pub fn set_active_tab(&mut self, name: &str) -> XlsxResult<()> {
        self.inner.set_active_tab(name)
    }

    /// Sets `selectedTabs`.
    pub fn set_selected_tabs(&mut self, names_json: &str) -> XlsxResult<()> {
        let names: Vec<String> = serde_json::from_str(names_json)
            .map_err(|e| XlsxError::value(format!("selectedTabs must be a string array: {e}")))?;
        self.inner.set_selected_tabs(&names)
    }

    /// Sets workbook window view.
    pub fn set_view(&mut self, view_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(view_json)
            .map_err(|e| XlsxError::value(format!("invalid view JSON: {e}")))?;
        self.inner.view = decode_book_view(&v)?;
        Ok(())
    }

    /// Sets core properties.
    pub fn set_properties(&mut self, props_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(props_json)
            .map_err(|e| XlsxError::value(format!("invalid properties JSON: {e}")))?;
        self.inner.properties = decode_core_props(&v)?;
        Ok(())
    }

    /// Sets extended properties.
    pub fn set_extended_properties(&mut self, props_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(props_json)
            .map_err(|e| XlsxError::value(format!("invalid extendedProperties JSON: {e}")))?;
        self.inner.extended_properties = decode_ext_props(&v)?;
        Ok(())
    }

    /// Sets custom properties map.
    pub fn set_custom_properties(&mut self, props_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(props_json)
            .map_err(|e| XlsxError::value(format!("invalid customProperties JSON: {e}")))?;
        let obj = v
            .as_object()
            .ok_or_else(|| XlsxError::value("customProperties must be an object"))?;
        let mut map = BTreeMap::new();
        for (k, val) in obj {
            map.insert(k.clone(), decode_custom_prop(val)?);
        }
        self.inner.custom_properties = map;
        Ok(())
    }

    /// Sets or clears workbook protection.
    pub fn set_protection(&mut self, prot_json: Option<&str>) -> XlsxResult<()> {
        match prot_json {
            None => {
                self.inner.protection = None;
            }
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid protection JSON: {e}")))?;
                if v.is_null() {
                    self.inner.protection = None;
                } else {
                    self.inner.protection = Some(decode_wb_protection(&v)?);
                }
            }
        }
        Ok(())
    }

    /// Sets `privacy`.
    pub fn set_privacy(&mut self, privacy: bool) {
        self.inner.privacy = privacy;
    }

    /// Sets workbook calculation properties.
    pub fn set_calculation(&mut self, calc_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(calc_json)
            .map_err(|e| XlsxError::value(format!("invalid calculation JSON: {e}")))?;
        self.inner.calculation = decode_calculation(&v)?;
        Ok(())
    }

    /// Gets raw theme XML bytes if present.
    pub fn get_theme(&self) -> Option<Vec<u8>> {
        self.inner.theme.clone()
    }

    /// Sets or clears raw theme XML bytes.
    pub fn set_theme(&mut self, bytes: Option<Vec<u8>>) {
        self.inner.theme = bytes;
    }

    /// Applies a named theme preset (`"office2023"`).
    pub fn apply_theme(&mut self, preset: &str) -> XlsxResult<()> {
        self.inner.apply_theme(preset)
    }

    /// Sets workbook default cell style (`Normal` xf).
    pub fn set_default_style(&mut self, style_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(style_json)
            .map_err(|e| XlsxError::value(format!("invalid defaultStyle JSON: {e}")))?;
        let st = decode_style(&v)?;
        self.inner.styles.set_default_style(&st)
    }

    /// Sets named styles map.
    pub fn set_named_styles(&mut self, map_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(map_json)
            .map_err(|e| XlsxError::value(format!("invalid namedStyles JSON: {e}")))?;
        let obj = v
            .as_object()
            .ok_or_else(|| XlsxError::value("namedStyles must be an object"))?;
        let mut map = BTreeMap::new();
        for (k, val) in obj {
            map.insert(k.clone(), decode_style(val)?);
        }
        self.inner.styles.set_named_styles(&map)
    }

    /// Resolves a worksheet by name or 0-based worksheet index, returning its stable `sheetId`.
    pub fn resolve_sheet(&self, key_json: &str, exact_name: bool) -> XlsxResult<u32> {
        let v: Json = serde_json::from_str(key_json)
            .map_err(|e| XlsxError::value(format!("invalid sheet key JSON: {e}")))?;
        let sel = decode_sheet_selector(&v)?;
        let tab_idx = self.inner.resolve_worksheet_tab_index(&sel, exact_name)?;
        Ok(self.inner.tabs[tab_idx].id())
    }

    /// Resolves a worksheet by stable `sheetId`, verifying it is a live worksheet.
    pub fn sheet_by_id(&self, id: u32) -> XlsxResult<u32> {
        let tab_idx = self.inner.resolve_worksheet_by_id(id)?;
        Ok(self.inner.tabs[tab_idx].id())
    }

    /// Adds a new worksheet and returns its stable `sheetId`.
    pub fn add_sheet(&mut self, name: &str, collision: Option<&str>) -> XlsxResult<u32> {
        let col = decode_collision(collision)?;
        self.inner.add_sheet(name, col)
    }

    /// Removes a tab by name and returns its removed `sheetId`.
    pub fn remove_sheet(&mut self, name: &str) -> XlsxResult<u32> {
        self.inner.remove_sheet(name)
    }

    /// Moves a worksheet tab to a 0-based worksheet index.
    pub fn move_sheet(&mut self, name: &str, index: usize) -> XlsxResult<()> {
        self.inner.move_sheet(name, index)
    }

    /// Deep-copies a worksheet from `source_wb` (or `self` if `same_wb` is true) into `self`.
    pub fn copy_sheet_same(&mut self, source_sheet_id: u32, new_name: &str) -> XlsxResult<u32> {
        let src_tab = self.inner.resolve_worksheet_by_id(source_sheet_id)?;
        let ws_clone = self
            .inner
            .worksheet_at(src_tab)
            .ok_or_else(|| XlsxError::value("source sheet is not a worksheet"))?
            .clone();
        let styles_clone = self.inner.styles.clone();
        let src_date_system = self.inner.date_system;
        self.inner
            .copy_sheet_from(&ws_clone, &styles_clone, src_date_system, new_name)
    }

    /// Deep-copies a worksheet from another [`BridgeWorkbook`] into `self`.
    pub fn copy_sheet_from(
        &mut self,
        source_wb: &BridgeWorkbook,
        source_sheet_id: u32,
        new_name: &str,
    ) -> XlsxResult<u32> {
        let src_tab = source_wb.inner.resolve_worksheet_by_id(source_sheet_id)?;
        let ws = source_wb
            .inner
            .worksheet_at(src_tab)
            .ok_or_else(|| XlsxError::value("source sheet is not a worksheet"))?;
        self.inner.copy_sheet_from(
            ws,
            &source_wb.inner.styles,
            source_wb.inner.date_system,
            new_name,
        )
    }

    /// Adds a chart sheet tab and returns its `sheetId`.
    pub fn add_chart_sheet(&mut self, name: &str, chart_json: &str) -> XlsxResult<u32> {
        let v: Json = serde_json::from_str(chart_json)
            .map_err(|e| XlsxError::value(format!("invalid chart JSON: {e}")))?;
        let chart = decode_chart(&v)?;
        self.inner.add_chart_sheet(name, chart)
    }

    /// Gets chart sheet JSON by name.
    pub fn get_chart_sheet(&self, name: &str) -> XlsxResult<String> {
        let cs = self.inner.chart_sheet(name)?;
        Ok(encode_chart_sheet(cs).to_string())
    }

    /// Renames a chart sheet by `sheetId`.
    pub fn set_chart_sheet_name(&mut self, sheet_id: u32, new_name: &str) -> XlsxResult<()> {
        self.inner.rename_sheet(sheet_id, new_name)
    }

    /// Replaces the chart definition on a chart sheet by `sheetId`.
    pub fn set_chart_sheet_chart(&mut self, sheet_id: u32, chart_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(chart_json)
            .map_err(|e| XlsxError::value(format!("invalid chart JSON: {e}")))?;
        let chart = decode_chart(&v)?;
        let name = self
            .inner
            .tabs
            .iter()
            .find(|t| t.id() == sheet_id)
            .map(|t| t.name().to_owned())
            .ok_or_else(|| {
                XlsxError::lookup(
                    crate::xlsx::error::RequestedKey::Index(i64::from(sheet_id)),
                    self.inner
                        .tabs
                        .iter()
                        .map(|t| t.name().to_owned())
                        .collect(),
                    format!("chart sheet id {sheet_id} not found"),
                )
            })?;
        let cs = self.inner.chart_sheet_mut(&name)?;
        cs.chart = chart;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Adds or updates a defined name.
    pub fn put_name(&mut self, def_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(def_json)
            .map_err(|e| XlsxError::value(format!("invalid definedName JSON: {e}")))?;
        self.inner.put_name(decode_defined_name(&v)?)
    }

    /// Deletes a defined name.
    pub fn delete_name(&mut self, name: &str, sheet: Option<&str>) {
        self.inner.delete_name(name, sheet);
    }

    /// Defines or removes a workbook-scoped defined name.
    pub fn define_name(&mut self, name: &str, formula: Option<&str>) -> XlsxResult<()> {
        self.inner.define_name(name, formula)
    }

    /// Returns defined names covering `(sheet, address)` as JSON array.
    pub fn names_at(&self, sheet: &str, addr_json: &str) -> XlsxResult<String> {
        let coord = decode_coord_str(addr_json)?;
        let list = self.inner.names_at(sheet, coord);
        Ok(json!(list.iter().map(encode_defined_name).collect::<Vec<_>>()).to_string())
    }

    // -----------------------------------------------------------------------
    // Worksheet operations (by stable `sheet_id`)

    /// Returns worksheet metadata snapshot as JSON.
    pub fn sheet_meta(&self, sheet_id: u32) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let ws = self.inner.worksheet_at(idx).expect("worksheet");
        Ok(encode_sheet_meta(ws).to_string())
    }

    /// Renames a worksheet (rewriting cross-sheet references and defined names).
    pub fn sheet_set_name(&mut self, sheet_id: u32, new_name: &str) -> XlsxResult<()> {
        self.inner.rename_sheet(sheet_id, new_name)
    }

    /// Sets worksheet visibility (`"visible"`, `"hidden"`, `"veryHidden"`).
    pub fn sheet_set_visibility(&mut self, sheet_id: u32, vis: &str) -> XlsxResult<()> {
        let v = SheetVisibility::parse(vis)?;
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        self.inner.worksheet_at_mut(idx).expect("ws").visibility = v;
        Ok(())
    }

    /// Sets or clears worksheet `declaredRange`.
    pub fn sheet_set_declared_range(
        &mut self,
        sheet_id: u32,
        range: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let ws = self.inner.worksheet_at_mut(idx).expect("ws");
        match range {
            None => {
                ws.declared_range = None;
                Ok(())
            }
            Some(r) => {
                let parsed = CellRange::parse_a1(r)?;
                if let Some(used) = ws.used_range()
                    && !parsed.contains_range(used)
                {
                    return Err(XlsxError::value(format!(
                        "declaredRange {r:?} excludes physical cells in {}",
                        used.to_a1()
                    ))
                    .with_sheet(&ws.name));
                }
                ws.declared_range = Some(parsed);
                Ok(())
            }
        }
    }

    /// Returns the master A1 address for `address` (resolving merged ranges).
    pub fn sheet_master(&self, sheet_id: u32, addr_json: &str) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        Ok(ws.master(coord).to_a1())
    }

    /// Reads one projected cell value as JSON.
    pub fn sheet_get(
        &self,
        sheet_id: u32,
        addr_json: &str,
        proj_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let proj = match proj_json {
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid projection JSON: {e}")))?;
                decode_projection(&v)?
            }
            None => Default::default(),
        };
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let val = ws.get(
            coord,
            &proj,
            self.inner.date_system,
            &self.inner.styles,
            for_js,
        )?;
        Ok(encode_value(&val).to_string())
    }

    /// Sets one cell value.
    pub fn sheet_set(&mut self, sheet_id: u32, addr_json: &str, val_json: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let v: Json = serde_json::from_str(val_json)
            .map_err(|e| XlsxError::value(format!("invalid cell value JSON: {e}")))?;
        let val = decode_value(&v)?;
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self
            .inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .set(coord, val, &mut styles);
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Reads a physical stored cell (`null` if no stored cell exists).
    pub fn sheet_stored_cell(&self, sheet_id: u32, addr_json: &str) -> XlsxResult<Option<String>> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        Ok(ws
            .stored_cell(coord, &self.inner.styles)
            .map(|c| encode_stored_cell(&c).to_string()))
    }

    /// Creates, updates, or deletes a physical stored cell.
    pub fn sheet_set_stored_cell(
        &mut self,
        sheet_id: u32,
        addr_json: &str,
        cell_json: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let write = match cell_json {
            None => None,
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid cell write JSON: {e}")))?;
                if v.is_null() {
                    None
                } else {
                    Some(decode_cell_write(&v)?)
                }
            }
        };
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self
            .inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .set_stored_cell(coord, write.as_ref(), &mut styles);
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Returns all physical cells (optionally restricted to `range`) as JSON array.
    pub fn sheet_cells(&self, sheet_id: u32, range: Option<&str>) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let list = ws.physical_cells(range, &self.inner.styles)?;
        Ok(json!(list.iter().map(encode_stored_cell).collect::<Vec<_>>()).to_string())
    }

    /// Returns formula references at `address` in lexical order.
    pub fn sheet_formula_references(
        &self,
        sheet_id: u32,
        addr_json: &str,
    ) -> XlsxResult<Vec<String>> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        ws.formula_references_at(coord)
    }

    /// Applies a formula group (`shared`, `array`, `dynamic`, `whatIf`).
    pub fn sheet_set_formula_group(&mut self, sheet_id: u32, group_json: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(group_json)
            .map_err(|e| XlsxError::value(format!("invalid formulaGroup JSON: {e}")))?;
        let group = decode_formula_group(&v)?;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .set_formula_group(group)?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Returns dense projected rows as JSON array.
    pub fn sheet_rows(
        &self,
        sheet_id: u32,
        opts_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let proj = decode_row_options(opts_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let rows = ws.rows(&proj, self.inner.date_system, &self.inner.styles, for_js)?;
        Ok(json!(rows.iter().map(encode_row).collect::<Vec<_>>()).to_string())
    }

    /// Returns sparse projected rows as JSON array.
    pub fn sheet_sparse_rows(
        &self,
        sheet_id: u32,
        opts_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let proj = decode_row_options(opts_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let rows = ws.sparse_rows(&proj, self.inner.date_system, &self.inner.styles, for_js)?;
        let ds_str = self.inner.date_system.as_str();
        let encoded: Vec<Json> = rows
            .iter()
            .map(|sr| {
                let mut entries = Map::new();
                for (offset, val) in &sr.values {
                    entries.insert(offset.to_string(), encode_value(val));
                }
                json!({
                    "index": sr.index,
                    "dateSystem": ds_str,
                    "sparse": Json::Object(entries),
                })
            })
            .collect();
        Ok(json!(encoded).to_string())
    }

    /// Returns a 2D projected matrix as JSON array of arrays.
    pub fn sheet_matrix(
        &self,
        sheet_id: u32,
        proj_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let proj = match proj_json {
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid projection JSON: {e}")))?;
                decode_projection(&v)?
            }
            None => Default::default(),
        };
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let mat = ws.matrix(&proj, self.inner.date_system, &self.inner.styles, for_js)?;
        let jmat: Vec<Vec<Json>> = mat
            .iter()
            .map(|r| r.iter().map(encode_value).collect())
            .collect();
        Ok(json!(jmat).to_string())
    }

    /// Returns structured records as JSON array.
    pub fn sheet_records(
        &self,
        sheet_id: u32,
        opts_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let opts = decode_record_options(opts_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let recs = ws.records(&opts, self.inner.date_system, &self.inner.styles, for_js)?;
        Ok(json!(recs.iter().map(encode_record).collect::<Vec<_>>()).to_string())
    }

    /// Returns `formulaList` strings.
    pub fn sheet_formula_list(
        &self,
        sheet_id: u32,
        range: Option<&str>,
        constants: bool,
        temporals_display: bool,
    ) -> XlsxResult<Vec<String>> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        ws.formula_list(
            range,
            constants,
            temporals_display,
            self.inner.date_system,
            &self.inner.styles,
        )
    }

    /// Writes rows atomically starting at `start`.
    pub fn sheet_write_rows(
        &mut self,
        sheet_id: u32,
        start_json: &str,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let start = decode_coord_str(start_json)?;
        let coercion = decode_coercion(coercion_json)?;
        let v: Json = serde_json::from_str(rows_json)
            .map_err(|e| XlsxError::value(format!("invalid rows JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("rows must be an array"))?;
        let mut rows = Vec::with_capacity(arr.len());
        for r in arr {
            rows.push(decode_row_write_with_policy(
                r,
                coercion.round_large_integers,
            )?);
        }
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self.inner.worksheet_at_mut(idx).expect("ws").write_rows(
            start,
            &rows,
            &coercion,
            &mut styles,
        );
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Appends rows below the anchor determined by `coercion.appendAfter`.
    pub fn sheet_append_rows(
        &mut self,
        sheet_id: u32,
        rows_json: &str,
        coercion_json: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coercion = decode_coercion(coercion_json)?;
        let v: Json = serde_json::from_str(rows_json)
            .map_err(|e| XlsxError::value(format!("invalid rows JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("rows must be an array"))?;
        let mut rows = Vec::with_capacity(arr.len());
        for r in arr {
            rows.push(decode_row_write_with_policy(
                r,
                coercion.round_large_integers,
            )?);
        }
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self.inner.worksheet_at_mut(idx).expect("ws").append_rows(
            &rows,
            &coercion,
            &mut styles,
        );
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Replaces all worksheet cells/rows while preserving sheet layout and objects.
    pub fn sheet_replace_rows(&mut self, sheet_id: u32, rows_json: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(rows_json)
            .map_err(|e| XlsxError::value(format!("invalid rows JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("rows must be an array"))?;
        let mut rows = Vec::with_capacity(arr.len());
        for r in arr {
            rows.push(decode_row_write(r)?);
        }
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self
            .inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .replace_rows(&rows, &mut styles);
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Gets effective style at `address` as JSON.
    pub fn sheet_get_style(&self, sheet_id: u32, addr_json: &str) -> XlsxResult<String> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        Ok(encode_style(&ws.get_style(coord, &self.inner.styles)).to_string())
    }

    /// Applies style patch to A1 range.
    pub fn sheet_set_style(
        &mut self,
        sheet_id: u32,
        range: &str,
        patch_json: &str,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(patch_json)
            .map_err(|e| XlsxError::value(format!("invalid style patch JSON: {e}")))?;
        let patch = decode_style(&v)?;
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res =
            self.inner
                .worksheet_at_mut(idx)
                .expect("ws")
                .set_style(range, &patch, &mut styles);
        self.inner.styles = styles;
        res
    }

    /// Applies a named workbook style to A1 range.
    pub fn sheet_set_style_name(
        &mut self,
        sheet_id: u32,
        range: &str,
        name: &str,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self
            .inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .set_style_name(range, name, &mut styles);
        self.inner.styles = styles;
        res
    }

    /// Merges an A1 range.
    pub fn sheet_merge(
        &mut self,
        sheet_id: u32,
        range: &str,
        covered: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .merge(range, covered.unwrap_or("reject"))?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Unmerges an A1 range.
    pub fn sheet_unmerge(&mut self, sheet_id: u32, range: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .unmerge(range)?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Gets axis layout for row or column at 1-based `index`.
    pub fn sheet_axis(&self, sheet_id: u32, axis: &str, index: u32) -> XlsxResult<String> {
        let is_row = parse_axis_flag(axis)?;
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        let ax = ws.axis(is_row, index, &self.inner.styles)?;
        Ok(encode_axis_layout(&ax).to_string())
    }

    /// Patches axis layout for 1-based `[first..=last]`.
    pub fn sheet_set_axis(
        &mut self,
        sheet_id: u32,
        axis: &str,
        first: u32,
        last: u32,
        patch_json: &str,
    ) -> XlsxResult<()> {
        let is_row = parse_axis_flag(axis)?;
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(patch_json)
            .map_err(|e| XlsxError::value(format!("invalid axis layout JSON: {e}")))?;
        let patch = decode_axis_layout(&v)?;
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = if is_row {
            self.inner.worksheet_at_mut(idx).expect("ws").set_axis_row(
                first,
                last,
                &patch,
                &mut styles,
            )
        } else {
            self.inner.worksheet_at_mut(idx).expect("ws").set_axis_col(
                first,
                last,
                &patch,
                &mut styles,
            )
        };
        self.inner.styles = styles;
        res
    }

    /// Patches worksheet layout settings.
    pub fn sheet_set_layout(&mut self, sheet_id: u32, patch_json: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(patch_json)
            .map_err(|e| XlsxError::value(format!("invalid layout JSON: {e}")))?;
        let patch = decode_layout(&v)?;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .set_layout(&patch)
    }

    /// Autofits column widths `[first..=last]`.
    pub fn sheet_autofit(
        &mut self,
        sheet_id: u32,
        first: u32,
        last: u32,
        max_pixels: Option<f64>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let styles = self.inner.styles.clone();
        let ds = self.inner.date_system;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .autofit(first, last, max_pixels, ds, &styles)
    }

    /// Gets hyperlink at `address`.
    pub fn sheet_get_link(&self, sheet_id: u32, addr_json: &str) -> XlsxResult<Option<String>> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        Ok(ws.links.get(&coord).map(|l| encode_link(l).to_string()))
    }

    /// Sets or removes hyperlink at `address`.
    pub fn sheet_set_link(
        &mut self,
        sheet_id: u32,
        addr_json: &str,
        link_json: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at_mut(idx).expect("ws");
        match link_json {
            None => {
                ws.links.remove(&coord);
            }
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid link JSON: {e}")))?;
                if v.is_null() {
                    ws.links.remove(&coord);
                } else {
                    ws.links.insert(coord, decode_link(&v)?);
                }
            }
        }
        Ok(())
    }

    /// Gets legacy note at `address`.
    pub fn sheet_get_note(&self, sheet_id: u32, addr_json: &str) -> XlsxResult<Option<String>> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at(idx).expect("ws");
        Ok(ws.notes.get(&coord).map(|n| encode_note(n).to_string()))
    }

    /// Sets or removes legacy note at `address`.
    pub fn sheet_set_note(
        &mut self,
        sheet_id: u32,
        addr_json: &str,
        note_json: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let coord = decode_coord_str(addr_json)?;
        let ws = self.inner.worksheet_at_mut(idx).expect("ws");
        match note_json {
            None => {
                ws.notes.remove(&coord);
            }
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid note JSON: {e}")))?;
                if v.is_null() {
                    ws.notes.remove(&coord);
                } else {
                    ws.notes.insert(coord, decode_note(&v)?);
                }
            }
        }
        Ok(())
    }

    /// Inserts or replaces a worksheet object (table, chart, image, rule, textBox, sparkline).
    pub fn sheet_put_object(
        &mut self,
        sheet_id: u32,
        obj_json: &str,
        binary_data: Option<Vec<u8>>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(obj_json)
            .map_err(|e| XlsxError::value(format!("invalid object JSON: {e}")))?;
        let obj = decode_object(&v, binary_data)?;
        if let crate::xlsx::types::XlsxObject::Table(t) = &obj {
            self.inner.check_table_name_unique(sheet_id, &t.name)?;
        }
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self
            .inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .put_object(obj, &mut styles);
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Removes a worksheet object by `(kind, name)`.
    pub fn sheet_remove_object(&mut self, sheet_id: u32, kind: &str, name: &str) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .remove_object(kind, name)?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Edits rows or columns of a table.
    pub fn sheet_edit_table(
        &mut self,
        sheet_id: u32,
        name: &str,
        axis: &str,
        edit_json: &str,
    ) -> XlsxResult<()> {
        let is_row = parse_axis_flag(axis)?;
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let v: Json = serde_json::from_str(edit_json)
            .map_err(|e| XlsxError::value(format!("invalid tableEdit JSON: {e}")))?;
        let edit = decode_table_edit(&v)?;
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self.inner.worksheet_at_mut(idx).expect("ws").edit_table(
            name,
            is_row,
            &edit,
            &mut styles,
        );
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Inserts or deletes rows/columns with reference rewriting.
    #[allow(clippy::too_many_arguments)]
    pub fn sheet_splice(
        &mut self,
        sheet_id: u32,
        axis: &str,
        first: u32,
        delete_count: u32,
        insert_count: u32,
        inherit: Option<&str>,
        references: Option<&str>,
    ) -> XlsxResult<()> {
        let is_row = parse_axis_flag(axis)?;
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let update_refs = match references {
            None | Some("update") => true,
            Some("literal") => false,
            Some(other) => {
                return Err(XlsxError::value(format!(
                    "invalid references mode {other:?}"
                )));
            }
        };
        let inherit_mode = inherit.unwrap_or("none");
        self.inner.worksheet_at_mut(idx).expect("ws").splice_axis(
            is_row,
            first,
            delete_count,
            insert_count,
            inherit_mode,
            update_refs,
        )?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Splices cells within one row starting at `start`.
    pub fn sheet_splice_cells(
        &mut self,
        sheet_id: u32,
        start_json: &str,
        delete_count: u32,
        values_json: &str,
        references: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let start = decode_coord_str(start_json)?;
        let update_refs = match references {
            None | Some("update") => true,
            Some("literal") => false,
            Some(other) => {
                return Err(XlsxError::value(format!(
                    "invalid references mode {other:?}"
                )));
            }
        };
        let v: Json = serde_json::from_str(values_json)
            .map_err(|e| XlsxError::value(format!("invalid spliceCells values JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("spliceCells values must be an array"))?;
        let mut cells = Vec::with_capacity(arr.len());
        for c in arr {
            cells.push(decode_input_cell(c)?);
        }
        let mut styles = std::mem::take(&mut self.inner.styles);
        let res = self.inner.worksheet_at_mut(idx).expect("ws").splice_cells(
            start,
            delete_count,
            &cells,
            update_refs,
            &mut styles,
        );
        self.inner.styles = styles;
        if res.is_ok() {
            self.inner.mark_content_dirty();
        }
        res
    }

    /// Copies a rectangle to `target`.
    pub fn sheet_copy_range(
        &mut self,
        sheet_id: u32,
        source: &str,
        target_json: &str,
        formulas: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let target = decode_coord_str(target_json)?;
        let translate = match formulas {
            None | Some("translate") => true,
            Some("literal") => false,
            Some(other) => {
                return Err(XlsxError::value(format!("invalid formulas mode {other:?}")));
            }
        };
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .copy_range(source, target, translate)?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    /// Moves a rectangle to `target`.
    pub fn sheet_move_range(
        &mut self,
        sheet_id: u32,
        source: &str,
        target_json: &str,
        formulas: Option<&str>,
        external_references: Option<&str>,
    ) -> XlsxResult<()> {
        let idx = self.inner.resolve_worksheet_by_id(sheet_id)?;
        let target = decode_coord_str(target_json)?;
        let translate = match formulas {
            None | Some("literal") => false,
            Some("translate") => true,
            Some(other) => {
                return Err(XlsxError::value(format!("invalid formulas mode {other:?}")));
            }
        };
        let update_ext = match external_references {
            None | Some("literal") => false,
            Some("update") => true,
            Some(other) => {
                return Err(XlsxError::value(format!(
                    "invalid externalReferences mode {other:?}"
                )));
            }
        };
        self.inner
            .worksheet_at_mut(idx)
            .expect("ws")
            .move_range(source, target, translate, update_ext)?;
        self.inner.mark_content_dirty();
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Lossless XlsxXml escape hatch

    /// Resolves `book.xml(part?)`.
    pub fn xml_resolve_book(&mut self, part: Option<&str>) -> XlsxResult<String> {
        let t = self.inner.resolve_book_xml_target(part)?;
        Ok(encode_xml_target(&t).to_string())
    }

    /// Resolves `sheet.xml(kind?, key?)`.
    pub fn xml_resolve_sheet(
        &mut self,
        sheet_id: u32,
        kind: Option<&str>,
        key: Option<&str>,
    ) -> XlsxResult<String> {
        let (part, base_path) = self.inner.resolve_sheet_xml_target(sheet_id, kind, key)?;
        Ok(
            encode_xml_target(&crate::xlsx::workbook::XlsxXmlTarget { part, base_path })
                .to_string(),
        )
    }

    /// Reads an XML attribute or element text.
    pub fn xml_read(&mut self, target_json: &str, path: &str) -> XlsxResult<Option<String>> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_read(&t, path)
    }

    /// Returns matching serialized XML nodes.
    pub fn xml_nodes(&mut self, target_json: &str, path: &str) -> XlsxResult<Vec<String>> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_nodes(&t, path)
    }

    /// Sets or removes an XML attribute or text value.
    pub fn xml_set(
        &mut self,
        target_json: &str,
        path: &str,
        value: Option<&str>,
    ) -> XlsxResult<()> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_set(&t, path, value)
    }

    /// Appends an XML fragment under `parent`.
    pub fn xml_append(&mut self, target_json: &str, parent: &str, xml: &str) -> XlsxResult<()> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_append(&t, parent, xml)
    }

    /// Replaces or removes the first element at `path`.
    pub fn xml_replace(
        &mut self,
        target_json: &str,
        path: &str,
        xml: Option<&str>,
    ) -> XlsxResult<()> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_replace(&t, path, xml)
    }

    /// Resolves a relationship ID from `target` to its related XML target JSON.
    pub fn xml_related(&mut self, target_json: &str, id: &str) -> XlsxResult<String> {
        let t = decode_xml_target(target_json)?;
        let rel = self.inner.xml_related(&t, id)?;
        Ok(encode_xml_target(&rel).to_string())
    }

    /// Attaches a new binary/XML part related to `target` and returns its `rId`.
    pub fn xml_attach(
        &mut self,
        target_json: &str,
        rel_type: &str,
        media_type: &str,
        data: Vec<u8>,
    ) -> XlsxResult<String> {
        let t = decode_xml_target(target_json)?;
        self.inner.xml_attach(&t, rel_type, media_type, data)
    }
}

fn parse_axis_flag(axis: &str) -> XlsxResult<bool> {
    match axis {
        "row" => Ok(true),
        "column" => Ok(false),
        other => Err(XlsxError::value(format!(
            "invalid axis {other:?}; expected 'row' or 'column'"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Streaming Scanners

/// Streaming shared-string table scanner bridge.
pub struct BridgeSharedStringScanner {
    inner: Option<PackageSharedStringScanner>,
}

impl BridgeSharedStringScanner {
    /// Opens from bytes.
    pub fn open_bytes(bytes: Vec<u8>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let inner = PackageSharedStringScanner::open(ZipSource::from_bytes(bytes), opts.limits)?;
        Ok(Self { inner: Some(inner) })
    }

    /// Opens from file path.
    pub fn open_file(path: impl AsRef<Path>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let inner = PackageSharedStringScanner::open(ZipSource::from_path(path)?, opts.limits)?;
        Ok(Self { inner: Some(inner) })
    }

    /// Pulls up to `max_items` shared string entries as a JSON array.
    pub fn next_batch(&mut self, max_items: usize) -> XlsxResult<String> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok("[]".to_owned());
        };
        let cap = max_items.max(1);
        let mut batch = Vec::with_capacity(cap.min(256));
        for _ in 0..cap {
            match inner.next_entry()? {
                Some(entry) => batch.push(encode_shared_string_entry(&entry)),
                None => break,
            }
        }
        Ok(json!(batch).to_string())
    }

    /// Closes the scanner and releases its underlying archive handle/buffer.
    pub fn close(&mut self) {
        self.inner = None;
    }
}

/// Streaming single-worksheet row scanner bridge.
pub struct BridgeRowScanner {
    inner: XlsxRowScanner,
}

impl BridgeRowScanner {
    /// Opens from bytes.
    pub fn open_bytes(
        bytes: Vec<u8>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxRowScanner::open(ZipSource::from_bytes(bytes), opts, for_js)?;
        Ok(Self { inner })
    }

    /// Opens from file path.
    pub fn open_file(
        path: impl AsRef<Path>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxRowScanner::open(ZipSource::from_path(path)?, opts, for_js)?;
        Ok(Self { inner })
    }

    /// Pulls up to `max_rows` rows as a JSON array.
    pub fn next_batch(&mut self, max_rows: usize) -> XlsxResult<String> {
        let batch = self.inner.next_batch(max_rows.max(1))?;
        Ok(json!(batch.iter().map(encode_row).collect::<Vec<_>>()).to_string())
    }

    /// Closes the scanner.
    pub fn close(&mut self) {
        self.inner.close();
    }
}

/// Streaming multi-worksheet scanner bridge.
pub struct BridgeSheetScanner {
    inner: XlsxSheetScanner,
}

impl BridgeSheetScanner {
    /// Opens from bytes.
    pub fn open_bytes(
        bytes: Vec<u8>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxSheetScanner::open(ZipSource::from_bytes(bytes), opts, for_js)?;
        Ok(Self { inner })
    }

    /// Opens from file path.
    pub fn open_file(
        path: impl AsRef<Path>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxSheetScanner::open(ZipSource::from_path(path)?, opts, for_js)?;
        Ok(Self { inner })
    }

    /// Advances to the next worksheet, returning JSON `{ tab, dateSystem, declaredRange }` or `None`.
    pub fn next_sheet(&mut self) -> XlsxResult<Option<String>> {
        let Some((tab, ds, declared)) = self.inner.next_sheet()? else {
            return Ok(None);
        };
        Ok(Some(
            json!({
                "tab": encode_tab(&tab),
                "dateSystem": ds.as_str(),
                "declaredRange": declared,
            })
            .to_string(),
        ))
    }

    /// Pulls up to `max_rows` rows from the current sheet as JSON array.
    pub fn next_row_batch(&mut self, max_rows: usize) -> XlsxResult<String> {
        let batch = self.inner.next_row_batch(max_rows.max(1))?;
        Ok(json!(batch.iter().map(encode_row).collect::<Vec<_>>()).to_string())
    }

    /// Drains the current sheet and converts all rows to records according to `opts_json`.
    pub fn collect_records(&mut self, opts_json: Option<&str>) -> XlsxResult<String> {
        let opts = decode_record_options(opts_json)?;
        let has_explicit_projection = opts_json
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .and_then(|v| v.as_object().map(|m| m.contains_key("projection")))
            .unwrap_or(false);
        let recs = self.inner.collect_records(&opts, has_explicit_projection)?;
        Ok(json!(recs.iter().map(encode_record).collect::<Vec<_>>()).to_string())
    }

    /// Drains any unread rows on the current sheet and returns its merged A1 ranges.
    pub fn take_merge_ranges(&mut self) -> XlsxResult<Vec<String>> {
        self.inner.take_merge_ranges()
    }

    /// Closes the scanner.
    pub fn close(&mut self) {
        self.inner.close();
    }
}

// ---------------------------------------------------------------------------
// Streaming Writer

/// Stateful streaming XLSX writer bridge (powers `streamXlsxRows` and `streamXlsxEvents`).
pub struct BridgeStreamWriter {
    inner: Option<StreamWorkbookBuilder>,
}

impl BridgeStreamWriter {
    /// Creates a new streaming workbook writer.
    pub fn new(options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_write_options(options_json)?;
        let inner = StreamWorkbookBuilder::new(opts)?;
        Ok(Self { inner: Some(inner) })
    }

    fn inner_mut(&mut self) -> XlsxResult<&mut StreamWorkbookBuilder> {
        self.inner
            .as_mut()
            .ok_or_else(|| XlsxError::value("stream writer already finished"))
    }

    /// Declares a worksheet tab.
    pub fn declare_sheet(&mut self, sheet_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(sheet_json)
            .map_err(|e| XlsxError::value(format!("invalid stream sheet JSON: {e}")))?;
        let sh = decode_stream_sheet(&v)?;
        self.inner_mut()?.declare_sheet(sh)
    }

    /// Declares a chart sheet tab.
    pub fn declare_chart_sheet(&mut self, chart_sheet_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(chart_sheet_json)
            .map_err(|e| XlsxError::value(format!("invalid stream chartSheet JSON: {e}")))?;
        let cs = decode_stream_chart_sheet(&v)?;
        self.inner_mut()?.declare_chart_sheet(cs)
    }

    /// Appends a batch of rows to `sheet_name`.
    pub fn push_rows(&mut self, sheet_name: &str, rows_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(rows_json)
            .map_err(|e| XlsxError::value(format!("invalid stream rows JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("stream rows must be an array"))?;
        let round = self.inner_mut()?.round_large_integers();
        let mut decoded: Vec<XlsxRowWrite> = Vec::with_capacity(arr.len());
        for item in arr {
            decoded.push(decode_row_write_with_policy(item, round)?);
        }
        let b = self.inner_mut()?;
        for row in decoded {
            b.push_row(sheet_name, row)?;
        }
        Ok(())
    }

    /// Returns the last 1-based row number written to `sheet_name` (or 0 if none).
    pub fn last_row_of(&mut self, sheet_name: &str) -> XlsxResult<u32> {
        self.inner_mut()?.last_row_of(sheet_name)
    }

    /// Finalizes `sheet_name` with optional late [`XlsxSheetEnd`] metadata.
    pub fn finish_sheet(&mut self, sheet_name: &str, end_json: Option<&str>) -> XlsxResult<()> {
        let end = match end_json {
            None => XlsxSheetEnd::default(),
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid XlsxSheetEnd JSON: {e}")))?;
                decode_sheet_end(&v)?
            }
        };
        self.inner_mut()?.finish_sheet(sheet_name, end)
    }

    /// Finalizes the workbook and returns the complete encoded XLSX bytes.
    pub fn finish_to_bytes(&mut self) -> XlsxResult<Vec<u8>> {
        let builder = self
            .inner
            .take()
            .ok_or_else(|| XlsxError::value("stream writer already finished"))?;
        builder.finish_into_writer(Vec::new())
    }
}
