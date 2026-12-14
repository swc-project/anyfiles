use std::collections::BTreeMap;

use super::{StoredCellData, Worksheet};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};
use crate::xlsx::formula::{parse_repeat_columns, parse_repeat_rows};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxAxisLayout, XlsxFilter, XlsxLayout, XlsxProjection, XlsxScalar, XlsxStyle, XlsxValue,
    XlsxView,
};

impl Worksheet {
    /// Counts the stored cells inside `range` without visiting the empty coordinates of the range
    /// or the stored cells beside it. `cells` is ordered by `(row, col)`.
    fn stored_cells_in(&self, range: CellRange) -> u64 {
        let rows = u64::from(range.height());
        if rows <= self.cells.len() as u64 {
            // Few rows: one bounded lookup per row visits only the cells inside the range.
            return (range.start.row..=range.end.row)
                .map(|row| {
                    self.cells
                        .range(
                            CellCoord {
                                row,
                                col: range.start.col,
                            }..=CellCoord {
                                row,
                                col: range.end.col,
                            },
                        )
                        .count() as u64
                })
                .sum();
        }
        // More rows than stored cells: walk the stored cells of the row span once.
        self.cells
            .range(
                CellCoord {
                    row: range.start.row,
                    col: 0,
                }..=CellCoord {
                    row: range.end.row,
                    col: u32::MAX,
                },
            )
            .filter(|(coord, _)| coord.col >= range.start.col && coord.col <= range.end.col)
            .count() as u64
    }

    /// Fails with a limit error when styling `range` would store more than `max_cells` cells.
    /// Only the cells that the range adds count, so a range that adds none always passes.
    fn check_style_range_budget(&self, range: CellRange) -> XlsxResult<()> {
        let area = u64::from(range.height()) * u64::from(range.width());
        if (self.cells.len() as u64) + area <= self.max_cells {
            // Even if every cell of the range were new, the sheet stays within its budget.
            return Ok(());
        }
        let stored_in_range = self.stored_cells_in(range);
        let added = area - stored_in_range;
        if added == 0 {
            // No new entry: restyling stored cells stays allowed even when other edits already
            // took the worksheet over its budget.
            return Ok(());
        }
        let total = (self.cells.len() as u64) + added;
        if total > self.max_cells {
            return Err(XlsxError::limit(format!(
                "styling {} would store {total} cells, which exceeds the limit of {}",
                range.to_a1(),
                self.max_cells
            ))
            .with_cell(&self.name, range.to_a1()));
        }
        Ok(())
    }

    /// Reads the resolved style of a single cell (`getStyle`).
    pub fn get_style(&self, coord: CellCoord, styles: &StyleSheet) -> XlsxStyle {
        self.effective_style_id(coord)
            .map(|sid| styles.resolve_xf(sid))
            .unwrap_or_default()
    }

