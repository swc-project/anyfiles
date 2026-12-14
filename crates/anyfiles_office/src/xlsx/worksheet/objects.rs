use super::{StoredCellData, Worksheet};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxCoercion, XlsxFormula, XlsxFormulaKind, XlsxInputCell, XlsxLink, XlsxNote, XlsxObject,
    XlsxScalar, XlsxTableEdit, XlsxValue,
};

/// Hyperlinks and notes that a table edit takes out of a block of cells.
type CellMetadata = (Vec<(CellCoord, XlsxLink)>, Vec<(CellCoord, XlsxNote)>);

impl Worksheet {
    /// Upserts a report object by `(kind, name)` (`putObject`).
    pub fn put_object(&mut self, obj: XlsxObject, styles: &mut StyleSheet) -> XlsxResult<()> {
        let kind = obj.kind().to_owned();
        if self.opaque_kinds.contains(&kind) {
            return Err(XlsxError::unsupported(
                Some(XlsxErrorReason::UnsupportedEdit),
                format!("object kind {kind:?} was opened as opaque"),
            )
            .with_sheet(&self.name));
        }

        match &obj {
            XlsxObject::Chart(ch) => {
                crate::xlsx::charts::validate_chart(ch)?;
            }
            XlsxObject::Table(tbl) => {
                let parsed = CellRange::parse_a1(&tbl.range)?;
                if tbl.name.chars().any(char::is_whitespace) {
                    return Err(XlsxError::value(format!(
                        "table name {:?} must not contain spaces",
                        tbl.name
                    )));
                }
                if tbl.columns.len() != parsed.width() as usize {
                    return Err(XlsxError::value(format!(
                        "table {:?} column count ({}) does not match range width ({})",
                        tbl.name,
                        tbl.columns.len(),
                        parsed.width()
                    )));
                }
                // Check overlap with other tables on this sheet
                for other in &self.objects {
                    // Table names are unique case-insensitively, so only the exact name is an upsert.
                    if let XlsxObject::Table(ot) = other
                        && ot.name != tbl.name
                        && ot.name.eq_ignore_ascii_case(&tbl.name)
                    {
                        return Err(XlsxError::value(format!(
                            "table name {:?} conflicts with existing table {:?} on sheet {:?}",
                            tbl.name, ot.name, self.name
                        )));
                    }
                    if let XlsxObject::Table(ot) = other
                        && ot.name != tbl.name
                        && let Ok(or) = CellRange::parse_a1(&ot.range)
                        && or.intersects(parsed)
                    {
                        return Err(XlsxError::value(format!(
                            "table {:?} overlaps existing table {:?}",
                            tbl.name, ot.name
                        )));
                    }
                }
                // Collect the table header, body formulas, and totals row cells first, so that
                // a cell that cannot be written does not leave earlier cells overwritten.
                let mut writes: Vec<(CellCoord, XlsxValue)> = Vec::new();
                let has_header = tbl.header.unwrap_or(true);
                let has_totals = tbl.totals.unwrap_or(false);
                if has_header {
                    for (i, col) in tbl.columns.iter().enumerate() {
                        let coord = CellCoord {
                            row: parsed.start.row,
                            col: parsed.start.col + i as u32,
                        };
                        writes.push((
                            coord,
                            XlsxValue::Scalar(XlsxScalar::String(col.name.clone())),
                        ));
                    }
                }
                let body_start = parsed.start.row + u32::from(has_header);
                let body_end = parsed.end.row.saturating_sub(u32::from(has_totals));
                for (i, col) in tbl.columns.iter().enumerate() {
                    if let Some(f) = &col.formula {
                        let expr = f.strip_prefix('=').unwrap_or(f);
                        for r in body_start..=body_end {
                            let coord = CellCoord {
                                row: r,
                                col: parsed.start.col + i as u32,
                            };
                            let existing_cache =
                                self.cells.get(&coord).and_then(|c| match &c.value {
                                    XlsxValue::Scalar(s) if !matches!(s, XlsxScalar::Null) => {
                                        Some(Box::new(s.clone()))
                                    }
                                    XlsxValue::Formula(ef) => ef.cached.clone(),
                                    _ => None,
                                });
                            writes.push((
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr.to_owned(),
                                    cached: existing_cache,
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                            ));
                        }
                    }
                }
                if has_totals {
                    for (i, col) in tbl.columns.iter().enumerate() {
                        let coord = CellCoord {
                            row: parsed.end.row,
                            col: parsed.start.col + i as u32,
                        };
                        if let Some(tf) = &col.total_formula {
                            let expr = tf.strip_prefix('=').unwrap_or(tf);
                            writes.push((
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr.to_owned(),
                                    cached: col.total_cached.clone().map(Box::new),
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                            ));
                        } else if let Some(func) = &col.total_function
                            && func != "none"
                            && func != "custom"
                        {
                            let subtotal_code = match func.as_str() {
                                "average" => 101,
                                "count" => 103,
                                "countNums" => 102,
                                "max" => 104,
                                "min" => 105,
                                "stdDev" => 107,
                                "sum" => 109,
                                "var" => 110,
                                _ => 109,
                            };
                            let expr =
                                format!("SUBTOTAL({subtotal_code},{}[{}])", tbl.name, col.name);
                            writes.push((
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr,
                                    cached: col.total_cached.clone().map(Box::new),
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                            ));
                        } else if let Some(lbl) = &col.total_label {
                            writes
                                .push((coord, XlsxValue::Scalar(XlsxScalar::String(lbl.clone()))));
                        }
                    }
                }

                for (coord, value) in &writes {
                    if self.is_subordinate_merge_cell(*coord) {
                        return Err(XlsxError::value(format!(
                            "cannot write to subordinate merged cell {}",
                            coord.to_a1()
                        ))
                        .with_cell(&self.name, coord.to_a1()));
                    }
                    super::cells::validate_direct_value(value, &self.name, *coord)?;
                }
                for (coord, value) in writes {
                    self.set(coord, value, styles)?;
                }
            }
            XlsxObject::Rule(r) => {
                CellRange::parse_sqref(&r.range)?;
                // Priority ordering for conditional formatting rules
                if r.kind == "conditionalFormat"
                    && let Some(req_prio) = r.priority
                {
                    let is_update = self
                        .objects
                        .iter()
                        .any(|o| o.kind() == "conditionalFormat" && o.name() == r.name);
                    if !is_update {
                        // Every existing rule at or above req_prio shifts up; u32::MAX cannot.
                        let cannot_shift = self.objects.iter().any(|o| {
                            matches!(o, XlsxObject::Rule(er)
                                if er.kind == "conditionalFormat"
                                    && er.priority == Some(u32::MAX))
                        });
                        if cannot_shift {
                            return Err(XlsxError::value(format!(
                                "cannot insert conditional format {:?} at priority {req_prio}: \
                                 an existing rule already has the maximum priority",
                                r.name
                            )));
                        }
                        // Explicitly inserting at an existing priority shifts following rules.
                        for existing in &mut self.objects {
                            if let XlsxObject::Rule(er) = existing
                                && er.kind == "conditionalFormat"
                                && let Some(ep) = er.priority
                                && ep >= req_prio
                            {
                                er.priority = Some(ep + 1);
                            }
                        }
                    }
                }
            }
            XlsxObject::TextBox(tb) => {
                if let Some(tref) = &tb.text_ref {
                    crate::xlsx::address::parse_internal_single_cell_ref(tref)?;
                }
            }
            _ => {}
        }

        if let Some(pos) = self
            .objects
            .iter()
            .position(|o| o.kind() == obj.kind() && o.name() == obj.name())
        {
            self.objects[pos] = obj;
        } else {
            let mut obj = obj;
            // Assign next priority to new conditionalFormat rule without explicit priority.
            if let XlsxObject::Rule(ref mut r) = obj
                && r.kind == "conditionalFormat"
                && r.priority.is_none()
            {
                let max_p = self
                    .objects
                    .iter()
                    .filter_map(|o| match o {
                        XlsxObject::Rule(er) if er.kind == "conditionalFormat" => er.priority,
                        _ => None,
                    })
                    .max()
                    .unwrap_or(0);
                let Some(next_p) = max_p.checked_add(1) else {
                    return Err(XlsxError::value(format!(
                        "cannot add conditional format {:?}: an existing rule already has the \
                         maximum priority",
                        r.name
                    )));
                };
                r.priority = Some(next_p);
            }
            self.objects.push(obj);
        }
        self.dirty = true;
        Ok(())
    }

