use std::collections::{BTreeMap, BTreeSet};

use super::{StoredCellData, Worksheet};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::numfmt::{
    builtin_display_format, classify_temporal_format, default_format_for_temporal,
    format_excel_number,
};
use crate::xlsx::projection::{build_records_from_rows, coerce_input_value, format_shortest_f64};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    AppendAfterPolicy, XlsxCoercion, XlsxFormulaKind, XlsxInputCell, XlsxLink, XlsxNote,
    XlsxProjection, XlsxRecord, XlsxRecordOptions, XlsxRow, XlsxRowWrite, XlsxScalar,
    XlsxSparseRow, XlsxStyle, XlsxValue,
};

impl Worksheet {
    /// Returns projected rows matching `proj` (supporting `range`, `empty_rows`, `visible_only`, `width`).
    pub fn rows(
        &self,
        proj: &XlsxProjection,
        date_system: DateSystem,
        styles: &StyleSheet,
        for_js: bool,
    ) -> XlsxResult<Vec<XlsxRow>> {
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;
        let bounds = match explicit_range {
            Some(r) => Some(r),
            None => self.used_range().map(|u| CellRange {
                start: CellCoord { row: 1, col: 1 },
                end: u.end,
            }),
        };
        let Some(bounds) = bounds else {
            return Ok(Vec::new());
        };

        let target_right_col = if explicit_range.is_some() {
            Some(bounds.end.col)
        } else if proj.width == crate::xlsx::types::WidthMode::Declared {
            self.declared_range.map(|d| d.end.col)
        } else {
            None
        };

        let mut out = Vec::new();
        for row_idx in bounds.start.row..=bounds.end.row {
            if proj.visible_only && self.is_row_hidden(row_idx) {
                continue;
            }
            // Find last stored column on this row within bounds.
            let mut max_col_in_row: Option<u32> = None;
            let row_start = CellCoord {
                row: row_idx,
                col: bounds.start.col,
            };
            let row_end = CellCoord {
                row: row_idx,
                col: if explicit_range.is_some() {
                    bounds.end.col
                } else {
                    MAX_COL
                },
            };
            for (&coord, _) in self.cells.range(row_start..=row_end) {
                max_col_in_row = Some(max_col_in_row.map_or(coord.col, |m| m.max(coord.col)));
            }

            let row_last_col = match (target_right_col, max_col_in_row) {
                (Some(tr), Some(mc)) => Some(tr.max(mc)),
                (Some(tr), None) => Some(tr),
                (None, Some(mc)) => Some(mc),
                (None, None) => None,
            };

            let mut values = Vec::new();
            let mut has_non_null = false;
            if let Some(last_c) = row_last_col {
                for col_idx in bounds.start.col..=last_c {
                    if proj.visible_only && self.is_col_hidden(col_idx) {
                        continue;
                    }
                    let coord = CellCoord {
                        row: row_idx,
                        col: col_idx,
                    };
                    let val = self.get(coord, proj, date_system, styles, for_js)?;
                    if !val.is_null() {
                        has_non_null = true;
                    }
                    values.push(val);
                }
            }

            // Trim trailing blanks when ragged and no explicit range width
            if explicit_range.is_none() && target_right_col.is_none() {
                while values.last().is_some_and(XlsxValue::is_null) {
                    values.pop();
                }
            }

            if !has_non_null && !proj.empty_rows {
                continue;
            }

            out.push(XlsxRow {
                index: row_idx,
                values,
                date_system,
                cells: None,
                layout: None,
            });
        }
        Ok(out)
    }

