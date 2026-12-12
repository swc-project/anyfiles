//! Bounded-memory streaming XLSX scanners:
//! - [`open_shared_strings_scanner`] (`scanXlsxSharedStrings`)
//! - [`XlsxRowScanner`] (`scanXlsxRows`)
//! - [`XlsxSheetScanner`] (`scanXlsxSheets`, including `declaredRange` and `mergeRanges`)

use std::collections::{BTreeMap, BTreeSet};

use crate::ooxml::ns::{OFFICE_RELS, SPREADSHEETML, rel_type};
use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::{XmlElement, XmlEvent, XmlReader};
use crate::ooxml::{PackageReader, ZipPartReader, ZipSource};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW, sheet_names_eq};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxLimits, XlsxResult};
use crate::xlsx::formula::translate_formula;
use crate::xlsx::numfmt::classify_temporal_format;
use crate::xlsx::objects::parse_comments_xml;
use crate::xlsx::projection::{
    ProjectCellContext, build_records_from_rows, iso_string_to_temporal, project_cell_value,
};
use crate::xlsx::shared_strings::{
    SharedStringScanner, SharedStringTable, read_element_text, read_rich_run,
};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    FormulaProjection, SheetSelector, WidthMode, XlsxErrorValue, XlsxFormula, XlsxFormulaGroup,
    XlsxFormulaKind, XlsxLink, XlsxNote, XlsxProjection, XlsxRecord, XlsxRecordOptions, XlsxRow,
    XlsxRun, XlsxScalar, XlsxScanOptions, XlsxScannedRowLayout, XlsxSharedStringEntry,
    XlsxStoredCell, XlsxTab, XlsxTemporal, XlsxValue,
};
use crate::xlsx::workbook::{
    parse_workbook_active_tab_index, parse_workbook_date_system, parse_workbook_tab_descriptors,
    resolve_workbook_part,
};

/// Streaming scanner over the original `xl/sharedStrings.xml` entries.
pub struct PackageSharedStringScanner {
    _reader: PackageReader,
    inner: SharedStringScanner<ZipPartReader>,
}

impl PackageSharedStringScanner {
    /// Opens a streaming shared-string scanner from `source` with `limits`.
    pub fn open(source: ZipSource, limits: XlsxLimits) -> XlsxResult<Self> {
        limits.validate()?;
        let reader = PackageReader::open(source, limits.to_ooxml_limits())?;
        let wb_part = resolve_workbook_part(&reader)?;
        let wb_rels = reader.read_part_rels(&wb_part)?;

        let inner = if let Some(rel) = wb_rels.first_by_type(rel_type::SHARED_STRINGS) {
            let target = rel.resolve_internal(Some(&wb_part))?;
            if !reader.has_part(&target) {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidZip),
                    format!("sharedStrings relationship targets missing part {target}"),
                ));
            }
            let part_reader = reader.open_part(&target)?;
            SharedStringScanner::new(part_reader, reader.limits().max_xml_depth)?
        } else {
            SharedStringScanner::empty()
        };

        Ok(Self {
            _reader: reader,
            inner,
        })
    }

    /// Pulls the next `<si>` entry in source order, or `None` at EOF.
    pub fn next_entry(&mut self) -> XlsxResult<Option<XlsxSharedStringEntry>> {
        self.inner.next_entry()
    }
}

/// Shared workbook context loaded once per streaming scan session.
struct ScanWorkbookContext {
    reader: PackageReader,
    date_system: DateSystem,
    styles: StyleSheet,
    sst: SharedStringTable,
    tabs: Vec<(XlsxTab, Option<PartName>)>,
    active_tab_index: usize,
    max_cells: u64,
}

impl ScanWorkbookContext {
    fn open(source: ZipSource, limits: XlsxLimits) -> XlsxResult<Self> {
        limits.validate()?;
        let reader = PackageReader::open(source, limits.to_ooxml_limits())?;
        let wb_part = resolve_workbook_part(&reader)?;
        let wb_doc = reader.read_xml_part(&wb_part)?;
        let wb_rels = reader.read_part_rels(&wb_part)?;

        let date_system = parse_workbook_date_system(&wb_doc);
        let active_tab_index = parse_workbook_active_tab_index(&wb_doc);
        let descriptors = parse_workbook_tab_descriptors(&wb_doc, &wb_rels);

        let mut tabs = Vec::with_capacity(descriptors.len());
        if let Some(sheets_el) = wb_doc.root.child(Some(SPREADSHEETML), "sheets") {
            let sheet_els: Vec<&XmlElement> = sheets_el
                .children_named(Some(SPREADSHEETML), "sheet")
                .collect();
            for (desc, s_el) in descriptors.into_iter().zip(sheet_els) {
                let part = s_el
                    .attr_ns(OFFICE_RELS, "id")
                    .and_then(|rid| wb_rels.by_id(rid))
                    .and_then(|rel| rel.resolve_internal(Some(&wb_part)).ok());
                tabs.push((desc, part));
            }
        }

        let styles = if let Some(rel) = wb_rels.first_by_type(rel_type::STYLES) {
            let sp = rel.resolve_internal(Some(&wb_part))?;
            if reader.has_part(&sp) {
                let sdoc = reader.read_xml_part(&sp)?;
                StyleSheet::parse_xml(&sdoc)?
            } else {
                StyleSheet::new_default()
            }
        } else {
            StyleSheet::new_default()
        };

        let sst = if let Some(rel) = wb_rels.first_by_type(rel_type::SHARED_STRINGS) {
            let ssp = rel.resolve_internal(Some(&wb_part))?;
            if !reader.has_part(&ssp) {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidZip),
                    format!("sharedStrings relationship targets missing part {ssp}"),
                ));
            }
            let r = reader.open_part(&ssp)?;
            SharedStringTable::load(r, reader.limits().max_xml_depth)?
        } else {
            SharedStringTable::new()
        };

        Ok(Self {
            reader,
            date_system,
            styles,
            sst,
            tabs,
            active_tab_index,
            max_cells: limits.max_cells,
        })
    }

    fn resolve_target_worksheet(&self, options: &XlsxScanOptions) -> XlsxResult<usize> {
        if options.active && options.sheet.is_some() {
            return Err(XlsxError::value(
                "cannot specify both active: true and an explicit sheet selector",
            ));
        }

        let ws_positions: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, (t, _))| (t.kind == "worksheet").then_some(i))
            .collect();
        let avail: Vec<String> = ws_positions
            .iter()
            .map(|&i| self.tabs[i].0.name.clone())
            .collect();

        if options.active {
            let Some((tab, _)) = self.tabs.get(self.active_tab_index) else {
                return Err(XlsxError::lookup(
                    RequestedKey::Index(self.active_tab_index as i64),
                    avail,
                    "workbook has no active tab",
                ));
            };
            if tab.kind != "worksheet" {
                return Err(XlsxError::lookup_with_reason(
                    XlsxErrorReason::ActiveTabNotWorksheet,
                    Some(RequestedKey::Name(tab.name.clone())),
                    Some(avail),
                    format!(
                        "active tab {:?} is a {}, not a worksheet",
                        tab.name, tab.kind
                    ),
                ));
            }
            return Ok(self.active_tab_index);
        }

        match &options.sheet {
            None => ws_positions.first().copied().ok_or_else(|| {
                XlsxError::lookup(
                    RequestedKey::Index(0),
                    avail,
                    "workbook contains no worksheets",
                )
            }),
            Some(SheetSelector::Index(idx)) => ws_positions.get(*idx).copied().ok_or_else(|| {
                XlsxError::lookup(
                    RequestedKey::Index(*idx as i64),
                    avail,
                    format!("worksheet index {idx} out of range"),
                )
            }),
            Some(SheetSelector::Name(name)) => {
                for &pos in &ws_positions {
                    let tname = &self.tabs[pos].0.name;
                    let matched = if options.exact_name {
                        tname == name
                    } else {
                        sheet_names_eq(tname, name)
                    };
                    if matched {
                        return Ok(pos);
                    }
                }
                Err(XlsxError::lookup(
                    RequestedKey::Name(name.clone()),
                    avail,
                    format!("worksheet {name:?} not found"),
                ))
            }
        }
    }
}

