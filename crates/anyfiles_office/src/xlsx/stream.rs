//! Bounded-memory streaming XLSX writers (`streamXlsxRows` and `streamXlsxEvents`)
//! with per-sheet disk/memory spooling, dynamic sheet declarations, `finish(lastRow)`
//! finalizers, pending cross-row spans, and custom `spoolDirectory` support.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;

use crate::ooxml::ns::{
    self, CHART, DRAWINGML, Dialect, OFFICE_RELS, SPREADSHEET_DRAWING, SPREADSHEETML, content_type,
    rel_type,
};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::TargetMode;
use crate::ooxml::spool::{Spool, SpoolConfig, SpoolMode};
use crate::ooxml::xml::chars::{escape_excel_xstring, needs_xml_space_preserve};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode, XmlWriter};
use crate::ooxml::{PackageBuilder, ZipWriteOptions};
use crate::xlsx::address::{
    CellCoord, CellRange, MAX_COL, MAX_ROW, sheet_names_eq, validate_sheet_name,
};
use crate::xlsx::charts::{build_chart_xml, validate_chart};
use crate::xlsx::dates::{DateSystem, format_serial_as_iso};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};
use crate::xlsx::numfmt::classify_temporal_format;
use crate::xlsx::objects::{
    PLACEHOLDER_PNG_1X1, build_autofilter_element, build_chart_frame_element, build_comments_vml,
    build_comments_xml, build_conditional_formattings, build_data_validations,
    build_picture_element, build_sheet_protection_element, build_sparklines_ext, build_table_xml,
    build_textbox_element, hash_excel_password, image_extension_for_media_type,
    intrinsic_image_dimensions, register_drawing_link, wrap_in_anchor,
};
use crate::xlsx::projection::{coerce_input_value, format_shortest_f64};
use crate::xlsx::shared_strings::{SharedStringTable, write_rich_runs_xml, write_t_element};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    DateStorage, SheetVisibility, StringStorage, WriteFormulasMode, XlsxAnchorSpec, XlsxCoercion,
    XlsxColumnSpan, XlsxCustomPropValue, XlsxDefinedName, XlsxFilter, XlsxFormulaGroup,
    XlsxFormulaKind, XlsxInputCell, XlsxLayout, XlsxLink, XlsxNote, XlsxObject, XlsxPageBreak,
    XlsxRowWrite, XlsxRule, XlsxScalar, XlsxSheetEnd, XlsxStreamChartSheet, XlsxStreamSheet,
    XlsxValue, XlsxWriteOptions,
};
use crate::xlsx::workbook::{
    build_dynamic_array_metadata_xml, make_zip_write_options, map_to_ooxml_custom,
    split_core_and_ext,
};
use crate::xlsx::worksheet::{ColAxisData, format_print_area_formula, format_print_titles_formula};

/// State of a single streaming worksheet whose `<row>` XML elements are spooled to disk/memory.
struct StreamSheetState {
    id: u32,
    name: String,
    visibility: SheetVisibility,
    part_name: PartName,
    layout: XlsxLayout,
    merges: Vec<CellRange>,
    col_axes: BTreeMap<u32, ColAxisData>,
    local_styles: BTreeMap<String, u32>,
    objects: Vec<XlsxObject>,
    formula_groups: Vec<XlsxFormulaGroup>,
    links: BTreeMap<CellCoord, XlsxLink>,
    notes: BTreeMap<CellCoord, XlsxNote>,
    /// Spooled `<row>...</row>` XML bytes (bounded RAM via `Spool`!).
    rows_spool: Spool,
    next_row_num: u32,
    last_row_written: u32,
    used_range: Option<CellRange>,
    /// Active cross-row spans: `(range, copy_border_id)`.
    pending_spans: Vec<(CellRange, Option<u32>)>,
    /// Selected output range filter if `options.sheet_ranges` specified one for this sheet.
    selected_range: Option<CellRange>,
    has_dynamic_array: bool,
    finished: bool,
}

enum StreamTabEntry {
    Worksheet(Box<StreamSheetState>),
    ChartSheet {
        id: u32,
        name: String,
        visibility: SheetVisibility,
        part_name: PartName,
        chart: Box<crate::xlsx::types::XlsxChart>,
    },
}

impl StreamTabEntry {
    fn name(&self) -> &str {
        match self {
            Self::Worksheet(w) => &w.name,
            Self::ChartSheet { name, .. } => name,
        }
    }

    fn visibility(&self) -> SheetVisibility {
        match self {
            Self::Worksheet(w) => w.visibility,
            Self::ChartSheet { visibility, .. } => *visibility,
        }
    }
}

/// Incremental bounded-memory XLSX workbook builder supporting sequential (`streamXlsxRows`)
/// and interleaved (`streamXlsxEvents`) row feeds.
pub struct StreamWorkbookBuilder {
    options: XlsxWriteOptions,
    zip_opts: ZipWriteOptions,
    spool_config: SpoolConfig,
    date_system: DateSystem,
    string_storage: StringStorage,
    coercion: XlsxCoercion,
    styles: StyleSheet,
    sst: SharedStringTable,
    tabs: Vec<StreamTabEntry>,
    next_sheet_id: u32,
    next_ws_num: u32,
    next_cs_num: u32,
    defined_names: Vec<XlsxDefinedName>,
    sheet_ranges: BTreeMap<String, CellRange>,
}