    /// Returns sparse rows retaining zero-based offsets from the selected first column (`sparseRows`).
    pub fn sparse_rows(
        &self,
        proj: &XlsxProjection,
        date_system: DateSystem,
        styles: &StyleSheet,
        for_js: bool,
    ) -> XlsxResult<Vec<XlsxSparseRow>> {
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;
        let bounds = match explicit_range {
            Some(r) => Some(r),
            None => self.used_range().map(|u| CellRange {
                start: CellCoord { row: 1, col: 1 },
                end: u.end,
            }),
        };
        let Some(bounds) = bounds else {
            return Ok(Vec::new());
        };

        let mut out = Vec::new();
        for row_idx in bounds.start.row..=bounds.end.row {
            if proj.visible_only && self.is_row_hidden(row_idx) {
                continue;
            }
            let row_start = CellCoord {
                row: row_idx,
                col: bounds.start.col,
            };
            let row_end = CellCoord {
                row: row_idx,
                col: bounds.end.col,
            };
            let mut map = BTreeMap::new();
            for &coord in self.cells.range(row_start..=row_end).map(|(k, _)| k) {
                if proj.visible_only && self.is_col_hidden(coord.col) {
                    continue;
                }
                let val = self.get(coord, proj, date_system, styles, for_js)?;
                if !val.is_null() {
                    map.insert(coord.col - bounds.start.col, val);
                }
            }
            if map.is_empty() && !proj.empty_rows {
                continue;
            }
            out.push(XlsxSparseRow {
                index: row_idx,
                values: map,
            });
        }
        Ok(out)
    }

    /// Returns a dense rectangular matrix of projected values (`matrix`).
    pub fn matrix(
        &self,
        proj: &XlsxProjection,
        date_system: DateSystem,
        styles: &StyleSheet,
        for_js: bool,
    ) -> XlsxResult<Vec<Vec<XlsxValue>>> {
        let mut p = proj.clone();
        p.empty_rows = true;
        let rows = self.rows(&p, date_system, styles, for_js)?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let explicit_range = proj.range.is_some();
        let mut mat: Vec<Vec<XlsxValue>> = rows.into_iter().map(|r| r.values).collect();

        if !explicit_range {
            // Trim empty bottom rows and empty right columns after conversion.
            while mat.last().is_some_and(|r| r.iter().all(XlsxValue::is_null)) {
                mat.pop();
            }
            if mat.is_empty() {
                return Ok(Vec::new());
            }
            let max_w = mat
                .iter()
                .map(|r| {
                    r.iter()
                        .rposition(|v| !v.is_null())
                        .map_or(0, |idx| idx + 1)
                })
                .max()
                .unwrap_or(0);
            if max_w == 0 {
                return Ok(Vec::new());
            }
            for r in &mut mat {
                r.resize(max_w, XlsxValue::Scalar(XlsxScalar::Null));
            }
        } else {
            let max_w = mat.iter().map(Vec::len).max().unwrap_or(0);
            for r in &mut mat {
                r.resize(max_w, XlsxValue::Scalar(XlsxScalar::Null));
            }
        }
        Ok(mat)
    }

