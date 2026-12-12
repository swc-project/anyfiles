use serde_json::{Map, Value as Json, json};

use super::BridgeWorkbook;
use crate::xlsx::address::CellRange;
use crate::xlsx::bridge_codec::*;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::SheetVisibility;

impl BridgeWorkbook {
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
}