impl StreamWorkbookBuilder {
    /// Creates a new streaming workbook builder, validating all write options and `spoolDirectory` upfront.
    pub fn new(options: XlsxWriteOptions) -> XlsxResult<Self> {
        let zip_opts = make_zip_write_options(&options)?;
        let spool_config = SpoolConfig {
            mode: options.spool,
            directory: options.spool_directory.clone(),
            spill_threshold: None,
        };
        // Validate spoolDirectory early when disk/auto spooling is configured!
        if options.spool != SpoolMode::Memory
            && let Some(dir) = &options.spool_directory
        {
            if !dir.exists() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("spoolDirectory {:?} does not exist", dir.display()),
                )
                .into());
            }
            if !dir.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotADirectory,
                    format!("spoolDirectory {:?} is not a directory", dir.display()),
                )
                .into());
            }
        }

        let mut sheet_ranges = BTreeMap::new();
        if let Some(sr_map) = &options.sheet_ranges {
            for (sname, rstr) in sr_map {
                sheet_ranges.insert(sname.to_lowercase(), CellRange::parse_a1(rstr)?);
            }
        }

        let mut styles = StyleSheet::new_default();
        if let Some(ds) = &options.default_style {
            styles.set_default_style(ds)?;
        }
        if let Some(ns_map) = &options.named_styles {
            styles.set_named_styles(ns_map)?;
        }

        let defined_names = options.defined_names.clone().unwrap_or_default();
        let date_system = options.date_system.unwrap_or(DateSystem::Epoch1900);
        let string_storage = options.strings.unwrap_or(StringStorage::Inline);
        let coercion = options.coercion.clone().unwrap_or_default();

        Ok(Self {
            options,
            zip_opts,
            spool_config,
            date_system,
            string_storage,
            coercion,
            styles,
            sst: SharedStringTable::new(),
            tabs: Vec::new(),
            next_sheet_id: 1,
            next_ws_num: 1,
            next_cs_num: 1,
            defined_names,
            sheet_ranges,
        })
    }

    /// Returns whether `largeIntegers: "round"` is enabled in the builder coercion options.
    pub fn round_large_integers(&self) -> bool {
        self.coercion.round_large_integers
    }

    /// Declares a new data worksheet in workbook tab order.
    pub fn declare_sheet(&mut self, settings: XlsxStreamSheet) -> XlsxResult<()> {
        validate_sheet_name(&settings.name)?;
        if self
            .tabs
            .iter()
            .any(|t| sheet_names_eq(t.name(), &settings.name))
        {
            return Err(XlsxError::value(format!(
                "duplicate sheet declaration {:?}",
                settings.name
            )));
        }

        let id = self.next_sheet_id;
        self.next_sheet_id += 1;
        let part_name = PartName::parse(&format!("/xl/worksheets/sheet{}.xml", self.next_ws_num))?;
        self.next_ws_num += 1;

        let mut merges = Vec::new();
        for m_str in &settings.merges {
            let parsed = CellRange::parse_a1(m_str)?;
            for ex in &merges {
                if parsed.intersects(*ex) {
                    return Err(XlsxError::value(format!(
                        "merge {m_str:?} overlaps existing merge {}",
                        ex.to_a1()
                    ))
                    .with_sheet(&settings.name));
                }
            }
            merges.push(parsed);
        }

        let mut col_axes = BTreeMap::new();
        apply_column_spans(&mut col_axes, &settings.columns, &mut self.styles)?;

        let mut local_styles = BTreeMap::new();
        for (sname, st) in &settings.styles {
            let sid = self.styles.patch_xf(None, st)?;
            local_styles.insert(sname.clone(), sid);
        }

        let mut objects = settings.objects;
        for r in settings.rules {
            objects.push(XlsxObject::Rule(r));
        }

        let selected_range = self
            .sheet_ranges
            .get(&settings.name.to_lowercase())
            .copied();

        let spool = Spool::new(self.spool_config.clone())?;
        let state = StreamSheetState {
            id,
            name: settings.name,
            visibility: settings.visibility,
            part_name,
            layout: settings.layout.unwrap_or_default(),
            merges,
            col_axes,
            local_styles,
            objects,
            formula_groups: settings.formula_groups,
            links: BTreeMap::new(),
            notes: BTreeMap::new(),
            rows_spool: spool,
            next_row_num: 1,
            last_row_written: 0,
            used_range: None,
            pending_spans: Vec::new(),
            selected_range,
            has_dynamic_array: false,
            finished: false,
        };
        self.tabs.push(StreamTabEntry::Worksheet(Box::new(state)));
        Ok(())
    }

    /// Declares a dedicated chart sheet in workbook tab order.
    pub fn declare_chart_sheet(&mut self, desc: XlsxStreamChartSheet) -> XlsxResult<()> {
        validate_sheet_name(&desc.name)?;
        if self
            .tabs
            .iter()
            .any(|t| sheet_names_eq(t.name(), &desc.name))
        {
            return Err(XlsxError::value(format!(
                "duplicate sheet declaration {:?}",
                desc.name
            )));
        }
        validate_chart(&desc.chart)?;
        let id = self.next_sheet_id;
        self.next_sheet_id += 1;
        let part_name = PartName::parse(&format!("/xl/chartsheets/sheet{}.xml", self.next_cs_num))?;
        self.next_cs_num += 1;
        self.tabs.push(StreamTabEntry::ChartSheet {
            id,
            name: desc.name,
            visibility: desc.visibility,
            part_name,
            chart: Box::new(desc.chart),
        });
        Ok(())
    }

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
        for (gap_r, cols) in materialized_gap_rows {
            if ws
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

    /// Returns the last written 1-based row number on `sheet_name` (`0` for an empty sheet).
    pub fn last_row_of(&self, sheet_name: &str) -> XlsxResult<u32> {
        for tab in &self.tabs {
            if sheet_names_eq(tab.name(), sheet_name)
                && let StreamTabEntry::Worksheet(ws) = tab
            {
                return Ok(ws.last_row_written);
            }
        }
        Err(XlsxError::lookup(
            RequestedKey::Name(sheet_name.to_owned()),
            self.tabs.iter().map(|t| t.name().to_owned()).collect(),
            format!("worksheet {sheet_name:?} not found"),
        ))
    }

    /// Applies trailing `XlsxSheetEnd` metadata returned by a sheet's `finish(lastRow)` callback.
    pub fn finish_sheet(&mut self, sheet_name: &str, end: XlsxSheetEnd) -> XlsxResult<()> {
        let Some(pos) = self
            .tabs
            .iter()
            .position(|t| sheet_names_eq(t.name(), sheet_name))
        else {
            return Err(XlsxError::lookup(
                RequestedKey::Name(sheet_name.to_owned()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("worksheet {sheet_name:?} not found"),
            ));
        };

        let StreamTabEntry::Worksheet(ws) = &mut self.tabs[pos] else {
            return Ok(());
        };

        // Check conflict between `end.auto_filter` shorthand and `end.layout.auto_filter`
        if let Some(af_short) = &end.auto_filter
            && let Some(lay) = &end.layout
            && let Some(Some(lay_af)) = &lay.auto_filter
            && af_short != lay_af
        {
            return Err(XlsxError::value(
                "conflicting autoFilter shorthand and layout.autoFilter in sheet finalizer",
            )
            .with_sheet(&ws.name));
        }

        // Apply trailing column spans (patching on top of starting columns)
        if let Some(cols) = &end.columns {
            apply_column_spans(&mut ws.col_axes, cols, &mut self.styles)?;
        }

        // Apply trailing layout patch
        if let Some(lay) = &end.layout {
            patch_stream_layout(&mut ws.layout, lay)?;
        }
        if let Some(af) = &end.auto_filter {
            CellRange::parse_a1(af)?;
            ws.layout.auto_filter = Some(Some(af.clone()));
            ws.layout.filter = Some(XlsxFilter {
                range: af.clone(),
                columns: None,
                sort: None,
            });
        }

        if let Some(rules) = end.rules {
            for r in rules {
                CellRange::parse_sqref(&r.range)?;
                ws.objects.push(XlsxObject::Rule(r));
            }
        }
        if let Some(objs) = end.objects {
            for o in objs {
                if let XlsxObject::Chart(c) = &o {
                    validate_chart(c)?;
                }
                ws.objects.push(o);
            }
        }
        if let Some(fgs) = end.formula_groups {
            for fg in fgs {
                let m = CellCoord::parse_a1(&fg.master)?;
                let r = CellRange::parse_a1(&fg.range)?;
                if !r.contains(m) {
                    return Err(XlsxError::value(format!(
                        "formulaGroup master {} outside range {}",
                        fg.master, fg.range
                    ))
                    .with_sheet(&ws.name));
                }
                // Check duplicates (idempotent if identical, error if conflicting)
                if let Some(existing) = ws
                    .formula_groups
                    .iter()
                    .find(|e| e.master == fg.master && e.range == fg.range)
                {
                    if existing != &fg {
                        return Err(XlsxError::value(format!(
                            "conflicting formulaGroup at {}",
                            fg.master
                        ))
                        .with_sheet(&ws.name));
                    }
                } else {
                    ws.formula_groups.push(fg);
                }
            }
        }

        // Flush any remaining pending spanBorders: 'copy' rows beyond last_row_written
        let remaining_spans = ws.pending_spans.clone();
        let mut extra_rows: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for (span_range, copy_bid_opt) in remaining_spans {
            if let Some(bid) = copy_bid_opt {
                for r in
                    (ws.last_row_written + 1).max(span_range.start.row + 1)..=span_range.end.row
                {
                    for c in span_range.start.col..=span_range.end.col {
                        extra_rows.entry(r).or_default().push((c, bid));
                    }
                }
            }
        }
        for (r, cols) in extra_rows {
            let mut w = XmlWriter::new(&mut ws.rows_spool);
            let mut r_el = w.start_element("row")?;
            r_el.attr("r", &r.to_string())?;
            r_el.finish()?;
            for (c, bid) in cols {
                let coord = CellCoord { row: r, col: c };
                let sid = self.styles.apply_border_id(None, bid);
                let mut c_el = w.start_element("c")?;
                c_el.attr("r", &coord.to_a1())?;
                c_el.attr("s", &sid.to_string())?;
                c_el.finish_empty()?;
            }
            w.end_element("row")?;
            ws.last_row_written = ws.last_row_written.max(r);
        }

        ws.finished = true;

        // Merge late defined names with idempotency / conflict checking
        if let Some(dns) = end.defined_names {
            for dn in dns {
                let norm = XlsxDefinedName {
                    formula: dn
                        .formula
                        .strip_prefix('=')
                        .unwrap_or(&dn.formula)
                        .to_owned(),
                    hidden: Some(dn.hidden.unwrap_or(false)),
                    ..dn
                };
                if let Some(existing) = self.defined_names.iter().find(|e| {
                    e.name.eq_ignore_ascii_case(&norm.name)
                        && match (&e.sheet, &norm.sheet) {
                            (None, None) => true,
                            (Some(a), Some(b)) => sheet_names_eq(a, b),
                            _ => false,
                        }
                }) {
                    let ex_hidden = existing.hidden.unwrap_or(false);
                    let new_hidden = norm.hidden.unwrap_or(false);
                    if existing.formula != norm.formula
                        || existing.comment != norm.comment
                        || ex_hidden != new_hidden
                    {
                        return Err(XlsxError::value(format!(
                            "conflicting defined name {:?} returned from sheet finalizer",
                            norm.name
                        )));
                    }
                } else {
                    self.defined_names.push(norm);
                }
            }
        }

        Ok(())
    }

    /// Finalizes all spooled sheets, validates cross-sheet metadata, and writes the complete
    /// XLSX package into `writer` using [`PackageBuilder`].
    pub fn finish_into_writer<W: Write>(mut self, writer: W) -> XlsxResult<W> {
        if self.tabs.is_empty() {
            return Err(XlsxError::value(
                "cannot publish a workbook with no worksheets or tabs",
            ));
        }
        let has_visible = self
            .tabs
            .iter()
            .any(|t| t.visibility() == SheetVisibility::Visible);
        if !has_visible {
            return Err(XlsxError::value(
                "publishing a workbook requires at least one visible tab",
            ));
        }

        // Validate activeTab & selectedTabs
        let active_tab_idx = if let Some(at) = &self.options.active_tab {
            let Some(idx) = self.tabs.iter().position(|t| t.name() == at) else {
                return Err(XlsxError::lookup(
                    RequestedKey::Name(at.clone()),
                    self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                    format!("activeTab {at:?} not found"),
                ));
            };
            if self.tabs[idx].visibility() != SheetVisibility::Visible {
                return Err(XlsxError::value(format!(
                    "activeTab {at:?} must be visible"
                )));
            }
            idx
        } else {
            self.tabs
                .iter()
                .position(|t| t.visibility() == SheetVisibility::Visible)
                .unwrap_or(0)
        };

        // Validate defined name sheet scopes
        let tab_names: Vec<String> = self.tabs.iter().map(|t| t.name().to_owned()).collect();
        for dn in &self.defined_names {
            if let Some(sh) = &dn.sheet
                && !tab_names.iter().any(|t| sheet_names_eq(t, sh))
            {
                return Err(XlsxError::lookup(
                    RequestedKey::Name(sh.clone()),
                    tab_names.clone(),
                    format!("defined name {:?} targets missing sheet {sh:?}", dn.name),
                ));
            }
        }

        // Validate linked custom properties against final defined names
        if let Some(cp_map) = &self.options.custom_properties {
            for (pname, pval) in cp_map {
                if let XlsxCustomPropValue::Linked { link_target, .. } = pval {
                    let count = self
                        .defined_names
                        .iter()
                        .filter(|d| d.name.eq_ignore_ascii_case(link_target))
                        .count();
                    if count != 1 {
                        return Err(XlsxError::lookup(
                            RequestedKey::Name(link_target.clone()),
                            self.defined_names.iter().map(|d| d.name.clone()).collect(),
                            format!(
                                "linked custom property {pname:?} references missing or ambiguous defined name {link_target:?}"
                            ),
                        ));
                    }
                }
            }
        }

        // Validate unique table names across workbook
        let mut seen_tables = BTreeSet::new();
        for tab in &self.tabs {
            if let StreamTabEntry::Worksheet(ws) = tab {
                for obj in &ws.objects {
                    if let XlsxObject::Table(t) = obj
                        && !seen_tables.insert(t.name.to_ascii_lowercase())
                    {
                        return Err(XlsxError::value(format!(
                            "duplicate table name {:?}",
                            t.name
                        )));
                    }
                }
            }
        }

        let dialect = Dialect::Transitional;
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
        let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);
        let xdr_ns = ns::uri_for_dialect(SPREADSHEET_DRAWING, dialect);
        let a_ns = ns::uri_for_dialect(DRAWINGML, dialect);
        let c_ns = ns::uri_for_dialect(CHART, dialect);

        let mut pkg = PackageBuilder::new(writer, dialect, self.zip_opts.clone())?;
        let wb_part = PartName::parse("/xl/workbook.xml")?;
        pkg.package_rels_mut().add(
            rel_type::OFFICE_DOCUMENT,
            wb_part.relative_to(None),
            TargetMode::Internal,
        );

        let mut sheet_entries: Vec<(u32, String, SheetVisibility, String)> = Vec::new();
        let mut print_defined_names: Vec<(usize, String, String)> = Vec::new();
        let mut any_dynamic_array = false;
        let mut next_table_id = 1u32;
        let mut next_chart_num = 1u32;
        let mut next_drawing_num = 1u32;
        let mut next_comment_num = 1u32;
        let mut next_media_num = 1u32;

        let eff_selected_tabs: Vec<String> = if let Some(sel) = &self.options.selected_tabs {
            let mut out = Vec::with_capacity(sel.len());
            for name in sel {
                let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), name)) else {
                    return Err(XlsxError::lookup(
                        crate::xlsx::error::RequestedKey::Name(name.clone()),
                        self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                        format!("selected tab {name:?} not found"),
                    ));
                };
                out.push(tab.name().to_owned());
            }
            out
        } else if let Some(active) = &self.options.active_tab {
            vec![active.clone()]
        } else {
            self.tabs
                .first()
                .map(|t| vec![t.name().to_owned()])
                .unwrap_or_default()
        };

        // Emit each tab by streaming spooled rows straight into the ZIP entry!
        let tabs = std::mem::take(&mut self.tabs);
        for (tab_idx, tab) in tabs.into_iter().enumerate() {
            match tab {
                StreamTabEntry::Worksheet(mut ws) => {
                    // Filter/clip formula groups against `ws.selected_range` before metadata/range/emission
                    let active_formula_groups: Vec<XlsxFormulaGroup> =
                        if self.options.formulas == WriteFormulasMode::CachedValues {
                            Vec::new()
                        } else {
                            filter_formula_groups_for_range(
                                &ws.formula_groups,
                                ws.selected_range,
                                &ws.name,
                            )?
                        };

                    if self.options.formulas != WriteFormulasMode::CachedValues
                        && (ws.has_dynamic_array
                            || active_formula_groups.iter().any(|fg| fg.kind == "dynamic"))
                    {
                        ws.has_dynamic_array = true;
                        any_dynamic_array = true;
                    }

                    // 1. Emit tables, comments, drawings, images, text boxes
                    let mut table_rids = Vec::new();
                    let mut drawing_anchors = Vec::new();
                    let mut bg_picture_rid = None;
                    let dpart =
                        PartName::parse(&format!("/xl/drawings/drawing{next_drawing_num}.xml"))?;
                    let mut obj_id = 2u32;

                    for obj in &ws.objects {
                        match obj {
                            XlsxObject::Table(tbl) => {
                                if let Some(sr) = ws.selected_range {
                                    let tr = CellRange::parse_a1(&tbl.range)?;
                                    if !sr.contains_range(tr) {
                                        if tr.intersects(sr) {
                                            return Err(XlsxError::value(format!(
                                                "sheetRange {} partially intersects table {:?} ({})",
                                                sr.to_a1(),
                                                tbl.name,
                                                tbl.range
                                            ))
                                            .with_sheet(&ws.name));
                                        }
                                        continue;
                                    }
                                }
                                let mut t_write = tbl.clone();
                                if self.options.formulas == WriteFormulasMode::CachedValues {
                                    for c in &mut t_write.columns {
                                        c.formula = None;
                                        c.total_formula = None;
                                    }
                                }
                                let tdoc = build_table_xml(
                                    &t_write,
                                    next_table_id,
                                    &mut self.styles,
                                    dialect,
                                )?;
                                let tpart = PartName::parse(&format!(
                                    "/xl/tables/table{next_table_id}.xml"
                                ))?;
                                next_table_id += 1;
                                pkg.write_part(&tpart, content_type::TABLE, &tdoc.to_bytes()?)?;
                                let rid = pkg.part_rels_mut(&ws.part_name).add(
                                    rel_type::TABLE,
                                    tpart.relative_to(Some(&ws.part_name)),
                                    TargetMode::Internal,
                                );
                                table_rids.push(rid);
                            }
                            XlsxObject::Chart(ch) => {
                                let cdoc = build_chart_xml(ch, dialect, None)?;
                                let cpart = PartName::parse(&format!(
                                    "/xl/charts/chart{next_chart_num}.xml"
                                ))?;
                                next_chart_num += 1;
                                pkg.write_part(&cpart, content_type::CHART, &cdoc.to_bytes()?)?;
                                let crid = pkg.part_rels_mut(&dpart).add(
                                    rel_type::CHART,
                                    cpart.relative_to(Some(&dpart)),
                                    TargetMode::Internal,
                                );
                                let gf = build_chart_frame_element(
                                    obj_id, &ch.name, &crid, xdr_ns, a_ns, c_ns, r_ns,
                                );
                                obj_id += 1;
                                drawing_anchors.push(wrap_in_anchor(&ch.anchor, gf, None, xdr_ns)?);
                            }
                            XlsxObject::Image(img) => {
                                if img.placement.as_deref() == Some("background") {
                                    let ext = image_extension_for_media_type(&img.media_type);
                                    let mpart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.{ext}"
                                    ))?;
                                    next_media_num += 1;
                                    pkg.write_part(&mpart, &img.media_type, &img.data)?;
                                    bg_picture_rid = Some(pkg.part_rels_mut(&ws.part_name).add(
                                        rel_type::IMAGE,
                                        mpart.relative_to(Some(&ws.part_name)),
                                        TargetMode::Internal,
                                    ));
                                    continue;
                                }
                                let (blip_rid, svg_rid) = if img.media_type == "image/svg+xml" {
                                    let fb =
                                        img.fallback_png.as_deref().unwrap_or(PLACEHOLDER_PNG_1X1);
                                    let ppart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.png"
                                    ))?;
                                    next_media_num += 1;
                                    pkg.write_part(&ppart, content_type::PNG, fb)?;
                                    let spart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.svg"
                                    ))?;
                                    next_media_num += 1;
                                    pkg.write_part(&spart, content_type::SVG, &img.data)?;
                                    let b = pkg.part_rels_mut(&dpart).add(
                                        rel_type::IMAGE,
                                        ppart.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    let s = pkg.part_rels_mut(&dpart).add(
                                        rel_type::IMAGE,
                                        spart.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    (b, Some(s))
                                } else {
                                    let ext = image_extension_for_media_type(&img.media_type);
                                    let mpart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.{ext}"
                                    ))?;
                                    next_media_num += 1;
                                    pkg.write_part(&mpart, &img.media_type, &img.data)?;
                                    let b = pkg.part_rels_mut(&dpart).add(
                                        rel_type::IMAGE,
                                        mpart.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    (b, None)
                                };
                                let link_rid = img.link.as_ref().and_then(|l| {
                                    register_drawing_link(pkg.part_rels_mut(&dpart), l, dialect)
                                });
                                let pic = build_picture_element(
                                    obj_id,
                                    img,
                                    &blip_rid,
                                    svg_rid.as_deref(),
                                    link_rid.as_deref(),
                                    xdr_ns,
                                    a_ns,
                                    r_ns,
                                );
                                obj_id += 1;
                                let intr = intrinsic_image_dimensions(&img.data, &img.media_type);
                                drawing_anchors.push(wrap_in_anchor(
                                    &img.anchor,
                                    pic,
                                    Some(intr),
                                    xdr_ns,
                                )?);
                            }
                            XlsxObject::TextBox(tb) => {
                                let link_rid = tb.link.as_ref().and_then(|l| {
                                    register_drawing_link(pkg.part_rels_mut(&dpart), l, dialect)
                                });
                                let sp = build_textbox_element(
                                    obj_id,
                                    tb,
                                    link_rid.as_deref(),
                                    xdr_ns,
                                    a_ns,
                                    r_ns,
                                )?;
                                obj_id += 1;
                                drawing_anchors.push(wrap_in_anchor(&tb.anchor, sp, None, xdr_ns)?);
                            }
                            _ => {}
                        }
                    }

                    let drawing_rid = if !drawing_anchors.is_empty() {
                        next_drawing_num += 1;
                        let mut droot =
                            XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "wsDr"));
                        droot.ensure_ns_decl(Some("xdr"), xdr_ns);
                        droot.ensure_ns_decl(Some("a"), a_ns);
                        droot.ensure_ns_decl(Some("r"), r_ns);
                        for anc in drawing_anchors {
                            droot.children.push(XmlNode::Element(anc));
                        }
                        pkg.write_part(
                            &dpart,
                            content_type::DRAWING,
                            &XmlDocument::new(droot).to_bytes()?,
                        )?;
                        Some(pkg.part_rels_mut(&ws.part_name).add(
                            rel_type::DRAWING,
                            dpart.relative_to(Some(&ws.part_name)),
                            TargetMode::Internal,
                        ))
                    } else {
                        None
                    };

                    let notes_vec: Vec<(CellCoord, &XlsxNote)> = ws
                        .notes
                        .iter()
                        .filter(|&(&c, _)| ws.selected_range.is_none_or(|sr| sr.contains(c)))
                        .map(|(&c, n)| (c, n))
                        .collect();
                    let vml_rid = if !notes_vec.is_empty() {
                        let cdoc = build_comments_xml(&notes_vec, dialect);
                        let cpart =
                            PartName::parse(&format!("/xl/comments{next_comment_num}.xml"))?;
                        let vpart = PartName::parse(&format!(
                            "/xl/drawings/vmlDrawing{next_comment_num}.vml"
                        ))?;
                        next_comment_num += 1;
                        pkg.write_part(&cpart, content_type::COMMENTS, &cdoc.to_bytes()?)?;
                        pkg.write_part(
                            &vpart,
                            content_type::VML_DRAWING,
                            &build_comments_vml(&notes_vec),
                        )?;
                        pkg.part_rels_mut(&ws.part_name).add(
                            rel_type::COMMENTS,
                            cpart.relative_to(Some(&ws.part_name)),
                            TargetMode::Internal,
                        );
                        Some(pkg.part_rels_mut(&ws.part_name).add(
                            rel_type::VML_DRAWING,
                            vpart.relative_to(Some(&ws.part_name)),
                            TargetMode::Internal,
                        ))
                    } else {
                        None
                    };

                    // Register hyperlinks on worksheet rels (filtered by selected_range)
                    let mut link_rids: Vec<(CellCoord, Option<String>, &XlsxLink)> = Vec::new();
                    for (&coord, link) in &ws.links {
                        if let Some(sr) = ws.selected_range
                            && !sr.contains(coord)
                        {
                            continue;
                        }
                        let rid = link.target.as_ref().map(|t| {
                            pkg.part_rels_mut(&ws.part_name).add(
                                rel_type::HYPERLINK,
                                t.clone(),
                                TargetMode::External,
                            )
                        });
                        link_rids.push((coord, rid, link));
                    }

                    // Collect print defined names
                    if let Some(areas) = &ws.layout.print_areas
                        && !areas.is_empty()
                    {
                        if ws.layout.print_area_encoding.as_deref() == Some("exceljs") {
                            for area in areas {
                                let f = format_print_area_formula(
                                    &ws.name,
                                    std::slice::from_ref(area),
                                )?;
                                print_defined_names.push((
                                    tab_idx,
                                    "_xlnm.Print_Area".to_owned(),
                                    f,
                                ));
                            }
                        } else {
                            let f = format_print_area_formula(&ws.name, areas)?;
                            print_defined_names.push((tab_idx, "_xlnm.Print_Area".to_owned(), f));
                        }
                    } else if let Some(Some(pa)) = &ws.layout.print_area {
                        let f = format_print_area_formula(&ws.name, std::slice::from_ref(pa))?;
                        print_defined_names.push((tab_idx, "_xlnm.Print_Area".to_owned(), f));
                    }
                    let rr = ws.layout.repeat_rows.as_ref().and_then(|o| o.as_deref());
                    let rc = ws.layout.repeat_columns.as_ref().and_then(|o| o.as_deref());
                    if let Some(pt_f) = format_print_titles_formula(&ws.name, rr, rc)? {
                        print_defined_names.push((tab_idx, "_xlnm.Print_Titles".to_owned(), pt_f));
                    }

                    // Expand used_range for active declared or finalizer formulaGroups
                    if !active_formula_groups.is_empty() {
                        for fg in &active_formula_groups {
                            if let Ok(fr) = CellRange::parse_a1(&fg.range) {
                                ws.used_range = Some(match ws.used_range {
                                    Some(u) => CellRange {
                                        start: CellCoord {
                                            row: u.start.row.min(fr.start.row),
                                            col: u.start.col.min(fr.start.col),
                                        },
                                        end: CellCoord {
                                            row: u.end.row.max(fr.end.row),
                                            col: u.end.col.max(fr.end.col),
                                        },
                                    },
                                    None => fr,
                                });
                            }
                        }
                    }

                    // Build worksheet header (before `<sheetData>`) and trailer (after `</sheetData>`),
                    // then stream `<sheetData>` directly from `ws.rows_spool` into the ZIP entry!
                    let tab_selected = eff_selected_tabs
                        .iter()
                        .any(|s| sheet_names_eq(s, &ws.name));
                    let header_bytes = build_stream_sheet_header(&ws, tab_selected, s_ns, r_ns)?;
                    let trailer_bytes = build_stream_sheet_trailer(
                        &ws,
                        &mut self.styles,
                        &link_rids,
                        drawing_rid.as_deref(),
                        vml_rid.as_deref(),
                        bg_picture_rid.as_deref(),
                        &table_rids,
                        s_ns,
                        r_ns,
                    )?;

                    let mut spool_reader = ws.rows_spool.into_reader()?;
                    let mut entry = pkg.begin_part(&ws.part_name, content_type::WORKSHEET)?;
                    entry.write_all(&header_bytes)?;
                    entry.write_all(b"<sheetData>")?;
                    if active_formula_groups.is_empty() {
                        std::io::copy(&mut spool_reader, &mut entry)?;
                    } else if ws.last_row_written == 0 {
                        write_standalone_formula_groups(&mut entry, &active_formula_groups)?;
                    } else {
                        merge_spool_with_formula_groups(
                            spool_reader,
                            &mut entry,
                            &active_formula_groups,
                            &self.sst,
                        )?;
                    }
                    entry.write_all(b"</sheetData>")?;
                    entry.write_all(&trailer_bytes)?;
                    entry.write_all(b"</worksheet>")?;
                    entry.finish()?;

                    let rid = pkg.part_rels_mut(&wb_part).add(
                        rel_type::WORKSHEET,
                        ws.part_name.relative_to(Some(&wb_part)),
                        TargetMode::Internal,
                    );
                    sheet_entries.push((ws.id, ws.name, ws.visibility, rid));
                }
                StreamTabEntry::ChartSheet {
                    id,
                    name,
                    visibility,
                    part_name,
                    chart,
                } => {
                    let cdoc = build_chart_xml(&chart, dialect, None)?;
                    let cpart = PartName::parse(&format!("/xl/charts/chart{next_chart_num}.xml"))?;
                    next_chart_num += 1;
                    pkg.write_part(&cpart, content_type::CHART, &cdoc.to_bytes()?)?;

                    let dpart =
                        PartName::parse(&format!("/xl/drawings/drawing{next_drawing_num}.xml"))?;
                    next_drawing_num += 1;
                    let crid = pkg.part_rels_mut(&dpart).add(
                        rel_type::CHART,
                        cpart.relative_to(Some(&dpart)),
                        TargetMode::Internal,
                    );
                    let mut droot = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "wsDr"));
                    droot.ensure_ns_decl(Some("xdr"), xdr_ns);
                    droot.ensure_ns_decl(Some("a"), a_ns);
                    droot.ensure_ns_decl(Some("r"), r_ns);
                    let gf =
                        build_chart_frame_element(2, &chart.name, &crid, xdr_ns, a_ns, c_ns, r_ns);
                    droot.children.push(XmlNode::Element(wrap_in_anchor(
                        &XlsxAnchorSpec::Range("A1:J20".to_owned()),
                        gf,
                        None,
                        xdr_ns,
                    )?));
                    pkg.write_part(
                        &dpart,
                        content_type::DRAWING,
                        &XmlDocument::new(droot).to_bytes()?,
                    )?;

                    let drid = pkg.part_rels_mut(&part_name).add(
                        rel_type::DRAWING,
                        dpart.relative_to(Some(&part_name)),
                        TargetMode::Internal,
                    );
                    let cs_selected_attr =
                        if eff_selected_tabs.iter().any(|s| sheet_names_eq(s, &name)) {
                            r#" tabSelected="1""#
                        } else {
                            ""
                        };
                    let cs_xml = format!(
                        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><chartsheet xmlns="{s_ns}" xmlns:r="{r_ns}"><sheetViews><sheetView{cs_selected_attr} workbookViewId="0"/></sheetViews><drawing r:id="{drid}"/></chartsheet>"#
                    );
                    pkg.write_part(&part_name, content_type::CHARTSHEET, cs_xml.as_bytes())?;

                    let rid = pkg.part_rels_mut(&wb_part).add(
                        rel_type::CHARTSHEET,
                        part_name.relative_to(Some(&wb_part)),
                        TargetMode::Internal,
                    );
                    sheet_entries.push((id, name, visibility, rid));
                }
            }
        }

        // Write `xl/styles.xml`
        let styles_part = PartName::parse("/xl/styles.xml")?;
        let styles_bytes = self.styles.to_xml_document(dialect).to_bytes()?;
        pkg.write_part(&styles_part, content_type::STYLES, &styles_bytes)?;
        pkg.part_rels_mut(&wb_part).add(
            rel_type::STYLES,
            styles_part.relative_to(Some(&wb_part)),
            TargetMode::Internal,
        );

        // Write `xl/sharedStrings.xml` if populated
        if !self.sst.is_empty() {
            let sst_part = PartName::parse("/xl/sharedStrings.xml")?;
            let sst_bytes = self.sst.to_bytes(dialect)?;
            pkg.write_part(&sst_part, content_type::SHARED_STRINGS, &sst_bytes)?;
            pkg.part_rels_mut(&wb_part).add(
                rel_type::SHARED_STRINGS,
                sst_part.relative_to(Some(&wb_part)),
                TargetMode::Internal,
            );
        }

        // Write theme if supplied
        if let Some(theme_bytes) = &self.options.theme {
            let tpart = PartName::parse("/xl/theme/theme1.xml")?;
            pkg.write_part(&tpart, content_type::THEME, theme_bytes)?;
            pkg.part_rels_mut(&wb_part).add(
                rel_type::THEME,
                tpart.relative_to(Some(&wb_part)),
                TargetMode::Internal,
            );
        }

        // Write `xl/metadata.xml` if dynamic arrays emitted
        if any_dynamic_array {
            let mpart = PartName::parse("/xl/metadata.xml")?;
            pkg.write_part(
                &mpart,
                content_type::METADATA,
                &build_dynamic_array_metadata_xml(dialect),
            )?;
            pkg.part_rels_mut(&wb_part).add(
                rel_type::METADATA,
                mpart.relative_to(Some(&wb_part)),
                TargetMode::Internal,
            );
        }

        // Write `xl/workbook.xml`
        let wb_bytes = build_stream_workbook_xml(
            dialect,
            self.date_system,
            &self.options,
            active_tab_idx,
            &sheet_entries,
            &self.defined_names,
            &print_defined_names,
            &tab_names,
        )?;
        pkg.write_part(&wb_part, content_type::WORKBOOK, &wb_bytes)?;

        // Write document properties
        let base_core = self.options.properties.clone().unwrap_or_default();
        let base_ext = self.options.extended_properties.clone().unwrap_or_default();
        let (core_ooxml, mut ext_ooxml) = split_core_and_ext(&base_core, &base_ext);
        if !core_ooxml.is_empty() {
            let p = PartName::parse("/docProps/core.xml")?;
            pkg.write_part(&p, content_type::CORE_PROPERTIES, &core_ooxml.to_bytes()?)?;
            pkg.package_rels_mut().add(
                rel_type::CORE_PROPERTIES,
                p.relative_to(None),
                TargetMode::Internal,
            );
        }
        if ext_ooxml.is_empty() {
            ext_ooxml.application = Some("anyfiles".to_owned());
        }
        {
            let p = PartName::parse("/docProps/app.xml")?;
            pkg.write_part(
                &p,
                content_type::EXTENDED_PROPERTIES,
                &ext_ooxml.to_bytes(dialect)?,
            )?;
            pkg.package_rels_mut().add(
                rel_type::EXTENDED_PROPERTIES,
                p.relative_to(None),
                TargetMode::Internal,
            );
        }
        if let Some(cp_map) = &self.options.custom_properties
            && !cp_map.is_empty()
        {
            let p = PartName::parse("/docProps/custom.xml")?;
            let cp = map_to_ooxml_custom(cp_map);
            pkg.write_part(&p, content_type::CUSTOM_PROPERTIES, &cp.to_bytes(dialect)?)?;
            pkg.package_rels_mut().add(
                rel_type::CUSTOM_PROPERTIES,
                p.relative_to(None),
                TargetMode::Internal,
            );
        }

        Ok(pkg.finish()?)
    }
}