/// Active streaming reader over a single worksheet's rows and trailing merge ranges.
pub struct ActiveSheetCursor {
    tab: XlsxTab,
    declared_range: Option<CellRange>,
    default_rows_hidden: bool,
    hidden_cols: BTreeSet<u32>,
    col_styles: BTreeMap<u32, u32>,
    hidden_rows: BTreeSet<u32>,
    xml: Option<XmlReader<ZipPartReader>>,
    in_sheet_data: bool,
    sheet_data_done: bool,
    merges: Option<Vec<String>>,
    merges_consumed: bool,
    explicit_range: Option<CellRange>,
    next_gap_row: u32,
    last_emitted_row: u32,
    pending_row: Option<(XlsxRow, Vec<Option<String>>)>,
    implicit_row_num: u32,
    shared_templates: BTreeMap<u32, (CellCoord, CellRange, String)>,
    visited_cells: u64,
    notes: BTreeMap<CellCoord, XlsxNote>,
    links: BTreeMap<CellCoord, XlsxLink>,
}

impl ActiveSheetCursor {
    fn open(
        ctx: &ScanWorkbookContext,
        tab: XlsxTab,
        part: &PartName,
        explicit_range: Option<CellRange>,
        load_metadata: bool,
    ) -> XlsxResult<Self> {
        let mut xml = ctx.reader.open_xml_part(part)?;
        let mut declared_range = None;
        let mut default_rows_hidden = false;
        let mut hidden_cols = BTreeSet::new();
        let mut col_styles = BTreeMap::new();
        let mut in_sheet_data = false;
        let mut sheet_data_done = false;
        let mut in_worksheet = false;

        // Parse header up to `<sheetData>` so `declared_range` and `default_rows_hidden`
        // are available immediately before the first row is pulled!
        loop {
            match xml.next_event()? {
                XmlEvent::StartElement(se) => {
                    if !in_worksheet {
                        if !se.name.matches(Some(SPREADSHEETML), "worksheet") {
                            return Err(XlsxError::invalid(
                                Some(XlsxErrorReason::InvalidXml),
                                format!("unexpected worksheet root <{}>", se.name.lexical_name()),
                            )
                            .with_sheet(&tab.name));
                        }
                        in_worksheet = true;
                        continue;
                    }
                    if se.name.matches(Some(SPREADSHEETML), "dimension") {
                        if let Some(r) = se.attr("ref")
                            && let Ok(parsed) = CellRange::parse_a1(r)
                        {
                            declared_range = Some(parsed);
                        }
                        xml.skip_element()?;
                    } else if se.name.matches(Some(SPREADSHEETML), "sheetFormatPr") {
                        default_rows_hidden = se
                            .attr("zeroHeight")
                            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                        xml.skip_element()?;
                    } else if se.name.matches(Some(SPREADSHEETML), "cols") {
                        parse_cols_metadata(&mut xml, &mut hidden_cols, &mut col_styles)?;
                    } else if se.name.matches(Some(SPREADSHEETML), "sheetData") {
                        in_sheet_data = true;
                        break;
                    } else {
                        xml.skip_element()?;
                    }
                }
                XmlEvent::Eof => {
                    sheet_data_done = true;
                    break;
                }
                _ => {}
            }
        }

        // Load notes and hyperlinks if metadata was requested
        let mut notes = BTreeMap::new();
        let mut links = BTreeMap::new();
        if load_metadata {
            let ws_rels = ctx.reader.read_part_rels(part).ok();
            if let Some(ref rels) = ws_rels
                && let Some(crel) = rels.first_by_type(rel_type::COMMENTS)
                && let Ok(cp) = crel.resolve_internal(Some(part))
                && ctx.reader.has_part(&cp)
                && let Ok(cdoc) = ctx.reader.read_xml_part(&cp)
                && let Ok(parsed) = parse_comments_xml(&cdoc)
            {
                for (coord, note) in parsed {
                    notes.insert(coord, note);
                }
            }
            if let Ok(parsed_links) = load_worksheet_hyperlinks(ctx, part, ws_rels.as_ref()) {
                links = parsed_links;
            }
        }

        let start_row = explicit_range.map_or(1, |r| r.start.row);

        Ok(Self {
            tab,
            declared_range,
            default_rows_hidden,
            hidden_cols,
            col_styles,
            hidden_rows: BTreeSet::new(),
            xml: Some(xml),
            in_sheet_data,
            sheet_data_done,
            merges: None,
            merges_consumed: false,
            explicit_range,
            next_gap_row: start_row,
            last_emitted_row: 0,
            pending_row: None,
            implicit_row_num: 0,
            shared_templates: BTreeMap::new(),
            visited_cells: 0,
            notes,
            links,
        })
    }