    /// Removes a report object by `(kind, name)` (`removeObject`).
    pub fn remove_object(&mut self, kind: &str, name: &str) -> XlsxResult<()> {
        if self.opaque_kinds.contains(kind) {
            return Err(XlsxError::unsupported(
                Some(XlsxErrorReason::UnsupportedEdit),
                format!("object kind {kind:?} was opened as opaque"),
            )
            .with_sheet(&self.name));
        }
        let Some(pos) = self
            .objects
            .iter()
            .position(|o| o.kind() == kind && o.name() == name)
        else {
            let avail: Vec<String> = self
                .objects
                .iter()
                .filter(|o| o.kind() == kind)
                .map(|o| o.name().to_owned())
                .collect();
            return Err(XlsxError::lookup(
                RequestedKey::Name(name.to_owned()),
                avail,
                format!("object {kind}:{name:?} not found"),
            )
            .with_sheet(&self.name));
        };
        self.objects.remove(pos);
        self.dirty = true;
        Ok(())
    }

    /// Removes the hyperlinks and notes of the cells in `range` and returns them.
    fn take_cell_metadata(&mut self, range: CellRange) -> CellMetadata {
        let inside = |c: &CellCoord| range.contains(*c);
        let link_keys: Vec<CellCoord> = self.links.keys().copied().filter(inside).collect();
        let note_keys: Vec<CellCoord> = self.notes.keys().copied().filter(inside).collect();
        let links = link_keys
            .into_iter()
            .filter_map(|c| self.links.remove(&c).map(|l| (c, l)))
            .collect();
        let notes = note_keys
            .into_iter()
            .filter_map(|c| self.notes.remove(&c).map(|n| (c, n)))
            .collect();
        (links, notes)
    }

