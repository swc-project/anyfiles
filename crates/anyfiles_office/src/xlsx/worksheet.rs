//! Editable worksheet model: cells, merges, axes, layout, hyperlinks, notes, objects,
//! formula groups, structural transforms (`splice`, `spliceCells`, `moveRange`, `copyRange`,
//! `editTable`), and lossless SpreadsheetML XML serialization.

use std::collections::{BTreeMap, BTreeSet};

use crate::ooxml::ns::{self, Dialect, OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::Relationships;
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{
    CellCoord, CellRange, MAX_COL, MAX_ROW, apply_long_text_policy, col_to_letters,
    quote_sheet_name,
};
use crate::xlsx::dates::{DateSystem, TemporalKind, format_serial_as_iso, rebase_calendar_serial};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::formula::{
    formula_references, parse_repeat_columns, parse_repeat_rows, rewrite_formula_on_move_range,
    rewrite_formula_on_row_splice_cells, rewrite_formula_on_splice, translate_formula,
};
use crate::xlsx::numfmt::{
    builtin_display_format, classify_temporal_format, default_format_for_temporal,
    format_excel_number,
};
use crate::xlsx::objects::{
    build_autofilter_element, build_conditional_formattings, build_data_validations,
    build_sheet_protection_element, build_sparklines_ext, parse_autofilter_element,
    parse_conditional_formatting, parse_data_validations, parse_sheet_protection_element,
    parse_sparklines_ext,
};
use crate::xlsx::projection::{
    ProjectCellContext, build_records_from_rows, coerce_input_value, format_shortest_f64,
    iso_string_to_temporal, project_cell_value,
};
use crate::xlsx::shared_strings::{SharedStringTable, build_inline_str_element};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    AppendAfterPolicy, DateStorage, SheetVisibility, StringStorage, WriteFormulasMode,
    XlsxAxisLayout, XlsxCellWrite, XlsxCoercion, XlsxErrorValue, XlsxFilter, XlsxFormula,
    XlsxFormulaGroup, XlsxFormulaKind, XlsxHeaders, XlsxIgnoredError, XlsxInputCell, XlsxLayout,
    XlsxLink, XlsxMargins, XlsxNote, XlsxObject, XlsxPageBreak, XlsxProjection, XlsxRecord,
    XlsxRecordOptions, XlsxRow, XlsxRowWrite, XlsxRule, XlsxRun, XlsxScalar, XlsxScannedRowLayout,
    XlsxSparseRow, XlsxStoredCell, XlsxStyle, XlsxTableEdit, XlsxTemporal, XlsxValue, XlsxView,
};

/// Internal storage for a single physical cell in an editable worksheet.
#[derive(Clone, Debug)]
pub struct StoredCellData {
    /// Logical cell value (`Scalar(Null)` for a physical blank).
    pub value: XlsxValue,
    /// Optional style XF index in the workbook's [`StyleSheet`].
    pub style_id: Option<u32>,
    /// Original zero-based shared-string index when loaded from `t="s"`.
    pub shared_string_index: Option<u32>,
    /// Original raw XML numeric spelling (`<v>`), preserved for `numbers: 'text' | 'token'`.
    pub raw_number_text: Option<String>,
    /// Original raw ISO date text (`t="d"`), preserved for `dates: 'native'` / `isoTimeAnchor`.
    pub raw_iso_text: Option<String>,
    /// Formula group key (master coordinate), if part of a shared/array/dynamic/whatIf group.
    pub formula_group_master: Option<CellCoord>,
}

/// Internal row axis settings.
#[derive(Clone, Debug, Default)]
pub struct RowAxisData {
    /// Explicit height in points.
    pub height: Option<f64>,
    /// Explicit hidden override (`None` = inherit sheet default).
    pub hidden: Option<bool>,
    /// Outline level (`0..=7`).
    pub outline_level: Option<u8>,
    /// Outline collapsed flag.
    pub collapsed: Option<bool>,
    /// Row default style XF index.
    pub style_id: Option<u32>,
}

/// Internal column axis settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColAxisData {
    /// Width in Excel character units.
    pub width: Option<f64>,
    /// Hidden flag.
    pub hidden: Option<bool>,
    /// Outline level (`0..=7`).
    pub outline_level: Option<u8>,
    /// Outline collapsed flag.
    pub collapsed: Option<bool>,
    /// Column default style XF index.
    pub style_id: Option<u32>,
}

/// Editable worksheet state owned by an [`XlsxWorkbook`](crate::xlsx::workbook::XlsxWorkbook).
#[derive(Clone, Debug)]
pub struct Worksheet {
    /// Persistent numeric `sheetId`.
    pub id: u32,
    /// Worksheet tab name.
    pub name: String,
    /// Tab visibility.
    pub visibility: SheetVisibility,
    /// OPC part name (e.g. `/xl/worksheets/sheet1.xml`).
    pub part_name: PartName,
    /// Physical cells keyed by `(row, col)` in row-major order.
    pub cells: BTreeMap<CellCoord, StoredCellData>,
    /// Formula groups keyed by master coordinate.
    pub formula_groups: BTreeMap<CellCoord, XlsxFormulaGroup>,
    /// Merged cell ranges in stored order.
    pub merges: Vec<CellRange>,
    /// Row axis metadata keyed by 1-based row index.
    pub row_axes: BTreeMap<u32, RowAxisData>,
    /// Column axis metadata keyed by 1-based column index.
    pub col_axes: BTreeMap<u32, ColAxisData>,
    /// Explicit declared `<dimension ref="..."/>` override.
    pub declared_range: Option<CellRange>,
    /// Hyperlinks keyed by cell coordinate.
    pub links: BTreeMap<CellCoord, XlsxLink>,
    /// Legacy notes/comments keyed by cell coordinate.
    pub notes: BTreeMap<CellCoord, XlsxNote>,
    /// Worksheet layout settings.
    pub layout: XlsxLayout,
    /// Report objects (tables, charts, images, rules, textBoxes, sparklines).
    pub objects: Vec<XlsxObject>,
    /// Whether this worksheet has been modified since opening.
    pub dirty: bool,
    /// Preserved unmodeled worksheet child elements (e.g. `phoneticPr`, `customProperties`).
    pub preserved_extra: Vec<XmlElement>,
    /// Preserved unmodeled `<ext>` entries from worksheet `<extLst>`.
    pub preserved_extensions: Vec<XmlElement>,
    /// Opaque subtree kinds skipped on load (e.g. `"validation"`).
    pub opaque_kinds: BTreeSet<String>,
    /// Preserved raw XML for opaque subtrees keyed by local element name.
    pub opaque_xml: Vec<XmlElement>,
    /// Preserved drawing anchor elements skipped on load (e.g. opaque charts/images/textBoxes).
    pub(crate) preserved_drawing_anchors: Vec<XmlElement>,
    /// Original drawing part path for `preserved_drawing_anchors`, if any.
    pub(crate) preserved_drawing_part: Option<PartName>,
    /// Original drawing relationships for `preserved_drawing_anchors`.
    pub(crate) preserved_drawing_rels: Relationships,
}

impl Worksheet {
    /// Creates a new empty worksheet.
    pub fn new(id: u32, name: String, part_name: PartName) -> Self {
        Self {
            id,
            name,
            visibility: SheetVisibility::Visible,
            part_name,
            cells: BTreeMap::new(),
            formula_groups: BTreeMap::new(),
            merges: Vec::new(),
            row_axes: BTreeMap::new(),
            col_axes: BTreeMap::new(),
            declared_range: None,
            links: BTreeMap::new(),
            notes: BTreeMap::new(),
            layout: XlsxLayout::default(),
            objects: Vec::new(),
            dirty: true,
            preserved_extra: Vec::new(),
            preserved_extensions: Vec::new(),
            opaque_kinds: BTreeSet::new(),
            opaque_xml: Vec::new(),
            preserved_drawing_anchors: Vec::new(),
            preserved_drawing_part: None,
            preserved_drawing_rels: Relationships::new(),
        }
    }

    /// Computes the bounding rectangle of actual stored physical cells, or `None` if empty.
    pub fn used_range(&self) -> Option<CellRange> {
        let mut iter = self.cells.keys();
        let first = *iter.next()?;
        let mut range = CellRange::single(first);
        for &coord in iter {
            range.include(coord);
        }
        Some(range)
    }

    /// Sets the explicit `<dimension ref="..."/>` override, rejecting ranges that exclude physical cells.
    pub fn set_declared_range(&mut self, range: Option<&str>) -> XlsxResult<()> {
        match range {
            None => {
                self.declared_range = None;
                self.dirty = true;
                Ok(())
            }
            Some(r_str) => {
                let parsed = CellRange::parse_a1(r_str)?;
                if let Some(used) = self.used_range()
                    && !parsed.contains_range(used)
                {
                    return Err(XlsxError::value(format!(
                        "declaredRange {r_str:?} excludes stored cells in {}",
                        used.to_a1()
                    ))
                    .with_sheet(&self.name));
                }
                self.declared_range = Some(parsed);
                self.dirty = true;
                Ok(())
            }
        }
    }

    /// Returns the merge anchor coordinate if `coord` lies inside a merged range, else `coord`.
    pub fn master(&self, coord: CellCoord) -> CellCoord {
        for m in &self.merges {
            if m.contains(coord) {
                return m.start;
            }
        }
        coord
    }

    /// Returns `true` if `coord` is a non-anchor subordinate cell of any merge.
    pub fn is_subordinate_merge_cell(&self, coord: CellCoord) -> bool {
        self.merges
            .iter()
            .any(|m| m.contains(coord) && m.start != coord)
    }

    /// Returns the effective hidden state of 1-based row `row`, applying `defaultRowsHidden`.
    pub fn is_row_hidden(&self, row: u32) -> bool {
        if let Some(ax) = self.row_axes.get(&row)
            && let Some(h) = ax.hidden
        {
            return h;
        }
        self.layout.default_rows_hidden.unwrap_or(false)
    }

    /// Returns the effective hidden state of 1-based column `col`.
    pub fn is_col_hidden(&self, col: u32) -> bool {
        self.col_axes
            .get(&col)
            .and_then(|ax| ax.hidden)
            .unwrap_or(false)
    }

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

