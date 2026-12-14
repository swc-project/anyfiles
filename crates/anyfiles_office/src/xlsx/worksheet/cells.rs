use super::{StoredCellData, Worksheet};
use crate::xlsx::address::{CellCoord, CellRange, apply_long_text_policy};
use crate::xlsx::dates::{DateSystem, TemporalKind};
use crate::xlsx::error::{XlsxError, XlsxLimits, XlsxResult};
use crate::xlsx::formula::{formula_references, translate_formula};
use crate::xlsx::numfmt::{classify_temporal_format, default_format_for_temporal};
use crate::xlsx::projection::{ProjectCellContext, project_cell_value};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxCellWrite, XlsxFormula, XlsxFormulaGroup, XlsxFormulaKind, XlsxProjection, XlsxScalar,
    XlsxStoredCell, XlsxStyle, XlsxTemporal, XlsxValue,
};

impl Worksheet {
    /// Reads and projects the cell at `coord`. Subordinate merged cells return blank (`Null`).
    pub fn get(
        &self,
        coord: CellCoord,
        proj: &XlsxProjection,
        date_system: DateSystem,
        styles: &StyleSheet,
        for_js: bool,
    ) -> XlsxResult<XlsxValue> {
        if self.is_subordinate_merge_cell(coord) {
            return project_cell_value(
                &XlsxValue::Scalar(XlsxScalar::Null),
                proj,
                &ProjectCellContext {
                    date_system,
                    style_id: None,
                    styles,
                    raw_number_text: None,
                    raw_iso_text: None,
                    for_js,
                    sheet: Some(&self.name),
                    address: Some(&coord.to_a1()),
                },
            );
        }
        let Some(cell) = self.cells.get(&coord) else {
            return project_cell_value(
                &XlsxValue::Scalar(XlsxScalar::Null),
                proj,
                &ProjectCellContext {
                    date_system,
                    style_id: None,
                    styles,
                    raw_number_text: None,
                    raw_iso_text: None,
                    for_js,
                    sheet: Some(&self.name),
                    address: Some(&coord.to_a1()),
                },
            );
        };
        let effective_sid = self.effective_style_id(coord);
        let addr = coord.to_a1();
        project_cell_value(
            &cell.value,
            proj,
            &ProjectCellContext {
                date_system,
                style_id: effective_sid,
                styles,
                raw_number_text: cell.raw_number_text.as_deref(),
                raw_iso_text: cell.raw_iso_text.as_deref(),
                for_js,
                sheet: Some(&self.name),
                address: Some(&addr),
            },
        )
    }