fn unwrap_number_token(val: XlsxValue) -> (XlsxValue, Option<String>) {
    match val {
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            let n = tok.number_text.parse::<f64>().unwrap_or(0.0);
            (
                XlsxValue::Scalar(XlsxScalar::Number(n)),
                Some(tok.number_text),
            )
        }
        other => (other, None),
    }
}

fn resolve_stream_cell_style(
    style_name: Option<&str>,
    inline_style: Option<&crate::xlsx::types::XlsxStyle>,
    auto_style: Option<&crate::xlsx::types::XlsxStyle>,
    local_styles: &BTreeMap<String, u32>,
    styles: &mut StyleSheet,
) -> XlsxResult<Option<u32>> {
    let mut sid = if let Some(name) = style_name {
        if let Some(&local_id) = local_styles.get(name) {
            Some(local_id)
        } else {
            Some(styles.xf_for_named_style(name)?)
        }
    } else {
        None
    };
    if let Some(ast) = auto_style {
        sid = Some(styles.patch_xf(sid, ast)?);
    }
    if let Some(ist) = inline_style {
        sid = Some(styles.patch_xf(sid, ist)?);
    }
    Ok(sid)
}

#[allow(clippy::too_many_arguments)]
fn write_stream_cell<W: Write>(
    w: &mut XmlWriter<W>,
    coord: CellCoord,
    sheet_name: &str,
    val: &XlsxValue,
    style_id: Option<u32>,
    default_date_format: Option<&str>,
    raw_num: Option<&str>,
    is_stub: bool,
    date_system: DateSystem,
    string_storage: StringStorage,
    date_storage: DateStorage,
    sst: &mut SharedStringTable,
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<()> {
    // Normalize native temporal variants up front before emitting `<c>` attributes so
    // an unstyled cell can receive a temporal number format XF before `s="..."` is written.
    let normalized_val: std::borrow::Cow<'_, XlsxValue> = match val {
        XlsxValue::Scalar(XlsxScalar::InvalidNativeDate) => {
            return Err(
                XlsxError::value("cannot serialize invalid native Date(NaN)")
                    .with_cell(sheet_name, coord.to_a1()),
            );
        }
        XlsxValue::Scalar(
            sc @ (XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)),
        ) => {
            let t = crate::xlsx::worksheet::native_temporal_to_xlsx_temporal(sc, date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                .expect("matched native temporal variant");
            std::borrow::Cow::Owned(XlsxValue::Scalar(XlsxScalar::Temporal(t)))
        }
        other => std::borrow::Cow::Borrowed(other),
    };

    let (nf_id, custom) = style_id
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let style_temporal = classify_temporal_format(Some(nf_id), custom, None);

    let mut effective_style_id = style_id;
    if let XlsxValue::Scalar(XlsxScalar::Temporal(t)) = normalized_val.as_ref() {
        let will_emit_iso = date_storage == DateStorage::Iso
            && format_serial_as_iso(t.serial, t.kind, date_system).is_some();
        if !will_emit_iso && style_temporal.is_none() {
            let mask = default_date_format
                .filter(|m| classify_temporal_format(None, Some(m), None) == Some(t.kind))
                .unwrap_or_else(|| crate::xlsx::numfmt::default_format_for_temporal(t.kind));
            effective_style_id = Some(styles.patch_xf(
                effective_style_id,
                &crate::xlsx::types::XlsxStyle {
                    number_format: Some(mask.to_owned()),
                    ..crate::xlsx::types::XlsxStyle::default()
                },
            )?);
        }
    }

    let mut c = w.start_element("c")?;
    c.attr("r", &coord.to_a1())?;
    if let Some(sid) = effective_style_id {
        c.attr("s", &sid.to_string())?;
    }

    match normalized_val.as_ref() {
        XlsxValue::Scalar(XlsxScalar::Null) => {
            let _ = is_stub;
            c.finish_empty()?;
        }
        XlsxValue::Scalar(XlsxScalar::String(s)) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_plain(s);
                c.attr("t", "s")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&idx.to_string())?;
                w.end_element("v")?;
                w.end_element("c")?;
            }
            StringStorage::Inline => {
                c.attr("t", "inlineStr")?;
                c.finish()?;
                w.start_element("is")?.finish()?;
                write_t_element(w, s)?;
                w.end_element("is")?;
                w.end_element("c")?;
            }
        },
        XlsxValue::RichText(runs) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_rich(runs);
                c.attr("t", "s")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&idx.to_string())?;
                w.end_element("v")?;
                w.end_element("c")?;
            }
            StringStorage::Inline => {
                c.attr("t", "inlineStr")?;
                c.finish()?;
                w.start_element("is")?.finish()?;
                write_rich_runs_xml(w, runs, s_ns)?;
                w.end_element("is")?;
                w.end_element("c")?;
            }
        },
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
            c.attr("t", "b")?;
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(if *b { "1" } else { "0" })?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Error(e)) => {
            c.attr("t", "e")?;
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&e.error)?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            if let Some(tk) = style_temporal
                && date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(*n, tk, date_system)
            {
                c.attr("t", "d")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&iso)?;
                w.end_element("v")?;
                w.end_element("c")?;
                return Ok(());
            }
            c.finish()?;
            w.start_element("v")?.finish()?;
            if let Some(rn) = raw_num {
                w.write_text(rn)?;
            } else {
                w.write_text(&format_shortest_f64(*n))?;
            }
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            if date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(t.serial, t.kind, date_system)
            {
                c.attr("t", "d")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&iso)?;
                w.end_element("v")?;
                w.end_element("c")?;
                return Ok(());
            }
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&format_shortest_f64(t.serial))?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Formula(f) => {
            if f.kind == XlsxFormulaKind::Dynamic {
                c.attr("cm", "1")?;
            }
            let cached_type = f.cached.as_deref().and_then(|sc| match sc {
                XlsxScalar::String(_) => Some("str"),
                XlsxScalar::Bool(_) => Some("b"),
                XlsxScalar::Error(_) => Some("e"),
                _ => None,
            });
            if let Some(ct) = cached_type {
                c.attr("t", ct)?;
            }
            c.finish()?;
            let mut f_el = w.start_element("f")?;
            if f.kind == XlsxFormulaKind::Array || f.kind == XlsxFormulaKind::Dynamic {
                f_el.attr("t", "array")?;
                f_el.attr("ref", f.range.as_deref().unwrap_or(&coord.to_a1()))?;
            }
            f_el.finish()?;
            w.write_text(&f.formula)?;
            w.end_element("f")?;
            if let Some(sc) = f.cached.as_deref() {
                match sc {
                    XlsxScalar::Null => {}
                    XlsxScalar::String(s) => {
                        let esc = escape_excel_xstring(s);
                        let mut v = w.start_element("v")?;
                        if needs_xml_space_preserve(&esc) {
                            v.attr("xml:space", "preserve")?;
                        }
                        v.finish()?;
                        w.write_text(&esc)?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Bool(b) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(if *b { "1" } else { "0" })?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Error(e) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&e.error)?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Number(n) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(*n))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Temporal(t) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(t.serial))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::NativeDateMillis(_)
                    | XlsxScalar::NativeDateTime { .. }
                    | XlsxScalar::NativeDurationMicros(_) => {
                        let t = crate::xlsx::worksheet::native_temporal_to_xlsx_temporal(
                            sc,
                            date_system,
                        )
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        .expect("matched native temporal variant");
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(t.serial))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::InvalidNativeDate => {
                        return Err(XlsxError::value(
                            "cannot serialize invalid native Date(NaN) in formula cache",
                        )
                        .with_cell(sheet_name, coord.to_a1()));
                    }
                    XlsxScalar::NumberToken(tok) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&tok.number_text)?;
                        w.end_element("v")?;
                    }
                }
            }
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&tok.number_text)?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(
            XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)
            | XlsxScalar::InvalidNativeDate,
        ) => unreachable!("native temporal variants normalized above"),
    }
    Ok(())
}