    /// Returns the sheet's tab descriptor.
    pub fn tab(&self) -> &XlsxTab {
        &self.tab
    }

    /// Returns the `<dimension ref="..."/>` string parsed before the first row, or `None`.
    pub fn declared_range_str(&self) -> Option<String> {
        self.declared_range.map(|r| r.to_a1())
    }

    /// Pulls the next projected row from this worksheet.
    fn next_row(
        &mut self,
        ctx: &ScanWorkbookContext,
        proj: &XlsxProjection,
        metadata: bool,
        for_js: bool,
    ) -> XlsxResult<Option<XlsxRow>> {
        Ok(self
            .next_row_with_formatted(ctx, proj, metadata, for_js, false)?
            .map(|(r, _)| r))
    }

    /// Pulls the next projected row together with optional Excel-formatted display strings
    /// aligned to `row.values` (for `HeaderMode::SheetJs` record derivation).
    fn next_row_with_formatted(
        &mut self,
        ctx: &ScanWorkbookContext,
        proj: &XlsxProjection,
        metadata: bool,
        for_js: bool,
        collect_formatted: bool,
    ) -> XlsxResult<Option<(XlsxRow, Vec<Option<String>>)>> {
        let start_col = self.explicit_range.map_or(1, |r| r.start.col);
        let target_right_col = if let Some(er) = self.explicit_range {
            Some(er.end.col)
        } else if proj.width == WidthMode::Declared {
            self.declared_range.map(|d| d.end.col)
        } else {
            None
        };

        loop {
            // 1. Emit synthesized gap rows before `pending_row` when `empty_rows` is true.
            if let Some((ref pending, _)) = self.pending_row {
                if proj.empty_rows && self.next_gap_row < pending.index {
                    let gap_idx = self.next_gap_row;
                    self.next_gap_row += 1;
                    let explicitly_hidden = self.hidden_rows.remove(&gap_idx);
                    if proj.visible_only && (self.default_rows_hidden || explicitly_hidden) {
                        continue;
                    }
                    let row = self.make_gap_row(
                        gap_idx,
                        start_col,
                        target_right_col,
                        ctx.date_system,
                        proj.visible_only,
                        metadata,
                    );
                    let fmt = vec![None; row.values.len()];
                    return Ok(Some((row, fmt)));
                }
                let (row, fmt) = self.pending_row.take().expect("checked");
                self.next_gap_row = row.index + 1;
                self.last_emitted_row = row.index;
                return Ok(Some((row, fmt)));
            }

            if self.sheet_data_done {
                // Emit trailing empty rows up to explicit_range.end.row if requested.
                if proj.empty_rows
                    && let Some(er) = self.explicit_range
                    && self.next_gap_row <= er.end.row
                {
                    let gap_idx = self.next_gap_row;
                    self.next_gap_row += 1;
                    let explicitly_hidden = self.hidden_rows.remove(&gap_idx);
                    if proj.visible_only && (self.default_rows_hidden || explicitly_hidden) {
                        continue;
                    }
                    let row = self.make_gap_row(
                        gap_idx,
                        start_col,
                        target_right_col,
                        ctx.date_system,
                        proj.visible_only,
                        metadata,
                    );
                    let fmt = vec![None; row.values.len()];
                    return Ok(Some((row, fmt)));
                }
                return Ok(None);
            }

            // 2. Read next `<row>` from XML stream
            let Some(xml) = self.xml.as_mut() else {
                self.sheet_data_done = true;
                return Ok(None);
            };

            let mut found_row = false;
            while let Some(ev) = Some(xml.next_event()?) {
                match ev {
                    XmlEvent::StartElement(se) if se.name.matches(Some(SPREADSHEETML), "row") => {
                        let row_num = se
                            .attr("r")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(self.implicit_row_num + 1);
                        self.implicit_row_num = row_num;
                        if row_num == 0 || row_num > MAX_ROW {
                            return Err(XlsxError::invalid(
                                Some(XlsxErrorReason::InvalidXml),
                                format!("row number {row_num} out of Excel bounds"),
                            )
                            .with_sheet(&self.tab.name));
                        }

                        // Check bounds against explicit_range
                        if let Some(er) = self.explicit_range {
                            if row_num < er.start.row {
                                scan_excluded_row_shared_masters(
                                    xml,
                                    row_num,
                                    &mut self.shared_templates,
                                )?;
                                continue;
                            }
                            if row_num > er.end.row {
                                xml.skip_element()?;
                                self.drain_to_merges()?;
                                break;
                            }
                        }

                        let row_height = se.attr("ht").and_then(|s| s.parse::<f64>().ok());
                        let row_hidden_override = se
                            .attr("hidden")
                            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                        let eff_hidden = row_hidden_override.unwrap_or(self.default_rows_hidden);
                        let row_outline =
                            se.attr("outlineLevel").and_then(|s| s.parse::<u8>().ok());
                        let row_collapsed = se
                            .attr("collapsed")
                            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                        let row_style_id = se.attr("s").and_then(|s| s.parse::<u32>().ok());

                        if proj.visible_only && eff_hidden {
                            self.hidden_rows.insert(row_num);
                            scan_excluded_row_shared_masters(
                                xml,
                                row_num,
                                &mut self.shared_templates,
                            )?;
                            continue;
                        }

                        let row_opt = parse_streaming_row(
                            xml,
                            row_num,
                            row_height,
                            eff_hidden,
                            row_outline,
                            row_collapsed,
                            row_style_id,
                            start_col,
                            target_right_col,
                            self.explicit_range,
                            &self.hidden_cols,
                            &self.col_styles,
                            &mut self.shared_templates,
                            &mut self.visited_cells,
                            &self.notes,
                            &self.links,
                            &self.tab.name,
                            ctx,
                            proj,
                            metadata,
                            for_js,
                            collect_formatted,
                        )?;

                        if let Some(row) = row_opt {
                            self.pending_row = Some(row);
                            found_row = true;
                            break;
                        }
                    }
                    XmlEvent::EndElement(_) => {
                        // End of `</sheetData>`!
                        self.in_sheet_data = false;
                        self.sheet_data_done = true;
                        self.parse_trailing_merges()?;
                        break;
                    }
                    XmlEvent::Eof => {
                        self.in_sheet_data = false;
                        self.sheet_data_done = true;
                        break;
                    }
                    _ => {}
                }
            }
            if !found_row && self.sheet_data_done {
                continue;
            }
        }
    }

