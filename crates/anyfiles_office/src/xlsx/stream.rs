//! Bounded-memory streaming XLSX writers (`streamXlsxRows` and `streamXlsxEvents`)
//! with per-sheet disk/memory spooling, dynamic sheet declarations, `finish(lastRow)`
//! finalizers, pending cross-row spans, and custom `spoolDirectory` support.

mod cell_writer;
mod finish;
mod formula_groups;
mod rows;
mod sheet_xml;

use std::collections::BTreeMap;

use cell_writer::{apply_column_spans, patch_stream_layout};

use crate::ooxml::ZipWriteOptions;
use crate::ooxml::part_name::PartName;
use crate::ooxml::spool::{Spool, SpoolConfig, SpoolMode};
use crate::ooxml::xml::XmlWriter;
use crate::xlsx::address::{CellCoord, CellRange, sheet_names_eq, validate_sheet_name};
use crate::xlsx::charts::validate_chart;
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetVisibility, StringStorage, XlsxCoercion, XlsxDefinedName, XlsxFilter, XlsxFormulaGroup,
    XlsxLayout, XlsxLink, XlsxNote, XlsxObject, XlsxSheetEnd, XlsxStreamChartSheet,
    XlsxStreamSheet, XlsxWriteOptions,
};
use crate::xlsx::workbook::make_zip_write_options;
use crate::xlsx::worksheet::{ColAxisData, validate_freeze_panes};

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

        if let Some(layout) = &settings.layout {
            validate_freeze_panes(layout.freeze_rows, layout.freeze_columns)
                .map_err(|e| e.with_sheet(&settings.name))?;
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
}