fn apply_column_spans(
    col_axes: &mut BTreeMap<u32, ColAxisData>,
    spans: &[XlsxColumnSpan],
    styles: &mut StyleSheet,
) -> XlsxResult<()> {
    for span in spans {
        if span.first == 0 || span.last < span.first || span.last > MAX_COL {
            return Err(XlsxError::value(format!(
                "invalid column span {}..={}",
                span.first, span.last
            )));
        }
        let sid = match &span.layout.style {
            Some(st) => Some(styles.patch_xf(None, st)?),
            None => None,
        };
        let width_chars = span
            .layout
            .size
            .or_else(|| span.layout.pixels.map(|px| ((px - 5.0) / 7.0).max(0.0)));
        for c in span.first..=span.last {
            let entry = col_axes.entry(c).or_default();
            if let Some(w) = width_chars {
                entry.width = Some(w);
            }
            if let Some(h) = span.layout.hidden {
                entry.hidden = Some(h);
            }
            if let Some(ol) = span.layout.outline_level {
                entry.outline_level = Some(ol);
            }
            if let Some(col) = span.layout.collapsed {
                entry.collapsed = Some(col);
            }
            if let Some(s) = sid {
                entry.style_id = Some(s);
            }
        }
    }
    Ok(())
}

fn patch_stream_layout(base: &mut XlsxLayout, patch: &XlsxLayout) -> XlsxResult<()> {
    // Reuse Worksheet::set_layout validation logic by creating a lightweight temporary worksheet!
    let mut tmp = crate::xlsx::worksheet::Worksheet::new(
        0,
        "tmp".to_owned(),
        PartName::parse("/xl/worksheets/sheet1.xml").expect("valid"),
    );
    tmp.layout = base.clone();
    tmp.set_layout(patch)?;
    *base = tmp.layout;
    Ok(())
}