    /// Stores hyperlinks and notes that `take_cell_metadata` returned, moved by `map`.
    fn restore_cell_metadata(
        &mut self,
        metadata: CellMetadata,
        map: impl Fn(CellCoord) -> CellCoord,
    ) {
        for (c, l) in metadata.0 {
            self.links.insert(map(c), l);
        }
        for (c, n) in metadata.1 {
            self.notes.insert(map(c), n);
        }
    }

    /// Splices body rows or columns of an Excel table (`editTable`).
    pub fn edit_table(
        &mut self,
        table_name: &str,
        is_row: bool,
        edit: &XlsxTableEdit,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let backup = self.clone();
        let styles_backup = styles.clone();
        let res = self.edit_table_inner(table_name, is_row, edit, styles);
        if res.is_err() {
            *self = backup;
            *styles = styles_backup;
        }
        res
    }

    fn edit_table_inner(
        &mut self,
        table_name: &str,
        is_row: bool,
        edit: &XlsxTableEdit,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let Some(pos) = self.objects.iter().position(
            |o| matches!(o, XlsxObject::Table(t) if t.name.eq_ignore_ascii_case(table_name)),
        ) else {
            let avail = self
                .objects
                .iter()
                .filter_map(|o| match o {
                    XlsxObject::Table(t) => Some(t.name.clone()),
                    _ => None,
                })
                .collect();
            return Err(XlsxError::lookup(
                RequestedKey::Name(table_name.to_owned()),
                avail,
                format!("table {table_name:?} not found"),
            )
            .with_sheet(&self.name));
        };

        let XlsxObject::Table(mut table) = self.objects[pos].clone() else {
            unreachable!();
        };
        let range = CellRange::parse_a1(&table.range)?;
        let has_header = table.header.unwrap_or(true);
        let has_totals = table.totals.unwrap_or(false);

        if is_row {
            let body_start = range.start.row + u32::from(has_header);
            let body_end = range.end.row.saturating_sub(u32::from(has_totals));
            let body_len = if body_end >= body_start {
                body_end - body_start + 1
            } else {
                0
            };
            let insert_idx = match edit.index {
                Some(idx) if edit.append != Some(true) => idx.min(body_len),
                _ => body_len,
            };
            let del_count = edit.delete_count.unwrap_or(0).min(body_len - insert_idx);
            let new_rows = edit.rows.as_deref().unwrap_or(&[]);
            let ins_count = new_rows.len() as u32;
            let net_delta = i64::from(ins_count) - i64::from(del_count);
            let new_end_row_i64 = i64::from(range.end.row) + net_delta;
            if new_end_row_i64 < i64::from(body_start) || new_end_row_i64 > i64::from(MAX_ROW) {
                return Err(XlsxError::value("table edit exceeds worksheet bounds"));
            }
            let new_end_row = new_end_row_i64 as u32;

            // Validate inserted rows fit within the table's column width and inserted row span
            // before mutating any worksheet cells.
            let table_width = (range.end.col - range.start.col + 1) as usize;
            let insert_start_row = body_start + insert_idx;
            for (row_offset, row_write) in new_rows.iter().enumerate() {
                let expected_row = insert_start_row + row_offset as u32;
                if let Some(explicit_idx) = row_write.index
                    && explicit_idx != expected_row
                {
                    return Err(XlsxError::value(format!(
                        "table row index {explicit_idx} falls outside inserted row {expected_row}"
                    ))
                    .with_sheet(&self.name));
                }
                if row_write.values.len() > table_width {
                    return Err(XlsxError::value(format!(
                        "table row has {} values, exceeding table width {table_width}",
                        row_write.values.len()
                    ))
                    .with_sheet(&self.name));
                }
                for (col_offset, input) in row_write.values.iter().enumerate() {
                    if let XlsxInputCell::Write(cw) = input {
                        let c_span = cw.column_span.unwrap_or(1).max(1) as usize;
                        let r_span = cw.row_span.unwrap_or(1).max(1) as usize;
                        if col_offset + c_span > table_width || row_offset + r_span > new_rows.len()
                        {
                            return Err(XlsxError::value(
                                "table row cell span exceeds inserted table bounds",
                            )
                            .with_sheet(&self.name));
                        }
                    }
                }
            }

            // Reject occupied target cells below table when growing
            if net_delta > 0 {
                for r in (range.end.row + 1)..=new_end_row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if self.cells.get(&coord).is_some_and(|x| !x.value.is_null()) {
                            return Err(XlsxError::value(format!(
                                "table expansion conflicts with occupied cell {}",
                                coord.to_a1()
                            ))
                            .with_cell(&self.name, coord.to_a1()));
                        }
                    }
                }
            }