    fn make_gap_row(
        &self,
        row_idx: u32,
        start_col: u32,
        target_right_col: Option<u32>,
        date_system: DateSystem,
        visible_only: bool,
        metadata: bool,
    ) -> XlsxRow {
        let mut values = Vec::new();
        if let Some(right) = target_right_col {
            for col in start_col..=right {
                if visible_only && self.hidden_cols.contains(&col) {
                    continue;
                }
                values.push(XlsxValue::Scalar(XlsxScalar::Null));
            }
        }
        let layout = if metadata {
            Some(XlsxScannedRowLayout {
                hidden: self.default_rows_hidden,
                size: None,
                pixels: None,
                outline_level: None,
                collapsed: None,
                style: None,
            })
        } else {
            None
        };
        XlsxRow {
            index: row_idx,
            values,
            date_system,
            cells: if metadata { Some(Vec::new()) } else { None },
            layout,
        }
    }

    /// Drains any unread `<sheetData>` rows without decoding cells and parses `<mergeCells>`.
    fn drain_to_merges(&mut self) -> XlsxResult<()> {
        if self.merges.is_some() {
            return Ok(());
        }
        if self.in_sheet_data
            && let Some(xml) = self.xml.as_mut()
        {
            // Skip remaining children of `<sheetData>` cleanly without decoding cells.
            xml.skip_element()?;
            self.in_sheet_data = false;
        }
        self.sheet_data_done = true;
        self.parse_trailing_merges()
    }

    fn parse_trailing_merges(&mut self) -> XlsxResult<()> {
        if self.merges.is_some() {
            return Ok(());
        }
        let mut found = Vec::new();
        if let Some(xml) = self.xml.as_mut() {
            loop {
                match xml.next_event()? {
                    XmlEvent::StartElement(se) => {
                        if se.name.matches(Some(SPREADSHEETML), "mergeCells") {
                            let mut depth = 1usize;
                            while depth > 0 {
                                match xml.next_event()? {
                                    XmlEvent::StartElement(mc) => {
                                        if depth == 1
                                            && mc.name.matches(Some(SPREADSHEETML), "mergeCell")
                                            && let Some(r) = mc.attr("ref")
                                        {
                                            found.push(r.to_owned());
                                        }
                                        depth += 1;
                                    }
                                    XmlEvent::EndElement(_) => depth -= 1,
                                    XmlEvent::Eof => break,
                                    _ => {}
                                }
                            }
                        } else {
                            xml.skip_element()?;
                        }
                    }
                    XmlEvent::Eof => break,
                    _ => {}
                }
            }
        }
        self.xml = None;
        self.merges = Some(found);
        Ok(())
    }

    /// Consumes and returns the sheet's merged A1 ranges in source order (single-use).
    pub fn take_merge_ranges(&mut self) -> XlsxResult<Vec<String>> {
        if self.merges_consumed {
            return Ok(Vec::new());
        }
        self.drain_to_merges()?;
        self.merges_consumed = true;
        Ok(self.merges.take().unwrap_or_default())
    }
}

fn parse_cols_metadata(
    xml: &mut XmlReader<ZipPartReader>,
    hidden_cols: &mut BTreeSet<u32>,
    col_styles: &mut BTreeMap<u32, u32>,
) -> XlsxResult<()> {
    let mut depth = 1usize;
    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "col") {
                    let is_hidden = se
                        .attr("hidden")
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                    let style_id = se.attr("style").and_then(|s| s.parse::<u32>().ok());
                    if is_hidden || style_id.is_some() {
                        let min = se
                            .attr("min")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, MAX_COL);
                        let max = se
                            .attr("max")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(min)
                            .clamp(min, MAX_COL);
                        if is_hidden {
                            for c in min..=max {
                                hidden_cols.insert(c);
                            }
                        }
                        if let Some(sid) = style_id {
                            for c in min..=max {
                                col_styles.insert(c, sid);
                            }
                        }
                    }
                }
                depth += 1;
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

fn load_worksheet_hyperlinks(
    ctx: &ScanWorkbookContext,
    part: &PartName,
    ws_rels: Option<&crate::ooxml::Relationships>,
) -> XlsxResult<BTreeMap<CellCoord, XlsxLink>> {
    let mut links = BTreeMap::new();
    let mut xml = ctx.reader.open_xml_part(part)?;
    let mut in_worksheet = false;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if !in_worksheet {
                    in_worksheet = true;
                    continue;
                }
                if se.name.matches(Some(SPREADSHEETML), "hyperlinks") {
                    loop {
                        match xml.next_event()? {
                            XmlEvent::StartElement(hl)
                                if hl.name.matches(Some(SPREADSHEETML), "hyperlink") =>
                            {
                                if let Some(ref_s) = hl.attr("ref")
                                    && let Ok(range) = CellRange::parse_a1(ref_s)
                                {
                                    let rid = hl.attr_ns(OFFICE_RELS, "id");
                                    let target = rid
                                        .and_then(|id| ws_rels.and_then(|r| r.by_id(id)))
                                        .map(|r| r.target.clone());
                                    let location = hl.attr("location").map(str::to_owned);
                                    let tooltip = hl.attr("tooltip").map(str::to_owned);
                                    let link = XlsxLink {
                                        target,
                                        location,
                                        tooltip,
                                    };
                                    for r in range.start.row..=range.end.row {
                                        for c in range.start.col..=range.end.col {
                                            links
                                                .insert(CellCoord { row: r, col: c }, link.clone());
                                        }
                                    }
                                }
                                xml.skip_element()?;
                            }
                            XmlEvent::StartElement(_) => xml.skip_element()?,
                            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
                            _ => {}
                        }
                    }
                    break;
                }
                xml.skip_element()?;
            }
            XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(links)
}