fn build_stream_sheet_header(
    ws: &StreamSheetState,
    tab_selected: bool,
    s_ns: &str,
    r_ns: &str,
) -> XlsxResult<Vec<u8>> {
    let mut buf = Vec::new();
    let mut w = XmlWriter::new(&mut buf);
    w.write_xml_decl(Some(true))?;
    let mut root = w.start_element("worksheet")?;
    root.ns(None, s_ns)?;
    root.ns(Some("r"), r_ns)?;
    root.finish()?;

    let has_fit = ws.layout.fit_width.is_some() || ws.layout.fit_height.is_some();
    if ws.layout.tab_color.is_some()
        || ws.layout.summary_below.is_some()
        || ws.layout.summary_right.is_some()
        || has_fit
    {
        w.start_element("sheetPr")?.finish()?;
        if let Some(tc) = &ws.layout.tab_color
            && let Ok(norm) = crate::xlsx::styles::normalize_color_token(tc)
        {
            let el = crate::xlsx::styles::build_color_element("tabColor", s_ns, &norm);
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
        }
        if ws.layout.summary_below.is_some() || ws.layout.summary_right.is_some() {
            let mut op = w.start_element("outlinePr")?;
            if let Some(sb) = ws.layout.summary_below {
                op.attr("summaryBelow", if sb { "1" } else { "0" })?;
            }
            if let Some(sr) = ws.layout.summary_right {
                op.attr("summaryRight", if sr { "1" } else { "0" })?;
            }
            op.finish_empty()?;
        }
        if has_fit {
            let mut psp = w.start_element("pageSetUpPr")?;
            psp.attr("fitToPage", "1")?;
            psp.finish_empty()?;
        }
        w.end_element("sheetPr")?;
    }

    if let Some(dim) = ws.selected_range.or(ws.used_range) {
        let mut d = w.start_element("dimension")?;
        d.attr("ref", &dim.to_a1())?;
        d.finish_empty()?;
    }

    // <sheetViews>
    w.start_element("sheetViews")?.finish()?;
    let mut sv = w.start_element("sheetView")?;
    if tab_selected {
        sv.attr("tabSelected", "1")?;
    }
    sv.attr("workbookViewId", "0")?;
    if let Some(gl) = ws.layout.grid_lines {
        sv.attr("showGridLines", if gl { "1" } else { "0" })?;
    }
    if let Some(v) = &ws.layout.view {
        if let Some(m) = &v.mode {
            sv.attr("view", m)?;
        }
        if let Some(sh) = v.show_headings {
            sv.attr("showRowColHeaders", if sh { "1" } else { "0" })?;
        }
        if let Some(sr) = v.show_ruler {
            sv.attr("showRuler", if sr { "1" } else { "0" })?;
        }
        if let Some(sz) = v.show_zeros {
            sv.attr("showZeros", if sz { "1" } else { "0" })?;
        }
        if let Some(z) = v.zoom {
            sv.attr("zoomScale", &(z.round() as u32).to_string())?;
        }
        if let Some(rtl) = v.right_to_left {
            sv.attr("rightToLeft", if rtl { "1" } else { "0" })?;
        }
    }
    let fr = ws.layout.freeze_rows.unwrap_or(0);
    let fc = ws.layout.freeze_columns.unwrap_or(0);
    if fr > 0 || fc > 0 {
        sv.finish()?;
        let mut pane = w.start_element("pane")?;
        if fc > 0 {
            pane.attr("xSplit", &fc.to_string())?;
        }
        if fr > 0 {
            pane.attr("ySplit", &fr.to_string())?;
        }
        pane.attr(
            "topLeftCell",
            &CellCoord {
                row: fr + 1,
                col: fc + 1,
            }
            .to_a1(),
        )?;
        pane.attr("state", "frozen")?;
        pane.finish_empty()?;
        w.end_element("sheetView")?;
    } else {
        sv.finish_empty()?;
    }
    w.end_element("sheetViews")?;

    // <sheetFormatPr>
    let mut sfp = w.start_element("sheetFormatPr")?;
    sfp.attr(
        "defaultRowHeight",
        &ws.layout.default_row_height.unwrap_or(15.0).to_string(),
    )?;
    if let Some(dcw) = ws.layout.default_column_width {
        sfp.attr("defaultColWidth", &dcw.to_string())?;
    }
    if ws.layout.default_rows_hidden == Some(true) {
        sfp.attr("zeroHeight", "1")?;
    }
    sfp.finish_empty()?;

    // <cols>
    if !ws.col_axes.is_empty() {
        w.start_element("cols")?.finish()?;
        for (&c, ax) in &ws.col_axes {
            let mut cel = w.start_element("col")?;
            cel.attr("min", &c.to_string())?;
            cel.attr("max", &c.to_string())?;
            if let Some(width) = ax.width {
                cel.attr("width", &width.to_string())?;
                cel.attr("customWidth", "1")?;
            }
            if ax.hidden == Some(true) {
                cel.attr("hidden", "1")?;
            }
            if let Some(ol) = ax.outline_level
                && ol > 0
            {
                cel.attr("outlineLevel", &ol.to_string())?;
            }
            if ax.collapsed == Some(true) {
                cel.attr("collapsed", "1")?;
            }
            if let Some(sid) = ax.style_id {
                cel.attr("style", &sid.to_string())?;
            }
            cel.finish_empty()?;
        }
        w.end_element("cols")?;
    }

    Ok(buf)
}