            // Snapshot trailing body rows + totals row
            let tail_start_row = body_start + insert_idx + del_count;
            let tail_metadata = self.take_cell_metadata(CellRange {
                start: CellCoord {
                    row: tail_start_row,
                    col: range.start.col,
                },
                end: range.end,
            });
            let mut tail_cells: Vec<(u32, u32, StoredCellData)> = Vec::new();
            for r in tail_start_row..=range.end.row {
                for c in range.start.col..=range.end.col {
                    if let Some(cell) = self.cells.remove(&CellCoord { row: r, col: c }) {
                        tail_cells.push((r - tail_start_row, c, cell));
                    }
                }
            }
            // Clear deleted rows
            for r in (body_start + insert_idx)..tail_start_row {
                for c in range.start.col..=range.end.col {
                    self.cells.remove(&CellCoord { row: r, col: c });
                }
            }
            if tail_start_row > body_start + insert_idx {
                // Hyperlinks and notes of deleted cells go with the cells.
                self.take_cell_metadata(CellRange {
                    start: CellCoord {
                        row: body_start + insert_idx,
                        col: range.start.col,
                    },
                    end: CellCoord {
                        row: tail_start_row - 1,
                        col: range.end.col,
                    },
                });
            }
            // Write inserted rows
            if !new_rows.is_empty() {
                self.write_rows_inner(
                    CellCoord {
                        row: body_start + insert_idx,
                        col: range.start.col,
                    },
                    new_rows,
                    &XlsxCoercion::default(),
                    styles,
                )?;
            }
            // Restore shifted tail + totals row
            let new_tail_start = body_start + insert_idx + ins_count;
            for (dr, c, cell) in tail_cells {
                self.cells.insert(
                    CellCoord {
                        row: new_tail_start + dr,
                        col: c,
                    },
                    cell,
                );
            }
            self.restore_cell_metadata(tail_metadata, |c| CellCoord {
                row: new_tail_start + (c.row - tail_start_row),
                col: c.col,
            });