/// Scans an excluded `<row>` solely to record any `<f t="shared" si="..." ref="...">` master
/// definitions so follower cells in subsequent included rows can expand their formulas.
fn scan_excluded_row_shared_masters(
    xml: &mut XmlReader<ZipPartReader>,
    row_num: u32,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
) -> XlsxResult<()> {
    let mut implicit_col = 0u32;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.matches(Some(SPREADSHEETML), "c") => {
                let coord = if let Some(r_attr) = se.attr("r") {
                    CellCoord::parse_a1(r_attr).unwrap_or(CellCoord {
                        row: row_num,
                        col: implicit_col.saturating_add(1),
                    })
                } else {
                    CellCoord {
                        row: row_num,
                        col: implicit_col.saturating_add(1),
                    }
                };
                implicit_col = coord.col;

                let mut depth = 1usize;
                while depth > 0 {
                    match xml.next_event()? {
                        XmlEvent::StartElement(fe)
                            if depth == 1 && fe.name.matches(Some(SPREADSHEETML), "f") =>
                        {
                            let is_shared = fe.attr("t") == Some("shared");
                            let fsi = fe.attr("si").and_then(|s| s.parse::<u32>().ok());
                            let fref = fe.attr("ref").map(str::to_owned);
                            let raw_expr = xml.read_text_element()?;
                            let trimmed = raw_expr.strip_prefix('=').unwrap_or(&raw_expr);
                            if is_shared
                                && let Some(si) = fsi
                                && !trimmed.is_empty()
                            {
                                let gr = fref
                                    .as_deref()
                                    .and_then(|r| CellRange::parse_a1(r).ok())
                                    .unwrap_or_else(|| CellRange::single(coord));
                                shared_templates.insert(si, (coord, gr, trimmed.to_owned()));
                            }
                        }
                        XmlEvent::StartElement(_) => {
                            depth += 1;
                        }
                        XmlEvent::EndElement(_) => {
                            depth -= 1;
                        }
                        XmlEvent::Eof => break,
                        _ => {}
                    }
                }
            }
            XmlEvent::StartElement(_) => {
                xml.skip_element()?;
            }
            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn parse_streaming_row(
    xml: &mut XmlReader<ZipPartReader>,
    row_num: u32,
    row_height: Option<f64>,
    eff_hidden: bool,
    row_outline: Option<u8>,
    row_collapsed: Option<bool>,
    row_style_id: Option<u32>,
    start_col: u32,
    target_right_col: Option<u32>,
    explicit_range: Option<CellRange>,
    hidden_cols: &BTreeSet<u32>,
    col_styles: &BTreeMap<u32, u32>,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    visited_cells: &mut u64,
    notes: &BTreeMap<CellCoord, XlsxNote>,
    links: &BTreeMap<CellCoord, XlsxLink>,
    sheet_name: &str,
    ctx: &ScanWorkbookContext,
    proj: &XlsxProjection,
    metadata: bool,
    for_js: bool,
    collect_formatted: bool,
) -> XlsxResult<Option<(XlsxRow, Vec<Option<String>>)>> {
    let mut row_cells: BTreeMap<u32, (XlsxValue, Option<XlsxStoredCell>, Option<String>)> =
        BTreeMap::new();
    let fmt_proj = collect_formatted.then(|| {
        let mut p = proj.clone();
        p.display_format = Some(crate::xlsx::types::DisplayFormatMode::Excel);
        p
    });
    let mut implicit_col = 0u32;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "c") {
                    let coord = if let Some(r_attr) = se.attr("r") {
                        CellCoord::parse_a1(r_attr).map_err(|e| {
                            XlsxError::invalid(Some(XlsxErrorReason::InvalidXml), e.message.clone())
                                .with_sheet(sheet_name)
                        })?
                    } else {
                        CellCoord::new(row_num, implicit_col + 1)?
                    };
                    implicit_col = coord.col;

                    *visited_cells += 1;
                    if *visited_cells > ctx.max_cells {
                        return Err(XlsxError::limit(format!(
                            "populated cell count exceeds limit of {}",
                            ctx.max_cells
                        ))
                        .with_cell(sheet_name, coord.to_a1()));
                    }

                    let cell_style_id = se.attr("s").and_then(|s| s.parse::<u32>().ok());
                    let effective_style_id = cell_style_id
                        .or(row_style_id)
                        .or_else(|| col_styles.get(&coord.col).copied());
                    let cell_type = se.attr("t").unwrap_or("n").to_owned();
                    let has_cm = se.attr("cm").is_some();

                    let (raw_val, ss_idx, raw_num, raw_iso, grp) = parse_streaming_cell_body(
                        xml,
                        coord,
                        effective_style_id,
                        &cell_type,
                        has_cm,
                        shared_templates,
                        sheet_name,
                        ctx,
                    )?;

                    if let Some(er) = explicit_range
                        && (coord.col < er.start.col || coord.col > er.end.col)
                    {
                        continue;
                    }
                    if coord.col < start_col {
                        continue;
                    }

                    let addr = coord.to_a1();
                    let cell_ctx = ProjectCellContext {
                        date_system: ctx.date_system,
                        style_id: effective_style_id,
                        styles: &ctx.styles,
                        raw_number_text: raw_num.as_deref(),
                        raw_iso_text: raw_iso.as_deref(),
                        for_js,
                        sheet: Some(sheet_name),
                        address: Some(&addr),
                    };
                    let projected = project_cell_value(&raw_val, proj, &cell_ctx)?;
                    let formatted_text = if let Some(fp) = fmt_proj.as_ref() {
                        project_cell_value(&raw_val, fp, &cell_ctx)?.as_plain_text()
                    } else {
                        None
                    };

                    let stored_meta = if metadata {
                        Some(XlsxStoredCell {
                            address: addr,
                            index: coord.row,
                            column: coord.col,
                            value: projected.clone(),
                            shared_string_index: ss_idx,
                            formula_group: grp,
                            style: cell_style_id.map(|sid| ctx.styles.resolve_xf(sid)),
                            style_name: cell_style_id
                                .and_then(|sid| ctx.styles.style_name_of_xf(sid)),
                            link: links.get(&coord).cloned(),
                            note: notes.get(&coord).cloned(),
                        })
                    } else {
                        None
                    };

                    row_cells.insert(coord.col, (projected, stored_meta, formatted_text));
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    let max_col = row_cells.keys().next_back().copied();
    let last_col = match (target_right_col, max_col) {
        (Some(tr), Some(mc)) => Some(tr.max(mc)),
        (Some(tr), None) => Some(tr),
        (None, Some(mc)) => Some(mc),
        (None, None) => None,
    };

    let mut values = Vec::new();
    let mut formatted = Vec::new();
    let mut stored_cells = Vec::new();
    let mut has_non_null = false;

    if let Some(lc) = last_col {
        for col in start_col..=lc {
            if proj.visible_only && hidden_cols.contains(&col) {
                continue;
            }
            if let Some((val, meta, fmt_text)) = row_cells.remove(&col) {
                if !val.is_null() {
                    has_non_null = true;
                }
                values.push(val);
                if collect_formatted {
                    formatted.push(fmt_text);
                }
                if let Some(m) = meta {
                    stored_cells.push(m);
                }
            } else {
                values.push(XlsxValue::Scalar(XlsxScalar::Null));
                if collect_formatted {
                    formatted.push(None);
                }
            }
        }
    }

    if explicit_range.is_none() && target_right_col.is_none() {
        while values.last().is_some_and(XlsxValue::is_null) {
            values.pop();
            if collect_formatted {
                formatted.pop();
            }
        }
    }

    if !has_non_null && !proj.empty_rows {
        return Ok(None);
    }

    let layout = if metadata {
        Some(XlsxScannedRowLayout {
            hidden: eff_hidden,
            size: row_height,
            pixels: None,
            outline_level: row_outline,
            collapsed: row_collapsed,
            style: row_style_id.map(|sid| ctx.styles.resolve_xf(sid)),
        })
    } else {
        None
    };

    Ok(Some((
        XlsxRow {
            index: row_num,
            values,
            date_system: ctx.date_system,
            cells: if metadata { Some(stored_cells) } else { None },
            layout,
        },
        formatted,
    )))
}

type StreamingCellParsed = (
    XlsxValue,
    Option<u32>,
    Option<String>,
    Option<String>,
    Option<XlsxFormulaGroup>,
);

#[allow(clippy::too_many_arguments)]
fn parse_streaming_cell_body(
    xml: &mut XmlReader<ZipPartReader>,
    coord: CellCoord,
    style_id: Option<u32>,
    cell_type: &str,
    has_cm: bool,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    sheet_name: &str,
    ctx: &ScanWorkbookContext,
) -> XlsxResult<StreamingCellParsed> {
    struct StreamingFormulaInfo {
        ft: String,
        fref: Option<String>,
        fsi: Option<u32>,
        expr: String,
        r1: Option<String>,
        r2: Option<String>,
        dtr: Option<bool>,
        dt2d: Option<bool>,
        del1: Option<bool>,
        del2: Option<bool>,
    }
    let mut v_text: Option<String> = None;
    let mut f_info: Option<StreamingFormulaInfo> = None;
    let mut inline_val: Option<XlsxValue> = None;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "v") {
                    v_text = Some(read_element_text(xml)?);
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "f") {
                    let ft = se.attr("t").unwrap_or("normal").to_owned();
                    let fref = se.attr("ref").map(str::to_owned);
                    let fsi = se.attr("si").and_then(|s| s.parse::<u32>().ok());
                    let r1 = se.attr("r1").map(str::to_owned);
                    let r2 = se.attr("r2").map(str::to_owned);
                    let parse_bool =
                        |v: Option<&str>| v.map(|s| s == "1" || s.eq_ignore_ascii_case("true"));
                    let dtr = parse_bool(se.attr("dtr"));
                    let dt2d = parse_bool(se.attr("dt2D"));
                    let del1 = parse_bool(se.attr("del1"));
                    let del2 = parse_bool(se.attr("del2"));
                    let expr = read_element_text(xml)?;
                    f_info = Some(StreamingFormulaInfo {
                        ft,
                        fref,
                        fsi,
                        expr,
                        r1,
                        r2,
                        dtr,
                        dt2d,
                        del1,
                        del2,
                    });
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "is") {
                    inline_val = Some(read_inline_str_streaming(xml)?);
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    let (nf_id, custom) = style_id
        .map(|sid| ctx.styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let temporal_kind = classify_temporal_format(Some(nf_id), custom, None);

    // Formula cell
    if let Some(fi) = f_info {
        let StreamingFormulaInfo {
            ft,
            fref,
            fsi,
            expr: raw_expr,
            r1,
            r2,
            dtr,
            dt2d,
            del1,
            del2,
        } = fi;
        let (expr, kind, range, grp) = match ft.as_str() {
            "shared" => {
                if let Some(si) = fsi {
                    if !raw_expr.is_empty() {
                        let gr = fref
                            .as_deref()
                            .and_then(|r| CellRange::parse_a1(r).ok())
                            .unwrap_or_else(|| CellRange::single(coord));
                        shared_templates.insert(si, (coord, gr, raw_expr.clone()));
                        let fg = XlsxFormulaGroup {
                            master: coord.to_a1(),
                            range: gr.to_a1(),
                            kind: "shared".to_owned(),
                            formula: Some(raw_expr.clone()),
                            input1: None,
                            input2: None,
                            row_input: None,
                            two_dimensional: None,
                            deleted1: None,
                            deleted2: None,
                        };
                        (raw_expr, XlsxFormulaKind::Normal, None, Some(fg))
                    } else if let Some((master, gr, mexpr)) = shared_templates.get(&si) {
                        let tr = translate_formula(
                            mexpr,
                            i64::from(coord.row) - i64::from(master.row),
                            i64::from(coord.col) - i64::from(master.col),
                        );
                        let fg = XlsxFormulaGroup {
                            master: master.to_a1(),
                            range: gr.to_a1(),
                            kind: "shared".to_owned(),
                            formula: Some(mexpr.clone()),
                            input1: None,
                            input2: None,
                            row_input: None,
                            two_dimensional: None,
                            deleted1: None,
                            deleted2: None,
                        };
                        (tr, XlsxFormulaKind::Normal, None, Some(fg))
                    } else {
                        (raw_expr, XlsxFormulaKind::Normal, None, None)
                    }
                } else {
                    (raw_expr, XlsxFormulaKind::Normal, None, None)
                }
            }
            "array" => {
                let k = if has_cm {
                    XlsxFormulaKind::Dynamic
                } else {
                    XlsxFormulaKind::Array
                };
                let gr = fref.unwrap_or_else(|| coord.to_a1());
                let fg = XlsxFormulaGroup {
                    master: coord.to_a1(),
                    range: gr.clone(),
                    kind: k.as_str().to_owned(),
                    formula: Some(raw_expr.clone()),
                    input1: None,
                    input2: None,
                    row_input: None,
                    two_dimensional: None,
                    deleted1: None,
                    deleted2: None,
                };
                (raw_expr, k, Some(gr), Some(fg))
            }
            "dataTable" => {
                let gr = fref.unwrap_or_else(|| coord.to_a1());
                let fg = XlsxFormulaGroup {
                    master: coord.to_a1(),
                    range: gr.clone(),
                    kind: "whatIf".to_owned(),
                    formula: None,
                    input1: r1,
                    input2: r2,
                    row_input: dtr,
                    two_dimensional: dt2d,
                    deleted1: del1,
                    deleted2: del2,
                };
                (raw_expr, XlsxFormulaKind::Normal, Some(gr), Some(fg))
            }
            _ => (raw_expr, XlsxFormulaKind::Normal, None, None),
        };

        let mut raw_num = None;
        let cached = if let Some(txt) = v_text {
            match cell_type {
                "str" => Some(Box::new(XlsxScalar::String(
                    crate::ooxml::xml::chars::unescape_excel_xstring(&txt),
                ))),
                "b" => Some(Box::new(XlsxScalar::Bool(
                    txt == "1" || txt.eq_ignore_ascii_case("true"),
                ))),
                "e" => Some(Box::new(XlsxScalar::Error(XlsxErrorValue { error: txt }))),
                "d" => {
                    let temp = iso_string_to_temporal(&txt, ctx.date_system)?;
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

        return Ok((
            XlsxValue::Formula(XlsxFormula {
                formula: expr,
                cached,
                range,
                kind,
            }),
            None,
            raw_num,
            None,
            grp,
        ));
    }

    // Non-formula cells
    match cell_type {
        "s" => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let idx: u32 = txt.trim().parse().map_err(|_| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!("malformed shared string index {txt:?}"),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let entry = ctx.sst.get(idx).ok_or_else(|| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!(
                        "shared string index {idx} out of bounds (table length {})",
                        ctx.sst.len()
                    ),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let val = if let Some(runs) = &entry.runs {
                XlsxValue::RichText(runs.clone())
            } else {
                XlsxValue::Scalar(XlsxScalar::String(entry.text.clone()))
            };
            Ok((val, Some(idx), None, None, None))
        }
        "inlineStr" => Ok((
            inline_val.unwrap_or_else(|| XlsxValue::Scalar(XlsxScalar::String(String::new()))),
            None,
            None,
            None,
            None,
        )),
        "str" => Ok((
            XlsxValue::Scalar(XlsxScalar::String(
                v_text
                    .map(|s| crate::ooxml::xml::chars::unescape_excel_xstring(&s))
                    .unwrap_or_default(),
            )),
            None,
            None,
            None,
            None,
        )),
        "b" => {
            let txt = v_text.unwrap_or_default();
            let b = txt.trim() == "1" || txt.trim().eq_ignore_ascii_case("true");
            Ok((
                XlsxValue::Scalar(XlsxScalar::Bool(b)),
                None,
                None,
                None,
                None,
            ))
        }
        "e" => Ok((
            XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue {
                error: v_text.unwrap_or_default(),
            })),
            None,
            None,
            None,
            None,
        )),
        "d" => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.trim().is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let temp = iso_string_to_temporal(&txt, ctx.date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
            Ok((
                XlsxValue::Scalar(XlsxScalar::Temporal(temp)),
                None,
                None,
                Some(txt),
                None,
            ))
        }
        _ => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.trim().is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let n: f64 = txt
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
                    serial: n,
                    kind: tk,
                }))
            } else {
                XlsxValue::Scalar(XlsxScalar::Number(n))
            };
            Ok((val, None, Some(txt), None, None))
        }
    }
}

