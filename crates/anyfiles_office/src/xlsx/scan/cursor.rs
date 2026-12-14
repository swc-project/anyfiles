use std::collections::{BTreeMap, BTreeSet};

use super::row_parser::{
    load_worksheet_hyperlinks, parse_cols_metadata, parse_streaming_row,
    scan_excluded_row_shared_masters,
};
use crate::ooxml::ns::{OFFICE_RELS, SPREADSHEETML, rel_type};
use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::{XmlElement, XmlEvent, XmlReader};
use crate::ooxml::{PackageReader, ZipPartReader, ZipSource};
use crate::xlsx::address::{CellCoord, CellRange, MAX_ROW, sheet_names_eq};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{
    RequestedKey, XlsxError, XlsxErrorCode, XlsxErrorReason, XlsxLimits, XlsxResult,
};
use crate::xlsx::objects::parse_comments_xml;
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetSelector, WidthMode, XlsxLink, XlsxNote, XlsxProjection, XlsxRow, XlsxScalar,
    XlsxScanOptions, XlsxScannedRowLayout, XlsxTab, XlsxValue,
};
use crate::xlsx::workbook::{
    parse_workbook_active_tab_index, parse_workbook_date_system, parse_workbook_tab_descriptors,
    resolve_workbook_part,
};

/// Shared workbook context loaded once per streaming scan session.
pub(super) struct ScanWorkbookContext {
    pub(super) reader: Option<PackageReader>,
    pub(super) date_system: DateSystem,
    pub(super) styles: StyleSheet,
    pub(super) sst: SharedStringTable,
    pub(super) tabs: Vec<(XlsxTab, Option<PartName>)>,
    pub(super) active_tab_index: usize,
    pub(super) max_cells: u64,
}

impl ScanWorkbookContext {
    pub(super) fn reader(&self) -> XlsxResult<&PackageReader> {
        self.reader
            .as_ref()
            .ok_or_else(|| XlsxError::value("scanner is closed"))
    }

    pub(super) fn open(source: ZipSource, limits: XlsxLimits) -> XlsxResult<Self> {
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
            reader: Some(reader),
            date_system,
            styles,
            sst,
            tabs,
            active_tab_index,
            max_cells: limits.max_cells,
        })
    }

    pub(super) fn resolve_target_worksheet(&self, options: &XlsxScanOptions) -> XlsxResult<usize> {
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
    pub(super) xml: Option<XmlReader<ZipPartReader>>,
    in_sheet_data: bool,
    sheet_data_done: bool,
    merges: Option<Vec<String>>,
    merges_consumed: bool,
    pub(super) explicit_range: Option<CellRange>,
    pub(super) next_gap_row: u32,
    pub(super) last_emitted_row: u32,
    pending_row: Option<(XlsxRow, Vec<Option<String>>)>,
    implicit_row_num: u32,
    shared_templates: BTreeMap<u32, (CellCoord, CellRange, String)>,
    visited_cells: u64,
    notes: BTreeMap<CellCoord, XlsxNote>,
    links: BTreeMap<CellCoord, XlsxLink>,
}

impl ActiveSheetCursor {
    pub(super) fn open(
        ctx: &ScanWorkbookContext,
        tab: XlsxTab,
        part: &PartName,
        explicit_range: Option<CellRange>,
        load_metadata: bool,
    ) -> XlsxResult<Self> {
        let reader = ctx.reader()?;
        let mut xml = reader.open_xml_part(part)?;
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
            let ws_rels = reader.read_part_rels(part).ok();
            if let Some(ref rels) = ws_rels
                && let Some(crel) = rels.first_by_type(rel_type::COMMENTS)
                && let Ok(cp) = crel.resolve_internal(Some(part))
                && reader.has_part(&cp)
                && let Ok(cdoc) = reader.read_xml_part(&cp)
                && let Ok(parsed) = parse_comments_xml(&cdoc)
            {
                for (coord, note) in parsed {
                    notes.insert(coord, note);
                }
            }
            match load_worksheet_hyperlinks(ctx, part, ws_rels.as_ref(), &tab.name) {
                Ok(parsed_links) => links = parsed_links,
                Err(e) if e.code == XlsxErrorCode::Limit => return Err(e),
                Err(_) => {}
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

    /// Returns the hidden columns of the sheet, which `visibleOnly` projections omit.
    pub(super) fn hidden_cols(&self) -> &BTreeSet<u32> {
        &self.hidden_cols
    }

    /// Returns the `<dimension ref="..."/>` string parsed before the first row, or `None`.
    pub fn declared_range_str(&self) -> Option<String> {
        self.declared_range.map(|r| r.to_a1())
    }

    /// Pulls the next projected row from this worksheet.
    pub(super) fn next_row(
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
    pub(super) fn next_row_with_formatted(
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
                                    &mut self.visited_cells,
                                    ctx.max_cells,
                                    &self.tab.name,
                                )
                                .map_err(|e| e.with_sheet(&self.tab.name))?;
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
                                &mut self.visited_cells,
                                ctx.max_cells,
                                &self.tab.name,
                            )
                            .map_err(|e| e.with_sheet(&self.tab.name))?;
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
    pub(super) fn drain_to_merges(&mut self) -> XlsxResult<()> {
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
