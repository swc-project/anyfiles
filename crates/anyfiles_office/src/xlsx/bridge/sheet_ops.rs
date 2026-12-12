use serde_json::Value as Json;

use super::BridgeWorkbook;
use crate::xlsx::bridge_codec::*;
use crate::xlsx::error::{XlsxError, XlsxResult};

impl BridgeWorkbook {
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