    /// Resolves the effective XF index at `coord` using cell > row > column precedence.
    pub(crate) fn effective_style_id(&self, coord: CellCoord) -> Option<u32> {
        self.cells
            .get(&coord)
            .and_then(|c| c.style_id)
            .or_else(|| self.row_axes.get(&coord.row).and_then(|r| r.style_id))
            .or_else(|| self.col_axes.get(&coord.col).and_then(|c| c.style_id))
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
        self.dissolve_formula_group_at(coord);

        // If setting a Null on a cell with no style/link/note, remove physical cell.
        if value.is_null() {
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
            self.dissolve_formula_group_at(coord);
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
    fn dissolve_formula_group_at(&mut self, coord: CellCoord) {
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

    /// Sets a formula group (`shared`, `array`, `dynamic`, or `whatIf`) atomically.
    pub fn set_formula_group(&mut self, group: XlsxFormulaGroup) -> XlsxResult<()> {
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
                // Tag follower cells in group
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if coord == master {
                            continue;
                        }
                        if let Some(cell) = self.cells.get_mut(&coord) {
                            cell.formula_group_master = Some(master);
                        }
                    }
                }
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
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if coord == master {
                            continue;
                        }
                        if let Some(cell) = self.cells.get_mut(&coord) {
                            cell.formula_group_master = Some(master);
                        }
                    }
                }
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

        build_records_from_rows(rows_with_fmt, col_start, opts)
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