    /// Applies a recursive style patch across every cell in `range` (`setStyle`).
    pub fn set_style(
        &mut self,
        range_str: &str,
        patch: &XlsxStyle,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let range = CellRange::parse_a1(range_str)?;
        self.check_style_range_budget(range)?;
        for r in range.start.row..=range.end.row {
            for c in range.start.col..=range.end.col {
                let coord = CellCoord { row: r, col: c };
                let base_sid = self.effective_style_id(coord);
                let new_sid = styles.patch_xf(base_sid, patch)?;
                let entry = self.cells.entry(coord).or_insert(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id: None,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
                // Unrelated style edits retain shared_string_index!
                entry.style_id = Some(new_sid);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Applies a named style to every cell in `range` (`setStyleName`).
    pub fn set_style_name(
        &mut self,
        range_str: &str,
        name: &str,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let range = CellRange::parse_a1(range_str)?;
        let sid = styles.xf_for_named_style(name)?;
        self.check_style_range_budget(range)?;
        for r in range.start.row..=range.end.row {
            for c in range.start.col..=range.end.col {
                let coord = CellCoord { row: r, col: c };
                let entry = self.cells.entry(coord).or_insert(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id: None,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
                entry.style_id = Some(sid);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Merges `range` with covered-cell policy (`"reject"`, `"discard"`, or `"preserve"`).
    pub fn merge(&mut self, range_str: &str, covered: &str) -> XlsxResult<()> {
        let range = CellRange::parse_a1(range_str)?;
        if range.start == range.end {
            return Err(
                XlsxError::value("merge range must cover at least two cells")
                    .with_cell(&self.name, range_str),
            );
        }
        for existing in &self.merges {
            if existing.intersects(range) {
                return Err(XlsxError::value(format!(
                    "merge range {} overlaps existing merge {}",
                    range.to_a1(),
                    existing.to_a1()
                ))
                .with_cell(&self.name, range_str));
            }
        }

        // Visit only stored cells: a sparse sheet must not pay for the empty coordinates of a
        // range. `cells` is ordered by `(row, col)`, so the rows of the range form one key span.
        let key_span = CellCoord {
            row: range.start.row,
            col: 0,
        }..=CellCoord {
            row: range.end.row,
            col: u32::MAX,
        };
        let in_range = |coord: &CellCoord| {
            *coord != range.start && coord.col >= range.start.col && coord.col <= range.end.col
        };

        match covered {
            "reject" => {
                if let Some((coord, _)) = self
                    .cells
                    .range(key_span)
                    .find(|(coord, cell)| in_range(coord) && !cell.value.is_null())
                {
                    return Err(XlsxError::value(format!(
                        "merge {} would lose nonblank subordinate cell {}",
                        range.to_a1(),
                        coord.to_a1()
                    ))
                    .with_cell(&self.name, coord.to_a1()));
                }
            }
            "discard" => {
                // Collect the covered keys first: dissolving a group changes other cells.
                let covered_coords: Vec<CellCoord> = self
                    .cells
                    .range(key_span)
                    .map(|(coord, _)| *coord)
                    .filter(|coord| in_range(coord))
                    .collect();
                for coord in covered_coords {
                    // Surviving members of a shared formula group must not depend on a
                    // master that this merge discards.
                    self.dissolve_formula_group_at(coord);
                    if let Some(cell) = self.cells.get_mut(&coord) {
                        cell.value = XlsxValue::Scalar(XlsxScalar::Null);
                        cell.shared_string_index = None;
                        cell.raw_number_text = None;
                        cell.raw_iso_text = None;
                    }
                }
            }
            "preserve" => {}
            other => {
                return Err(XlsxError::value(format!(
                    "invalid merge covered policy {other:?}; expected 'reject', 'discard', or 'preserve'"
                )));
            }
        }

        self.merges.push(range);
        self.dirty = true;
        Ok(())
    }

    /// Removes a merged range (`unmerge`).
    pub fn unmerge(&mut self, range_str: &str) -> XlsxResult<()> {
        let range = CellRange::parse_a1(range_str)?;
        let before = self.merges.len();
        self.merges.retain(|m| *m != range);
        if self.merges.len() == before {
            return Err(XlsxError::lookup(
                RequestedKey::Name(range.to_a1()),
                self.merges.iter().map(CellRange::to_a1).collect(),
                format!("merge range {} not found", range.to_a1()),
            )
            .with_sheet(&self.name));
        }
        self.dirty = true;
        Ok(())
    }

    /// Reads row or column axis layout (`axis`).
    pub fn axis(
        &self,
        is_row: bool,
        index: u32,
        styles: &StyleSheet,
    ) -> XlsxResult<XlsxAxisLayout> {
        let max = if is_row { MAX_ROW } else { MAX_COL };
        if index == 0 || index > max {
            return Err(XlsxError::value(format!(
                "axis index {index} out of bounds"
            )));
        }
        if is_row {
            let eff_hidden = self.is_row_hidden(index);
            if let Some(r) = self.row_axes.get(&index) {
                Ok(XlsxAxisLayout {
                    size: r.height,
                    pixels: r.height.map(|pts| pts * 96.0 / 72.0),
                    hidden: Some(eff_hidden),
                    outline_level: r.outline_level,
                    collapsed: r.collapsed,
                    style: r.style_id.map(|sid| styles.resolve_xf(sid)),
                })
            } else {
                Ok(XlsxAxisLayout {
                    hidden: if eff_hidden { Some(true) } else { Some(false) },
                    ..XlsxAxisLayout::default()
                })
            }
        } else if let Some(c) = self.col_axes.get(&index) {
            Ok(XlsxAxisLayout {
                size: c.width,
                pixels: c.width.map(|w| (w * 7.0 + 5.0).round()),
                hidden: c.hidden,
                outline_level: c.outline_level,
                collapsed: c.collapsed,
                style: c.style_id.map(|sid| styles.resolve_xf(sid)),
            })
        } else {
            Ok(XlsxAxisLayout::default())
        }
    }

    /// Sets row axis properties across `first..=last`.
    pub fn set_axis_row(
        &mut self,
        first: u32,
        last: u32,
        patch: &XlsxAxisLayout,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        if first == 0 || last < first || last > MAX_ROW {
            return Err(XlsxError::value(format!(
                "invalid row span {first}..={last}"
            )));
        }
        let sid = match &patch.style {
            Some(st) => Some(styles.patch_xf(None, st)?),
            None => None,
        };
        let height_pts = patch
            .size
            .or_else(|| patch.pixels.map(|px| px * 72.0 / 96.0));
        for idx in first..=last {
            let entry = self.row_axes.entry(idx).or_default();
            if let Some(h) = height_pts {
                entry.height = Some(h);
            }
            if let Some(hid) = patch.hidden {
                entry.hidden = Some(hid);
            }
            if let Some(ol) = patch.outline_level {
                entry.outline_level = Some(ol);
            }
            if let Some(col) = patch.collapsed {
                entry.collapsed = Some(col);
            }
            if let Some(s) = sid {
                entry.style_id = Some(s);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Sets column axis properties across `first..=last`.
    pub fn set_axis_col(
        &mut self,
        first: u32,
        last: u32,
        patch: &XlsxAxisLayout,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        if first == 0 || last < first || last > MAX_COL {
            return Err(XlsxError::value(format!(
                "invalid column span {first}..={last}"
            )));
        }
        let sid = match &patch.style {
            Some(st) => Some(styles.patch_xf(None, st)?),
            None => None,
        };
        let width_chars = patch
            .size
            .or_else(|| patch.pixels.map(|px| ((px - 5.0) / 7.0).max(0.0)));
        for idx in first..=last {
            let entry = self.col_axes.entry(idx).or_default();
            if let Some(w) = width_chars {
                entry.width = Some(w);
            }
            if let Some(hid) = patch.hidden {
                entry.hidden = Some(hid);
            }
            if let Some(ol) = patch.outline_level {
                entry.outline_level = Some(ol);
            }
            if let Some(col) = patch.collapsed {
                entry.collapsed = Some(col);
            }
            if let Some(s) = sid {
                entry.style_id = Some(s);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Patches worksheet layout settings (`setLayout`), enforcing conflict and bounds validation.
    pub fn set_layout(&mut self, patch: &XlsxLayout) -> XlsxResult<()> {
        if patch.print_area.is_some() && patch.print_areas.is_some() {
            return Err(XlsxError::value(
                "cannot specify both printArea and printAreas in the same layout patch",
            )
            .with_sheet(&self.name));
        }
        if patch.scale.is_some() && (patch.fit_width.is_some() || patch.fit_height.is_some()) {
            return Err(
                XlsxError::value("scale and fitWidth/fitHeight are mutually exclusive")
                    .with_sheet(&self.name),
            );
        }
        if let Some(sc) = patch.scale
            && !(10..=400).contains(&sc)
        {
            return Err(XlsxError::value(format!(
                "print scale {sc} must be in 10..=400"
            )));
        }
        validate_freeze_panes(patch.freeze_rows, patch.freeze_columns)
            .map_err(|e| e.with_sheet(&self.name))?;
        if let Some(dpi) = patch.horizontal_dpi
            && dpi == 0
        {
            return Err(XlsxError::value("horizontalDpi must be a positive integer"));
        }
        if let Some(dpi) = patch.vertical_dpi
            && dpi == 0
        {
            return Err(XlsxError::value("verticalDpi must be a positive integer"));
        }
        if let Some(pe) = &patch.print_errors
            && !matches!(pe.as_str(), "displayed" | "blank" | "dash" | "NA")
        {
            return Err(XlsxError::value(format!("invalid printErrors {pe:?}")));
        }
        if let Some(Some(rr)) = &patch.repeat_rows {
            parse_repeat_rows(rr)?;
        }
        if let Some(Some(rc)) = &patch.repeat_columns {
            parse_repeat_columns(rc)?;
        }
        if let Some(Some(pa)) = &patch.print_area {
            CellRange::parse_a1(pa)?;
        }
        if let Some(pas) = &patch.print_areas {
            for a in pas {
                CellRange::parse_a1(a)?;
            }
        }
        if let Some(Some(af)) = &patch.auto_filter {
            CellRange::parse_a1(af)?;
        }
        if let Some(f) = &patch.filter {
            CellRange::parse_a1(&f.range)?;
        }
        if let Some(v) = &patch.view
            && let Some(z) = v.zoom
            && !(10.0..=400.0).contains(&z)
        {
            return Err(XlsxError::value(format!(
                "view zoom {z} must be in 10..=400"
            )));
        }

        // Apply patch fields selectively (unspecified fields retain current value).
        if let Some(v) = patch.freeze_rows {
            self.layout.freeze_rows = Some(v);
        }
        if let Some(v) = patch.freeze_columns {
            self.layout.freeze_columns = Some(v);
        }
        if let Some(v) = &patch.auto_filter {
            self.layout.auto_filter = Some(v.clone());
            if v.is_none() {
                self.layout.filter = None;
            } else if let Some(r) = v {
                self.layout.filter = Some(XlsxFilter {
                    range: r.clone(),
                    columns: None,
                    sort: None,
                });
            }
        }
        if let Some(v) = &patch.filter {
            self.layout.filter = Some(v.clone());
            self.layout.auto_filter = Some(Some(v.range.clone()));
        }
        if let Some(v) = &patch.orientation {
            self.layout.orientation = Some(v.clone());
        }
        if let Some(v) = patch.paper_size {
            self.layout.paper_size = Some(v);
        }
        if let Some(v) = &patch.print_area {
            self.layout.print_area = Some(v.clone());
            self.layout.print_areas = v.as_ref().map(|a| vec![a.clone()]);
        }
        if let Some(v) = &patch.print_areas {
            self.layout.print_areas = Some(v.clone());
            self.layout.print_area = if v.len() == 1 {
                Some(Some(v[0].clone()))
            } else if v.is_empty() {
                Some(None)
            } else {
                None
            };
        }
        if let Some(v) = &patch.print_area_encoding {
            self.layout.print_area_encoding = Some(v.clone());
        }
        if let Some(v) = &patch.repeat_rows {
            self.layout.repeat_rows = Some(v.clone());
        }
        if let Some(v) = &patch.repeat_columns {
            self.layout.repeat_columns = Some(v.clone());
        }
        if let Some(v) = patch.grid_lines {
            self.layout.grid_lines = Some(v);
        }
        if let Some(v) = patch.print_grid_lines {
            self.layout.print_grid_lines = Some(v);
        }
        if let Some(v) = patch.print_headings {
            self.layout.print_headings = Some(v);
        }
        if let Some(v) = patch.fit_width {
            self.layout.fit_width = Some(v);
            self.layout.scale = None;
        }
        if let Some(v) = patch.fit_height {
            self.layout.fit_height = Some(v);
            self.layout.scale = None;
        }
        if let Some(v) = patch.scale {
            self.layout.scale = Some(v);
            self.layout.fit_width = None;
            self.layout.fit_height = None;
        }
        if let Some(v) = &patch.page_order {
            self.layout.page_order = Some(v.clone());
        }
        if let Some(v) = patch.first_page_number {
            self.layout.first_page_number = Some(v);
        }
        if let Some(v) = patch.black_and_white {
            self.layout.black_and_white = Some(v);
        }
        if let Some(v) = patch.draft_quality {
            self.layout.draft_quality = Some(v);
        }
        if let Some(v) = patch.horizontal_dpi {
            self.layout.horizontal_dpi = Some(v);
        }
        if let Some(v) = patch.vertical_dpi {
            self.layout.vertical_dpi = Some(v);
        }
        if let Some(v) = &patch.print_errors {
            self.layout.print_errors = Some(v.clone());
        }
        if let Some(v) = &patch.cell_comments {
            self.layout.cell_comments = Some(v.clone());
        }
        if let Some(v) = &patch.protection {
            self.layout.protection = Some(v.clone());
        }
        if let Some(v) = &patch.view {
            self.layout.view = Some(v.clone());
        }
        if (patch.freeze_rows.is_some() || patch.freeze_columns.is_some())
            && patch.view.is_none()
            && let Some(v) = &mut self.layout.view
        {
            let fr = self.layout.freeze_rows.unwrap_or(0);
            let fc = self.layout.freeze_columns.unwrap_or(0);
            if fr == 0 && fc == 0 {
                v.split_x = None;
                v.split_y = None;
                v.pane_top_left = None;
                v.active_pane = None;
                v.state = None;
                if *v == XlsxView::default() {
                    self.layout.view = None;
                }
            } else {
                v.split_x = (fc > 0).then_some(f64::from(fc));
                v.split_y = (fr > 0).then_some(f64::from(fr));
                v.pane_top_left = Some(
                    CellCoord {
                        row: fr + 1,
                        col: fc + 1,
                    }
                    .to_a1(),
                );
                v.active_pane = Some(
                    if fr > 0 && fc > 0 {
                        "bottomRight"
                    } else if fr > 0 {
                        "bottomLeft"
                    } else {
                        "topRight"
                    }
                    .to_owned(),
                );
                v.state = Some("frozen".to_owned());
            }
        }
        if let Some(v) = &patch.tab_color {
            self.layout.tab_color = Some(v.clone());
        }
        if let Some(v) = patch.default_row_height {
            self.layout.default_row_height = Some(v);
        }
        if let Some(v) = patch.default_rows_hidden {
            self.layout.default_rows_hidden = Some(v);
        }
        if let Some(v) = patch.default_column_width {
            self.layout.default_column_width = Some(v);
        }
        if let Some(v) = patch.summary_below {
            self.layout.summary_below = Some(v);
        }
        if let Some(v) = patch.summary_right {
            self.layout.summary_right = Some(v);
        }
        if let Some(v) = &patch.margins {
            self.layout.margins = Some(v.clone());
        }
        if let Some(v) = &patch.headers {
            self.layout.headers = Some(v.clone());
        }
        if let Some(v) = &patch.headers_images {
            self.layout.headers_images = Some(v.clone());
        }
        if let Some(v) = patch.center_horizontal {
            self.layout.center_horizontal = Some(v);
        }
        if let Some(v) = patch.center_vertical {
            self.layout.center_vertical = Some(v);
        }
        if let Some(v) = &patch.row_breaks {
            self.layout.row_breaks = Some(v.clone());
        }
        if let Some(v) = &patch.column_breaks {
            self.layout.column_breaks = Some(v.clone());
        }
        if let Some(v) = &patch.row_break_spans {
            self.layout.row_break_spans = Some(v.clone());
        }
        if let Some(v) = &patch.column_break_spans {
            self.layout.column_break_spans = Some(v.clone());
        }
        if let Some(v) = &patch.default_date_format {
            self.layout.default_date_format = Some(v.clone());
        }
        if let Some(v) = &patch.ignored_errors {
            self.layout.ignored_errors = Some(v.clone());
        }
        self.dirty = true;
        Ok(())
    }

    /// Estimates formatted column widths across `first..=last` (`autofit`).
    pub fn autofit(
        &mut self,
        first: u32,
        last: u32,
        max_pixels: Option<f64>,
        date_system: DateSystem,
        styles: &StyleSheet,
    ) -> XlsxResult<()> {
        if first == 0 || last < first || last > MAX_COL {
            return Err(XlsxError::value(format!(
                "invalid autofit column range {first}..={last}"
            )));
        }
        let max_chars = max_pixels.map(|px| ((px - 5.0) / 7.0).max(1.0));
        let fmt_proj = XlsxProjection {
            display_format: Some(crate::xlsx::types::DisplayFormatMode::Excel),
            ..XlsxProjection::default()
        };

        let mut max_len: BTreeMap<u32, f64> = BTreeMap::new();
        for &coord in self.cells.keys() {
            if coord.col < first || coord.col > last {
                continue;
            }
            if let Ok(val) = self.get(coord, &fmt_proj, date_system, styles, true)
                && let Some(text) = val.as_plain_text()
            {
                let longest_line =
                    text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
                let est = longest_line + 2.0;
                let entry = max_len.entry(coord.col).or_insert(8.43);
                if est > *entry {
                    *entry = est;
                }
            }
        }

        for col in first..=last {
            let mut width = max_len.get(&col).copied().unwrap_or(8.43);
            if let Some(cap) = max_chars {
                width = width.min(cap);
            }
            self.col_axes.entry(col).or_default().width = Some(width);
        }
        self.dirty = true;
        Ok(())
    }
}

/// Checks that the cell after the frozen rows and columns, which is the top-left cell of the
/// pane, stays inside the worksheet grid.
pub(crate) fn validate_freeze_panes(
    freeze_rows: Option<u32>,
    freeze_columns: Option<u32>,
) -> XlsxResult<()> {
    if let Some(fr) = freeze_rows
        && fr >= MAX_ROW
    {
        return Err(XlsxError::value(format!(
            "freezeRows {fr} must be in 0..={}",
            MAX_ROW - 1
        )));
    }
    if let Some(fc) = freeze_columns
        && fc >= MAX_COL
    {
        return Err(XlsxError::value(format!(
            "freezeColumns {fc} must be in 0..={}",
            MAX_COL - 1
        )));
    }
    Ok(())
}