            let new_range = CellRange {
                start: range.start,
                end: CellCoord {
                    row: new_end_row,
                    col: range.end.col,
                },
            };
            table.range = new_range.to_a1();
            if let Some(fs) = &mut table.filter_settings {
                let af_end = if has_totals {
                    new_end_row.saturating_sub(1)
                } else {
                    new_end_row
                };
                fs.range = CellRange {
                    start: new_range.start,
                    end: CellCoord {
                        row: af_end,
                        col: new_range.end.col,
                    },
                }
                .to_a1();
            }
            self.objects[pos] = XlsxObject::Table(table.clone());
            // Re-apply calculated column formulas and totals
            self.put_object(XlsxObject::Table(table), styles)?;
        } else {
            // Column axis splice
            let col_len = table.columns.len() as u32;
            let insert_idx = match edit.index {
                Some(idx) if edit.append != Some(true) => idx.min(col_len),
                _ => col_len,
            };
            let del_count = edit.delete_count.unwrap_or(0).min(col_len - insert_idx);
            let new_cols = edit.columns.as_deref().unwrap_or(&[]);
            let ins_count = new_cols.len() as u32;
            let net_delta = i64::from(ins_count) - i64::from(del_count);
            let new_end_col_i64 = i64::from(range.end.col) + net_delta;
            if new_end_col_i64 < i64::from(range.start.col) || new_end_col_i64 > i64::from(MAX_COL)
            {
                return Err(XlsxError::value("table column edit exceeds bounds"));
            }
            let new_end_col = new_end_col_i64 as u32;

            if net_delta > 0 {
                for r in range.start.row..=range.end.row {
                    for c in (range.end.col + 1)..=new_end_col {
                        let coord = CellCoord { row: r, col: c };
                        if self.cells.get(&coord).is_some_and(|x| !x.value.is_null()) {
                            return Err(XlsxError::value(format!(
                                "table column expansion conflicts with occupied cell {}",
                                coord.to_a1()
                            ))
                            .with_cell(&self.name, coord.to_a1()));
                        }
                    }
                }
            }

            let tail_start_col = range.start.col + insert_idx + del_count;
            let tail_metadata = self.take_cell_metadata(CellRange {
                start: CellCoord {
                    row: range.start.row,
                    col: tail_start_col,
                },
                end: range.end,
            });
            let mut tail_cells: Vec<(u32, u32, StoredCellData)> = Vec::new();
            for r in range.start.row..=range.end.row {
                for c in tail_start_col..=range.end.col {
                    if let Some(cell) = self.cells.remove(&CellCoord { row: r, col: c }) {
                        tail_cells.push((r, c - tail_start_col, cell));
                    }
                }
            }
            for r in range.start.row..=range.end.row {
                for c in (range.start.col + insert_idx)..tail_start_col {
                    self.cells.remove(&CellCoord { row: r, col: c });
                }
            }
            if tail_start_col > range.start.col + insert_idx {
                // Hyperlinks and notes of deleted cells go with the cells.
                self.take_cell_metadata(CellRange {
                    start: CellCoord {
                        row: range.start.row,
                        col: range.start.col + insert_idx,
                    },
                    end: CellCoord {
                        row: range.end.row,
                        col: tail_start_col - 1,
                    },
                });
            }
            let new_tail_start = range.start.col + insert_idx + ins_count;
            for (r, dc, cell) in tail_cells {
                self.cells.insert(
                    CellCoord {
                        row: r,
                        col: new_tail_start + dc,
                    },
                    cell,
                );
            }
            self.restore_cell_metadata(tail_metadata, |c| CellCoord {
                row: c.row,
                col: new_tail_start + (c.col - tail_start_col),
            });

            table.columns.splice(
                (insert_idx as usize)..((insert_idx + del_count) as usize),
                new_cols.iter().cloned(),
            );
            table.range = CellRange {
                start: range.start,
                end: CellCoord {
                    row: range.end.row,
                    col: new_end_col,
                },
            }
            .to_a1();
            self.objects[pos] = XlsxObject::Table(table.clone());
            self.put_object(XlsxObject::Table(table), styles)?;
        }

        self.dirty = true;
        Ok(())
    }
}