    /// Returns header-keyed records (`records`).
    pub fn records(
        &self,
        opts: &XlsxRecordOptions,
        date_system: DateSystem,
        styles: &StyleSheet,
        for_js: bool,
    ) -> XlsxResult<Vec<XlsxRecord>> {
        let mut proj = opts.projection.clone();
        if let Some(r) = &opts.range {
            proj.range = Some(r.clone());
        }
        if opts.visible_only {
            proj.visible_only = true;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;
        let col_start = explicit_range.map_or(1, |r| r.start.col);
        let rows = self.rows(&proj, date_system, styles, for_js)?;

        let mut fmt_proj = proj.clone();
        fmt_proj.display_format = Some(crate::xlsx::types::DisplayFormatMode::Excel);

        let mut rows_with_fmt = Vec::with_capacity(rows.len());
        let mut visible_cols: Vec<u32> = Vec::new();
        let mut next_col = col_start;
        for row in rows {
            let mut formatted = Vec::new();
            if opts.header_mode == crate::xlsx::types::HeaderMode::SheetJs {
                while visible_cols.len() < row.values.len() && next_col <= MAX_COL {
                    if !proj.visible_only || !self.is_col_hidden(next_col) {
                        visible_cols.push(next_col);
                    }
                    next_col += 1;
                }
                for off in 0..row.values.len() {
                    let Some(&col) = visible_cols.get(off) else {
                        break;
                    };
                    let coord = CellCoord {
                        row: row.index,
                        col,
                    };
                    let fval = self.get(coord, &fmt_proj, date_system, styles, for_js)?;
                    formatted.push(fval.as_plain_text());
                }
            }
            rows_with_fmt.push((row.index, row.values, formatted));
        }

        let hidden_cols: BTreeSet<u32> = if proj.visible_only {
            self.col_axes
                .iter()
                .filter(|(_, ax)| ax.hidden == Some(true))
                .map(|(&col, _)| col)
                .collect()
        } else {
            BTreeSet::new()
        };
        build_records_from_rows(rows_with_fmt, col_start, &hidden_cols, opts)
    }

    /// Returns `A1=expression` lines in row-major order (`formulaList`).
    pub fn formula_list(
        &self,
        range: Option<&str>,
        constants: bool,
        temporals_display: bool,
        date_system: DateSystem,
        styles: &StyleSheet,
    ) -> XlsxResult<Vec<String>> {
        let bounds = range.map(CellRange::parse_a1).transpose()?;
        let mut out = Vec::new();

        for (&coord, cell) in &self.cells {
            if let Some(b) = bounds
                && !b.contains(coord)
            {
                continue;
            }
            // Skip array/dynamic followers (non-master cells in an array/dynamic group)
            if let Some(master) = cell.formula_group_master
                && master != coord
                && let Some(grp) = self.formula_groups.get(&master)
                && matches!(grp.kind.as_str(), "array" | "dynamic")
            {
                continue;
            }
            match &cell.value {
                XlsxValue::Formula(f) => {
                    let lhs = if matches!(f.kind, XlsxFormulaKind::Array | XlsxFormulaKind::Dynamic)
                        && let Some(rng) = &f.range
                    {
                        rng.clone()
                    } else {
                        coord.to_a1()
                    };
                    out.push(format!("{lhs}={}", f.formula));
                }
                XlsxValue::Scalar(XlsxScalar::Null) => {}
                other if constants => {
                    let rhs = match other {
                        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
                            let (nf_id, custom) = self
                                .effective_style_id(coord)
                                .map(|sid| styles.num_fmt_of_xf(sid))
                                .unwrap_or((0, None));
                            if temporals_display
                                && classify_temporal_format(Some(nf_id), custom, None).is_some()
                            {
                                let fmt = custom
                                    .or_else(|| builtin_display_format(nf_id, None))
                                    .unwrap_or("General");
                                format!("'{}", format_excel_number(*n, fmt, date_system, None))
                            } else {
                                format_shortest_f64(*n)
                            }
                        }
                        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
                            if temporals_display {
                                let (nf_id, custom) = self
                                    .effective_style_id(coord)
                                    .map(|sid| styles.num_fmt_of_xf(sid))
                                    .unwrap_or((0, None));
                                let fmt = custom
                                    .or_else(|| builtin_display_format(nf_id, None))
                                    .unwrap_or_else(|| default_format_for_temporal(t.kind));
                                format!(
                                    "'{}",
                                    format_excel_number(t.serial, fmt, date_system, None)
                                )
                            } else {
                                format_shortest_f64(t.serial)
                            }
                        }
                        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
                            if *b { "TRUE" } else { "FALSE" }.to_owned()
                        }
                        XlsxValue::Scalar(XlsxScalar::String(s)) => format!("'{s}"),
                        XlsxValue::Scalar(XlsxScalar::Error(e)) => format!("'{}", e.error),
                        XlsxValue::RichText(runs) => {
                            let joined: String = runs.iter().map(|r| r.text.as_str()).collect();
                            format!("'{joined}")
                        }
                        _ => continue,
                    };
                    out.push(format!("{}={rhs}", coord.to_a1()));
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// Writes a matrix of rows starting at `start` atomically (`writeRows`), applying coercion,
    /// `rowSpan`/`columnSpan`/`spanBorders`, and cell height hints.
    pub fn write_rows(
        &mut self,
        start: CellCoord,
        rows: &[XlsxRowWrite],
        coercion: &XlsxCoercion,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        // Atomic snapshot for rollback on any validation/merge/bounds error.
        let backup = self.clone();
        let styles_backup = styles.clone();

        let res = self.write_rows_inner(start, rows, coercion, styles);
        if res.is_err() {
            *self = backup;
            *styles = styles_backup;
        }
        res
    }

    pub(super) fn write_rows_inner(
        &mut self,
        start: CellCoord,
        rows: &[XlsxRowWrite],
        coercion: &XlsxCoercion,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let mut next_row = start.row;
        let default_df = self.layout.default_date_format.clone();
        // Track pending spans: (anchor, range, copy_border_id)
        let mut pending_spans: Vec<(CellRange, Option<u32>)> = Vec::new();

        for row_write in rows {
            let row_idx = row_write.index.unwrap_or(next_row);
            if row_idx == 0 || row_idx > MAX_ROW {
                return Err(
                    XlsxError::value(format!("row index {row_idx} exceeds Excel bounds"))
                        .with_sheet(&self.name),
                );
            }
            next_row = row_idx.saturating_add(1);

            let mut max_height_hint: Option<f64> = None;
            let explicit_row_size = row_write
                .layout
                .as_ref()
                .and_then(|l| l.size.or_else(|| l.pixels.map(|p| p * 0.75)));

            if let Some(rl) = &row_write.layout {
                self.set_axis_row(row_idx, row_idx, rl, styles)?;
            }

            let slice_start = usize::from(coercion.one_based_rows);
            let cells_slice = if slice_start < row_write.values.len() {
                &row_write.values[slice_start..]
            } else {
                &[]
            };

            for (offset, input_cell) in cells_slice.iter().enumerate() {
                let col_idx = start.col.checked_add(offset as u32).ok_or_else(|| {
                    XlsxError::value("column exceeds Excel bounds").with_sheet(&self.name)
                })?;
                if col_idx > MAX_COL {
                    return Err(XlsxError::value(format!(
                        "column {col_idx} exceeds Excel maximum {MAX_COL}"
                    ))
                    .with_sheet(&self.name));
                }
                let coord = CellCoord {
                    row: row_idx,
                    col: col_idx,
                };

                match input_cell {
                    XlsxInputCell::Skip => continue,
                    XlsxInputCell::Value(val) => {
                        if self.is_subordinate_merge_cell(coord) {
                            if !val.is_null() {
                                return Err(XlsxError::value(format!(
                                    "cannot write value to subordinate merged cell {}",
                                    coord.to_a1()
                                ))
                                .with_cell(&self.name, coord.to_a1()));
                            }
                            continue;
                        }
                        let coerced = coerce_input_value(
                            val.clone(),
                            coord,
                            coercion,
                            default_df.as_deref(),
                        )?;
                        self.apply_coerced_cell(coord, coerced, None, None, None, None, styles)?;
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
                                .with_cell(&self.name, coord.to_a1()));
                            }
                            max_height_hint = Some(max_height_hint.map_or(h, |m| m.max(h)));
                        }

                        if self.is_subordinate_merge_cell(coord) {
                            if cw.value.as_ref().is_some_and(|v| !v.is_null()) {
                                return Err(XlsxError::value(format!(
                                    "cannot write value to subordinate merged cell {}",
                                    coord.to_a1()
                                ))
                                .with_cell(&self.name, coord.to_a1()));
                            }
                            // Allow style-only patch on subordinate covered blank!
                            if cw.style.is_some() || cw.style_name.is_some() {
                                self.apply_style_to_cell(
                                    coord,
                                    cw.style.as_ref(),
                                    cw.style_name.as_deref(),
                                    styles,
                                )?;
                            }
                            continue;
                        }

                        if let Some(val) = &cw.value {
                            let coerced = coerce_input_value(
                                val.clone(),
                                coord,
                                coercion,
                                default_df.as_deref(),
                            )?;
                            self.apply_coerced_cell(
                                coord,
                                coerced,
                                cw.style.as_ref(),
                                cw.style_name.as_deref(),
                                cw.link.as_ref(),
                                cw.note.as_ref(),
                                styles,
                            )?;
                        } else {
                            self.apply_style_to_cell(
                                coord,
                                cw.style.as_ref(),
                                cw.style_name.as_deref(),
                                styles,
                            )?;
                            if let Some(link) = &cw.link {
                                self.links.insert(coord, link.clone());
                            }
                            if let Some(note) = &cw.note {
                                self.notes.insert(coord, note.clone());
                            }
                        }

                        let rs = cw.row_span.unwrap_or(1);
                        let cs = cw.column_span.unwrap_or(1);
                        if rs == 0 || cs == 0 {
                            return Err(XlsxError::value("rowSpan and columnSpan must be >= 1")
                                .with_cell(&self.name, coord.to_a1()));
                        }
                        if rs > 1 || cs > 1 {
                            let end = CellCoord::new(
                                coord.row.saturating_add(rs - 1),
                                coord.col.saturating_add(cs - 1),
                            )?;
                            let span_range = CellRange { start: coord, end };
                            self.merge(&span_range.to_a1(), "reject")?;
                            let copy_border_id = if cw.span_borders.as_deref() == Some("copy") {
                                self.cells
                                    .get(&coord)
                                    .and_then(|c| c.style_id)
                                    .map(|sid| styles.border_id_of_xf(sid))
                            } else {
                                None
                            };
                            pending_spans.push((span_range, copy_border_id));
                        }
                    }
                }
            }

            if explicit_row_size.is_none()
                && let Some(h) = max_height_hint
            {
                let entry = self.row_axes.entry(row_idx).or_default();
                if entry.height.is_none() {
                    entry.height = Some(h);
                }
            }
        }

