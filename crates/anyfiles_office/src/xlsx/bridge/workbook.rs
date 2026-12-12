use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value as Json, json};

use super::BridgeWorkbook;
use crate::ooxml::ZipSource;
use crate::xlsx::bridge_codec::*;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::workbook::XlsxWorkbook;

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
            "hasContentEdits": self.inner.has_content_edits(),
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
}