    /// Sets the value at `coord`. Rejects writes to subordinate merged cells and non-finite numbers.
    pub fn set(
        &mut self,
        coord: CellCoord,
        value: XlsxValue,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        if self.is_subordinate_merge_cell(coord) {
            return Err(XlsxError::value(format!(
                "cannot write to subordinate merged cell {}",
                coord.to_a1()
            ))
            .with_cell(&self.name, coord.to_a1()));
        }
        validate_direct_value(&value, &self.name, coord)?;

        // If setting a Null on a cell with no style/link/note, remove physical cell.
        if value.is_null() {
            self.dissolve_formula_group_at(coord);
            if let Some(existing) = self.cells.get_mut(&coord) {
                if existing.style_id.is_none()
                    && !self.links.contains_key(&coord)
                    && !self.notes.contains_key(&coord)
                {
                    self.cells.remove(&coord);
                } else {
                    existing.value = XlsxValue::Scalar(XlsxScalar::Null);
                    existing.shared_string_index = None;
                    existing.raw_number_text = None;
                    existing.raw_iso_text = None;
                    existing.formula_group_master = None;
                }
            }
            self.dirty = true;
            return Ok(());
        }

        // Handle raw number token preservation & native temporal auto-formatting.
        let mut raw_num = None;
        let mut auto_num_fmt: Option<String> = None;
        let stored_val = match value {
            XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
                let parsed = tok.number_text.parse::<f64>().unwrap_or(0.0);
                raw_num = Some(tok.number_text);
                XlsxValue::Scalar(XlsxScalar::Number(parsed))
            }
            XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
                let effective_sid = self.effective_style_id(coord);
                let has_date_fmt = effective_sid.is_some_and(|sid| {
                    let (id, custom) = styles.num_fmt_of_xf(sid);
                    classify_temporal_format(Some(id), custom, None).is_some()
                });
                if !has_date_fmt {
                    auto_num_fmt = Some(
                        self.layout
                            .default_date_format
                            .clone()
                            .unwrap_or_else(|| default_format_for_temporal(t.kind).to_owned()),
                    );
                }
                XlsxValue::Scalar(XlsxScalar::Temporal(t))
            }
            other => other,
        };

        let existing_sid = self.cells.get(&coord).and_then(|c| c.style_id);
        let final_sid = if let Some(mask) = auto_num_fmt {
            let base_sid = existing_sid.or_else(|| self.effective_style_id(coord));
            Some(styles.patch_xf(
                base_sid,
                &XlsxStyle {
                    number_format: Some(mask),
                    ..XlsxStyle::default()
                },
            )?)
        } else {
            existing_sid
        };

        // Dissolve only after every fallible step, so an error leaves the group intact.
        self.dissolve_formula_group_at(coord);
        self.shrink_array_group_around(coord);
        self.cells.insert(
            coord,
            StoredCellData {
                value: stored_val,
                style_id: final_sid,
                shared_string_index: None,
                raw_number_text: raw_num,
                raw_iso_text: None,
                formula_group_master: None,
            },
        );
        self.dirty = true;
        Ok(())
    }

    /// Returns the physical stored cell descriptor at `coord`, or `None` if absent.
    pub fn stored_cell(&self, coord: CellCoord, styles: &StyleSheet) -> Option<XlsxStoredCell> {
        let cell = self.cells.get(&coord)?;
        let formula_group = cell
            .formula_group_master
            .and_then(|m| self.formula_groups.get(&m).cloned());
        let style = cell.style_id.map(|sid| styles.resolve_xf(sid));
        let style_name = cell.style_id.and_then(|sid| styles.style_name_of_xf(sid));
        Some(XlsxStoredCell {
            address: coord.to_a1(),
            index: coord.row,
            column: coord.col,
            value: cell.value.clone(),
            shared_string_index: cell.shared_string_index,
            formula_group,
            style,
            style_name,
            link: self.links.get(&coord).cloned(),
            note: self.notes.get(&coord).cloned(),
        })
    }

    /// Iterates physical stored cells (optionally restricted to `range`).
    pub fn physical_cells(
        &self,
        range: Option<&str>,
        styles: &StyleSheet,
    ) -> XlsxResult<Vec<XlsxStoredCell>> {
        let bounds = range.map(CellRange::parse_a1).transpose()?;
        let mut out = Vec::new();
        for &coord in self.cells.keys() {
            if let Some(b) = bounds
                && !b.contains(coord)
            {
                continue;
            }
            if let Some(sc) = self.stored_cell(coord, styles) {
                out.push(sc);
            }
        }
        Ok(out)
    }

    /// Directly writes or deletes a physical stored cell (`setStoredCell`).
    pub fn set_stored_cell(
        &mut self,
        coord: CellCoord,
        write: Option<&XlsxCellWrite>,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let Some(w) = write else {
            self.dissolve_formula_group_at(coord);
            self.cells.remove(&coord);
            self.links.remove(&coord);
            self.notes.remove(&coord);
            self.dirty = true;
            return Ok(());
        };
        if w.skip {
            return Ok(());
        }
        let mut cell = self.cells.get(&coord).cloned().unwrap_or(StoredCellData {
            value: XlsxValue::Scalar(XlsxScalar::Null),
            style_id: None,
            shared_string_index: None,
            raw_number_text: None,
            raw_iso_text: None,
            formula_group_master: None,
        });

        if let Some(val) = &w.value {
            validate_direct_value(val, &self.name, coord)?;
            if let XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) = val {
                cell.value =
                    XlsxValue::Scalar(XlsxScalar::Number(tok.number_text.parse().unwrap_or(0.0)));
                cell.raw_number_text = Some(tok.number_text.clone());
            } else {
                cell.value = val.clone();
                cell.raw_number_text = None;
            }
            cell.shared_string_index = None;
            cell.raw_iso_text = None;
            cell.formula_group_master = None;
        }
        if let Some(sname) = &w.style_name {
            cell.style_id = Some(styles.xf_for_named_style(sname)?);
        }
        if let Some(st) = &w.style {
            let base_sid = cell.style_id.or_else(|| self.effective_style_id(coord));
            cell.style_id = Some(styles.patch_xf(base_sid, st)?);
        }
        // Dissolve only after every fallible step, so an error leaves the group intact.
        if let Some(value) = &w.value {
            self.dissolve_formula_group_at(coord);
            if !value.is_null() {
                self.shrink_array_group_around(coord);
            }
        }
        if let Some(link) = &w.link {
            self.links.insert(coord, link.clone());
        }
        if let Some(note) = &w.note {
            self.notes.insert(coord, note.clone());
        }
        self.cells.insert(coord, cell);
        self.dirty = true;
        Ok(())
    }

    /// Returns ordered lexical reference operands for the formula at `coord` (`formulaReferences`).
    pub fn formula_references_at(&self, coord: CellCoord) -> XlsxResult<Vec<String>> {
        if self.is_subordinate_merge_cell(coord) {
            return Ok(Vec::new());
        }
        let Some(cell) = self.cells.get(&coord) else {
            return Ok(Vec::new());
        };
        let XlsxValue::Formula(f) = &cell.value else {
            return Ok(Vec::new());
        };
        formula_references(&f.formula).map_err(|e| e.with_cell(&self.name, coord.to_a1()))
    }

    /// Dissolves a formula group when its master (or any member of a shared group)
    /// is overwritten or removed so surviving followers remain valid independent formulas.
    pub(super) fn dissolve_formula_group_at(&mut self, coord: CellCoord) {
        if self.formula_groups.is_empty() {
            return;
        }
        let target_master = if self.formula_groups.contains_key(&coord) {
            Some(coord)
        } else {
            self.cells
                .get(&coord)
                .and_then(|c| c.formula_group_master)
                .filter(|master| {
                    self.formula_groups
                        .get(master)
                        .is_some_and(|g| g.kind == "shared")
                })
        };
        let Some(master) = target_master else {
            return;
        };
        self.formula_groups.remove(&master);
        for cell in self.cells.values_mut() {
            if cell.formula_group_master == Some(master) {
                cell.formula_group_master = None;
            }
        }
    }

    /// Shrinks an `array` or `dynamic` group to its master cell when a non-blank value is
    /// written at another coordinate inside the group range.
    ///
    /// A blank coordinate of such a range has no follower tag, so the write would keep the
    /// declared range while the cell holds an independent value. The master keeps its formula
    /// and its group. Both then cover the master cell only, and the other cells of the old range
    /// become independent cells.
    pub(super) fn shrink_array_group_around(&mut self, coord: CellCoord) {
        let Some(master) = self
            .formula_groups
            .iter()
            .find(|(master, group)| {
                **master != coord
                    && matches!(group.kind.as_str(), "array" | "dynamic")
                    && CellRange::parse_a1(&group.range).is_ok_and(|r| r.contains(coord))
            })
            .map(|(master, _)| *master)
        else {
            return;
        };
        let single = master.to_a1();
        if let Some(group) = self.formula_groups.get_mut(&master) {
            group.range = single.clone();
        }
        for (&at, cell) in &mut self.cells {
            if at == master {
                if let XlsxValue::Formula(f) = &mut cell.value {
                    f.range = Some(single.clone());
                }
            } else if cell.formula_group_master == Some(master) {
                cell.formula_group_master = None;
            }
        }
    }

    /// Tags the stored cells of `range`, except the master, as members of the group.
    ///
    /// Walks only the stored cells in the row band of `range`, so the cost does not depend on
    /// the number of blank coordinates in a large sparse range.
    fn tag_group_followers(&mut self, master: CellCoord, range: CellRange) {
        for (&coord, cell) in self.cells.range_mut(range.start..=range.end) {
            if coord != master && range.contains(coord) {
                cell.formula_group_master = Some(master);
            }
        }
    }

    /// Sets a formula group (`shared`, `array`, `dynamic`, or `whatIf`) atomically.
    ///
    /// A `shared` group stores one formula cell for each coordinate of its range. The range may
    /// not exceed [`XlsxLimits::default`]`.max_cells` coordinates.
    pub fn set_formula_group(&mut self, group: XlsxFormulaGroup) -> XlsxResult<()> {
        self.set_formula_group_with_cell_budget(group, XlsxLimits::default().max_cells)
    }

    /// Like [`Worksheet::set_formula_group`], but a `shared` group may cover at most `max_cells`
    /// coordinates. A larger group returns a limit error and leaves the worksheet unchanged.
    pub fn set_formula_group_with_cell_budget(
        &mut self,
        group: XlsxFormulaGroup,
        max_cells: u64,
    ) -> XlsxResult<()> {
        let master = CellCoord::parse_a1(&group.master)?;
        let range = CellRange::parse_a1(&group.range)?;
        if !range.contains(master) {
            return Err(XlsxError::value(format!(
                "formulaGroup master {} is outside range {}",
                group.master, group.range
            ))
            .with_sheet(&self.name));
        }
        // Check overlap with existing groups
        for (existing_master, existing) in &self.formula_groups {
            if *existing_master == master {
                continue;
            }
            if let Ok(er) = CellRange::parse_a1(&existing.range)
                && er.intersects(range)
            {
                return Err(XlsxError::value(format!(
                    "formulaGroup range {} overlaps existing group {}",
                    group.range, existing.range
                ))
                .with_sheet(&self.name));
            }
        }

        let normalized = XlsxFormulaGroup {
            master: master.to_a1(),
            range: range.to_a1(),
            ..group
        };

        match normalized.kind.as_str() {
            "shared" => {
                let expr = normalized.formula.as_deref().ok_or_else(|| {
                    XlsxError::value("shared formulaGroup requires a formula expression")
                })?;
                let expr = expr.strip_prefix('=').unwrap_or(expr);
                let area = u64::from(range.height()) * u64::from(range.width());
                if area > max_cells {
                    return Err(XlsxError::limit(format!(
                        "shared formulaGroup range {} covers {area} cells, which exceeds the limit of {max_cells}",
                        normalized.range
                    ))
                    .with_sheet(&self.name));
                }
                self.dissolve_formula_group_at(master);
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        let translated = translate_formula(
                            expr,
                            i64::from(r) - i64::from(master.row),
                            i64::from(c) - i64::from(master.col),
                        );
                        // Reuse existing scalar value as per-cell cache where available.
                        let existing_cache =
                            self.cells.get(&coord).and_then(|cell| match &cell.value {
                                XlsxValue::Scalar(s) if !matches!(s, XlsxScalar::Null) => {
                                    Some(Box::new(s.clone()))
                                }
                                XlsxValue::Formula(f) => f.cached.clone(),
                                _ => None,
                            });
                        let style_id = self.cells.get(&coord).and_then(|x| x.style_id);
                        self.cells.insert(
                            coord,
                            StoredCellData {
                                value: XlsxValue::Formula(XlsxFormula {
                                    formula: translated,
                                    cached: existing_cache,
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                                style_id,
                                shared_string_index: None,
                                raw_number_text: None,
                                raw_iso_text: None,
                                formula_group_master: Some(master),
                            },
                        );
                    }
                }
            }
            "array" | "dynamic" => {
                let expr = normalized.formula.as_deref().ok_or_else(|| {
                    XlsxError::value("array/dynamic formulaGroup requires a formula expression")
                })?;
                let expr = expr.strip_prefix('=').unwrap_or(expr);
                self.dissolve_formula_group_at(master);
                let kind = if normalized.kind == "dynamic" {
                    XlsxFormulaKind::Dynamic
                } else {
                    XlsxFormulaKind::Array
                };
                let existing_cache = self.cells.get(&master).and_then(|cell| match &cell.value {
                    XlsxValue::Scalar(s) if !matches!(s, XlsxScalar::Null) => {
                        Some(Box::new(s.clone()))
                    }
                    XlsxValue::Formula(f) => f.cached.clone(),
                    _ => None,
                });
                let style_id = self.cells.get(&master).and_then(|x| x.style_id);
                self.cells.insert(
                    master,
                    StoredCellData {
                        value: XlsxValue::Formula(XlsxFormula {
                            formula: expr.to_owned(),
                            cached: existing_cache,
                            range: Some(range.to_a1()),
                            kind,
                        }),
                        style_id,
                        shared_string_index: None,
                        raw_number_text: None,
                        raw_iso_text: None,
                        formula_group_master: Some(master),
                    },
                );
                self.tag_group_followers(master, range);
            }
            "whatIf" => {
                self.dissolve_formula_group_at(master);
                let style_id = self.cells.get(&master).and_then(|x| x.style_id);
                let existing_cache = self.cells.get(&master).and_then(|cell| match &cell.value {
                    XlsxValue::Scalar(s) if !matches!(s, XlsxScalar::Null) => {
                        Some(Box::new(s.clone()))
                    }
                    XlsxValue::Formula(f) => f.cached.clone(),
                    _ => None,
                });
                self.cells.insert(
                    master,
                    StoredCellData {
                        value: XlsxValue::Formula(XlsxFormula {
                            formula: String::new(),
                            cached: existing_cache,
                            range: Some(range.to_a1()),
                            kind: XlsxFormulaKind::Normal,
                        }),
                        style_id,
                        shared_string_index: None,
                        raw_number_text: None,
                        raw_iso_text: None,
                        formula_group_master: Some(master),
                    },
                );
                self.tag_group_followers(master, range);
            }
            other => {
                return Err(XlsxError::value(format!(
                    "unsupported formulaGroup kind {other:?}"
                )));
            }
        }

        self.formula_groups.insert(master, normalized);
        self.dirty = true;
        Ok(())
    }
}

