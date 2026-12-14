use std::collections::BTreeMap;

use super::{StoredCellData, Worksheet};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::formula::{
    rewrite_formula_on_move_range, rewrite_formula_on_row_splice_cells, rewrite_formula_on_splice,
    translate_formula,
};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxCoercion, XlsxFormula, XlsxFormulaGroup, XlsxInputCell, XlsxObject, XlsxRowWrite,
    XlsxScalar, XlsxTable, XlsxValue,
};

impl Worksheet {
    /// Splices cells within one physical row (`spliceCells`).
    pub fn splice_cells(
        &mut self,
        start: CellCoord,
        delete_count: u32,
        values: &[XlsxInputCell],
        update_refs: bool,
        styles: &mut StyleSheet,
    ) -> XlsxResult<()> {
        let insert_count = values.len() as u32;
        let del_end = start.col.saturating_add(delete_count);
        let delta = i64::from(insert_count) - i64::from(delete_count);

        // Check bounds and merges
        for m in &self.merges {
            if m.start.row <= start.row && m.end.row >= start.row && m.end.col >= start.col {
                return Err(XlsxError::value(
                    "spliceCells conflicts with merged range on target row",
                )
                .with_cell(&self.name, start.to_a1()));
            }
        }

        // Collect all coords (cells, links, notes) on this row from start.col onward
        // and validate all destination bounds BEFORE mutating any storage.
        let mut row_coord_set = std::collections::BTreeSet::new();
        let row_range = CellCoord {
            row: start.row,
            col: start.col,
        }..=CellCoord {
            row: start.row,
            col: MAX_COL,
        };
        for (&k, _) in self.cells.range(row_range.clone()) {
            row_coord_set.insert(k);
        }
        for (&k, _) in self.links.range(row_range.clone()) {
            row_coord_set.insert(k);
        }
        for (&k, _) in self.notes.range(row_range) {
            row_coord_set.insert(k);
        }
        let row_coords: Vec<CellCoord> = row_coord_set.into_iter().collect();

        if insert_count > 0
            && i64::from(start.col) + i64::from(insert_count) - 1 > i64::from(MAX_COL)
        {
            return Err(XlsxError::value(
                "spliceCells inserts cells out of Excel bounds",
            ));
        }
        for &c in &row_coords {
            if c.col >= del_end {
                let nc = i64::from(c.col) + delta;
                if nc < 1 || nc > i64::from(MAX_COL) {
                    return Err(XlsxError::value(
                        "spliceCells shifts cell out of Excel bounds",
                    ));
                }
            }
        }

        // Snapshot before mutating so an error during write_rows cannot leave partial changes.
        let backup_cells = self.cells.clone();
        let backup_links = self.links.clone();
        let backup_notes = self.notes.clone();
        let backup_groups = self.formula_groups.clone();

        // Detach any formula groups touched by horizontal cell splicing so followers
        // never point at a moved or deleted master.
        let mut touched_masters = std::collections::BTreeSet::new();
        for &c in &row_coords {
            if let Some(m) = self.cells.get(&c).and_then(|d| d.formula_group_master) {
                touched_masters.insert(m);
            }
        }
        if !touched_masters.is_empty() {
            for m in &touched_masters {
                self.formula_groups.remove(m);
            }
            for cell in self.cells.values_mut() {
                if let Some(m) = cell.formula_group_master
                    && touched_masters.contains(&m)
                {
                    cell.formula_group_master = None;
                }
            }
        }

        // Collect all cells/links/notes on this row from start.col onward
        let mut moved_cells = Vec::new();
        let mut moved_links = Vec::new();
        let mut moved_notes = Vec::new();

        for c in row_coords {
            if let Some(data) = self.cells.remove(&c)
                && c.col >= del_end
            {
                let nc = (i64::from(c.col) + delta) as u32;
                moved_cells.push((
                    CellCoord {
                        row: start.row,
                        col: nc,
                    },
                    data,
                ));
            }
            if let Some(l) = self.links.remove(&c)
                && c.col >= del_end
            {
                moved_links.push((
                    CellCoord {
                        row: start.row,
                        col: (i64::from(c.col) + delta) as u32,
                    },
                    l,
                ));
            }
            if let Some(n) = self.notes.remove(&c)
                && c.col >= del_end
            {
                moved_notes.push((
                    CellCoord {
                        row: start.row,
                        col: (i64::from(c.col) + delta) as u32,
                    },
                    n,
                ));
            }
        }

        for (c, d) in moved_cells {
            self.cells.insert(c, d);
        }
        for (c, l) in moved_links {
            self.links.insert(c, l);
        }
        for (c, n) in moved_notes {
            self.notes.insert(c, n);
        }

        // Write inserted cells; restore on error so splice_cells is atomic.
        if !values.is_empty() {
            let row_write = XlsxRowWrite {
                index: Some(start.row),
                layout: None,
                values: values.to_vec(),
            };
            if let Err(err) = self.write_rows(start, &[row_write], &XlsxCoercion::default(), styles)
            {
                self.cells = backup_cells;
                self.links = backup_links;
                self.notes = backup_notes;
                self.formula_groups = backup_groups;
                return Err(err);
            }
        }

        // Update local formula references if requested
        if update_refs {
            let sheet_name = self.name.clone();
            for cell in self.cells.values_mut() {
                if let XlsxValue::Formula(f) = &mut cell.value {
                    f.formula = rewrite_formula_on_row_splice_cells(
                        &f.formula,
                        Some(&sheet_name),
                        &sheet_name,
                        start.row,
                        start.col,
                        delete_count,
                        insert_count,
                    );
                }
            }
        }

        self.dirty = true;
        Ok(())
    }