#[allow(clippy::too_many_arguments)]
fn build_stream_sheet_trailer(
    ws: &StreamSheetState,
    styles: &mut StyleSheet,
    link_rids: &[(CellCoord, Option<String>, &XlsxLink)],
    drawing_rid: Option<&str>,
    vml_rid: Option<&str>,
    bg_picture_rid: Option<&str>,
    table_rids: &[String],
    s_ns: &str,
    r_ns: &str,
) -> XlsxResult<Vec<u8>> {
    let mut buf = Vec::new();
    let mut w = XmlWriter::new(&mut buf);

    if let Some(Some(prot)) = &ws.layout.protection {
        let el = build_sheet_protection_element(prot, s_ns);
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
        if let Some(ers) = &prot.editable_ranges
            && !ers.is_empty()
        {
            w.start_element("protectedRanges")?.finish()?;
            for er in ers {
                let mut r_el = w.start_element("protectedRange")?;
                r_el.attr("name", &er.name)?;
                r_el.attr("sqref", &er.range)?;
                r_el.finish_empty()?;
            }
            w.end_element("protectedRanges")?;
        }
    }

    if let Some(af) = &ws.layout.filter {
        let el = build_autofilter_element(af, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
    } else if let Some(Some(r)) = &ws.layout.auto_filter {
        let f = XlsxFilter {
            range: r.clone(),
            columns: None,
            sort: None,
        };
        let el = build_autofilter_element(&f, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
    }

    if !ws.merges.is_empty() {
        let mut mcs = w.start_element("mergeCells")?;
        mcs.attr("count", &ws.merges.len().to_string())?;
        mcs.finish()?;
        for m in &ws.merges {
            let mut mc = w.start_element("mergeCell")?;
            mc.attr("ref", &m.to_a1())?;
            mc.finish_empty()?;
        }
        w.end_element("mergeCells")?;
    }

    let mut ext_children = Vec::new();
    let cf_rules: Vec<&XlsxRule> = ws
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) if r.kind == "conditionalFormat" => Some(r),
            _ => None,
        })
        .collect();
    if !cf_rules.is_empty() {
        let (cfs, x14_cf) = build_conditional_formattings(&cf_rules, styles, s_ns)?;
        for cf in cfs {
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &cf)?;
        }
        if let Some(ext) = x14_cf {
            ext_children.push(ext);
        }
    }

    let dv_rules: Vec<&XlsxRule> = ws
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) if r.kind == "validation" => Some(r),
            _ => None,
        })
        .collect();
    if !dv_rules.is_empty() {
        let dvs = build_data_validations(&dv_rules, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &dvs)?;
    }

    if !link_rids.is_empty() {
        w.start_element("hyperlinks")?.finish()?;
        for (coord, rid, link) in link_rids {
            let mut hl = w.start_element("hyperlink")?;
            hl.attr("ref", &coord.to_a1())?;
            if let Some(r) = rid {
                hl.attr("r:id", r)?;
            }
            if let Some(loc) = &link.location {
                hl.attr("location", loc)?;
            }
            if let Some(tt) = &link.tooltip {
                hl.attr("tooltip", tt)?;
            }
            hl.finish_empty()?;
        }
        w.end_element("hyperlinks")?;
    }

    if ws.layout.print_grid_lines.is_some()
        || ws.layout.print_headings.is_some()
        || ws.layout.center_horizontal.is_some()
        || ws.layout.center_vertical.is_some()
    {
        let mut po = w.start_element("printOptions")?;
        if let Some(v) = ws.layout.center_horizontal {
            po.attr("horizontalCentered", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.center_vertical {
            po.attr("verticalCentered", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.print_headings {
            po.attr("headings", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.print_grid_lines {
            po.attr("gridLines", if v { "1" } else { "0" })?;
        }
        po.finish_empty()?;
    }

    if let Some(m) = &ws.layout.margins {
        let mut pm = w.start_element("pageMargins")?;
        pm.attr("left", &m.left.unwrap_or(0.7).to_string())?;
        pm.attr("right", &m.right.unwrap_or(0.7).to_string())?;
        pm.attr("top", &m.top.unwrap_or(0.75).to_string())?;
        pm.attr("bottom", &m.bottom.unwrap_or(0.75).to_string())?;
        pm.attr("header", &m.header.unwrap_or(0.3).to_string())?;
        pm.attr("footer", &m.footer.unwrap_or(0.3).to_string())?;
        pm.finish_empty()?;
    }

    if ws.layout.orientation.is_some()
        || ws.layout.paper_size.is_some()
        || ws.layout.scale.is_some()
        || ws.layout.fit_width.is_some()
        || ws.layout.fit_height.is_some()
        || ws.layout.page_order.is_some()
        || ws.layout.first_page_number.is_some()
        || ws.layout.black_and_white.is_some()
        || ws.layout.draft_quality.is_some()
        || ws.layout.horizontal_dpi.is_some()
        || ws.layout.vertical_dpi.is_some()
        || ws.layout.print_errors.is_some()
        || ws.layout.cell_comments.is_some()
    {
        let mut ps = w.start_element("pageSetup")?;
        if let Some(v) = ws.layout.paper_size {
            ps.attr("paperSize", &v.to_string())?;
        }
        if let Some(v) = ws.layout.scale {
            ps.attr("scale", &v.to_string())?;
        }
        if let Some(v) = ws.layout.first_page_number {
            ps.attr("firstPageNumber", &v.to_string())?;
            ps.attr("useFirstPageNumber", "1")?;
        }
        if let Some(v) = ws.layout.fit_width {
            ps.attr("fitToWidth", &v.to_string())?;
        }
        if let Some(v) = ws.layout.fit_height {
            ps.attr("fitToHeight", &v.to_string())?;
        }
        if let Some(v) = &ws.layout.page_order {
            ps.attr("pageOrder", v)?;
        }
        if let Some(v) = &ws.layout.orientation {
            ps.attr("orientation", v)?;
        }
        if let Some(v) = ws.layout.black_and_white {
            ps.attr("blackAndWhite", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.draft_quality {
            ps.attr("draft", if v { "1" } else { "0" })?;
        }
        if let Some(v) = &ws.layout.cell_comments {
            ps.attr("cellComments", v)?;
        }
        if let Some(v) = ws.layout.horizontal_dpi {
            ps.attr("horizontalDpi", &v.to_string())?;
        }
        if let Some(v) = ws.layout.vertical_dpi {
            ps.attr("verticalDpi", &v.to_string())?;
        }
        if let Some(v) = &ws.layout.print_errors {
            ps.attr("errors", v)?;
        }
        ps.finish_empty()?;
    }

    if let Some(hf) = &ws.layout.headers {
        let mut hf_el = w.start_element("headerFooter")?;
        if hf.different_odd_even == Some(true) {
            hf_el.attr("differentOddEven", "1")?;
        }
        if hf.different_first == Some(true) {
            hf_el.attr("differentFirst", "1")?;
        }
        hf_el.finish()?;
        for (tag, val) in [
            ("oddHeader", &hf.odd_header),
            ("oddFooter", &hf.odd_footer),
            ("evenHeader", &hf.even_header),
            ("evenFooter", &hf.even_footer),
            ("firstHeader", &hf.first_header),
            ("firstFooter", &hf.first_footer),
        ] {
            if let Some(text) = val {
                let ch = w.start_element(tag)?;
                ch.finish()?;
                w.write_text(text)?;
                w.end_element(tag)?;
            }
        }
        w.end_element("headerFooter")?;
    }

    if let Some(spans) = &ws.layout.row_break_spans
        && !spans.is_empty()
    {
        write_stream_page_breaks(&mut w, "rowBreaks", spans)?;
    } else if let Some(nums) = &ws.layout.row_breaks
        && !nums.is_empty()
    {
        let spans: Vec<XlsxPageBreak> = nums
            .iter()
            .map(|&a| XlsxPageBreak {
                after: a,
                first: None,
                last: None,
            })
            .collect();
        write_stream_page_breaks(&mut w, "rowBreaks", &spans)?;
    }
    if let Some(spans) = &ws.layout.column_break_spans
        && !spans.is_empty()
    {
        write_stream_page_breaks(&mut w, "colBreaks", spans)?;
    } else if let Some(nums) = &ws.layout.column_breaks
        && !nums.is_empty()
    {
        let spans: Vec<XlsxPageBreak> = nums
            .iter()
            .map(|&a| XlsxPageBreak {
                after: a,
                first: None,
                last: None,
            })
            .collect();
        write_stream_page_breaks(&mut w, "colBreaks", &spans)?;
    }

    if let Some(drid) = drawing_rid {
        let mut el = w.start_element("drawing")?;
        el.attr("r:id", drid)?;
        el.finish_empty()?;
    }
    if let Some(vrid) = vml_rid {
        let mut el = w.start_element("legacyDrawing")?;
        el.attr("r:id", vrid)?;
        el.finish_empty()?;
    }
    if let Some(prid) = bg_picture_rid {
        let mut el = w.start_element("picture")?;
        el.attr("r:id", prid)?;
        el.finish_empty()?;
    }
    if !table_rids.is_empty() {
        let mut tps = w.start_element("tableParts")?;
        tps.attr("count", &table_rids.len().to_string())?;
        tps.finish()?;
        for trid in table_rids {
            let mut tp = w.start_element("tablePart")?;
            tp.attr("r:id", trid)?;
            tp.finish_empty()?;
        }
        w.end_element("tableParts")?;
    }

    let sparklines: Vec<&crate::xlsx::types::XlsxSparkline> = ws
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
    if !ext_children.is_empty() {
        w.start_element("extLst")?.finish()?;
        for ext in ext_children {
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &ext)?;
        }
        w.end_element("extLst")?;
    }

    let _ = r_ns;
    Ok(buf)
}

fn write_stream_page_breaks<W: Write>(
    w: &mut XmlWriter<W>,
    tag: &str,
    spans: &[XlsxPageBreak],
) -> XlsxResult<()> {
    let mut el = w.start_element(tag)?;
    el.attr("count", &spans.len().to_string())?;
    el.attr("manualBreakCount", &spans.len().to_string())?;
    el.finish()?;
    for sp in spans {
        let mut b = w.start_element("brk")?;
        b.attr("id", &sp.after.to_string())?;
        if let Some(f) = sp.first {
            b.attr("min", &f.to_string())?;
        }
        b.attr("max", &sp.last.unwrap_or(16383).to_string())?;
        b.attr("man", "1")?;
        b.finish_empty()?;
    }
    w.end_element(tag)?;
    Ok(())
}

fn filter_formula_groups_for_range(
    groups: &[XlsxFormulaGroup],
    selected_range: Option<CellRange>,
    sheet_name: &str,
) -> XlsxResult<Vec<XlsxFormulaGroup>> {
    let Some(sr) = selected_range else {
        return Ok(groups.to_vec());
    };
    let mut out = Vec::new();
    for g in groups {
        let range = CellRange::parse_a1(&g.range)?;
        if !range.intersects(sr) {
            continue;
        }
        if sr.contains_range(range) {
            out.push(g.clone());
            continue;
        }
        if g.kind == "shared" {
            let master = CellCoord::parse_a1(&g.master)?;
            let clipped = CellRange {
                start: CellCoord {
                    row: range.start.row.max(sr.start.row),
                    col: range.start.col.max(sr.start.col),
                },
                end: CellCoord {
                    row: range.end.row.min(sr.end.row),
                    col: range.end.col.min(sr.end.col),
                },
            };
            let new_master = clipped.start;
            let translated = g.formula.as_deref().map(|expr| {
                let clean = expr.strip_prefix('=').unwrap_or(expr);
                crate::xlsx::formula::translate_formula(
                    clean,
                    i64::from(new_master.row) - i64::from(master.row),
                    i64::from(new_master.col) - i64::from(master.col),
                )
            });
            out.push(XlsxFormulaGroup {
                master: new_master.to_a1(),
                range: clipped.to_a1(),
                formula: translated,
                ..g.clone()
            });
        } else {
            return Err(XlsxError::value(format!(
                "sheetRange {} partially intersects {} formulaGroup {}",
                sr.to_a1(),
                g.kind,
                g.range
            ))
            .with_sheet(sheet_name));
        }
    }
    Ok(out)
}

#[derive(Clone)]
struct FormulaGroupCellSpec {
    kind: String,
    expr: Option<String>,
    si: Option<u32>,
    ref_range: Option<String>,
    is_dynamic: bool,
    two_dimensional: Option<bool>,
    row_input: Option<bool>,
    input1: Option<String>,
    input2: Option<String>,
    deleted1: Option<bool>,
    deleted2: Option<bool>,
}

enum CompiledFormulaGroup {
    Shared {
        master: CellCoord,
        range: CellRange,
        range_a1: String,
        expr: String,
        si: u32,
    },
    Point {
        coord: CellCoord,
        spec: FormulaGroupCellSpec,
    },
}

/// Compact representation of formula groups that generates per-row cell specs
/// on demand in O(number of groups) memory instead of materializing every cell upfront.
struct FormulaGroupPlan {
    groups: Vec<CompiledFormulaGroup>,
}

impl FormulaGroupPlan {
    fn compile(groups: &[XlsxFormulaGroup]) -> XlsxResult<Self> {
        let mut compiled = Vec::with_capacity(groups.len());
        let mut next_si = 0u32;
        for g in groups {
            let master = CellCoord::parse_a1(&g.master)?;
            let range = CellRange::parse_a1(&g.range)?;
            match g.kind.as_str() {
                "shared" => {
                    if let Some(expr) = &g.formula {
                        let expr_clean = expr.strip_prefix('=').unwrap_or(expr).to_owned();
                        let si = next_si;
                        next_si += 1;
                        compiled.push(CompiledFormulaGroup::Shared {
                            master,
                            range,
                            range_a1: range.to_a1(),
                            expr: expr_clean,
                            si,
                        });
                    }
                }
                "array" | "dynamic" => {
                    if let Some(expr) = &g.formula {
                        let expr_clean = expr.strip_prefix('=').unwrap_or(expr).to_owned();
                        compiled.push(CompiledFormulaGroup::Point {
                            coord: master,
                            spec: FormulaGroupCellSpec {
                                kind: "array".to_owned(),
                                expr: Some(expr_clean),
                                si: None,
                                ref_range: Some(range.to_a1()),
                                is_dynamic: g.kind == "dynamic",
                                two_dimensional: None,
                                row_input: None,
                                input1: None,
                                input2: None,
                                deleted1: None,
                                deleted2: None,
                            },
                        });
                    }
                }
                "whatIf" => {
                    compiled.push(CompiledFormulaGroup::Point {
                        coord: master,
                        spec: FormulaGroupCellSpec {
                            kind: "dataTable".to_owned(),
                            expr: None,
                            si: None,
                            ref_range: Some(range.to_a1()),
                            is_dynamic: false,
                            two_dimensional: g.two_dimensional,
                            row_input: g.row_input,
                            input1: g.input1.clone(),
                            input2: g.input2.clone(),
                            deleted1: g.deleted1,
                            deleted2: g.deleted2,
                        },
                    });
                }
                _ => {}
            }
        }
        Ok(Self { groups: compiled })
    }

    fn next_row_at_or_after(&self, min_row: u32) -> Option<u32> {
        let mut best: Option<u32> = None;
        for g in &self.groups {
            let cand = match g {
                CompiledFormulaGroup::Shared { range, .. } => {
                    if range.end.row >= min_row {
                        Some(min_row.max(range.start.row))
                    } else {
                        None
                    }
                }
                CompiledFormulaGroup::Point { coord, .. } => {
                    if coord.row >= min_row {
                        Some(coord.row)
                    } else {
                        None
                    }
                }
            };
            if let Some(r) = cand {
                best = Some(best.map_or(r, |b| b.min(r)));
            }
        }
        best
    }

    fn cells_for_row(&self, row: u32) -> BTreeMap<u32, FormulaGroupCellSpec> {
        let mut cells = BTreeMap::new();
        for g in &self.groups {
            match g {
                CompiledFormulaGroup::Shared {
                    master,
                    range,
                    range_a1,
                    expr,
                    si,
                } => {
                    if row >= range.start.row && row <= range.end.row {
                        for c in range.start.col..=range.end.col {
                            let is_master = row == master.row && c == master.col;
                            cells.insert(
                                c,
                                FormulaGroupCellSpec {
                                    kind: "shared".to_owned(),
                                    expr: is_master.then(|| expr.clone()),
                                    si: Some(*si),
                                    ref_range: is_master.then(|| range_a1.clone()),
                                    is_dynamic: false,
                                    two_dimensional: None,
                                    row_input: None,
                                    input1: None,
                                    input2: None,
                                    deleted1: None,
                                    deleted2: None,
                                },
                            );
                        }
                    }
                }
                CompiledFormulaGroup::Point { coord, spec } => {
                    if coord.row == row {
                        cells.insert(coord.col, spec.clone());
                    }
                }
            }
        }
        cells
    }
}

fn write_formula_group_f_element<W: Write>(
    w: &mut XmlWriter<W>,
    spec: &FormulaGroupCellSpec,
) -> XlsxResult<()> {
    let mut f_el = w.start_element("f")?;
    f_el.attr("t", &spec.kind)?;
    if let Some(si_n) = spec.si {
        f_el.attr("si", &si_n.to_string())?;
    }
    if let Some(ref_s) = &spec.ref_range {
        f_el.attr("ref", ref_s)?;
    }
    if spec.two_dimensional == Some(true) {
        f_el.attr("dt2D", "1")?;
    }
    if spec.row_input == Some(true) {
        f_el.attr("dtr", "1")?;
    }
    if let Some(r1) = &spec.input1 {
        f_el.attr("r1", r1)?;
    }
    if let Some(r2) = &spec.input2 {
        f_el.attr("r2", r2)?;
    }
    if spec.deleted1 == Some(true) {
        f_el.attr("del1", "1")?;
    }
    if spec.deleted2 == Some(true) {
        f_el.attr("del2", "1")?;
    }
    if let Some(expr) = &spec.expr {
        f_el.finish()?;
        w.write_text(expr)?;
        w.end_element("f")?;
    } else {
        f_el.finish_empty()?;
    }
    Ok(())
}

fn write_formula_group_cell<W: Write>(
    w: &mut XmlWriter<W>,
    row: u32,
    col: u32,
    spec: &FormulaGroupCellSpec,
) -> XlsxResult<()> {
    let coord = CellCoord { row, col };
    let mut c_el = w.start_element("c")?;
    c_el.attr("r", &coord.to_a1())?;
    if spec.is_dynamic {
        c_el.attr("cm", "1")?;
    }
    c_el.finish()?;
    write_formula_group_f_element(w, spec)?;
    w.end_element("c")?;
    Ok(())
}

fn write_formula_group_row<W: Write>(
    w: &mut XmlWriter<W>,
    row: u32,
    cells: &BTreeMap<u32, FormulaGroupCellSpec>,
) -> XlsxResult<()> {
    let mut r_el = w.start_element("row")?;
    r_el.attr("r", &row.to_string())?;
    r_el.finish()?;
    for (&col, spec) in cells {
        write_formula_group_cell(w, row, col, spec)?;
    }
    w.end_element("row")?;
    Ok(())
}

fn write_standalone_formula_groups<W: Write>(
    writer: &mut W,
    groups: &[XlsxFormulaGroup],
) -> XlsxResult<()> {
    let plan = FormulaGroupPlan::compile(groups)?;
    let mut w = XmlWriter::new(writer);
    let mut cur_row = 1u32;
    while let Some(r) = plan.next_row_at_or_after(cur_row) {
        let cells = plan.cells_for_row(r);
        if !cells.is_empty() {
            write_formula_group_row(&mut w, r, &cells)?;
        }
        let Some(next) = r.checked_add(1) else {
            break;
        };
        cur_row = next;
    }
    Ok(())
}

fn merge_spool_with_formula_groups<R: std::io::Read, W: Write>(
    spool_reader: R,
    writer: &mut W,
    groups: &[XlsxFormulaGroup],
    sst: &SharedStringTable,
) -> XlsxResult<()> {
    use std::io::Read as _;

    use crate::ooxml::xml::{XmlEvent, XmlReader, XmlReaderOptions};

    let plan = FormulaGroupPlan::compile(groups)?;
    let chained = std::io::Cursor::new(&b"<sheetData>"[..])
        .chain(spool_reader)
        .chain(std::io::Cursor::new(&b"</sheetData>"[..]));
    let mut xml = XmlReader::new(chained, XmlReaderOptions::default())?;
    let mut w = XmlWriter::new(writer);

    // Consume opening <sheetData>
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.local == "sheetData" => break,
            XmlEvent::Eof => return Ok(()),
            _ => {}
        }
    }

    let mut next_row_idx = 0u32;
    let mut next_fg_row = 1u32;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.local == "row" => {
                let row_num = se
                    .attr("r")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(next_row_idx + 1);
                next_row_idx = row_num;

                // Flush any formula-group rows that strictly precede this spooled row.
                while let Some(er) = plan.next_row_at_or_after(next_fg_row) {
                    if er >= row_num {
                        break;
                    }
                    let cells = plan.cells_for_row(er);
                    if !cells.is_empty() {
                        write_formula_group_row(&mut w, er, &cells)?;
                    }
                    next_fg_row = er.saturating_add(1);
                }

                let mut fg_cells = plan.cells_for_row(row_num);
                next_fg_row = row_num.saturating_add(1);
                let mut r_el = w.start_element("row")?;
                for attr in &se.attributes {
                    r_el.attr(&attr.name.local, &attr.value)?;
                }
                r_el.finish()?;

                // Stream cells within this `<row>`
                loop {
                    match xml.next_event()? {
                        XmlEvent::StartElement(ce) if ce.name.local == "c" => {
                            let col = ce
                                .attr("r")
                                .and_then(|a| CellCoord::parse_a1(a).ok())
                                .map_or(0, |cc| cc.col);

                            // Emit any formula-group cells strictly before `col`.
                            let earlier_cols: Vec<u32> =
                                fg_cells.range(..col).map(|(&c, _)| c).collect();
                            for ec in earlier_cols {
                                if let Some(spec) = fg_cells.remove(&ec) {
                                    write_formula_group_cell(&mut w, row_num, ec, &spec)?;
                                }
                            }

                            if let Some(spec) = fg_cells.remove(&col) {
                                // Read the spooled cell's children first so shared/inline strings
                                // can be converted into `t="str"` formula caches before emitting `<c>`.
                                let orig_t = ce.attr("t").map(str::to_owned);
                                let mut depth = 1usize;
                                let mut in_v = false;
                                let mut in_is = false;
                                let mut in_t = false;
                                let mut v_text: Option<String> = None;
                                let mut saw_is = false;
                                let mut inline_text = String::new();
                                while depth > 0 {
                                    match xml.next_event()? {
                                        XmlEvent::StartElement(child) => {
                                            depth += 1;
                                            if depth == 2 && child.name.local == "v" {
                                                in_v = true;
                                                v_text = Some(String::new());
                                            } else if depth == 2 && child.name.local == "is" {
                                                in_is = true;
                                                saw_is = true;
                                            } else if in_is && child.name.local == "t" {
                                                in_t = true;
                                            }
                                        }
                                        XmlEvent::Text(t) => {
                                            if in_v {
                                                if let Some(buf) = &mut v_text {
                                                    buf.push_str(&t);
                                                }
                                            } else if in_t {
                                                inline_text.push_str(&t);
                                            }
                                        }
                                        XmlEvent::EndElement(_) => {
                                            if in_t && in_is {
                                                in_t = false;
                                            }
                                            if depth == 2 {
                                                in_v = false;
                                                in_is = false;
                                            }
                                            depth -= 1;
                                        }
                                        XmlEvent::Eof => break,
                                        _ => {}
                                    }
                                }

                                let (merged_t, cached_v): (Option<String>, Option<String>) =
                                    match orig_t.as_deref() {
                                        Some("s") => {
                                            let resolved = v_text
                                                .as_deref()
                                                .and_then(|s| s.trim().parse::<u32>().ok())
                                                .and_then(|idx| sst.get(idx))
                                                .map(|entry| escape_excel_xstring(&entry.text));
                                            if resolved.is_some() {
                                                (Some("str".to_owned()), resolved)
                                            } else {
                                                (None, None)
                                            }
                                        }
                                        Some("inlineStr") => {
                                            if saw_is {
                                                let decoded =
                                                    crate::ooxml::xml::chars::unescape_excel_xstring(
                                                        &inline_text,
                                                    );
                                                (
                                                    Some("str".to_owned()),
                                                    Some(escape_excel_xstring(&decoded)),
                                                )
                                            } else {
                                                (None, None)
                                            }
                                        }
                                        _ => (orig_t, v_text),
                                    };

                                let mut c_el = w.start_element("c")?;
                                for attr in &ce.attributes {
                                    if matches!(attr.name.local.as_str(), "r" | "s") {
                                        c_el.attr(&attr.name.local, &attr.value)?;
                                    }
                                }
                                if let Some(t_val) = &merged_t {
                                    c_el.attr("t", t_val)?;
                                }
                                if spec.is_dynamic {
                                    c_el.attr("cm", "1")?;
                                }
                                c_el.finish()?;
                                write_formula_group_f_element(&mut w, &spec)?;
                                if let Some(v_str) = &cached_v {
                                    let mut v_el = w.start_element("v")?;
                                    if merged_t.as_deref() == Some("str")
                                        && needs_xml_space_preserve(v_str)
                                    {
                                        v_el.attr("xml:space", "preserve")?;
                                    }
                                    v_el.finish()?;
                                    w.write_text(v_str)?;
                                    w.end_element("v")?;
                                }
                                w.end_element("c")?;
                            } else {
                                // Replay spooled `<c>` element verbatim
                                let mut c_el = w.start_element("c")?;
                                for attr in &ce.attributes {
                                    c_el.attr(&attr.name.local, &attr.value)?;
                                }
                                c_el.finish()?;
                                let mut depth = 1usize;
                                let mut tag_stack: Vec<String> = Vec::new();
                                while depth > 0 {
                                    match xml.next_event()? {
                                        XmlEvent::StartElement(child) => {
                                            depth += 1;
                                            let lname = child.name.lexical_name();
                                            let mut ch_el = w.start_element(&lname)?;
                                            for attr in &child.attributes {
                                                ch_el
                                                    .attr(&attr.name.lexical_name(), &attr.value)?;
                                            }
                                            ch_el.finish()?;
                                            tag_stack.push(lname);
                                        }
                                        XmlEvent::Text(t) => {
                                            w.write_text(&t)?;
                                        }
                                        XmlEvent::EndElement(_) => {
                                            depth -= 1;
                                            if let Some(tag) = tag_stack.pop() {
                                                w.end_element(&tag)?;
                                            }
                                        }
                                        XmlEvent::Eof => break,
                                        _ => {}
                                    }
                                }
                                w.end_element("c")?;
                            }
                        }
                        XmlEvent::EndElement(_) => {
                            // Emit any remaining formula-group cells after the last spooled cell.
                            for (rc, spec) in fg_cells {
                                write_formula_group_cell(&mut w, row_num, rc, &spec)?;
                            }
                            w.end_element("row")?;
                            break;
                        }
                        XmlEvent::Eof => break,
                        _ => {}
                    }
                }
            }
            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
            _ => {}
        }
    }

    // Flush any remaining formula-group rows after the last spooled row.
    while let Some(r) = plan.next_row_at_or_after(next_fg_row) {
        let cells = plan.cells_for_row(r);
        if !cells.is_empty() {
            write_formula_group_row(&mut w, r, &cells)?;
        }
        let Some(next) = r.checked_add(1) else {
            break;
        };
        next_fg_row = next;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_stream_workbook_xml(
    dialect: Dialect,
    date_system: DateSystem,
    options: &XlsxWriteOptions,
    active_tab_idx: usize,
    sheets: &[(u32, String, SheetVisibility, String)],
    defined_names: &[XlsxDefinedName],
    print_defined_names: &[(usize, String, String)],
    tab_names: &[String],
) -> XlsxResult<Vec<u8>> {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

    let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbook"));
    root.ensure_ns_decl(None, s_ns);
    root.ensure_ns_decl(Some("r"), r_ns);

    if date_system == DateSystem::Epoch1904 || options.privacy == Some(true) {
        let mut wpr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookPr"));
        if date_system == DateSystem::Epoch1904 {
            wpr.set_attr(QName::local("date1904"), "1");
        }
        if options.privacy == Some(true) {
            wpr.set_attr(QName::local("filterPrivacy"), "1");
        }
        root.children.push(XmlNode::Element(wpr));
    }

    if let Some(Some(prot)) = &options.protection {
        let mut wp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookProtection"));
        if prot.lock_structure == Some(true) {
            wp.set_attr(QName::local("lockStructure"), "1");
        }
        if prot.lock_windows == Some(true) {
            wp.set_attr(QName::local("lockWindows"), "1");
        }
        if let Some(pw) = &prot.password {
            let (alg, hash, salt, sc) = hash_excel_password(pw, 100_000);
            wp.set_attr(QName::local("workbookAlgorithmName"), alg);
            wp.set_attr(QName::local("workbookHashValue"), hash);
            wp.set_attr(QName::local("workbookSaltValue"), salt);
            wp.set_attr(QName::local("workbookSpinCount"), sc.to_string());
        }
        root.children.push(XmlNode::Element(wp));
    }

    // <bookViews>
    {
        let mut bvs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "bookViews"));
        let mut wv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookView"));
        if let Some(v) = &options.view {
            if let Some(x) = v.x {
                wv.set_attr(QName::local("xWindow"), x.to_string());
            }
            if let Some(y) = v.y {
                wv.set_attr(QName::local("yWindow"), y.to_string());
            }
            if let Some(w) = v.width {
                wv.set_attr(QName::local("windowWidth"), w.to_string());
            }
            if let Some(h) = v.height {
                wv.set_attr(QName::local("windowHeight"), h.to_string());
            }
            if let Some(ft) = v.first_tab {
                wv.set_attr(QName::local("firstSheet"), ft.to_string());
            }
            if let Some(vis) = &v.visibility {
                wv.set_attr(QName::local("visibility"), vis);
            }
        }
        if active_tab_idx > 0 {
            wv.set_attr(QName::local("activeTab"), active_tab_idx.to_string());
        }
        bvs.children.push(XmlNode::Element(wv));
        root.children.push(XmlNode::Element(bvs));
    }

    // <sheets>
    {
        let mut shs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheets"));
        for (id, name, vis, rid) in sheets {
            let mut s = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheet"));
            s.set_attr(QName::local("name"), name);
            s.set_attr(QName::local("sheetId"), id.to_string());
            if *vis != SheetVisibility::Visible {
                s.set_attr(QName::local("state"), vis.as_str());
            }
            s.set_attr(QName::new(Some(r_ns), Some("r"), "id"), rid);
            shs.children.push(XmlNode::Element(s));
        }
        root.children.push(XmlNode::Element(shs));
    }

    // <definedNames>
    if !defined_names.is_empty() || !print_defined_names.is_empty() {
        let mut dns = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedNames"));
        for dn in defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), &dn.name);
            if let Some(sh) = &dn.sheet
                && let Some(idx) = tab_names.iter().position(|t| sheet_names_eq(t, sh))
            {
                el.set_attr(QName::local("localSheetId"), idx.to_string());
            }
            if let Some(comment) = &dn.comment {
                el.set_attr(QName::local("comment"), comment);
            }
            if dn.hidden == Some(true) {
                el.set_attr(QName::local("hidden"), "1");
            }
            el.set_text(&dn.formula);
            dns.children.push(XmlNode::Element(el));
        }
        for (lsid, pname, pformula) in print_defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), pname);
            el.set_attr(QName::local("localSheetId"), lsid.to_string());
            el.set_text(pformula);
            dns.children.push(XmlNode::Element(el));
        }
        root.children.push(XmlNode::Element(dns));
    }

    // <calcPr>
    if let Some(calc) = &options.calculation {
        let mut cp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "calcPr"));
        cp.set_attr(QName::local("calcId"), "191029");
        if let Some(m) = &calc.mode {
            cp.set_attr(QName::local("calcMode"), m);
        }
        if calc.full_calc_on_load == Some(true) {
            cp.set_attr(QName::local("fullCalcOnLoad"), "1");
        }
        if calc.force_full_calc == Some(true) {
            cp.set_attr(QName::local("forceFullCalc"), "1");
        }
        if calc.iterate == Some(true) {
            cp.set_attr(QName::local("iterate"), "1");
        }
        if let Some(ic) = calc.iterate_count {
            cp.set_attr(QName::local("iterateCount"), ic.to_string());
        }
        if let Some(id) = calc.iterate_delta {
            cp.set_attr(QName::local("iterateDelta"), id.to_string());
        }
        root.children.push(XmlNode::Element(cp));
    }

    Ok(XmlDocument::new(root).to_bytes()?)
}