/// Converts native temporal scalar variants (`NativeDateMillis`, `NativeDateTime`,
/// `NativeDurationMicros`) into an [`XlsxTemporal`] serial in `date_system`.
pub(crate) fn native_temporal_to_xlsx_temporal(
    scalar: &XlsxScalar,
    date_system: DateSystem,
) -> XlsxResult<Option<XlsxTemporal>> {
    match scalar {
        XlsxScalar::NativeDateMillis(ms) => {
            let serial = crate::xlsx::dates::unix_millis_to_serial(*ms, date_system)?;
            let kind = if ms.rem_euclid(86_400_000) == 0 {
                TemporalKind::Date
            } else {
                TemporalKind::DateTime
            };
            Ok(Some(XlsxTemporal { serial, kind }))
        }
        XlsxScalar::NativeDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            microsecond,
            kind,
        } => {
            let time = chrono::NaiveTime::from_hms_micro_opt(*hour, *minute, *second, *microsecond)
                .ok_or_else(|| {
                    XlsxError::value(format!(
                        "invalid native time {hour:02}:{minute:02}:{second:02}.{microsecond:06}"
                    ))
                })?;
            let serial = if *kind == TemporalKind::Time {
                crate::xlsx::dates::naive_time_to_serial(time)
            } else {
                let date =
                    chrono::NaiveDate::from_ymd_opt(*year, *month, *day).ok_or_else(|| {
                        XlsxError::value(format!("invalid native date {year}-{month:02}-{day:02}"))
                    })?;
                crate::xlsx::dates::naive_datetime_to_serial(date.and_time(time), date_system)
            };
            Ok(Some(XlsxTemporal {
                serial,
                kind: *kind,
            }))
        }
        XlsxScalar::NativeDurationMicros(micros) => Ok(Some(XlsxTemporal {
            serial: (*micros as f64) / 86_400_000_000.0,
            kind: TemporalKind::Duration,
        })),
        _ => Ok(None),
    }
}

