//! Editable worksheet model: cells, merges, axes, layout, hyperlinks, notes, objects,
//! formula groups, structural transforms (`splice`, `spliceCells`, `moveRange`, `copyRange`,
//! `editTable`), and lossless SpreadsheetML XML serialization.

mod cell_xml;
mod cells;
mod layout;
mod objects;
mod rows;
mod splice;
mod xml_read;
mod xml_write;

use std::collections::{BTreeMap, BTreeSet};

use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::Relationships;
use crate::ooxml::xml::{QName, XmlElement};
use crate::xlsx::address::{CellCoord, CellRange, col_to_letters, quote_sheet_name};
use crate::xlsx::error::{XlsxError, XlsxLimits, XlsxResult};
use crate::xlsx::formula::{parse_repeat_columns, parse_repeat_rows};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetVisibility, XlsxFormulaGroup, XlsxLayout, XlsxLink, XlsxNote, XlsxObject,
    XlsxScannedRowLayout, XlsxValue,
};

pub(crate) use cells::native_temporal_to_xlsx_temporal;
pub(crate) use layout::validate_freeze_panes;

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
    /// Source `<protectedRange>` elements from the loaded `<protectedRanges>`. The model keeps
    /// only each range's name and reference, so the writer reuses these elements to keep other
    /// attributes such as password hashes.
    pub(crate) protected_range_sources: Vec<XmlElement>,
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
    /// Maximum number of stored cells that a range style edit may leave in `cells`.
    pub(crate) max_cells: u64,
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
            protected_range_sources: Vec::new(),
            preserved_extensions: Vec::new(),
            opaque_kinds: BTreeSet::new(),
            opaque_xml: Vec::new(),
            preserved_drawing_anchors: Vec::new(),
            preserved_drawing_part: None,
            preserved_drawing_rels: Relationships::new(),
            max_cells: XlsxLimits::default().max_cells,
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

    /// Resolves the effective XF index at `coord` using cell > row > column precedence.
    pub(crate) fn effective_style_id(&self, coord: CellCoord) -> Option<u32> {
        self.cells
            .get(&coord)
            .and_then(|c| c.style_id)
            .or_else(|| self.row_axes.get(&coord.row).and_then(|r| r.style_id))
            .or_else(|| self.col_axes.get(&coord.col).and_then(|c| c.style_id))
    }
}

pub(super) fn s_elem(local: &str, s_ns: &str) -> XmlElement {
    XmlElement::new(QName::new(Some(s_ns), None::<&str>, local))
}

pub(super) fn parse_bool_attr(val: Option<&str>) -> Option<bool> {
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