        // Materialize spanBorders: 'copy' covered blanks (preserving any explicit style patch
        // applied after the copied border).
        for (span_range, copy_bid_opt) in pending_spans {
            if let Some(bid) = copy_bid_opt {
                for r in span_range.start.row..=span_range.end.row {
                    for c in span_range.start.col..=span_range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if coord == span_range.start {
                            continue;
                        }
                        let base_sid = self.effective_style_id(coord);
                        let new_sid = if let Some(sid) = base_sid {
                            // If covered blank had an explicit style, keep its overrides on top of copied border
                            let explicit_st = styles.resolve_xf(sid);
                            let with_border = styles.apply_border_id(Some(0), bid);
                            styles.patch_xf(Some(with_border), &explicit_st)?
                        } else {
                            styles.apply_border_id(None, bid)
                        };
                        let entry = self.cells.entry(coord).or_insert(StoredCellData {
                            value: XlsxValue::Scalar(XlsxScalar::Null),
                            style_id: None,
                            shared_string_index: None,
                            raw_number_text: None,
                            raw_iso_text: None,
                            formula_group_master: None,
                        });
                        entry.style_id = Some(new_sid);
                    }
                }
            }
        }

        self.dirty = true;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_coerced_cell(
        &mut self,
        coord: CellCoord,
        coerced: crate::xlsx::projection::CoercedCell,
        style: Option<&XlsxStyle>,
        style_name: Option<&str>,
        link: Option<&XlsxLink>,
        note: Option<&XlsxNote>,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let Some(val) = coerced.value else {
            return Ok(());
        };
        self.dissolve_formula_group_at(coord);

        let existing_sid = self.cells.get(&coord).and_then(|c| c.style_id);
        let mut sid = existing_sid;
        if let Some(sn) = style_name {
            sid = Some(styles.xf_for_named_style(sn)?);
        }
        if let Some(auto_st) = &coerced.auto_style {
            let base = sid.or_else(|| self.effective_style_id(coord));
            sid = Some(styles.patch_xf(base, auto_st)?);
        }
        if let Some(st) = style {
            let base = sid.or_else(|| self.effective_style_id(coord));
            sid = Some(styles.patch_xf(base, st)?);
        }

        if let Some(l) = link.or(coerced.auto_link.as_ref()) {
            self.links.insert(coord, l.clone());
        }
        if let Some(n) = note {
            self.notes.insert(coord, n.clone());
        }

        if val.is_null()
            && !coerced.force_stub
            && sid.is_none()
            && !self.links.contains_key(&coord)
            && !self.notes.contains_key(&coord)
        {
            self.cells.remove(&coord);
            return Ok(());
        }

        let mut raw_num = None;
        let final_val = match val {
            XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
                let parsed = tok.number_text.parse::<f64>().unwrap_or(0.0);
                raw_num = Some(tok.number_text);
                XlsxValue::Scalar(XlsxScalar::Number(parsed))
            }
            other => other,
        };

        self.cells.insert(
            coord,
            StoredCellData {
                value: final_val,
                style_id: sid,
                shared_string_index: None,
                raw_number_text: raw_num,
                raw_iso_text: None,
                formula_group_master: None,
            },
        );
        Ok(())
    }

    fn apply_style_to_cell(
        &mut self,
        coord: CellCoord,
        style: Option<&XlsxStyle>,
        style_name: Option<&str>,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        if style.is_none() && style_name.is_none() {
            return Ok(());
        }
        let mut sid = self.cells.get(&coord).and_then(|c| c.style_id);
        if let Some(sn) = style_name {
            sid = Some(styles.xf_for_named_style(sn)?);
        }
        if let Some(st) = style {
            let base = sid.or_else(|| self.effective_style_id(coord));
            sid = Some(styles.patch_xf(base, st)?);
        }
        let entry = self.cells.entry(coord).or_insert(StoredCellData {
            value: XlsxValue::Scalar(XlsxScalar::Null),
            style_id: None,
            shared_string_index: None,
            raw_number_text: None,
            raw_iso_text: None,
            formula_group_master: None,
        });
        entry.style_id = sid;
        Ok(())
    }

    /// Computes the next 1-based row to append below, according to `coercion.append_after`.
    pub fn next_append_row(&self, policy: AppendAfterPolicy) -> u32 {
        match policy {
            AppendAfterPolicy::Value => {
                self.cells
                    .iter()
                    .filter(|(_, c)| !c.value.is_null())
                    .map(|(k, _)| k.row)
                    .max()
                    .unwrap_or(0)
                    + 1
            }
            AppendAfterPolicy::Stored => self.cells.keys().map(|k| k.row).max().unwrap_or(0) + 1,
            AppendAfterPolicy::Declared => {
                let stored_max = self.cells.keys().map(|k| k.row).max().unwrap_or(0);
                let decl_max = self.declared_range.map_or(0, |d| d.end.row);
                stored_max.max(decl_max) + 1
            }
        }
    }

    /// Appends rows below the last row determined by `coercion.append_after` (`appendRows`).
    pub fn append_rows(
        &mut self,
        rows: &[XlsxRowWrite],
        coercion: &XlsxCoercion,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let start_row = self.next_append_row(coercion.append_after);
        let start = CellCoord::new(start_row, 1)?;
        self.write_rows(start, rows, coercion, styles)
    }

    /// Clears sheet content, styles, merges, and objects while preserving tab identity (`replaceRows`).
    pub fn replace_rows(
        &mut self,
        rows: &[XlsxRowWrite],
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        if !self.opaque_kinds.is_empty() || !self.opaque_xml.is_empty() {
            return Err(XlsxError::unsupported(
                Some(XlsxErrorReason::UnsupportedEdit),
                "cannot replaceRows on a worksheet with opaque content",
            )
            .with_sheet(&self.name));
        }
        let backup = self.clone();
        let styles_backup = styles.clone();
        self.cells.clear();
        self.formula_groups.clear();
        self.merges.clear();
        self.links.clear();
        self.notes.clear();
        self.objects.clear();
        self.declared_range = None;

        if !rows.is_empty() {
            let res = self.write_rows_inner(
                CellCoord { row: 1, col: 1 },
                rows,
                &XlsxCoercion::default(),
                styles,
            );
            if res.is_err() {
                *self = backup;
                *styles = styles_backup;
                return res;
            }
        }
        self.dirty = true;
        Ok(())
    }
}