pub(super) fn validate_direct_value(
    val: &XlsxValue,
    sheet_name: &str,
    coord: CellCoord,
) -> XlsxResult<()> {
    crate::xlsx::projection::validate_formula_cache_finite(val)
        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
    match val {
        XlsxValue::Scalar(XlsxScalar::InvalidNativeDate) => {
            return Err(XlsxError::value("cannot write invalid native Date(NaN)")
                .with_cell(sheet_name, coord.to_a1()));
        }
        XlsxValue::Scalar(
            s @ (XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)),
        ) => {
            native_temporal_to_xlsx_temporal(s, DateSystem::Epoch1900)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) if !n.is_finite() => {
            return Err(XlsxError::value(format!("number {n} must be finite"))
                .with_cell(sheet_name, coord.to_a1()));
        }
        XlsxValue::Scalar(XlsxScalar::String(s)) => {
            apply_long_text_policy(s, crate::xlsx::address::LongTextPolicy::Reject)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
        }
        XlsxValue::RichText(runs) => {
            let total: usize = runs.iter().map(|r| r.text.chars().count()).sum();
            if total > crate::xlsx::address::MAX_CELL_TEXT {
                return Err(XlsxError::limit(format!(
                    "rich text length {total} exceeds Excel limit of {}",
                    crate::xlsx::address::MAX_CELL_TEXT
                ))
                .with_cell(sheet_name, coord.to_a1()));
            }
        }
        XlsxValue::Formula(f) if f.formula.starts_with('=') => {
            return Err(XlsxError::value(
                "formula expression must use Excel file syntax without a leading '='",
            )
            .with_cell(sheet_name, coord.to_a1()));
        }
        _ => {}
    }
    Ok(())
}