fn read_inline_str_streaming(xml: &mut XmlReader<ZipPartReader>) -> XlsxResult<XlsxValue> {
    let mut text = String::new();
    let mut runs: Vec<XlsxRun> = Vec::new();
    let mut is_rich = false;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "t") {
                    let raw = read_element_text(xml)?;
                    text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(&raw));
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "r") {
                    is_rich = true;
                    runs.push(read_rich_run(xml)?);
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    if is_rich {
        Ok(XlsxValue::RichText(runs))
    } else {
        Ok(XlsxValue::Scalar(XlsxScalar::String(text)))
    }
}

/// Streaming single-sheet row scanner (`scanXlsxRows`).
pub struct XlsxRowScanner {
    ctx: ScanWorkbookContext,
    cursor: ActiveSheetCursor,
    proj: XlsxProjection,
    metadata: bool,
    for_js: bool,
    closed: bool,
}

impl XlsxRowScanner {
    /// Opens a streaming row scanner for one worksheet.
    pub fn open(source: ZipSource, options: XlsxScanOptions, for_js: bool) -> XlsxResult<Self> {
        let mut proj = options.projection.clone();
        if let Some(r) = &options.range {
            proj.range = Some(r.clone());
        }
        if let Some(f) = options.formulas {
            proj.formulas = f;
        }
        if let Some(e) = options.empty_rows {
            proj.empty_rows = e;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;

        let ctx = ScanWorkbookContext::open(source, options.limits)?;
        let tab_idx = ctx.resolve_target_worksheet(&options)?;
        let (tab, part_opt) = ctx.tabs[tab_idx].clone();
        let part = part_opt.ok_or_else(|| {
            XlsxError::invalid(
                Some(XlsxErrorReason::InvalidZip),
                format!("worksheet {:?} has no valid OPC part", tab.name),
            )
        })?;
        let cursor = ActiveSheetCursor::open(&ctx, tab, &part, explicit_range, options.metadata)?;

        Ok(Self {
            ctx,
            cursor,
            proj,
            metadata: options.metadata,
            for_js,
            closed: false,
        })
    }

    /// Pulls the next row, or `Ok(None)` at end of sheet.
    pub fn next_row(&mut self) -> XlsxResult<Option<XlsxRow>> {
        if self.closed {
            return Ok(None);
        }
        self.cursor
            .next_row(&self.ctx, &self.proj, self.metadata, self.for_js)
    }

    /// Pulls up to `max_rows` rows in one batch (used by async Node thread pool / Python GIL-free batching).
    pub fn next_batch(&mut self, max_rows: usize) -> XlsxResult<Vec<XlsxRow>> {
        let mut batch = Vec::with_capacity(max_rows.min(256));
        for _ in 0..max_rows {
            match self.next_row()? {
                Some(row) => batch.push(row),
                None => break,
            }
        }
        Ok(batch)
    }

    /// Closes the scanner and releases underlying resources.
    pub fn close(&mut self) {
        self.closed = true;
        self.cursor.xml = None;
    }
}

/// Multi-sheet streaming scanner (`scanXlsxSheets`).
pub struct XlsxSheetScanner {
    ctx: ScanWorkbookContext,
    ws_tab_indices: Vec<usize>,
    next_ws_pos: usize,
    current: Option<ActiveSheetCursor>,
    proj: XlsxProjection,
    explicit_range: Option<CellRange>,
    metadata: bool,
    for_js: bool,
    closed: bool,
}

impl XlsxSheetScanner {
    /// Opens a streaming scanner over worksheets in workbook order.
    pub fn open(source: ZipSource, options: XlsxScanOptions, for_js: bool) -> XlsxResult<Self> {
        let mut proj = options.projection.clone();
        if let Some(r) = &options.range {
            proj.range = Some(r.clone());
        }
        if let Some(f) = options.formulas {
            proj.formulas = f;
        }
        if let Some(e) = options.empty_rows {
            proj.empty_rows = e;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;

        let ctx = ScanWorkbookContext::open(source, options.limits)?;
        let ws_tab_indices = if options.active || options.sheet.is_some() {
            vec![ctx.resolve_target_worksheet(&options)?]
        } else {
            ctx.tabs
                .iter()
                .enumerate()
                .filter_map(|(i, (t, _))| (t.kind == "worksheet").then_some(i))
                .collect()
        };

        Ok(Self {
            ctx,
            ws_tab_indices,
            next_ws_pos: 0,
            current: None,
            proj,
            explicit_range,
            metadata: options.metadata,
            for_js,
            closed: false,
        })
    }

    /// Advances to the next worksheet, closing the previous sheet cursor.
    ///
    /// Returns `(tab, date_system, declared_range)` immediately after parsing the worksheet header.
    pub fn next_sheet(&mut self) -> XlsxResult<Option<(XlsxTab, DateSystem, Option<String>)>> {
        if self.closed {
            return Ok(None);
        }
        // Close previous sheet first
        self.current = None;

        if self.next_ws_pos >= self.ws_tab_indices.len() {
            return Ok(None);
        }
        let tab_idx = self.ws_tab_indices[self.next_ws_pos];
        self.next_ws_pos += 1;

        let (tab, part_opt) = self.ctx.tabs[tab_idx].clone();
        let part = part_opt.ok_or_else(|| {
            XlsxError::invalid(
                Some(XlsxErrorReason::InvalidZip),
                format!("worksheet {:?} has no valid OPC part", tab.name),
            )
        })?;
        let cursor = ActiveSheetCursor::open(
            &self.ctx,
            tab.clone(),
            &part,
            self.explicit_range,
            self.metadata,
        )?;
        let declared = cursor.declared_range_str();
        self.current = Some(cursor);
        Ok(Some((tab, self.ctx.date_system, declared)))
    }

    /// Pulls the next row from the currently active scanned sheet.
    pub fn next_row(&mut self) -> XlsxResult<Option<XlsxRow>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(None);
        };
        cur.next_row(&self.ctx, &self.proj, self.metadata, self.for_js)
    }

