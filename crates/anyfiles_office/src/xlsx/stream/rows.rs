use std::collections::BTreeMap;

use super::cell_writer::{resolve_stream_cell_style, unwrap_number_token, write_stream_cell};
use super::{StreamTabEntry, StreamWorkbookBuilder};
use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::XmlWriter;
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW, sheet_names_eq};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};
use crate::xlsx::projection::coerce_input_value;
use crate::xlsx::types::{
    WriteFormulasMode, XlsxFormulaKind, XlsxInputCell, XlsxRowWrite, XlsxScalar, XlsxValue,
};

impl StreamWorkbookBuilder {
    /// Appends one row to the named worksheet (streaming its `<row>` XML immediately into that sheet's spool).
    pub fn push_row(&mut self, sheet_name: &str, row_write: XlsxRowWrite) -> XlsxResult<()> {
        let Some(pos) = self
            .tabs
            .iter()
            .position(|t| sheet_names_eq(t.name(), sheet_name))
        else {
            return Err(XlsxError::lookup(
                RequestedKey::Name(sheet_name.to_owned()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("unknown target sheet {sheet_name:?}"),
            ));
        };

        let StreamTabEntry::Worksheet(ws) = &mut self.tabs[pos] else {
            return Err(XlsxError::value(format!(
                "cannot write row event to chartsheet {sheet_name:?}"
            )));
        };

        let row_num = row_write.index.unwrap_or(ws.next_row_num);
        if row_num == 0 || row_num > MAX_ROW {
            return Err(
                XlsxError::value(format!("row index {row_num} out of Excel bounds"))
                    .with_sheet(&ws.name),
            );
        }
        if row_num < ws.next_row_num {
            return Err(XlsxError::value(format!(
                "streamed row index {row_num} must be strictly increasing (expected >= {})",
                ws.next_row_num
            ))
            .with_sheet(&ws.name));
        }
        let prev_row_written = ws.last_row_written;
        ws.next_row_num = row_num.saturating_add(1);
        ws.last_row_written = row_num;

        // Materialize any pending `spanBorders: 'copy'` gaps strictly between the previous written row and `row_num`.
        let mut materialized_gap_rows: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for &(span_range, copy_bid_opt) in &ws.pending_spans {
            if let Some(bid) = copy_bid_opt {
                let gap_start = prev_row_written
                    .saturating_add(1)
                    .max(span_range.start.row.saturating_add(1));
                let gap_end = span_range.end.row.min(row_num.saturating_sub(1));
                for r in gap_start..=gap_end {
                    for c in span_range.start.col..=span_range.end.col {
                        materialized_gap_rows.entry(r).or_default().push((c, bid));
                    }
                }
            }
        }
        for (gap_r, mut cols) in materialized_gap_rows {
            if let Some(sr) = ws.selected_range {
                cols.retain(|&(c, _)| c >= sr.start.col && c <= sr.end.col);
            }
            if !cols.is_empty()
                && ws
                    .selected_range
                    .is_none_or(|sr| gap_r >= sr.start.row && gap_r <= sr.end.row)
            {
                let mut w = XmlWriter::new(&mut ws.rows_spool);
                let mut r_el = w.start_element("row")?;
                r_el.attr("r", &gap_r.to_string())?;
                r_el.finish()?;
                for (c, bid) in cols {
                    let coord = CellCoord { row: gap_r, col: c };
                    let sid = self.styles.apply_border_id(None, bid);
                    let mut c_el = w.start_element("c")?;
                    c_el.attr("r", &coord.to_a1())?;
                    c_el.attr("s", &sid.to_string())?;
                    c_el.finish_empty()?;
                }
                w.end_element("row")?;
            }
        }

        // Prune expired spans
        ws.pending_spans.retain(|(sr, _)| sr.end.row >= row_num);

        // Process incoming row cells
        let slice_start = usize::from(self.coercion.one_based_rows);
        let cells_slice = if slice_start < row_write.values.len() {
            &row_write.values[slice_start..]
        } else {
            &[]
        };

        let mut max_height_hint: Option<f64> = None;
        let explicit_row_height = row_write
            .layout
            .as_ref()
            .and_then(|l| l.size.or_else(|| l.pixels.map(|p| p * 72.0 / 96.0)));
        let row_style_id = match row_write.layout.as_ref().and_then(|l| l.style.as_ref()) {
            Some(st) => Some(self.styles.patch_xf(None, st)?),
            None => None,
        };

        // Collect rendered cells for this row keyed by column
        struct RenderedStreamCell {
            val: XlsxValue,
            style_id: Option<u32>,
            raw_num: Option<String>,
            is_stub: bool,
        }
        let mut rendered: BTreeMap<u32, RenderedStreamCell> = BTreeMap::new();
        let default_df = ws.layout.default_date_format.clone();

        for (offset, icell) in cells_slice.iter().enumerate() {
            let col_num = (offset as u32) + 1;
            if col_num > MAX_COL {
                return Err(XlsxError::value(format!(
                    "column {col_num} exceeds Excel maximum {MAX_COL}"
                ))
                .with_sheet(&ws.name));
            }
            let coord = CellCoord {
                row: row_num,
                col: col_num,
            };

            let is_covered = ws
                .pending_spans
                .iter()
                .any(|(sr, _)| sr.contains(coord) && sr.start != coord)
                || ws
                    .merges
                    .iter()
                    .any(|m| m.contains(coord) && m.start != coord);

            match icell {
                XlsxInputCell::Skip => continue,
                XlsxInputCell::Value(val) => {
                    if is_covered {
                        if !val.is_null() {
                            return Err(XlsxError::value(format!(
                                "streamed row supplies nonblank value to covered cell {}",
                                coord.to_a1()
                            ))
                            .with_cell(&ws.name, coord.to_a1()));
                        }
                        continue;
                    }
                    let coerced = coerce_input_value(
                        val.clone(),
                        coord,
                        &self.coercion,
                        default_df.as_deref(),
                    )?;
                    let Some(v) = coerced.value else {
                        continue;
                    };
                    let mut sid = None;
                    if let Some(auto_st) = &coerced.auto_style {
                        sid = Some(self.styles.patch_xf(None, auto_st)?);
                    }
                    if let Some(link) = coerced.auto_link {
                        ws.links.insert(coord, link);
                    }
                    if v.is_null() && !coerced.force_stub && sid.is_none() {
                        continue;
                    }
                    let (final_v, raw_num) = unwrap_number_token(v);
                    if matches!(
                        &final_v,
                        XlsxValue::Formula(f) if f.kind == XlsxFormulaKind::Dynamic
                    ) {
                        ws.has_dynamic_array = true;
                    }
                    rendered.insert(
                        col_num,
                        RenderedStreamCell {
                            val: final_v,
                            style_id: sid,
                            raw_num,
                            is_stub: coerced.force_stub,
                        },
                    );
                }
                XlsxInputCell::Write(cw) => {
                    if cw.skip {
                        continue;
                    }
                    if let Some(h) = cw.height {
                        if !h.is_finite() || h <= 0.0 {
                            return Err(XlsxError::value(format!(
                                "cell height hint {h} must be positive"
                            ))
                            .with_cell(&ws.name, coord.to_a1()));
                        }
                        max_height_hint = Some(max_height_hint.map_or(h, |m| m.max(h)));
                    }

                    if is_covered {
                        if cw.value.as_ref().is_some_and(|v| !v.is_null()) {
                            return Err(XlsxError::value(format!(
                                "streamed row supplies nonblank value to covered cell {}",
                                coord.to_a1()
                            ))
                            .with_cell(&ws.name, coord.to_a1()));
                        }
                        // Allow explicit style patch on covered blank
                        let sid = resolve_stream_cell_style(
                            cw.style_name.as_deref(),
                            cw.style.as_ref(),
                            None,
                            &ws.local_styles,
                            &mut self.styles,
                        )?;
                        if sid.is_some() {
                            rendered.insert(
                                col_num,
                                RenderedStreamCell {
                                    val: XlsxValue::Scalar(XlsxScalar::Null),
                                    style_id: sid,
                                    raw_num: None,
                                    is_stub: true,
                                },
                            );
                        }
                        continue;
                    }

                    let (final_val, raw_num, is_stub, auto_style, auto_link) =
                        if let Some(val) = &cw.value {
                            let coerced = coerce_input_value(
                                val.clone(),
                                coord,
                                &self.coercion,
                                default_df.as_deref(),
                            )?;
                            let Some(v) = coerced.value else {
                                continue;
                            };
                            let (fv, rn) = unwrap_number_token(v);
                            (
                                fv,
                                rn,
                                coerced.force_stub,
                                coerced.auto_style,
                                coerced.auto_link,
                            )
                        } else {
                            (XlsxValue::Scalar(XlsxScalar::Null), None, true, None, None)
                        };

                    let sid = resolve_stream_cell_style(
                        cw.style_name.as_deref(),
                        cw.style.as_ref(),
                        auto_style.as_ref(),
                        &ws.local_styles,
                        &mut self.styles,
                    )?;
                    if let Some(link) = cw.link.clone().or(auto_link) {
                        ws.links.insert(coord, link);
                    }
                    if let Some(note) = &cw.note {
                        ws.notes.insert(coord, note.clone());
                    }
                    if matches!(
                        &final_val,
                        XlsxValue::Formula(f) if f.kind == XlsxFormulaKind::Dynamic
                    ) {
                        ws.has_dynamic_array = true;
                    }

                    // Handle rowSpan / columnSpan
                    let rs = cw.row_span.unwrap_or(1);
                    let cs = cw.column_span.unwrap_or(1);
                    if rs == 0 || cs == 0 {
                        return Err(XlsxError::value("rowSpan and columnSpan must be >= 1")
                            .with_cell(&ws.name, coord.to_a1()));
                    }
                    if rs > 1 || cs > 1 {
                        let end = CellCoord::new(
                            coord.row.saturating_add(rs - 1),
                            coord.col.saturating_add(cs - 1),
                        )?;
                        let span_range = CellRange { start: coord, end };
                        for ex in &ws.merges {
                            if ex.intersects(span_range) {
                                return Err(XlsxError::value(format!(
                                    "cell span {} overlaps existing merge {}",
                                    span_range.to_a1(),
                                    ex.to_a1()
                                ))
                                .with_cell(&ws.name, coord.to_a1()));
                            }
                        }
                        ws.merges.push(span_range);
                        let copy_bid = if cw.span_borders.as_deref() == Some("copy") {
                            sid.map(|s| self.styles.border_id_of_xf(s))
                        } else {
                            None
                        };
                        ws.pending_spans.push((span_range, copy_bid));
                    }

                    rendered.insert(
                        col_num,
                        RenderedStreamCell {
                            val: final_val,
                            style_id: sid,
                            raw_num,
                            is_stub,
                        },
                    );
                }
            }
        }

        // Apply pending `spanBorders: 'copy'` for covered coordinates on `row_num`
        for &(span_range, copy_bid_opt) in &ws.pending_spans {
            if let Some(bid) = copy_bid_opt
                && row_num >= span_range.start.row
                && row_num <= span_range.end.row
            {
                for c in span_range.start.col..=span_range.end.col {
                    if row_num == span_range.start.row && c == span_range.start.col {
                        continue;
                    }
                    if let Some(existing) = rendered.get_mut(&c) {
                        if let Some(ex_sid) = existing.style_id {
                            let ex_st = self.styles.resolve_xf(ex_sid);
                            let base = self.styles.apply_border_id(Some(0), bid);
                            existing.style_id = Some(self.styles.patch_xf(Some(base), &ex_st)?);
                        } else {
                            existing.style_id = Some(self.styles.apply_border_id(None, bid));
                        }
                    } else {
                        rendered.insert(
                            c,
                            RenderedStreamCell {
                                val: XlsxValue::Scalar(XlsxScalar::Null),
                                style_id: Some(self.styles.apply_border_id(None, bid)),
                                raw_num: None,
                                is_stub: true,
                            },
                        );
                    }
                }
            }
        }

        // Filter by `sheet_ranges` if configured
        if let Some(sr) = ws.selected_range {
            if row_num < sr.start.row || row_num > sr.end.row {
                return Ok(());
            }
            rendered.retain(|&c, _| c >= sr.start.col && c <= sr.end.col);
        }

        let eff_height = explicit_row_height.or(max_height_hint);
        let row_hidden = row_write.layout.as_ref().and_then(|l| l.hidden);
        let row_outline = row_write.layout.as_ref().and_then(|l| l.outline_level);
        let row_collapsed = row_write.layout.as_ref().and_then(|l| l.collapsed);

        if rendered.is_empty()
            && eff_height.is_none()
            && row_hidden.is_none()
            && row_outline.is_none()
            && row_style_id.is_none()
        {
            return Ok(());
        }

        // Write `<row>` directly into the sheet's spool!
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, Dialect::Transitional);
        let mut w = XmlWriter::new(&mut ws.rows_spool);
        let mut r_el = w.start_element("row")?;
        r_el.attr("r", &row_num.to_string())?;
        if let Some(h) = eff_height {
            r_el.attr("ht", &h.to_string())?;
            r_el.attr("customHeight", "1")?;
        }
        if let Some(hid) = row_hidden {
            r_el.attr("hidden", if hid { "1" } else { "0" })?;
        }
        if let Some(ol) = row_outline
            && ol > 0
        {
            r_el.attr("outlineLevel", &ol.to_string())?;
        }
        if row_collapsed == Some(true) {
            r_el.attr("collapsed", "1")?;
        }
        if let Some(sid) = row_style_id {
            r_el.attr("s", &sid.to_string())?;
            r_el.attr("customFormat", "1")?;
        }
        r_el.finish()?;

        for (col_num, cell) in rendered {
            let coord = CellCoord {
                row: row_num,
                col: col_num,
            };
            match &mut ws.used_range {
                Some(ur) => ur.include(coord),
                None => ws.used_range = Some(CellRange::single(coord)),
            }

            let effective_val = match (&cell.val, self.options.formulas) {
                (XlsxValue::Formula(f), WriteFormulasMode::CachedValues) => match &f.cached {
                    Some(c) => XlsxValue::Scalar((**c).clone()),
                    None => XlsxValue::Scalar(XlsxScalar::Null),
                },
                (other, _) => other.clone(),
            };

            write_stream_cell(
                &mut w,
                coord,
                &ws.name,
                &effective_val,
                cell.style_id,
                ws.layout.default_date_format.as_deref(),
                cell.raw_num.as_deref(),
                cell.is_stub,
                self.date_system,
                self.string_storage,
                self.options.date_storage,
                &mut self.sst,
                &mut self.styles,
                s_ns,
            )?;
        }

        w.end_element("row")?;
        Ok(())
    }
}