    /// Splices whole rows or columns (`splice`).
    pub fn splice_axis(
        &mut self,
        is_row: bool,
        first: u32,
        delete_count: u32,
        insert_count: u32,
        inherit: &str,
        update_refs: bool,
    ) -> XlsxResult<()> {
        let max = if is_row { MAX_ROW } else { MAX_COL };
        if first == 0 || first > max {
            return Err(XlsxError::value(format!(
                "splice start {first} out of bounds"
            )));
        }
        let del_end = first.saturating_add(delete_count);
        let delta = i64::from(insert_count) - i64::from(delete_count);

        let shift_coord = |c: CellCoord| -> XlsxResult<Option<CellCoord>> {
            let v = if is_row { c.row } else { c.col };
            if v < first {
                return Ok(Some(c));
            }
            if v < del_end {
                return Ok(None);
            }
            let nv = i64::from(v) + delta;
            if nv < 1 || nv > i64::from(max) {
                return Err(XlsxError::value("splice shifts cells out of Excel bounds"));
            }
            Ok(Some(if is_row {
                CellCoord {
                    row: nv as u32,
                    col: c.col,
                }
            } else {
                CellCoord {
                    row: c.row,
                    col: nv as u32,
                }
            }))
        };

        // Snapshot style/axis source for inherit: 'before' | 'after' BEFORE mutating
        let inherit_source_idx: Option<u32> = match inherit {
            "before" if first > 1 => Some(first - 1),
            // `del_end` saturates, so a source past the grid finds no axis or styled cell.
            "after" => Some(del_end),
            "none" | "before" => None,
            other => {
                return Err(XlsxError::value(format!(
                    "invalid splice inherit policy {other:?}"
                )));
            }
        };

        let inherited_row_axis = if is_row {
            inherit_source_idx.and_then(|i| self.row_axes.get(&i).cloned())
        } else {
            None
        };
        let inherited_col_axis = if !is_row {
            inherit_source_idx.and_then(|i| self.col_axes.get(&i).cloned())
        } else {
            None
        };
        let inherited_cell_styles: Vec<(u32, u32)> = if let Some(src_i) = inherit_source_idx {
            self.cells
                .iter()
                .filter_map(|(&coord, cell)| {
                    let sid = cell.style_id?;
                    if is_row && coord.row == src_i {
                        Some((coord.col, sid))
                    } else if !is_row && coord.col == src_i {
                        Some((coord.row, sid))
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        // Move cells, links, notes, and formula-group metadata
        let mut new_formula_groups: BTreeMap<CellCoord, XlsxFormulaGroup> = BTreeMap::new();
        let mut group_master_remap: BTreeMap<CellCoord, Option<CellCoord>> = BTreeMap::new();
        for (&old_master, grp) in &self.formula_groups {
            let parsed_range = CellRange::parse_a1(&grp.range).ok();
            let Some(rng) = parsed_range else {
                group_master_remap.insert(old_master, None);
                continue;
            };
            let (s, e) = if is_row {
                (rng.start.row, rng.end.row)
            } else {
                (rng.start.col, rng.end.col)
            };
            if e < first {
                // Entire group precedes the splice point: preserve unchanged.
                let mut kept = grp.clone();
                if update_refs && let Some(f) = &mut kept.formula {
                    *f = rewrite_formula_on_splice(
                        f,
                        Some(&self.name),
                        &self.name,
                        is_row,
                        first,
                        delete_count,
                        insert_count,
                    );
                }
                new_formula_groups.insert(old_master, kept);
                group_master_remap.insert(old_master, Some(old_master));
            } else if s >= del_end {
                // Entire group shifts intact past the splice point.
                let Some(new_master) = shift_coord(old_master)? else {
                    group_master_remap.insert(old_master, None);
                    continue;
                };
                let (Some(ns), Some(ne)) = (shift_coord(rng.start)?, shift_coord(rng.end)?) else {
                    group_master_remap.insert(old_master, None);
                    continue;
                };
                let mut shifted = grp.clone();
                shifted.master = new_master.to_a1();
                shifted.range = CellRange { start: ns, end: ne }.to_a1();
                if update_refs && let Some(f) = &mut shifted.formula {
                    *f = rewrite_formula_on_splice(
                        f,
                        Some(&self.name),
                        &self.name,
                        is_row,
                        first,
                        delete_count,
                        insert_count,
                    );
                }
                new_formula_groups.insert(new_master, shifted);
                group_master_remap.insert(old_master, Some(new_master));
            } else {
                // Splice intersects this group: materialize surviving cells as independent
                // formulas so followers never reference a moved or deleted master.
                group_master_remap.insert(old_master, None);
            }
        }

        let mut new_cells = BTreeMap::new();
        for (&coord, data) in &self.cells {
            if let Some(nc) = shift_coord(coord)? {
                let mut cloned = data.clone();
                if let Some(old_master) = cloned.formula_group_master {
                    cloned.formula_group_master =
                        group_master_remap.get(&old_master).copied().flatten();
                }
                if update_refs && let XlsxValue::Formula(f) = &mut cloned.value {
                    f.formula = rewrite_formula_on_splice(
                        &f.formula,
                        Some(&self.name),
                        &self.name,
                        is_row,
                        first,
                        delete_count,
                        insert_count,
                    );
                }
                if let XlsxValue::Formula(f) = &mut cloned.value
                    && let Some(range_str) = &f.range
                {
                    // A group that the splice intersects no longer owns its other cells, so
                    // its surviving master keeps only its own cell in the range. This also
                    // applies when an endpoint of the range does not survive the shift.
                    let intersected = group_master_remap
                        .get(&coord)
                        .is_some_and(|remapped| remapped.is_none());
                    let shifted = match CellRange::parse_a1(range_str) {
                        Ok(fr) if !intersected => {
                            match (shift_coord(fr.start), shift_coord(fr.end)) {
                                (Ok(Some(ns)), Ok(Some(ne))) => {
                                    Some(CellRange { start: ns, end: ne })
                                }
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    f.range = Some(shifted.unwrap_or(CellRange { start: nc, end: nc }).to_a1());
                }
                new_cells.insert(nc, cloned);
            }
        }

        let mut new_links = BTreeMap::new();
        for (&coord, l) in &self.links {
            if let Some(nc) = shift_coord(coord)? {
                new_links.insert(nc, l.clone());
            }
        }

        let mut new_notes = BTreeMap::new();
        for (&coord, n) in &self.notes {
            if let Some(nc) = shift_coord(coord)? {
                new_notes.insert(nc, n.clone());
            }
        }

        // Shift merges
        let mut new_merges = Vec::new();
        for m in &self.merges {
            let (s, e) = if is_row {
                (m.start.row, m.end.row)
            } else {
                (m.start.col, m.end.col)
            };
            if delete_count > 0 && s >= first && e < del_end {
                continue;
            }
            let ns = if s < first {
                s
            } else if s < del_end {
                first + insert_count
            } else {
                (i64::from(s) + delta) as u32
            };
            let ne = if e < first {
                e
            } else if e < del_end {
                first.saturating_sub(1)
            } else {
                (i64::from(e) + delta) as u32
            };
            if ns <= ne && ns >= 1 && ne <= max {
                let nm = if is_row {
                    CellRange {
                        start: CellCoord {
                            row: ns,
                            col: m.start.col,
                        },
                        end: CellCoord {
                            row: ne,
                            col: m.end.col,
                        },
                    }
                } else {
                    CellRange {
                        start: CellCoord {
                            row: m.start.row,
                            col: ns,
                        },
                        end: CellCoord {
                            row: m.end.row,
                            col: ne,
                        },
                    }
                };
                if nm.start != nm.end {
                    new_merges.push(nm);
                }
            }
        }

        // Keep table ranges on the cells that they covered before the splice. A table that the
        // splice cannot keep fails here, before any axis map changes.
        let new_objects = self.splice_table_objects(is_row, first, delete_count, insert_count)?;

        // Inserted axes past the last row or column are cut at the bound.
        let inserted_in_bounds = insert_count.min(max - first + 1);

        // Shift row/column axes
        if is_row {
            let mut next_axes = BTreeMap::new();
            for (&r, ax) in &self.row_axes {
                if r < first {
                    next_axes.insert(r, ax.clone());
                } else if r >= del_end {
                    // Metadata shifted past the last row falls off the grid.
                    let shifted = i64::from(r) + delta;
                    if shifted <= i64::from(max) {
                        next_axes.insert(shifted as u32, ax.clone());
                    }
                }
            }
            if let Some(inh) = inherited_row_axis {
                for offset in 0..inserted_in_bounds {
                    next_axes.insert(first + offset, inh.clone());
                }
            }
            self.row_axes = next_axes;
        } else {
            let mut next_axes = BTreeMap::new();
            for (&c, ax) in &self.col_axes {
                if c < first {
                    next_axes.insert(c, ax.clone());
                } else if c >= del_end {
                    // Metadata shifted past the last column falls off the grid.
                    let shifted = i64::from(c) + delta;
                    if shifted <= i64::from(max) {
                        next_axes.insert(shifted as u32, ax.clone());
                    }
                }
            }
            if let Some(inh) = inherited_col_axis {
                for offset in 0..inserted_in_bounds {
                    next_axes.insert(first + offset, inh.clone());
                }
            }
            self.col_axes = next_axes;
        }

        // Apply inherited styled blank cells onto inserted rows/columns
        if !inherited_cell_styles.is_empty() && insert_count > 0 {
            for offset in 0..inserted_in_bounds {
                let new_i = first + offset;
                for &(orth, sid) in &inherited_cell_styles {
                    let coord = if is_row {
                        CellCoord {
                            row: new_i,
                            col: orth,
                        }
                    } else {
                        CellCoord {
                            row: orth,
                            col: new_i,
                        }
                    };
                    new_cells.entry(coord).or_insert(StoredCellData {
                        value: XlsxValue::Scalar(XlsxScalar::Null),
                        style_id: Some(sid),
                        shared_string_index: None,
                        raw_number_text: None,
                        raw_iso_text: None,
                        formula_group_master: None,
                    });
                }
            }
        }

        self.cells = new_cells;
        self.formula_groups = new_formula_groups;
        self.links = new_links;
        self.notes = new_notes;
        self.merges = new_merges;
        self.objects = new_objects;
        self.dirty = true;
        Ok(())
    }

    /// Returns the stored cells of `range` in row-major order without visiting blank positions.
    fn cells_in_range(
        &self,
        range: CellRange,
    ) -> impl Iterator<Item = (CellCoord, &StoredCellData)> {
        self.cells
            .range(row_band(range))
            .filter(move |(c, _)| range.contains(**c))
            .map(|(&c, d)| (c, d))
    }

    /// Removes the stored cells, links, and notes of `range` and dissolves the formula groups
    /// that lose a member or master, visiting only stored positions.
    fn clear_stored_range(&mut self, range: CellRange) {
        let mut coords: Vec<CellCoord> = self
            .cells
            .range(row_band(range))
            .map(|(&c, _)| c)
            .chain(self.links.range(row_band(range)).map(|(&c, _)| c))
            .chain(self.notes.range(row_band(range)).map(|(&c, _)| c))
            .chain(self.formula_groups.range(row_band(range)).map(|(&c, _)| c))
            .filter(|c| range.contains(*c))
            .collect();
        coords.sort_unstable();
        coords.dedup();
        for coord in coords {
            self.dissolve_formula_group_at(coord);
            self.cells.remove(&coord);
            self.links.remove(&coord);
            self.notes.remove(&coord);
        }
    }

    /// Returns the objects of this worksheet with table ranges that follow a whole row or
    /// column splice.
    ///
    /// A splice before a table shifts the table. A row splice inside a table grows or shrinks
    /// it. A table that the splice removes completely is dropped. A column splice inside a table
    /// leaves the table unchanged, because the table columns are not part of the splice.
    fn splice_table_objects(
        &self,
        is_row: bool,
        first: u32,
        delete_count: u32,
        insert_count: u32,
    ) -> XlsxResult<Vec<XlsxObject>> {
        let max = if is_row { MAX_ROW } else { MAX_COL };
        let mut objects = Vec::with_capacity(self.objects.len());
        for obj in &self.objects {
            let XlsxObject::Table(table) = obj else {
                objects.push(obj.clone());
                continue;
            };
            let Ok(range) = CellRange::parse_a1(&table.range) else {
                objects.push(obj.clone());
                continue;
            };
            let (s, e) = if is_row {
                (range.start.row, range.end.row)
            } else {
                (range.start.col, range.end.col)
            };
            let del_end = first.saturating_add(delete_count);
            let remap = |s: u32, e: u32| -> XlsxResult<SpanRemap> {
                remap_span(s, e, first, del_end, insert_count, max)
            };
            let span = match remap(s, e)? {
                SpanRemap::Removed => continue,
                SpanRemap::Cut if !is_row => {
                    objects.push(obj.clone());
                    continue;
                }
                SpanRemap::Cut if table.header == Some(false) => {
                    // A table without a header row survives with the body rows that the
                    // splice does not delete.
                    let new_s = i64::from(first) + i64::from(insert_count);
                    let new_e = i64::from(e) - i64::from(del_end) + new_s;
                    if new_e > i64::from(max) {
                        return Err(XlsxError::value("splice shifts cells out of Excel bounds"));
                    }
                    (new_s as u32, new_e as u32)
                }
                SpanRemap::Cut => {
                    return Err(XlsxError::value(format!(
                        "splice would remove the header row of table {:?} without removing the table",
                        table.name
                    ))
                    .with_sheet(&self.name));
                }
                SpanRemap::Kept(span) => span,
            };
            if span == (s, e) {
                objects.push(obj.clone());
                continue;
            }
            if !is_row && (first <= e && del_end > s) {
                // The splice crosses the table columns; keep the table as it is.
                objects.push(obj.clone());
                continue;
            }
            let to_range = |(ns, ne): (u32, u32)| -> CellRange {
                if is_row {
                    CellRange {
                        start: CellCoord {
                            row: ns,
                            col: range.start.col,
                        },
                        end: CellCoord {
                            row: ne,
                            col: range.end.col,
                        },
                    }
                } else {
                    CellRange {
                        start: CellCoord {
                            row: range.start.row,
                            col: ns,
                        },
                        end: CellCoord {
                            row: range.end.row,
                            col: ne,
                        },
                    }
                }
            };
            let mut table: XlsxTable = table.clone();
            let has_header = table.header.unwrap_or(true);
            let mut has_totals = table.totals.unwrap_or(false);
            if is_row && has_totals && e >= first && e < del_end {
                // The splice deletes the totals row; the table keeps its body rows.
                has_totals = false;
                table.totals = Some(false);
                for col in &mut table.columns {
                    col.total_function = None;
                    col.total_label = None;
                    col.total_formula = None;
                    col.total_cached = None;
                }
            }
            let min_rows = u32::from(has_header) + u32::from(has_totals) + 1;
            if is_row && span.1 - span.0 + 1 < min_rows {
                return Err(XlsxError::value(format!(
                    "splice would remove every body row of table {:?} without removing the table",
                    table.name
                ))
                .with_sheet(&self.name));
            }
            table.range = to_range(span).to_a1();
            if let Some(fs) = &mut table.filter_settings {
                let filter_span = CellRange::parse_a1(&fs.range).ok().and_then(|fr| {
                    let (fs_s, fs_e) = if is_row {
                        (fr.start.row, fr.end.row)
                    } else {
                        (fr.start.col, fr.end.col)
                    };
                    match remap(fs_s, fs_e) {
                        Ok(SpanRemap::Kept((ns, mut ne))) => {
                            // Rows inserted right before the totals row join the body, so a
                            // filter that ended on the last body row grows with them.
                            if is_row
                                && has_totals
                                && insert_count > 0
                                && first == e
                                && fs_e + 1 == e
                            {
                                ne = span.1 - 1;
                            }
                            Some((fr, (ns, ne)))
                        }
                        _ => None,
                    }
                });
                fs.range = match filter_span {
                    Some((fr, (ns, ne))) => if is_row {
                        CellRange {
                            start: CellCoord {
                                row: ns,
                                col: fr.start.col,
                            },
                            end: CellCoord {
                                row: ne,
                                col: fr.end.col,
                            },
                        }
                    } else {
                        CellRange {
                            start: CellCoord {
                                row: fr.start.row,
                                col: ns,
                            },
                            end: CellCoord {
                                row: fr.end.row,
                                col: ne,
                            },
                        }
                    }
                    .to_a1(),
                    None => {
                        let (a_s, a_e) = (span.0, span.1 - u32::from(has_totals && is_row));
                        to_range((a_s, a_e.max(a_s))).to_a1()
                    }
                };
            }
            objects.push(XlsxObject::Table(table));
        }
        self.reject_new_table_overlaps(&objects)?;
        Ok(objects)
    }

    /// Rejects a splice that makes two tables overlap. A column splice that crosses one table
    /// keeps that table as it is while a later table shifts, so the two can meet.
    fn reject_new_table_overlaps(&self, objects: &[XlsxObject]) -> XlsxResult<()> {
        let tables_with_ranges = |objs: &[XlsxObject]| -> Vec<(String, CellRange)> {
            objs.iter()
                .filter_map(|o| match o {
                    XlsxObject::Table(t) => CellRange::parse_a1(&t.range)
                        .ok()
                        .map(|r| (t.name.clone(), r)),
                    _ => None,
                })
                .collect()
        };
        let before = tables_with_ranges(&self.objects);
        let after = tables_with_ranges(objects);
        for (i, (name_a, range_a)) in after.iter().enumerate() {
            for (name_b, range_b) in &after[i + 1..] {
                if !range_a.intersects(*range_b) {
                    continue;
                }
                // Tables that already overlapped before the splice are not this splice's doing.
                let overlapped_before = before
                    .iter()
                    .find(|(n, _)| n == name_a)
                    .zip(before.iter().find(|(n, _)| n == name_b))
                    .is_some_and(|((_, a), (_, b))| a.intersects(*b));
                if !overlapped_before {
                    return Err(XlsxError::value(format!(
                        "splice would make table {name_a:?} overlap table {name_b:?}"
                    ))
                    .with_sheet(&self.name));
                }
            }
        }
        Ok(())
    }

    /// Copies a rectangular block to `target` top-left (`copyRange`).
    pub fn copy_range(
        &mut self,
        source_str: &str,
        target: CellCoord,
        translate_formulas: bool,
    ) -> XlsxResult<()> {
        let src = CellRange::parse_a1(source_str)?;
        let drow = i64::from(target.row) - i64::from(src.start.row);
        let dcol = i64::from(target.col) - i64::from(src.start.col);
        let dest_end = CellCoord::new(
            (i64::from(src.end.row) + drow) as u32,
            (i64::from(src.end.col) + dcol) as u32,
        )?;
        let dest = CellRange {
            start: target,
            end: dest_end,
        };

        // Snapshot the stored source cells, links, and notes. Blank source positions have no
        // snapshot entry; clearing the destination range handles them.
        let mut snap_cells = Vec::new();
        for (sc, cell) in self.cells_in_range(src) {
            let mut cloned = cell.clone();
            cloned.shared_string_index = None;
            cloned.formula_group_master = None;
            if let XlsxValue::Formula(f) = &mut cloned.value {
                shift_array_range(f, src, drow, dcol);
                if translate_formulas {
                    f.formula = translate_formula(&f.formula, drow, dcol);
                }
            }
            snap_cells.push((shift_coord_by(sc, drow, dcol), cloned));
        }
        let snap_links: Vec<_> = self
            .links
            .range(row_band(src))
            .filter(|(c, _)| src.contains(**c))
            .map(|(&c, l)| (shift_coord_by(c, drow, dcol), l.clone()))
            .collect();
        let snap_notes: Vec<_> = self
            .notes
            .range(row_band(src))
            .filter(|(c, _)| src.contains(**c))
            .map(|(&c, n)| (shift_coord_by(c, drow, dcol), n.clone()))
            .collect();

        // Check merge intersections in destination
        let mut new_merges = Vec::new();
        for m in &self.merges {
            if src.contains_range(*m) {
                let nm = CellRange {
                    start: CellCoord {
                        row: (i64::from(m.start.row) + drow) as u32,
                        col: (i64::from(m.start.col) + dcol) as u32,
                    },
                    end: CellCoord {
                        row: (i64::from(m.end.row) + drow) as u32,
                        col: (i64::from(m.end.col) + dcol) as u32,
                    },
                };
                new_merges.push(nm);
            } else if m.intersects(dest) && !dest.contains_range(*m) {
                return Err(XlsxError::value(
                    "copyRange destination partially intersects an existing merge",
                )
                .with_sheet(&self.name));
            }
        }

        // Clear destination and apply snapshot
        self.merges.retain(|m| !dest.contains_range(*m));
        self.clear_stored_range(dest);
        for (dc, cell) in snap_cells {
            self.cells.insert(dc, cell);
        }
        for (dc, l) in snap_links {
            self.links.insert(dc, l);
        }
        for (dc, n) in snap_notes {
            self.notes.insert(dc, n);
        }
        for nm in new_merges {
            if !self.merges.contains(&nm) {
                self.merges.push(nm);
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Moves a rectangular block to `target` top-left (`moveRange`), supporting overlap in any direction.
    pub fn move_range(
        &mut self,
        source_str: &str,
        target: CellCoord,
        translate_moved: bool,
        update_external: bool,
    ) -> XlsxResult<(CellRange, CellCoord)> {
        let src = CellRange::parse_a1(source_str)?;
        let drow = i64::from(target.row) - i64::from(src.start.row);
        let dcol = i64::from(target.col) - i64::from(src.start.col);
        let dest_end = CellCoord::new(
            (i64::from(src.end.row) + drow) as u32,
            (i64::from(src.end.col) + dcol) as u32,
        )?;
        let dest = CellRange {
            start: target,
            end: dest_end,
        };

        // Check partial merge intersections
        for m in &self.merges {
            if (m.intersects(src) && !src.contains_range(*m))
                || (m.intersects(dest) && !dest.contains_range(*m) && !src.contains_range(*m))
            {
                return Err(
                    XlsxError::value("moveRange partially intersects an existing merge")
                        .with_sheet(&self.name),
                );
            }
        }

        // Snapshot the stored source cells, links, and notes.
        let mut snap_cells = Vec::new();
        for (sc, cell) in self.cells_in_range(src) {
            let mut cloned = cell.clone();
            cloned.formula_group_master = None;
            if let XlsxValue::Formula(f) = &mut cloned.value {
                shift_array_range(f, src, drow, dcol);
                if translate_moved {
                    f.formula = translate_formula(&f.formula, drow, dcol);
                }
            }
            snap_cells.push((shift_coord_by(sc, drow, dcol), cloned));
        }
        let snap_links: Vec<_> = self
            .links
            .range(row_band(src))
            .filter(|(c, _)| src.contains(**c))
            .map(|(&c, l)| (shift_coord_by(c, drow, dcol), l.clone()))
            .collect();
        let snap_notes: Vec<_> = self
            .notes
            .range(row_band(src))
            .filter(|(c, _)| src.contains(**c))
            .map(|(&c, n)| (shift_coord_by(c, drow, dcol), n.clone()))
            .collect();

        let moved_merges: Vec<CellRange> = self
            .merges
            .iter()
            .filter(|m| src.contains_range(**m))
            .map(|m| CellRange {
                start: CellCoord {
                    row: (i64::from(m.start.row) + drow) as u32,
                    col: (i64::from(m.start.col) + dcol) as u32,
                },
                end: CellCoord {
                    row: (i64::from(m.end.row) + drow) as u32,
                    col: (i64::from(m.end.col) + dcol) as u32,
                },
            })
            .collect();

        // Remove source and overwritten destination merges
        self.merges
            .retain(|m| !src.contains_range(*m) && !dest.contains_range(*m));

        // Clear vacated source cells & destination cells
        self.clear_stored_range(src);
        self.clear_stored_range(dest);
        for (dc, cell) in snap_cells {
            self.cells.insert(dc, cell);
        }
        for (dc, l) in snap_links {
            self.links.insert(dc, l);
        }
        for (dc, n) in snap_notes {
            self.notes.insert(dc, n);
        }
        self.merges.extend(moved_merges);

        if update_external {
            let sname = self.name.clone();
            for (&coord, cell) in &mut self.cells {
                if dest.contains(coord) {
                    continue;
                }
                if let XlsxValue::Formula(f) = &mut cell.value {
                    f.formula = rewrite_formula_on_move_range(
                        &f.formula,
                        Some(&sname),
                        &sname,
                        src,
                        target,
                    );
                }
            }
        }

        self.dirty = true;
        Ok((src, target))
    }
}

/// Key range that covers every cell of the rows of `range`.
fn row_band(range: CellRange) -> std::ops::RangeInclusive<CellCoord> {
    CellCoord {
        row: range.start.row,
        col: 1,
    }..=CellCoord {
        row: range.end.row,
        col: MAX_COL,
    }
}

/// Moves a coordinate by a row and column offset that the caller has checked.
fn shift_coord_by(c: CellCoord, drow: i64, dcol: i64) -> CellCoord {
    CellCoord {
        row: (i64::from(c.row) + drow) as u32,
        col: (i64::from(c.col) + dcol) as u32,
    }
}

/// Result of mapping the extent of a table on one axis through a whole row or column splice.
enum SpanRemap {
    /// The splice leaves the first line of the extent in place or moves it; the new extent.
    Kept((u32, u32)),
    /// The splice deletes the first line of the extent but not the whole extent.
    Cut,
    /// The splice deletes the whole extent.
    Removed,
}

/// Maps the 1-based extent `s..=e` through a splice that deletes `first..del_end` and then
/// inserts `insert_count` lines at `first`.
fn remap_span(
    s: u32,
    e: u32,
    first: u32,
    del_end: u32,
    insert_count: u32,
    max: u32,
) -> XlsxResult<SpanRemap> {
    let delta = i64::from(insert_count) - i64::from(del_end - first);
    let shift = |v: u32| -> XlsxResult<u32> {
        let nv = i64::from(v) + delta;
        if nv < 1 || nv > i64::from(max) {
            return Err(XlsxError::value("splice shifts cells out of Excel bounds"));
        }
        Ok(nv as u32)
    };
    if first > e {
        return Ok(SpanRemap::Kept((s, e)));
    }
    if del_end <= s {
        return Ok(SpanRemap::Kept((shift(s)?, shift(e)?)));
    }
    if first <= s {
        // The deleted lines include the first line of the extent.
        return Ok(if del_end > e {
            SpanRemap::Removed
        } else {
            SpanRemap::Cut
        });
    }
    // The splice starts inside the extent after its first line.
    let ne = if e < del_end { first - 1 } else { shift(e)? };
    Ok(SpanRemap::Kept((s, ne)))
}

/// Moves the array or dynamic-array range of a copied or moved formula with its cell.
///
/// Only the part of the range inside the source block travels, so the new range stays inside
/// the destination block.
fn shift_array_range(f: &mut XlsxFormula, src: CellRange, drow: i64, dcol: i64) {
    let Some(range) = f
        .range
        .as_deref()
        .and_then(|r| CellRange::parse_a1(r).ok())
        .and_then(|r| r.intersection(src))
    else {
        return;
    };
    f.range = Some(
        CellRange {
            start: shift_coord_by(range.start, drow, dcol),
            end: shift_coord_by(range.end, drow, dcol),
        }
        .to_a1(),
    );
}