    /// Pulls a batch of rows from the currently active scanned sheet.
    pub fn next_row_batch(&mut self, max_rows: usize) -> XlsxResult<Vec<XlsxRow>> {
        let mut out = Vec::with_capacity(max_rows.min(256));
        for _ in 0..max_rows {
            match self.next_row()? {
                Some(r) => out.push(r),
                None => break,
            }
        }
        Ok(out)
    }

    /// Drains the active scanned sheet with record selection and projection options applied,
    /// converting the selected rows into [`XlsxRecord`] entries.
    pub fn collect_records(
        &mut self,
        opts: &XlsxRecordOptions,
        has_explicit_projection: bool,
    ) -> XlsxResult<Vec<XlsxRecord>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(Vec::new());
        };
        let mut proj = if has_explicit_projection || opts.projection != XlsxProjection::default() {
            opts.projection.clone()
        } else {
            self.proj.clone()
        };
        if let Some(r) = &opts.range {
            proj.range = Some(r.clone());
        }
        if opts.visible_only {
            proj.visible_only = true;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;
        let col_start = explicit_range.map_or(1, |r| r.start.col);

        cur.explicit_range = explicit_range;
        if cur.last_emitted_row == 0 {
            cur.next_gap_row = explicit_range.map_or(1, |r| r.start.row);
        }

        let need_formatted = opts.header_mode == crate::xlsx::types::HeaderMode::SheetJs;
        let mut all_rows = Vec::new();
        while let Some((r, fmt)) =
            cur.next_row_with_formatted(&self.ctx, &proj, false, self.for_js, need_formatted)?
        {
            let formatted = if need_formatted {
                fmt
            } else {
                vec![None; r.values.len()]
            };
            all_rows.push((r.index, r.values, formatted));
        }
        build_records_from_rows(all_rows, col_start, opts)
    }

    /// Drains any unread rows on the current sheet and returns its merged A1 ranges in source order.
    pub fn take_merge_ranges(&mut self) -> XlsxResult<Vec<String>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(Vec::new());
        };
        cur.take_merge_ranges()
    }

    /// Closes the sheet scanner and drops any open sheet streams.
    pub fn close(&mut self) {
        self.closed = true;
        self.current = None;
    }
}

/// Ensures `FormulaProjection` import stays used for doc tests.
const _: FormulaProjection = FormulaProjection::Formula;