    fn write_rows_inner(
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

        match covered {
            "reject" => {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if coord == range.start {
                            continue;
                        }
                        if self.cells.get(&coord).is_some_and(|x| !x.value.is_null()) {
                            return Err(XlsxError::value(format!(
                                "merge {} would lose nonblank subordinate cell {}",
                                range.to_a1(),
                                coord.to_a1()
                            ))
                            .with_cell(&self.name, coord.to_a1()));
                        }
                    }
                }
            }
            "discard" => {
                for r in range.start.row..=range.end.row {
                    for c in range.start.col..=range.end.col {
                        let coord = CellCoord { row: r, col: c };
                        if coord == range.start {
                            continue;
                        }
                        if let Some(cell) = self.cells.get_mut(&coord) {
                            cell.value = XlsxValue::Scalar(XlsxScalar::Null);
                            cell.shared_string_index = None;
                            cell.raw_number_text = None;
                            cell.raw_iso_text = None;
                        }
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
                // Write table header, body formulas, and totals row into corresponding cells.
                let has_header = tbl.header.unwrap_or(true);
                let has_totals = tbl.totals.unwrap_or(false);
                if has_header {
                    for (i, col) in tbl.columns.iter().enumerate() {
                        let coord = CellCoord {
                            row: parsed.start.row,
                            col: parsed.start.col + i as u32,
                        };
                        self.set(
                            coord,
                            XlsxValue::Scalar(XlsxScalar::String(col.name.clone())),
                            styles,
                        )?;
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
                            self.set(
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr.to_owned(),
                                    cached: existing_cache,
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                                styles,
                            )?;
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
                            self.set(
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr.to_owned(),
                                    cached: col.total_cached.clone().map(Box::new),
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                                styles,
                            )?;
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
                            self.set(
                                coord,
                                XlsxValue::Formula(XlsxFormula {
                                    formula: expr,
                                    cached: col.total_cached.clone().map(Box::new),
                                    range: None,
                                    kind: XlsxFormulaKind::Normal,
                                }),
                                styles,
                            )?;
                        } else if let Some(lbl) = &col.total_label {
                            self.set(
                                coord,
                                XlsxValue::Scalar(XlsxScalar::String(lbl.clone())),
                                styles,
                            )?;
                        }
                    }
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
                r.priority = Some(max_p + 1);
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
            "after" => Some(first + delete_count),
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
                    && let Some(ref range_str) = f.range
                    && let Ok(fr) = CellRange::parse_a1(range_str)
                    && let (Ok(Some(ns)), Ok(Some(ne))) =
                        (shift_coord(fr.start), shift_coord(fr.end))
                {
                    f.range = Some(CellRange { start: ns, end: ne }.to_a1());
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

        // Shift row/column axes
        if is_row {
            let mut next_axes = BTreeMap::new();
            for (&r, ax) in &self.row_axes {
                if r < first {
                    next_axes.insert(r, ax.clone());
                } else if r >= del_end {
                    next_axes.insert((i64::from(r) + delta) as u32, ax.clone());
                }
            }
            if let Some(inh) = inherited_row_axis {
                for offset in 0..insert_count {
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
                    next_axes.insert((i64::from(c) + delta) as u32, ax.clone());
                }
            }
            if let Some(inh) = inherited_col_axis {
                for offset in 0..insert_count {
                    next_axes.insert(first + offset, inh.clone());
                }
            }
            self.col_axes = next_axes;
        }

        // Apply inherited styled blank cells onto inserted rows/columns
        if !inherited_cell_styles.is_empty() && insert_count > 0 {
            for offset in 0..insert_count {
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
        self.dirty = true;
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

        // Snapshot source cells, links, notes, merges
        let mut snap_cells = Vec::new();
        let mut snap_links = Vec::new();
        let mut snap_notes = Vec::new();
        for r in src.start.row..=src.end.row {
            for c in src.start.col..=src.end.col {
                let sc = CellCoord { row: r, col: c };
                let dc = CellCoord {
                    row: (i64::from(r) + drow) as u32,
                    col: (i64::from(c) + dcol) as u32,
                };
                if let Some(cell) = self.cells.get(&sc) {
                    let mut cloned = cell.clone();
                    cloned.shared_string_index = None;
                    cloned.formula_group_master = None;
                    if translate_formulas && let XlsxValue::Formula(f) = &mut cloned.value {
                        f.formula = translate_formula(&f.formula, drow, dcol);
                    }
                    snap_cells.push((dc, Some(cloned)));
                } else {
                    snap_cells.push((dc, None));
                }
                if let Some(l) = self.links.get(&sc) {
                    snap_links.push((dc, l.clone()));
                }
                if let Some(n) = self.notes.get(&sc) {
                    snap_notes.push((dc, n.clone()));
                }
            }
        }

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
        for (dc, opt) in snap_cells {
            self.dissolve_formula_group_at(dc);
            match opt {
                Some(cell) => {
                    self.cells.insert(dc, cell);
                }
                None => {
                    self.cells.remove(&dc);
                }
            }
            self.links.remove(&dc);
            self.notes.remove(&dc);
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

        // Snapshot source block
        let mut snap_cells = Vec::new();
        let mut snap_links = Vec::new();
        let mut snap_notes = Vec::new();
        for r in src.start.row..=src.end.row {
            for c in src.start.col..=src.end.col {
                let sc = CellCoord { row: r, col: c };
                let dc = CellCoord {
                    row: (i64::from(r) + drow) as u32,
                    col: (i64::from(c) + dcol) as u32,
                };
                if let Some(cell) = self.cells.get(&sc) {
                    let mut cloned = cell.clone();
                    cloned.formula_group_master = None;
                    if translate_moved && let XlsxValue::Formula(f) = &mut cloned.value {
                        f.formula = translate_formula(&f.formula, drow, dcol);
                    }
                    snap_cells.push((dc, Some(cloned)));
                } else {
                    snap_cells.push((dc, None));
                }
                if let Some(l) = self.links.get(&sc) {
                    snap_links.push((dc, l.clone()));
                }
                if let Some(n) = self.notes.get(&sc) {
                    snap_notes.push((dc, n.clone()));
                }
            }
        }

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
        for r in src.start.row..=src.end.row {
            for c in src.start.col..=src.end.col {
                let sc = CellCoord { row: r, col: c };
                self.dissolve_formula_group_at(sc);
                self.cells.remove(&sc);
                self.links.remove(&sc);
                self.notes.remove(&sc);
            }
        }
        for (dc, opt) in snap_cells {
            self.dissolve_formula_group_at(dc);
            match opt {
                Some(cell) => {
                    self.cells.insert(dc, cell);
                }
                None => {
                    self.cells.remove(&dc);
                }
            }
            self.links.remove(&dc);
            self.notes.remove(&dc);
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

    /// Parses a worksheet XML document (`xl/worksheets/sheetN.xml`) into a [`Worksheet`].
    #[allow(clippy::too_many_arguments)]
    pub fn parse_xml(
        id: u32,
        name: String,
        visibility: SheetVisibility,
        part_name: PartName,
        doc: &XmlDocument,
        rels: &Relationships,
        sst: &SharedStringTable,
        styles: &StyleSheet,
        date_system: DateSystem,
        max_cells: u64,
        opaque_kinds: &BTreeSet<String>,
    ) -> XlsxResult<Self> {
        let root = &doc.root;
        if !root.name.matches(Some(SPREADSHEETML), "worksheet") {
            return Err(XlsxError::invalid(
                Some(XlsxErrorReason::InvalidXml),
                format!(
                    "unexpected worksheet root element <{}>",
                    root.name.lexical_name()
                ),
            )
            .with_sheet(&name));
        }

        let mut ws = Self::new(id, name.clone(), part_name);
        ws.visibility = visibility;
        ws.dirty = false;
        ws.opaque_kinds = opaque_kinds.clone();

        // Shared formula templates indexed by `si`
        let mut shared_templates: BTreeMap<u32, (CellCoord, CellRange, String)> = BTreeMap::new();
        let mut visited_cells = 0u64;
        let mut hyperlink_cells = 0u64;

        for child in root.child_elements() {
            if !ns::ns_eq(child.name.namespace.as_deref(), Some(SPREADSHEETML)) {
                ws.preserved_extra.push(child.clone());
                continue;
            }
            match child.name.local.as_str() {
                "sheetPr" => {
                    if let Some(tc) = child.child(Some(SPREADSHEETML), "tabColor") {
                        ws.layout.tab_color = crate::xlsx::styles::parse_color_element(tc);
                    }
                    if let Some(op) = child.child(Some(SPREADSHEETML), "outlinePr") {
                        ws.layout.summary_below = parse_bool_attr(op.attr("summaryBelow"));
                        ws.layout.summary_right = parse_bool_attr(op.attr("summaryRight"));
                    }
                }
                "dimension" => {
                    if let Some(r) = child.attr("ref")
                        && let Ok(parsed) = CellRange::parse_a1(r)
                    {
                        ws.declared_range = Some(parsed);
                    }
                }
                "sheetViews" => {
                    if let Some(sv) = child.child(Some(SPREADSHEETML), "sheetView") {
                        ws.layout.grid_lines = parse_bool_attr(sv.attr("showGridLines"));
                        let mut view = XlsxView {
                            mode: sv.attr("view").map(str::to_owned),
                            show_headings: parse_bool_attr(sv.attr("showRowColHeaders")),
                            show_ruler: parse_bool_attr(sv.attr("showRuler")),
                            show_zeros: parse_bool_attr(sv.attr("showZeros")),
                            top_left: sv.attr("topLeftCell").map(str::to_owned),
                            zoom: sv.attr("zoomScale").and_then(|s| s.parse::<f64>().ok()),
                            normal_zoom: sv
                                .attr("zoomScaleNormal")
                                .and_then(|s| s.parse::<f64>().ok()),
                            right_to_left: parse_bool_attr(sv.attr("rightToLeft")),
                            ..XlsxView::default()
                        };
                        if let Some(pane) = sv.child(Some(SPREADSHEETML), "pane") {
                            view.split_x = pane.attr("xSplit").and_then(|s| s.parse::<f64>().ok());
                            view.split_y = pane.attr("ySplit").and_then(|s| s.parse::<f64>().ok());
                            view.pane_top_left = pane.attr("topLeftCell").map(str::to_owned);
                            view.active_pane = pane.attr("activePane").map(str::to_owned);
                            view.state = pane.attr("state").map(str::to_owned);
                            if view.state.as_deref() == Some("frozen")
                                || view.state.as_deref() == Some("frozenSplit")
                            {
                                if let Some(y) = view.split_y
                                    && y > 0.0
                                {
                                    ws.layout.freeze_rows = Some(y as u32);
                                }
                                if let Some(x) = view.split_x
                                    && x > 0.0
                                {
                                    ws.layout.freeze_columns = Some(x as u32);
                                }
                            }
                        }
                        if let Some(sel) = sv.child(Some(SPREADSHEETML), "selection") {
                            view.active_cell = sel.attr("activeCell").map(str::to_owned);
                            view.selection = sel.attr("sqref").map(str::to_owned);
                        }
                        if view != XlsxView::default() {
                            ws.layout.view = Some(view);
                        }
                    }
                }
                "sheetFormatPr" => {
                    ws.layout.default_row_height = child
                        .attr("defaultRowHeight")
                        .and_then(|s| s.parse::<f64>().ok());
                    ws.layout.default_column_width = child
                        .attr("defaultColWidth")
                        .and_then(|s| s.parse::<f64>().ok());
                    ws.layout.default_rows_hidden = parse_bool_attr(child.attr("zeroHeight"));
                }
                "cols" => {
                    for col_el in child.children_named(Some(SPREADSHEETML), "col") {
                        let min = col_el
                            .attr("min")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, MAX_COL);
                        let max = col_el
                            .attr("max")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(min)
                            .clamp(min, MAX_COL);
                        let width = col_el.attr("width").and_then(|s| s.parse::<f64>().ok());
                        let hidden = parse_bool_attr(col_el.attr("hidden"));
                        let outline_level = col_el
                            .attr("outlineLevel")
                            .and_then(|s| s.parse::<u8>().ok());
                        let collapsed = parse_bool_attr(col_el.attr("collapsed"));
                        let style_id = col_el.attr("style").and_then(|s| s.parse::<u32>().ok());
                        let data = ColAxisData {
                            width,
                            hidden,
                            outline_level,
                            collapsed,
                            style_id,
                        };
                        for c in min..=max {
                            ws.col_axes.insert(c, data.clone());
                        }
                    }
                }
                "sheetData" => {
                    let mut implicit_row = 0u32;
                    for row_el in child.children_named(Some(SPREADSHEETML), "row") {
                        let row_num = row_el
                            .attr("r")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(implicit_row + 1);
                        implicit_row = row_num;
                        if row_num == 0 || row_num > MAX_ROW {
                            return Err(XlsxError::invalid(
                                Some(XlsxErrorReason::InvalidXml),
                                format!("row number {row_num} out of Excel bounds"),
                            )
                            .with_sheet(&name));
                        }
                        let row_height = row_el.attr("ht").and_then(|s| s.parse::<f64>().ok());
                        let row_hidden = parse_bool_attr(row_el.attr("hidden"));
                        let row_outline = row_el
                            .attr("outlineLevel")
                            .and_then(|s| s.parse::<u8>().ok());
                        let row_collapsed = parse_bool_attr(row_el.attr("collapsed"));
                        let row_style = row_el.attr("s").and_then(|s| s.parse::<u32>().ok());
                        if row_height.is_some()
                            || row_hidden.is_some()
                            || row_outline.is_some()
                            || row_collapsed.is_some()
                            || row_style.is_some()
                        {
                            ws.row_axes.insert(
                                row_num,
                                RowAxisData {
                                    height: row_height,
                                    hidden: row_hidden,
                                    outline_level: row_outline,
                                    collapsed: row_collapsed,
                                    style_id: row_style,
                                },
                            );
                        }

                        let mut implicit_col = 0u32;
                        for c_el in row_el.children_named(Some(SPREADSHEETML), "c") {
                            let coord = if let Some(r_attr) = c_el.attr("r") {
                                CellCoord::parse_a1(r_attr).map_err(|e| {
                                    XlsxError::invalid(
                                        Some(XlsxErrorReason::InvalidXml),
                                        e.message.clone(),
                                    )
                                    .with_sheet(&name)
                                })?
                            } else {
                                CellCoord::new(row_num, implicit_col + 1)?
                            };
                            implicit_col = coord.col;

                            visited_cells += 1;
                            if visited_cells > max_cells {
                                return Err(XlsxError::limit(format!(
                                    "populated cell count exceeds limit of {max_cells}"
                                ))
                                .with_cell(&name, coord.to_a1()));
                            }

                            let parsed_cell = parse_cell_element(
                                c_el,
                                coord,
                                sst,
                                styles,
                                date_system,
                                &mut shared_templates,
                                &mut ws.formula_groups,
                                &name,
                            )?;
                            ws.cells.insert(coord, parsed_cell);
                        }
                    }
                }
                "mergeCells" => {
                    for mc in child.children_named(Some(SPREADSHEETML), "mergeCell") {
                        if let Some(r) = mc.attr("ref")
                            && let Ok(parsed) = CellRange::parse_a1(r)
                        {
                            ws.merges.push(parsed);
                        }
                    }
                }
                "autoFilter" => {
                    if let Some(af) = parse_autofilter_element(child) {
                        ws.layout.auto_filter = Some(Some(af.range.clone()));
                        ws.layout.filter = Some(af);
                    }
                }
                "sheetProtection" => {
                    ws.layout.protection = Some(Some(parse_sheet_protection_element(child)));
                }
                "dataValidations" => {
                    if opaque_kinds.contains("validation") {
                        ws.opaque_xml.push(child.clone());
                    } else {
                        for r in parse_data_validations(child) {
                            ws.objects.push(XlsxObject::Rule(r));
                        }
                    }
                }
                "conditionalFormatting" => {
                    if opaque_kinds.contains("conditionalFormat") {
                        ws.opaque_xml.push(child.clone());
                    } else {
                        let cur_cf = ws
                            .objects
                            .iter()
                            .filter(|o| o.kind() == "conditionalFormat")
                            .count();
                        for r in parse_conditional_formatting(child, styles, cur_cf) {
                            ws.objects.push(XlsxObject::Rule(r));
                        }
                    }
                }
                "hyperlinks" => {
                    for hl in child.children_named(Some(SPREADSHEETML), "hyperlink") {
                        let Some(ref_s) = hl.attr("ref") else {
                            continue;
                        };
                        let Ok(range) = CellRange::parse_a1(ref_s) else {
                            continue;
                        };
                        let rows = u64::from(range.end.row - range.start.row) + 1;
                        let cols = u64::from(range.end.col - range.start.col) + 1;
                        hyperlink_cells = hyperlink_cells.saturating_add(rows.saturating_mul(cols));
                        if hyperlink_cells > max_cells {
                            return Err(XlsxError::limit(format!(
                                "hyperlink range expansion ({hyperlink_cells} cells) exceeds limit of {max_cells}"
                            ))
                            .with_cell(&name, range.to_a1()));
                        }
                        let rid = hl.attr_ns(OFFICE_RELS, "id");
                        let target = rid.and_then(|id| rels.by_id(id)).map(|r| r.target.clone());
                        let location = hl.attr("location").map(str::to_owned);
                        let tooltip = hl.attr("tooltip").map(str::to_owned);
                        let link = XlsxLink {
                            target,
                            location,
                            tooltip,
                        };
                        for r in range.start.row..=range.end.row {
                            for c in range.start.col..=range.end.col {
                                ws.links.insert(CellCoord { row: r, col: c }, link.clone());
                            }
                        }
                    }
                }
                "printOptions" => {
                    ws.layout.print_grid_lines = parse_bool_attr(child.attr("gridLines"));
                    ws.layout.print_headings = parse_bool_attr(child.attr("headings"));
                    ws.layout.center_horizontal = parse_bool_attr(child.attr("horizontalCentered"));
                    ws.layout.center_vertical = parse_bool_attr(child.attr("verticalCentered"));
                }
                "pageMargins" => {
                    ws.layout.margins = Some(XlsxMargins {
                        left: child.attr("left").and_then(|s| s.parse::<f64>().ok()),
                        right: child.attr("right").and_then(|s| s.parse::<f64>().ok()),
                        top: child.attr("top").and_then(|s| s.parse::<f64>().ok()),
                        bottom: child.attr("bottom").and_then(|s| s.parse::<f64>().ok()),
                        header: child.attr("header").and_then(|s| s.parse::<f64>().ok()),
                        footer: child.attr("footer").and_then(|s| s.parse::<f64>().ok()),
                    });
                }
                "pageSetup" => {
                    ws.layout.orientation = child.attr("orientation").map(str::to_owned);
                    ws.layout.paper_size =
                        child.attr("paperSize").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.scale = child.attr("scale").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.fit_width =
                        child.attr("fitToWidth").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.fit_height = child
                        .attr("fitToHeight")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.page_order = child.attr("pageOrder").map(str::to_owned);
                    if parse_bool_attr(child.attr("useFirstPageNumber")) == Some(true) {
                        ws.layout.first_page_number = child
                            .attr("firstPageNumber")
                            .and_then(|s| s.parse::<u32>().ok());
                    }
                    ws.layout.black_and_white = parse_bool_attr(child.attr("blackAndWhite"));
                    ws.layout.draft_quality = parse_bool_attr(child.attr("draft"));
                    ws.layout.horizontal_dpi = child
                        .attr("horizontalDpi")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.vertical_dpi = child
                        .attr("verticalDpi")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.print_errors = child.attr("errors").map(str::to_owned);
                    ws.layout.cell_comments = child.attr("cellComments").map(str::to_owned);
                }
                "headerFooter" => {
                    ws.layout.headers = Some(XlsxHeaders {
                        odd_header: child
                            .child(Some(SPREADSHEETML), "oddHeader")
                            .map(XmlElement::text_content),
                        even_header: child
                            .child(Some(SPREADSHEETML), "evenHeader")
                            .map(XmlElement::text_content),
                        first_header: child
                            .child(Some(SPREADSHEETML), "firstHeader")
                            .map(XmlElement::text_content),
                        odd_footer: child
                            .child(Some(SPREADSHEETML), "oddFooter")
                            .map(XmlElement::text_content),
                        even_footer: child
                            .child(Some(SPREADSHEETML), "evenFooter")
                            .map(XmlElement::text_content),
                        first_footer: child
                            .child(Some(SPREADSHEETML), "firstFooter")
                            .map(XmlElement::text_content),
                        different_first: parse_bool_attr(child.attr("differentFirst")),
                        different_odd_even: parse_bool_attr(child.attr("differentOddEven")),
                    });
                }
                "rowBreaks" => {
                    let (nums, spans) = parse_page_breaks(child);
                    if !nums.is_empty() {
                        ws.layout.row_breaks = Some(nums);
                        ws.layout.row_break_spans = Some(spans);
                    }
                }
                "colBreaks" => {
                    let (nums, spans) = parse_page_breaks(child);
                    if !nums.is_empty() {
                        ws.layout.column_breaks = Some(nums);
                        ws.layout.column_break_spans = Some(spans);
                    }
                }
                "ignoredErrors" => {
                    let mut ies = Vec::new();
                    for ie in child.children_named(Some(SPREADSHEETML), "ignoredError") {
                        if let Some(sq) = ie.attr("sqref") {
                            let types: Vec<String> = ie
                                .attributes
                                .iter()
                                .filter(|a| {
                                    a.name.local != "sqref"
                                        && (a.value == "1" || a.value.eq_ignore_ascii_case("true"))
                                })
                                .map(|a| a.name.local.clone())
                                .collect();
                            ies.push(XlsxIgnoredError {
                                range: sq.to_owned(),
                                types,
                            });
                        }
                    }
                    if !ies.is_empty() {
                        ws.layout.ignored_errors = Some(ies);
                    }
                }
                "extLst" => {
                    const X14: &str =
                        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
                    for ext in child.child_elements() {
                        if ext.name.local == "ext"
                            && ext.child(Some(X14), "sparklineGroups").is_some()
                            && !opaque_kinds.contains("sparkline")
                        {
                            let mut wrapper = XmlElement::new(child.name.clone());
                            wrapper.children.push(XmlNode::Element(ext.clone()));
                            for sp in parse_sparklines_ext(&wrapper) {
                                ws.objects.push(XlsxObject::Sparkline(sp));
                            }
                        } else if ext.name.local == "ext" {
                            ws.preserved_extensions.push(ext.clone());
                        }
                    }
                }
                "drawing" | "legacyDrawing" | "tableParts" | "picture" => {
                    // Handled by workbook-level relationship loader
                }
                _ => {
                    ws.preserved_extra.push(child.clone());
                }
            }
        }

        // Resolve shared formula followers that appeared before or after master
        for cell in ws.cells.values_mut() {
            if let Some(master) = cell.formula_group_master
                && let Some(grp) = ws.formula_groups.get(&master)
                && grp.kind == "shared"
            {
                let _ = grp;
            }
        }

        Ok(ws)
    }

    /// Serializes this worksheet to a SpreadsheetML `<worksheet>` [`XmlDocument`].
    #[allow(clippy::too_many_arguments)]
    pub fn to_xml_document(
        &self,
        dialect: Dialect,
        src_date_system: DateSystem,
        target_date_system: DateSystem,
        string_storage: StringStorage,
        date_storage: DateStorage,
        formulas_mode: WriteFormulasMode,
        selected_range: Option<CellRange>,
        sst: &mut SharedStringTable,
        styles: &mut StyleSheet,
        rels: &mut Relationships,
        drawing_rid: Option<&str>,
        vml_rid: Option<&str>,
        bg_picture_rid: Option<&str>,
        table_rids: &[String],
    ) -> XlsxResult<XmlDocument> {
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
        let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

        let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "worksheet"));
        root.ensure_ns_decl(None, s_ns);
        root.ensure_ns_decl(Some("r"), r_ns);

        // 1. <sheetPr>
        let has_fit = self.layout.fit_width.is_some() || self.layout.fit_height.is_some();
        if self.layout.tab_color.is_some()
            || self.layout.summary_below.is_some()
            || self.layout.summary_right.is_some()
            || has_fit
        {
            let mut spr = s_elem("sheetPr", s_ns);
            if let Some(tc) = &self.layout.tab_color
                && let Ok(norm) = crate::xlsx::styles::normalize_color_token(tc)
            {
                spr.children
                    .push(XmlNode::Element(crate::xlsx::styles::build_color_element(
                        "tabColor", s_ns, &norm,
                    )));
            }
            if self.layout.summary_below.is_some() || self.layout.summary_right.is_some() {
                let mut op = s_elem("outlinePr", s_ns);
                if let Some(sb) = self.layout.summary_below {
                    op.set_attr(QName::local("summaryBelow"), if sb { "1" } else { "0" });
                }
                if let Some(sr) = self.layout.summary_right {
                    op.set_attr(QName::local("summaryRight"), if sr { "1" } else { "0" });
                }
                spr.children.push(XmlNode::Element(op));
            }
            if has_fit {
                let mut psp = s_elem("pageSetUpPr", s_ns);
                psp.set_attr(QName::local("fitToPage"), "1");
                spr.children.push(XmlNode::Element(psp));
            }
            root.children.push(XmlNode::Element(spr));
        }

        // 2. <dimension>
        let dim = selected_range
            .or(self.declared_range)
            .or_else(|| self.used_range());
        if let Some(d) = dim {
            let mut dim_el = s_elem("dimension", s_ns);
            dim_el.set_attr(QName::local("ref"), d.to_a1());
            root.children.push(XmlNode::Element(dim_el));
        }

        // 3. <sheetViews>
        {
            let mut svs = s_elem("sheetViews", s_ns);
            let mut sv = s_elem("sheetView", s_ns);
            sv.set_attr(QName::local("workbookViewId"), "0");
            if let Some(gl) = self.layout.grid_lines {
                sv.set_attr(QName::local("showGridLines"), if gl { "1" } else { "0" });
            }
            if let Some(v) = &self.layout.view {
                if let Some(m) = &v.mode {
                    sv.set_attr(QName::local("view"), m);
                }
                if let Some(sh) = v.show_headings {
                    sv.set_attr(
                        QName::local("showRowColHeaders"),
                        if sh { "1" } else { "0" },
                    );
                }
                if let Some(sr) = v.show_ruler {
                    sv.set_attr(QName::local("showRuler"), if sr { "1" } else { "0" });
                }
                if let Some(sz) = v.show_zeros {
                    sv.set_attr(QName::local("showZeros"), if sz { "1" } else { "0" });
                }
                if let Some(tl) = &v.top_left {
                    sv.set_attr(QName::local("topLeftCell"), tl);
                }
                if let Some(z) = v.zoom {
                    sv.set_attr(QName::local("zoomScale"), (z.round() as u32).to_string());
                }
                if let Some(nz) = v.normal_zoom {
                    sv.set_attr(
                        QName::local("zoomScaleNormal"),
                        (nz.round() as u32).to_string(),
                    );
                }
                if let Some(rtl) = v.right_to_left {
                    sv.set_attr(QName::local("rightToLeft"), if rtl { "1" } else { "0" });
                }
            }

            let fr = self.layout.freeze_rows.unwrap_or(0);
            let fc = self.layout.freeze_columns.unwrap_or(0);
            if fr > 0 || fc > 0 {
                let mut pane = s_elem("pane", s_ns);
                if fc > 0 {
                    pane.set_attr(QName::local("xSplit"), fc.to_string());
                }
                if fr > 0 {
                    pane.set_attr(QName::local("ySplit"), fr.to_string());
                }
                let tl = CellCoord {
                    row: fr + 1,
                    col: fc + 1,
                };
                pane.set_attr(QName::local("topLeftCell"), tl.to_a1());
                let active_pane = if fr > 0 && fc > 0 {
                    "bottomRight"
                } else if fr > 0 {
                    "bottomLeft"
                } else {
                    "topRight"
                };
                pane.set_attr(QName::local("activePane"), active_pane);
                pane.set_attr(QName::local("state"), "frozen");
                sv.children.push(XmlNode::Element(pane));
            } else if let Some(v) = &self.layout.view
                && (v.split_x.is_some() || v.split_y.is_some() || v.state.is_some())
            {
                let mut pane = s_elem("pane", s_ns);
                if let Some(x) = v.split_x {
                    pane.set_attr(QName::local("xSplit"), x.to_string());
                }
                if let Some(y) = v.split_y {
                    pane.set_attr(QName::local("ySplit"), y.to_string());
                }
                if let Some(tl) = &v.pane_top_left {
                    pane.set_attr(QName::local("topLeftCell"), tl);
                }
                if let Some(ap) = &v.active_pane {
                    pane.set_attr(QName::local("activePane"), ap);
                }
                if let Some(st) = &v.state {
                    pane.set_attr(QName::local("state"), st);
                }
                sv.children.push(XmlNode::Element(pane));
            }

            if let Some(v) = &self.layout.view
                && (v.active_cell.is_some() || v.selection.is_some())
            {
                let mut sel = s_elem("selection", s_ns);
                if let Some(ac) = &v.active_cell {
                    sel.set_attr(QName::local("activeCell"), ac);
                }
                if let Some(sq) = &v.selection {
                    sel.set_attr(QName::local("sqref"), sq);
                }
                sv.children.push(XmlNode::Element(sel));
            }

            svs.children.push(XmlNode::Element(sv));
            root.children.push(XmlNode::Element(svs));
        }

        // 4. <sheetFormatPr>
        {
            let mut sfp = s_elem("sheetFormatPr", s_ns);
            sfp.set_attr(
                QName::local("defaultRowHeight"),
                self.layout.default_row_height.unwrap_or(15.0).to_string(),
            );
            if let Some(dcw) = self.layout.default_column_width {
                sfp.set_attr(QName::local("defaultColWidth"), dcw.to_string());
            }
            if self.layout.default_rows_hidden == Some(true) {
                sfp.set_attr(QName::local("zeroHeight"), "1");
            }
            root.children.push(XmlNode::Element(sfp));
        }

        // 5. <cols> (coalesce contiguous columns with identical settings into min..=max runs)
        if !self.col_axes.is_empty() {
            let mut cols_el = s_elem("cols", s_ns);
            let mut current_run: Option<(u32, u32, &ColAxisData)> = None;
            let flush_run = |cols_el: &mut XmlElement, run: (u32, u32, &ColAxisData)| {
                let (min_c, max_c, ax) = run;
                let mut col_el = s_elem("col", s_ns);
                col_el.set_attr(QName::local("min"), min_c.to_string());
                col_el.set_attr(QName::local("max"), max_c.to_string());
                if let Some(w) = ax.width {
                    col_el.set_attr(QName::local("width"), w.to_string());
                    col_el.set_attr(QName::local("customWidth"), "1");
                }
                if ax.hidden == Some(true) {
                    col_el.set_attr(QName::local("hidden"), "1");
                }
                if let Some(ol) = ax.outline_level
                    && ol > 0
                {
                    col_el.set_attr(QName::local("outlineLevel"), ol.to_string());
                }
                if ax.collapsed == Some(true) {
                    col_el.set_attr(QName::local("collapsed"), "1");
                }
                if let Some(sid) = ax.style_id {
                    col_el.set_attr(QName::local("style"), sid.to_string());
                }
                cols_el.children.push(XmlNode::Element(col_el));
            };
            for (&col_idx, ax) in &self.col_axes {
                if let Some(sr) = selected_range
                    && (col_idx < sr.start.col || col_idx > sr.end.col)
                {
                    continue;
                }
                match current_run {
                    Some((min_c, max_c, prev_ax)) if col_idx == max_c + 1 && prev_ax == ax => {
                        current_run = Some((min_c, col_idx, prev_ax));
                    }
                    Some(prev) => {
                        flush_run(&mut cols_el, prev);
                        current_run = Some((col_idx, col_idx, ax));
                    }
                    None => {
                        current_run = Some((col_idx, col_idx, ax));
                    }
                }
            }
            if let Some(last) = current_run {
                flush_run(&mut cols_el, last);
            }
            if !cols_el.children.is_empty() {
                root.children.push(XmlNode::Element(cols_el));
            }
        }

        // 6. <sheetData>
        {
            let mut sd = s_elem("sheetData", s_ns);
            // Collect all rows that either have cells or row axis settings
            let mut row_nums: BTreeSet<u32> = BTreeSet::new();
            for &coord in self.cells.keys() {
                if selected_range.is_none_or(|sr| sr.contains(coord)) {
                    row_nums.insert(coord.row);
                }
            }
            for &r in self.row_axes.keys() {
                if selected_range.is_none_or(|sr| r >= sr.start.row && r <= sr.end.row) {
                    row_nums.insert(r);
                }
            }

            // Assign shared-formula `si` indices only for groups fully contained in
            // `selected_range`; partially selected shared groups materialize as standalone formulas.
            let mut shared_si: BTreeMap<CellCoord, u32> = BTreeMap::new();
            let mut next_si = 0u32;
            for (&master, grp) in &self.formula_groups {
                if grp.kind == "shared" {
                    let fully_selected = match selected_range {
                        None => true,
                        Some(sr) => {
                            sr.contains(master)
                                && CellRange::parse_a1(&grp.range)
                                    .is_ok_and(|gr| sr.contains_range(gr))
                        }
                    };
                    if fully_selected {
                        shared_si.insert(master, next_si);
                        next_si += 1;
                    }
                }
            }

            for row_num in row_nums {
                let mut row_el = s_elem("row", s_ns);
                row_el.set_attr(QName::local("r"), row_num.to_string());
                if let Some(ax) = self.row_axes.get(&row_num) {
                    if let Some(h) = ax.height {
                        row_el.set_attr(QName::local("ht"), h.to_string());
                        row_el.set_attr(QName::local("customHeight"), "1");
                    }
                    if let Some(hid) = ax.hidden {
                        row_el.set_attr(QName::local("hidden"), if hid { "1" } else { "0" });
                    }
                    if let Some(ol) = ax.outline_level
                        && ol > 0
                    {
                        row_el.set_attr(QName::local("outlineLevel"), ol.to_string());
                    }
                    if ax.collapsed == Some(true) {
                        row_el.set_attr(QName::local("collapsed"), "1");
                    }
                    if let Some(sid) = ax.style_id {
                        row_el.set_attr(QName::local("s"), sid.to_string());
                        row_el.set_attr(QName::local("customFormat"), "1");
                    }
                }

                let row_start = CellCoord {
                    row: row_num,
                    col: selected_range.map_or(1, |sr| sr.start.col),
                };
                let row_end = CellCoord {
                    row: row_num,
                    col: selected_range.map_or(MAX_COL, |sr| sr.end.col),
                };

                for (&coord, cell) in self.cells.range(row_start..=row_end) {
                    let effective_sid = self.effective_style_id(coord);
                    let c_el = serialize_cell_element(
                        coord,
                        cell,
                        effective_sid,
                        self.layout.default_date_format.as_deref(),
                        &self.name,
                        &self.formula_groups,
                        &shared_si,
                        src_date_system,
                        target_date_system,
                        string_storage,
                        date_storage,
                        formulas_mode,
                        sst,
                        styles,
                        s_ns,
                    )?;
                    row_el.children.push(XmlNode::Element(c_el));
                }

                sd.children.push(XmlNode::Element(row_el));
            }
            root.children.push(XmlNode::Element(sd));
        }

        // 7. <sheetProtection>
        if let Some(Some(prot)) = &self.layout.protection {
            root.children
                .push(XmlNode::Element(build_sheet_protection_element(prot, s_ns)));
            if let Some(ers) = &prot.editable_ranges
                && !ers.is_empty()
            {
                let mut pr = s_elem("protectedRanges", s_ns);
                for er in ers {
                    let mut r_el = s_elem("protectedRange", s_ns);
                    r_el.set_attr(QName::local("name"), &er.name);
                    r_el.set_attr(QName::local("sqref"), &er.range);
                    pr.children.push(XmlNode::Element(r_el));
                }
                root.children.push(XmlNode::Element(pr));
            }
        }

        // 8. <autoFilter>
        if let Some(af) = &self.layout.filter {
            root.children
                .push(XmlNode::Element(build_autofilter_element(af, s_ns)?));
        } else if let Some(Some(af_range)) = &self.layout.auto_filter {
            let f = XlsxFilter {
                range: af_range.clone(),
                columns: None,
                sort: None,
            };
            root.children
                .push(XmlNode::Element(build_autofilter_element(&f, s_ns)?));
        }

        // 9. <mergeCells>
        let filtered_merges: Vec<CellRange> = if let Some(sr) = selected_range {
            let mut kept = Vec::new();
            for &m in &self.merges {
                if sr.contains_range(m) {
                    kept.push(m);
                } else if m.intersects(sr) {
                    return Err(XlsxError::value(format!(
                        "sheetRange {} partially intersects merge {}",
                        sr.to_a1(),
                        m.to_a1()
                    ))
                    .with_sheet(&self.name));
                }
            }
            kept
        } else {
            self.merges.clone()
        };
        if !filtered_merges.is_empty() {
            let mut mcs = s_elem("mergeCells", s_ns);
            mcs.set_attr(QName::local("count"), filtered_merges.len().to_string());
            for m in &filtered_merges {
                let mut mc = s_elem("mergeCell", s_ns);
                mc.set_attr(QName::local("ref"), m.to_a1());
                mcs.children.push(XmlNode::Element(mc));
            }
            root.children.push(XmlNode::Element(mcs));
        }

        // 10. <conditionalFormatting>
        let cf_rules: Vec<&XlsxRule> = self
            .objects
            .iter()
            .filter_map(|o| match o {
                XlsxObject::Rule(r) if r.kind == "conditionalFormat" => Some(r),
                _ => None,
            })
            .collect();
        let mut ext_children: Vec<XmlElement> = Vec::new();
        if !cf_rules.is_empty() {
            let (cf_els, x14_cf) = build_conditional_formattings(&cf_rules, styles, s_ns)?;
            for el in cf_els {
                root.children.push(XmlNode::Element(el));
            }
            if let Some(ext) = x14_cf {
                ext_children.push(ext);
            }
        }

        // 11. <dataValidations>
        let dv_rules: Vec<&XlsxRule> = self
            .objects
            .iter()
            .filter_map(|o| match o {
                XlsxObject::Rule(r) if r.kind == "validation" => Some(r),
                _ => None,
            })
            .collect();
        if !dv_rules.is_empty() {
            root.children
                .push(XmlNode::Element(build_data_validations(&dv_rules, s_ns)?));
        }

        // Re-emit preserved opaque XML (e.g. opaque validations/CFs)
        for op in &self.opaque_xml {
            root.children.push(XmlNode::Element(op.clone()));
        }

        // 12. <hyperlinks>
        if !self.links.is_empty() {
            let mut hls = s_elem("hyperlinks", s_ns);
            for (&coord, link) in &self.links {
                if let Some(sr) = selected_range
                    && !sr.contains(coord)
                {
                    continue;
                }
                let mut hl = s_elem("hyperlink", s_ns);
                hl.set_attr(QName::local("ref"), coord.to_a1());
                if let Some(target) = &link.target {
                    let rel_type = ns::rel_type_for_dialect(ns::rel_type::HYPERLINK, dialect);
                    let rid =
                        rels.add(rel_type, target.clone(), crate::ooxml::TargetMode::External);
                    hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), rid);
                }
                if let Some(loc) = &link.location {
                    hl.set_attr(QName::local("location"), loc);
                }
                if let Some(tt) = &link.tooltip {
                    hl.set_attr(QName::local("tooltip"), tt);
                }
                hls.children.push(XmlNode::Element(hl));
            }
            if !hls.children.is_empty() {
                root.children.push(XmlNode::Element(hls));
            }
        }

        // 13. <printOptions>
        if self.layout.print_grid_lines.is_some()
            || self.layout.print_headings.is_some()
            || self.layout.center_horizontal.is_some()
            || self.layout.center_vertical.is_some()
        {
            let mut po = s_elem("printOptions", s_ns);
            if let Some(v) = self.layout.center_horizontal {
                po.set_attr(
                    QName::local("horizontalCentered"),
                    if v { "1" } else { "0" },
                );
            }
            if let Some(v) = self.layout.center_vertical {
                po.set_attr(QName::local("verticalCentered"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.print_headings {
                po.set_attr(QName::local("headings"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.print_grid_lines {
                po.set_attr(QName::local("gridLines"), if v { "1" } else { "0" });
            }
            root.children.push(XmlNode::Element(po));
        }

        // 14. <pageMargins>
        if let Some(m) = &self.layout.margins {
            let mut pm = s_elem("pageMargins", s_ns);
            pm.set_attr(QName::local("left"), m.left.unwrap_or(0.7).to_string());
            pm.set_attr(QName::local("right"), m.right.unwrap_or(0.7).to_string());
            pm.set_attr(QName::local("top"), m.top.unwrap_or(0.75).to_string());
            pm.set_attr(QName::local("bottom"), m.bottom.unwrap_or(0.75).to_string());
            pm.set_attr(QName::local("header"), m.header.unwrap_or(0.3).to_string());
            pm.set_attr(QName::local("footer"), m.footer.unwrap_or(0.3).to_string());
            root.children.push(XmlNode::Element(pm));
        }

        // 15. <pageSetup>
        if self.layout.orientation.is_some()
            || self.layout.paper_size.is_some()
            || self.layout.scale.is_some()
            || self.layout.fit_width.is_some()
            || self.layout.fit_height.is_some()
            || self.layout.page_order.is_some()
            || self.layout.first_page_number.is_some()
            || self.layout.black_and_white.is_some()
            || self.layout.draft_quality.is_some()
            || self.layout.horizontal_dpi.is_some()
            || self.layout.vertical_dpi.is_some()
            || self.layout.print_errors.is_some()
            || self.layout.cell_comments.is_some()
        {
            let mut ps = s_elem("pageSetup", s_ns);
            if let Some(v) = self.layout.paper_size {
                ps.set_attr(QName::local("paperSize"), v.to_string());
            }
            if let Some(v) = self.layout.scale {
                ps.set_attr(QName::local("scale"), v.to_string());
            }
            if let Some(v) = self.layout.first_page_number {
                ps.set_attr(QName::local("firstPageNumber"), v.to_string());
                ps.set_attr(QName::local("useFirstPageNumber"), "1");
            }
            if let Some(v) = self.layout.fit_width {
                ps.set_attr(QName::local("fitToWidth"), v.to_string());
            }
            if let Some(v) = self.layout.fit_height {
                ps.set_attr(QName::local("fitToHeight"), v.to_string());
            }
            if let Some(v) = &self.layout.page_order {
                ps.set_attr(QName::local("pageOrder"), v);
            }
            if let Some(v) = &self.layout.orientation {
                ps.set_attr(QName::local("orientation"), v);
            }
            if let Some(v) = self.layout.black_and_white {
                ps.set_attr(QName::local("blackAndWhite"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.draft_quality {
                ps.set_attr(QName::local("draft"), if v { "1" } else { "0" });
            }
            if let Some(v) = &self.layout.cell_comments {
                ps.set_attr(QName::local("cellComments"), v);
            }
            if let Some(v) = self.layout.horizontal_dpi {
                ps.set_attr(QName::local("horizontalDpi"), v.to_string());
            }
            if let Some(v) = self.layout.vertical_dpi {
                ps.set_attr(QName::local("verticalDpi"), v.to_string());
            }
            if let Some(v) = &self.layout.print_errors {
                ps.set_attr(QName::local("errors"), v);
            }
            root.children.push(XmlNode::Element(ps));
        }

        // 16. <headerFooter>
        if let Some(hf) = &self.layout.headers {
            let mut hf_el = s_elem("headerFooter", s_ns);
            if hf.different_odd_even == Some(true) {
                hf_el.set_attr(QName::local("differentOddEven"), "1");
            }
            if hf.different_first == Some(true) {
                hf_el.set_attr(QName::local("differentFirst"), "1");
            }
            for (tag, val) in [
                ("oddHeader", &hf.odd_header),
                ("oddFooter", &hf.odd_footer),
                ("evenHeader", &hf.even_header),
                ("evenFooter", &hf.even_footer),
                ("firstHeader", &hf.first_header),
                ("firstFooter", &hf.first_footer),
            ] {
                if let Some(text) = val {
                    let mut ch = s_elem(tag, s_ns);
                    ch.set_text(text.as_str());
                    hf_el.children.push(XmlNode::Element(ch));
                }
            }
            root.children.push(XmlNode::Element(hf_el));
        }

        // 17. <rowBreaks> & <colBreaks>
        if let Some(spans) = &self.layout.row_break_spans {
            if !spans.is_empty() {
                root.children.push(XmlNode::Element(build_page_breaks(
                    "rowBreaks",
                    spans,
                    s_ns,
                )));
            }
        } else if let Some(nums) = &self.layout.row_breaks
            && !nums.is_empty()
        {
            let spans: Vec<XlsxPageBreak> = nums
                .iter()
                .map(|&n| XlsxPageBreak {
                    after: n,
                    first: None,
                    last: None,
                })
                .collect();
            root.children.push(XmlNode::Element(build_page_breaks(
                "rowBreaks",
                &spans,
                s_ns,
            )));
        }

        if let Some(spans) = &self.layout.column_break_spans {
            if !spans.is_empty() {
                root.children.push(XmlNode::Element(build_page_breaks(
                    "colBreaks",
                    spans,
                    s_ns,
                )));
            }
        } else if let Some(nums) = &self.layout.column_breaks
            && !nums.is_empty()
        {
            let spans: Vec<XlsxPageBreak> = nums
                .iter()
                .map(|&n| XlsxPageBreak {
                    after: n,
                    first: None,
                    last: None,
                })
                .collect();
            root.children.push(XmlNode::Element(build_page_breaks(
                "colBreaks",
                &spans,
                s_ns,
            )));
        }

        // 18. <ignoredErrors>
        if let Some(ies) = &self.layout.ignored_errors
            && !ies.is_empty()
        {
            let mut ies_el = s_elem("ignoredErrors", s_ns);
            for ie in ies {
                let mut el = s_elem("ignoredError", s_ns);
                el.set_attr(QName::local("sqref"), &ie.range);
                for tok in &ie.types {
                    el.set_attr(QName::local(tok), "1");
                }
                ies_el.children.push(XmlNode::Element(el));
            }
            root.children.push(XmlNode::Element(ies_el));
        }

        // 19. <drawing>, <legacyDrawing>, <picture>, <tableParts>
        if let Some(drid) = drawing_rid {
            let mut el = s_elem("drawing", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), drid);
            root.children.push(XmlNode::Element(el));
        }
        if let Some(vrid) = vml_rid {
            let mut el = s_elem("legacyDrawing", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), vrid);
            root.children.push(XmlNode::Element(el));
        }
        if let Some(prid) = bg_picture_rid {
            let mut el = s_elem("picture", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), prid);
            root.children.push(XmlNode::Element(el));
        }
        if !table_rids.is_empty() {
            let mut tps = s_elem("tableParts", s_ns);
            tps.set_attr(QName::local("count"), table_rids.len().to_string());
            for trid in table_rids {
                let mut tp = s_elem("tablePart", s_ns);
                tp.set_attr(QName::new(Some(r_ns), Some("r"), "id"), trid);
                tps.children.push(XmlNode::Element(tp));
            }
            root.children.push(XmlNode::Element(tps));
        }

        // 20. Sparklines & <extLst>
        let sparklines: Vec<&crate::xlsx::types::XlsxSparkline> = self
            .objects
            .iter()
            .filter_map(|o| match o {
                XlsxObject::Sparkline(sp) => Some(sp),
                _ => None,
            })
            .collect();
        if !sparklines.is_empty() {
            ext_children.push(build_sparklines_ext(&sparklines, s_ns)?);
        }
        let generated_uris: BTreeSet<String> = ext_children
            .iter()
            .filter_map(|e| e.attr("uri").map(str::to_ascii_lowercase))
            .collect();
        for preserved in &self.preserved_extensions {
            let duplicated = preserved
                .attr("uri")
                .is_some_and(|u| generated_uris.contains(&u.to_ascii_lowercase()));
            if !duplicated {
                ext_children.push(preserved.clone());
            }
        }
        if !ext_children.is_empty() {
            let mut ext_lst = s_elem("extLst", s_ns);
            for ext in ext_children {
                ext_lst.children.push(XmlNode::Element(ext));
            }
            root.children.push(XmlNode::Element(ext_lst));
        }

        // Preserved unmodeled worksheet elements
        for extra in &self.preserved_extra {
            root.children.push(XmlNode::Element(extra.clone()));
        }

        Ok(XmlDocument::new(root))
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_cell_element(
    c_el: &XmlElement,
    coord: CellCoord,
    sst: &SharedStringTable,
    styles: &StyleSheet,
    date_system: DateSystem,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    formula_groups: &mut BTreeMap<CellCoord, XlsxFormulaGroup>,
    sheet_name: &str,
) -> XlsxResult<StoredCellData> {
    let style_id = c_el.attr("s").and_then(|s| s.parse::<u32>().ok());
    let cell_type = c_el.attr("t").unwrap_or("n");
    let cm_attr = c_el.attr("cm");
    let v_el = c_el.child(Some(SPREADSHEETML), "v");
    let f_el = c_el.child(Some(SPREADSHEETML), "f");
    let is_el = c_el.child(Some(SPREADSHEETML), "is");

    let (num_fmt_id, custom_code) = style_id
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let temporal_kind = classify_temporal_format(Some(num_fmt_id), custom_code, None);

    // Formula cell
    if let Some(f) = f_el {
        let f_type = f.attr("t").unwrap_or("normal");
        let f_ref = f.attr("ref").map(str::to_owned);
        let f_si = f.attr("si").and_then(|s| s.parse::<u32>().ok());
        let raw_expr = f.text_content();

        let (expr, kind, range, group_master) = match f_type {
            "shared" => {
                if let Some(si) = f_si {
                    if !raw_expr.is_empty() {
                        let grp_range = f_ref
                            .as_deref()
                            .and_then(|r| CellRange::parse_a1(r).ok())
                            .unwrap_or_else(|| CellRange::single(coord));
                        shared_templates.insert(si, (coord, grp_range, raw_expr.clone()));
                        formula_groups.insert(
                            coord,
                            XlsxFormulaGroup {
                                master: coord.to_a1(),
                                range: grp_range.to_a1(),
                                kind: "shared".to_owned(),
                                formula: Some(raw_expr.clone()),
                                input1: None,
                                input2: None,
                                row_input: None,
                                two_dimensional: None,
                                deleted1: None,
                                deleted2: None,
                            },
                        );
                        (raw_expr, XlsxFormulaKind::Normal, None, Some(coord))
                    } else if let Some((master, _, master_expr)) = shared_templates.get(&si) {
                        let translated = translate_formula(
                            master_expr,
                            i64::from(coord.row) - i64::from(master.row),
                            i64::from(coord.col) - i64::from(master.col),
                        );
                        (translated, XlsxFormulaKind::Normal, None, Some(*master))
                    } else {
                        (raw_expr, XlsxFormulaKind::Normal, None, None)
                    }
                } else {
                    (raw_expr, XlsxFormulaKind::Normal, None, None)
                }
            }
            "array" => {
                let kind = if cm_attr.is_some() {
                    XlsxFormulaKind::Dynamic
                } else {
                    XlsxFormulaKind::Array
                };
                let grp_range = f_ref.clone().unwrap_or_else(|| coord.to_a1());
                formula_groups.insert(
                    coord,
                    XlsxFormulaGroup {
                        master: coord.to_a1(),
                        range: grp_range.clone(),
                        kind: kind.as_str().to_owned(),
                        formula: Some(raw_expr.clone()),
                        input1: None,
                        input2: None,
                        row_input: None,
                        two_dimensional: None,
                        deleted1: None,
                        deleted2: None,
                    },
                );
                (raw_expr, kind, Some(grp_range), Some(coord))
            }
            "dataTable" => {
                let grp_range = f_ref.clone().unwrap_or_else(|| coord.to_a1());
                formula_groups.insert(
                    coord,
                    XlsxFormulaGroup {
                        master: coord.to_a1(),
                        range: grp_range.clone(),
                        kind: "whatIf".to_owned(),
                        formula: None,
                        input1: f.attr("r1").map(str::to_owned),
                        input2: f.attr("r2").map(str::to_owned),
                        row_input: parse_bool_attr(f.attr("dtr")),
                        two_dimensional: parse_bool_attr(f.attr("dt2D")),
                        deleted1: parse_bool_attr(f.attr("del1")),
                        deleted2: parse_bool_attr(f.attr("del2")),
                    },
                );
                (
                    raw_expr,
                    XlsxFormulaKind::Normal,
                    Some(grp_range),
                    Some(coord),
                )
            }
            _ => (raw_expr, XlsxFormulaKind::Normal, None, None),
        };

        let mut raw_num = None;
        let cached: Option<Box<XlsxScalar>> = if let Some(v) = v_el {
            let txt = v.text_content();
            match cell_type {
                "str" => Some(Box::new(XlsxScalar::String(
                    crate::ooxml::xml::chars::unescape_excel_xstring(&txt),
                ))),
                "b" => Some(Box::new(XlsxScalar::Bool(
                    txt == "1" || txt.eq_ignore_ascii_case("true"),
                ))),
                "e" => Some(Box::new(XlsxScalar::Error(XlsxErrorValue { error: txt }))),
                "d" => {
                    let temp = iso_string_to_temporal(&txt, date_system)?;
                    Some(Box::new(XlsxScalar::Temporal(temp)))
                }
                _ => {
                    if txt.is_empty() {
                        None
                    } else if let Ok(n) = txt.trim().parse::<f64>()
                        && n.is_finite()
                    {
                        raw_num = Some(txt);
                        if let Some(tk) = temporal_kind {
                            Some(Box::new(XlsxScalar::Temporal(XlsxTemporal {
                                serial: n,
                                kind: tk,
                            })))
                        } else {
                            Some(Box::new(XlsxScalar::Number(n)))
                        }
                    } else {
                        None
                    }
                }
            }
        } else {
            None
        };

        return Ok(StoredCellData {
            value: XlsxValue::Formula(XlsxFormula {
                formula: expr,
                cached,
                range,
                kind,
            }),
            style_id,
            shared_string_index: None,
            raw_number_text: raw_num,
            raw_iso_text: None,
            formula_group_master: group_master,
        });
    }

    // Non-formula cells
    match cell_type {
        "s" => {
            // Spec: a nonformula cell of type s with no direct v child or an empty direct v element
            // is a physical blank! Omit sharedStringIndex.
            let Some(v) = v_el else {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            };
            let txt = v.direct_text();
            if txt.is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let idx: u32 = txt.trim().parse().map_err(|_| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!("malformed shared string index {txt:?}"),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let entry = sst.get(idx).ok_or_else(|| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!(
                        "shared string index {idx} out of bounds (table length {})",
                        sst.len()
                    ),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let val = if let Some(runs) = &entry.runs {
                XlsxValue::RichText(runs.clone())
            } else {
                XlsxValue::Scalar(XlsxScalar::String(entry.text.clone()))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: Some(idx),
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "inlineStr" => {
            let val = if let Some(is) = is_el {
                parse_inline_str_element(is)
            } else {
                XlsxValue::Scalar(XlsxScalar::String(String::new()))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "str" => {
            let txt = v_el
                .map(|v| crate::ooxml::xml::chars::unescape_excel_xstring(&v.text_content()))
                .unwrap_or_default();
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::String(txt)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "b" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            let b = txt.trim() == "1" || txt.trim().eq_ignore_ascii_case("true");
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Bool(b)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "e" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue { error: txt })),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "d" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            if txt.trim().is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let temp = iso_string_to_temporal(&txt, date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Temporal(temp)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: Some(txt),
                formula_group_master: None,
            })
        }
        _ => {
            // Numeric or physical blank
            let Some(v) = v_el else {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            };
            let txt = v.text_content();
            if txt.trim().is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let num: f64 = txt
                .trim()
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())
                .ok_or_else(|| {
                    XlsxError::invalid(
                        Some(XlsxErrorReason::InvalidXml),
                        format!("invalid numeric cell value {txt:?}"),
                    )
                    .with_cell(sheet_name, coord.to_a1())
                })?;
            let val = if let Some(tk) = temporal_kind {
                XlsxValue::Scalar(XlsxScalar::Temporal(XlsxTemporal {
                    serial: num,
                    kind: tk,
                }))
            } else {
                XlsxValue::Scalar(XlsxScalar::Number(num))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: None,
                raw_number_text: Some(txt),
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
    }
}

fn parse_inline_str_element(is_el: &XmlElement) -> XlsxValue {
    let mut runs = Vec::new();
    let mut is_rich = false;
    let mut text = String::new();
    for ch in is_el.child_elements() {
        if ch.name.matches(Some(SPREADSHEETML), "r") {
            is_rich = true;
            let font = ch
                .child(Some(SPREADSHEETML), "rPr")
                .map(crate::xlsx::styles::parse_font_element);
            let t = ch
                .child(Some(SPREADSHEETML), "t")
                .map(|e| crate::ooxml::xml::chars::unescape_excel_xstring(&e.text_content()))
                .unwrap_or_default();
            runs.push(XlsxRun { text: t, font });
        } else if ch.name.matches(Some(SPREADSHEETML), "t") {
            text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(
                &ch.text_content(),
            ));
        }
    }
    if is_rich {
        XlsxValue::RichText(runs)
    } else {
        XlsxValue::Scalar(XlsxScalar::String(text))
    }
}

#[allow(clippy::too_many_arguments)]
fn serialize_cell_element(
    coord: CellCoord,
    cell: &StoredCellData,
    effective_sid: Option<u32>,
    default_date_format: Option<&str>,
    sheet_name: &str,
    formula_groups: &BTreeMap<CellCoord, XlsxFormulaGroup>,
    shared_si: &BTreeMap<CellCoord, u32>,
    src_date_system: DateSystem,
    target_date_system: DateSystem,
    string_storage: StringStorage,
    date_storage: DateStorage,
    formulas_mode: WriteFormulasMode,
    sst: &mut SharedStringTable,
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<XmlElement> {
    let mut c_el = s_elem("c", s_ns);
    c_el.set_attr(QName::local("r"), coord.to_a1());
    if let Some(sid) = cell.style_id {
        c_el.set_attr(QName::local("s"), sid.to_string());
    }

    let (nf_id, custom) = effective_sid
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let style_temporal = classify_temporal_format(Some(nf_id), custom, None);

    // Handle formulas: 'cachedValues' materialization
    let effective_value = match (&cell.value, formulas_mode) {
        (XlsxValue::Formula(f), WriteFormulasMode::CachedValues) => match &f.cached {
            Some(c) => XlsxValue::Scalar((**c).clone()),
            None => XlsxValue::Scalar(XlsxScalar::Null),
        },
        (other, _) => other.clone(),
    };

    match effective_value {
        XlsxValue::Scalar(XlsxScalar::Null) => {
            // Physical blank: just <c r="..." s="..."/>
        }
        XlsxValue::Scalar(XlsxScalar::String(s)) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_plain(&s);
                c_el.set_attr(QName::local("t"), "s");
                let mut v = s_elem("v", s_ns);
                v.set_text(idx.to_string());
                c_el.children.push(XmlNode::Element(v));
            }
            StringStorage::Inline => {
                c_el.set_attr(QName::local("t"), "inlineStr");
                c_el.children
                    .push(XmlNode::Element(build_inline_str_element(
                        Some(&s),
                        None,
                        s_ns,
                    )));
            }
        },
        XlsxValue::RichText(runs) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_rich(&runs);
                c_el.set_attr(QName::local("t"), "s");
                let mut v = s_elem("v", s_ns);
                v.set_text(idx.to_string());
                c_el.children.push(XmlNode::Element(v));
            }
            StringStorage::Inline => {
                c_el.set_attr(QName::local("t"), "inlineStr");
                c_el.children
                    .push(XmlNode::Element(build_inline_str_element(
                        None,
                        Some(&runs),
                        s_ns,
                    )));
            }
        },
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
            c_el.set_attr(QName::local("t"), "b");
            let mut v = s_elem("v", s_ns);
            v.set_text(if b { "1" } else { "0" });
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::Error(e)) => {
            c_el.set_attr(QName::local("t"), "e");
            let mut v = s_elem("v", s_ns);
            v.set_text(e.error);
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            // Rebase calendar serial if formatted as a calendar date/datetime and epoch changed!
            let is_calendar = matches!(
                style_temporal,
                Some(TemporalKind::Date | TemporalKind::DateTime)
            );
            let final_n = if is_calendar && src_date_system != target_date_system {
                rebase_calendar_serial(n, src_date_system, target_date_system)
                    .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
            } else {
                n
            };
            if let Some(tk) = style_temporal
                && date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(final_n, tk, target_date_system)
            {
                c_el.set_attr(QName::local("t"), "d");
                let mut v = s_elem("v", s_ns);
                v.set_text(iso);
                c_el.children.push(XmlNode::Element(v));
                return Ok(c_el);
            }
            let mut v = s_elem("v", s_ns);
            if src_date_system == target_date_system
                && let Some(raw) = &cell.raw_number_text
            {
                v.set_text(raw.as_str());
            } else {
                v.set_text(format_shortest_f64(final_n));
            }
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(
            s @ (XlsxScalar::Temporal(_)
            | XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)),
        ) => {
            let (t, already_target_epoch) = match s {
                XlsxScalar::Temporal(t) => (t, false),
                ref native => (
                    native_temporal_to_xlsx_temporal(native, target_date_system)
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        .expect("matched native temporal variant"),
                    true,
                ),
            };
            let is_calendar = matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime);
            let final_serial =
                if !already_target_epoch && is_calendar && src_date_system != target_date_system {
                    rebase_calendar_serial(t.serial, src_date_system, target_date_system)
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                } else {
                    t.serial
                };
            if date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(final_serial, t.kind, target_date_system)
            {
                c_el.set_attr(QName::local("t"), "d");
                let mut v = s_elem("v", s_ns);
                v.set_text(iso);
                c_el.children.push(XmlNode::Element(v));
                return Ok(c_el);
            }
            if style_temporal.is_none() {
                let mask = default_date_format
                    .filter(|m| classify_temporal_format(None, Some(m), None) == Some(t.kind))
                    .unwrap_or_else(|| default_format_for_temporal(t.kind));
                let patched_sid = styles.patch_xf(
                    effective_sid,
                    &XlsxStyle {
                        number_format: Some(mask.to_owned()),
                        ..XlsxStyle::default()
                    },
                )?;
                c_el.set_attr(QName::local("s"), patched_sid.to_string());
            }
            let mut v = s_elem("v", s_ns);
            v.set_text(format_shortest_f64(final_serial));
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::InvalidNativeDate) => {
            return Err(
                XlsxError::value("cannot serialize invalid native Date(NaN)")
                    .with_cell(sheet_name, coord.to_a1()),
            );
        }
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            let mut v = s_elem("v", s_ns);
            v.set_text(tok.number_text);
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Formula(f) => {
            let mut f_el = s_elem("f", s_ns);
            let mut emit_expr = true;
            if let Some(master) = cell.formula_group_master
                && let Some(grp) = formula_groups.get(&master)
            {
                match grp.kind.as_str() {
                    "shared" => {
                        if let Some(&si) = shared_si.get(&master) {
                            f_el.set_attr(QName::local("t"), "shared");
                            f_el.set_attr(QName::local("si"), si.to_string());
                            if master == coord {
                                f_el.set_attr(QName::local("ref"), &grp.range);
                            } else {
                                emit_expr = false;
                            }
                        }
                    }
                    "whatIf" if master == coord => {
                        f_el.set_attr(QName::local("t"), "dataTable");
                        f_el.set_attr(QName::local("ref"), &grp.range);
                        if grp.two_dimensional == Some(true) {
                            f_el.set_attr(QName::local("dt2D"), "1");
                        }
                        if grp.row_input == Some(true) {
                            f_el.set_attr(QName::local("dtr"), "1");
                        }
                        if let Some(r1) = &grp.input1 {
                            f_el.set_attr(QName::local("r1"), r1);
                        }
                        if let Some(r2) = &grp.input2 {
                            f_el.set_attr(QName::local("r2"), r2);
                        }
                        if grp.deleted1 == Some(true) {
                            f_el.set_attr(QName::local("del1"), "1");
                        }
                        if grp.deleted2 == Some(true) {
                            f_el.set_attr(QName::local("del2"), "1");
                        }
                        emit_expr = false;
                    }
                    _ => {}
                }
            }
            if f.kind == XlsxFormulaKind::Array || f.kind == XlsxFormulaKind::Dynamic {
                f_el.set_attr(QName::local("t"), "array");
                f_el.set_attr(
                    QName::local("ref"),
                    f.range.as_deref().unwrap_or(&coord.to_a1()),
                );
                if f.kind == XlsxFormulaKind::Dynamic {
                    c_el.set_attr(QName::local("cm"), "1");
                }
            }
            if emit_expr {
                f_el.set_text(&f.formula);
            }
            c_el.children.push(XmlNode::Element(f_el));

            if let Some(cached) = &f.cached {
                match cached.as_ref() {
                    XlsxScalar::Null => {}
                    XlsxScalar::String(s) => {
                        c_el.set_attr(QName::local("t"), "str");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(crate::ooxml::xml::chars::escape_excel_xstring(s));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Bool(b) => {
                        c_el.set_attr(QName::local("t"), "b");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(if *b { "1" } else { "0" });
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Error(e) => {
                        c_el.set_attr(QName::local("t"), "e");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(&e.error);
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Number(n) => {
                        let is_cal = matches!(
                            style_temporal,
                            Some(TemporalKind::Date | TemporalKind::DateTime)
                        );
                        let final_n = if is_cal && src_date_system != target_date_system {
                            rebase_calendar_serial(*n, src_date_system, target_date_system)
                                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        } else {
                            *n
                        };
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(final_n));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Temporal(t) => {
                        let is_cal = matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime);
                        let final_s = if is_cal && src_date_system != target_date_system {
                            rebase_calendar_serial(t.serial, src_date_system, target_date_system)
                                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        } else {
                            t.serial
                        };
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(final_s));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::NativeDateMillis(_)
                    | XlsxScalar::NativeDateTime { .. }
                    | XlsxScalar::NativeDurationMicros(_) => {
                        let t = native_temporal_to_xlsx_temporal(cached, target_date_system)
                            .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                            .expect("matched native temporal variant");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(t.serial));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::InvalidNativeDate => {
                        return Err(XlsxError::value(
                            "cannot serialize invalid native Date(NaN) in formula cache",
                        )
                        .with_cell(sheet_name, coord.to_a1()));
                    }
                    XlsxScalar::NumberToken(tok) => {
                        let mut v = s_elem("v", s_ns);
                        v.set_text(&tok.number_text);
                        c_el.children.push(XmlNode::Element(v));
                    }
                }
            }
        }
    }

    Ok(c_el)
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

fn validate_direct_value(val: &XlsxValue, sheet_name: &str, coord: CellCoord) -> XlsxResult<()> {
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

fn parse_page_breaks(el: &XmlElement) -> (Vec<u32>, Vec<XlsxPageBreak>) {
    let mut nums = Vec::new();
    let mut spans = Vec::new();
    for brk in el.children_named(Some(SPREADSHEETML), "brk") {
        if let Some(id) = brk.attr("id").and_then(|s| s.parse::<u32>().ok()) {
            nums.push(id);
            let min = brk.attr("min").and_then(|s| s.parse::<u32>().ok());
            let max = brk.attr("max").and_then(|s| s.parse::<u32>().ok());
            spans.push(XlsxPageBreak {
                after: id,
                first: min,
                last: max,
            });
        }
    }
    (nums, spans)
}

fn build_page_breaks(tag: &str, spans: &[XlsxPageBreak], s_ns: &str) -> XmlElement {
    let mut el = s_elem(tag, s_ns);
    el.set_attr(QName::local("count"), spans.len().to_string());
    el.set_attr(QName::local("manualBreakCount"), spans.len().to_string());
    for sp in spans {
        let mut brk = s_elem("brk", s_ns);
        brk.set_attr(QName::local("id"), sp.after.to_string());
        if let Some(f) = sp.first {
            brk.set_attr(QName::local("min"), f.to_string());
        }
        if let Some(l) = sp.last {
            brk.set_attr(QName::local("max"), l.to_string());
        } else {
            brk.set_attr(QName::local("max"), "16383");
        }
        brk.set_attr(QName::local("man"), "1");
        el.children.push(XmlNode::Element(brk));
    }
    el
}

fn s_elem(local: &str, s_ns: &str) -> XmlElement {
    XmlElement::new(QName::new(Some(s_ns), None::<&str>, local))
}

fn parse_bool_attr(val: Option<&str>) -> Option<bool> {
    match val? {
        "1" | "true" | "TRUE" => Some(true),
        "0" | "false" | "FALSE" => Some(false),
        _ => None,
    }
}

/// Helper for converting `XlsxRowWrite` layout into `XlsxScannedRowLayout` with effective `hidden`.
pub fn scanned_row_layout_for(
    row: u32,
    ws: &Worksheet,
    styles: &StyleSheet,
) -> XlsxScannedRowLayout {
    let eff_hidden = ws.is_row_hidden(row);
    if let Some(ax) = ws.row_axes.get(&row) {
        XlsxScannedRowLayout {
            hidden: eff_hidden,
            size: ax.height,
            pixels: None,
            outline_level: ax.outline_level,
            collapsed: ax.collapsed,
            style: ax.style_id.map(|sid| styles.resolve_xf(sid)),
        }
    } else {
        XlsxScannedRowLayout {
            hidden: eff_hidden,
            size: None,
            pixels: None,
            outline_level: None,
            collapsed: None,
            style: None,
        }
    }
}

/// Formats a worksheet-qualified print area or print title formula for `_xlnm.Print_Area` / `_xlnm.Print_Titles`.
pub fn format_print_area_formula(sheet_name: &str, areas: &[String]) -> XlsxResult<String> {
    let quoted = quote_sheet_name(sheet_name);
    let mut parts = Vec::with_capacity(areas.len());
    for a in areas {
        let range = CellRange::parse_a1(a)?;
        parts.push(format!("{quoted}!{}", range.to_a1_abs()));
    }
    Ok(parts.join(","))
}

/// Formats `_xlnm.Print_Titles` formula from optional repeat rows and repeat columns.
pub fn format_print_titles_formula(
    sheet_name: &str,
    repeat_rows: Option<&str>,
    repeat_cols: Option<&str>,
) -> XlsxResult<Option<String>> {
    let quoted = quote_sheet_name(sheet_name);
    let mut parts = Vec::new();
    if let Some(rc) = repeat_cols {
        let (c1, c2) = parse_repeat_columns(rc)?;
        parts.push(format!(
            "{quoted}!${}:${}",
            col_to_letters(c1),
            col_to_letters(c2)
        ));
    }
    if let Some(rr) = repeat_rows {
        let (r1, r2) = parse_repeat_rows(rr)?;
        parts.push(format!("{quoted}!${r1}:${r2}"));
    }
    if parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(parts.join(",")))
    }
}
