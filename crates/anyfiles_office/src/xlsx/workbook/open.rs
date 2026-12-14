use std::collections::{BTreeMap, BTreeSet};

use super::workbook_xml::{combine_core_props, ooxml_custom_to_map};
use super::{ChartSheet, OpaqueTab, WorkbookTab, XlsxWorkbook, resolve_workbook_part};
use crate::ooxml::ns::{
    self, CHART, DRAWINGML, OFFICE_RELS, SPREADSHEET_DRAWING, SPREADSHEETML, rel_type,
};
use crate::ooxml::part_name::{PartKey, PartName};
use crate::ooxml::relationships::{Relationships, TargetMode};
use crate::ooxml::xml::{XmlDocument, XmlElement};
use crate::ooxml::{Package, PackageReader, ZipSource};
use crate::xlsx::address::{CellRange, split_sheet_qualified_ref};
use crate::xlsx::charts::{extract_chart_caches, parse_chart_xml};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxErrorCode, XlsxErrorReason, XlsxLimits, XlsxResult};
use crate::xlsx::objects::{
    apply_comments_vml, parse_anchor_element, parse_comments_xml, parse_table_xml,
    parse_textbox_formatting,
};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetVisibility, XlsxAnchorSpec, XlsxBookView, XlsxCalculation, XlsxChainEntry,
    XlsxDefinedName, XlsxImage, XlsxInfo, XlsxLink, XlsxObject, XlsxReadOptions, XlsxTab,
    XlsxTextBox, XlsxWorkbookProtection,
};
use crate::xlsx::worksheet::Worksheet;

impl XlsxWorkbook {
    /// Inspects workbook metadata and tab inventory without inflating any worksheet XML.
    pub fn inspect(source: ZipSource, limits: XlsxLimits) -> XlsxResult<XlsxInfo> {
        limits.validate()?;
        let reader = PackageReader::open(source, limits.to_ooxml_limits())?;
        let wb_part = resolve_workbook_part(&reader)?;
        let wb_doc = reader.read_xml_part(&wb_part)?;
        let wb_rels = reader.read_part_rels(&wb_part)?;

        let date_system = parse_workbook_date_system(&wb_doc);
        let active_idx = parse_workbook_active_tab_index(&wb_doc);
        let tabs = parse_workbook_tab_descriptors(&wb_doc, &wb_rels);
        let active_tab = tabs
            .get(active_idx)
            .or_else(|| tabs.first())
            .map(|t| t.name.clone())
            .unwrap_or_default();

        let core_ooxml = reader.read_core_properties()?.unwrap_or_default();
        let ext_ooxml = reader.read_extended_properties()?.unwrap_or_default();
        let custom_ooxml = reader.read_custom_properties()?.unwrap_or_default();

        let properties = combine_core_props(&core_ooxml, &ext_ooxml);
        let custom_properties = ooxml_custom_to_map(&custom_ooxml);

        Ok(XlsxInfo {
            tabs,
            active_tab,
            date_system,
            properties,
            extended_properties: ext_ooxml,
            custom_properties,
        })
    }

    /// Opens an existing XLSX workbook for lossless reading and editing.
    pub fn open(source: ZipSource, options: &XlsxReadOptions) -> XlsxResult<Self> {
        options.limits.validate()?;
        let reader = PackageReader::open(source, options.limits.to_ooxml_limits())?;
        let wb_part = resolve_workbook_part(&reader)?;
        let dialect = reader.dialect();

        // Reject macro-enabled or non-XLSX office packages cleanly if workbook content type is wrong.
        if let Some(ct) = reader.content_type_of(&wb_part)
            && (ct.contains("macroEnabled")
                || ct.contains("wordprocessingml")
                || ct.contains("presentationml"))
        {
            return Err(XlsxError::unsupported(
                Some(XlsxErrorReason::UnsupportedFormat),
                format!("unsupported office document content type {ct:?}"),
            ));
        }

        let wb_doc = reader.read_xml_part(&wb_part)?;
        let wb_rels = reader.read_part_rels(&wb_part)?;
        let date_system = parse_workbook_date_system(&wb_doc);
        let active_idx = parse_workbook_active_tab_index(&wb_doc);
        let view = parse_workbook_view(&wb_doc);
        let calculation = parse_workbook_calc(&wb_doc);
        let (protection, preserved_protection_attrs) = parse_workbook_protection(&wb_doc);
        let initial_protection = protection.clone();
        let privacy = wb_doc
            .root
            .child(Some(SPREADSHEETML), "workbookPr")
            .and_then(|e| e.attr("filterPrivacy"))
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));

        // Styles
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

        // Shared strings
        let (sst, source_used_shared_strings) =
            if let Some(rel) = wb_rels.first_by_type(rel_type::SHARED_STRINGS) {
                let ssp = rel.resolve_internal(Some(&wb_part))?;
                if reader.has_part(&ssp) {
                    let sreader = reader.open_part(&ssp)?;
                    (
                        SharedStringTable::load(sreader, reader.limits().max_xml_depth)?,
                        true,
                    )
                } else {
                    return Err(XlsxError::invalid(
                        Some(XlsxErrorReason::InvalidZip),
                        format!("dangling sharedStrings relationship targets missing part {ssp}"),
                    ));
                }
            } else {
                (SharedStringTable::new(), false)
            };

        // Theme
        let theme = if let Some(rel) = wb_rels.first_by_type(rel_type::THEME) {
            let tp = rel.resolve_internal(Some(&wb_part))?;
            if reader.has_part(&tp) {
                Some(reader.read_part_bytes(&tp)?)
            } else {
                None
            }
        } else {
            None
        };

        // Calculation chain
        let calculation_chain = if let Some(rel) = wb_rels.first_by_type(rel_type::CALC_CHAIN) {
            let cp = rel.resolve_internal(Some(&wb_part))?;
            if reader.has_part(&cp) {
                let cdoc = reader.read_xml_part(&cp)?;
                parse_calc_chain(&cdoc)
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        // Document properties
        let core_ooxml = reader.read_core_properties()?.unwrap_or_default();
        let ext_ooxml = reader.read_extended_properties()?.unwrap_or_default();
        let custom_ooxml = reader.read_custom_properties()?.unwrap_or_default();
        let properties = combine_core_props(&core_ooxml, &ext_ooxml);
        let custom_properties = ooxml_custom_to_map(&custom_ooxml);

        let opaque_kinds: BTreeSet<String> = options.opaque.iter().cloned().collect();

        // Tabs (worksheets, chartsheets, opaque tabs)
        let mut tabs = Vec::new();
        let mut max_sheet_id = 0u32;
        let mut selected_tabs = Vec::new();
        let mut source_part_rels: BTreeMap<PartKey, Relationships> = BTreeMap::new();

        if let Some(sheets_el) = wb_doc.root.child(Some(SPREADSHEETML), "sheets") {
            for s_el in sheets_el.children_named(Some(SPREADSHEETML), "sheet") {
                let Some(name) = s_el.attr("name").map(str::to_owned) else {
                    continue;
                };
                let id = s_el
                    .attr("sheetId")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(max_sheet_id.saturating_add(1));
                max_sheet_id = max_sheet_id.max(id);
                let visibility = match s_el.attr("state") {
                    Some("hidden") => SheetVisibility::Hidden,
                    Some("veryHidden") => SheetVisibility::VeryHidden,
                    _ => SheetVisibility::Visible,
                };
                let rid = s_el.attr_ns(OFFICE_RELS, "id").unwrap_or("").to_owned();
                let Some(rel) = wb_rels.by_id(&rid) else {
                    tabs.push(WorkbookTab::Opaque(OpaqueTab {
                        id,
                        name,
                        visibility,
                        rel_id: rid,
                    }));
                    continue;
                };

                if ns::rel_type_matches(&rel.rel_type, rel_type::WORKSHEET) {
                    let part = rel.resolve_internal(Some(&wb_part))?;
                    let ws_doc = reader.read_xml_part(&part)?;
                    let ws_rels = reader.read_part_rels(&part)?;
                    source_part_rels.insert(part.key(), ws_rels.clone());
                    if ws_doc
                        .root
                        .child(Some(SPREADSHEETML), "sheetViews")
                        .and_then(|svs| svs.child(Some(SPREADSHEETML), "sheetView"))
                        .and_then(|sv| sv.attr("tabSelected"))
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                    {
                        selected_tabs.push(name.clone());
                    }

                    let mut ws = Worksheet::parse_xml(
                        id,
                        name,
                        visibility,
                        part.clone(),
                        &ws_doc,
                        &ws_rels,
                        &sst,
                        &styles,
                        date_system,
                        options.limits.max_cells,
                        &opaque_kinds,
                    )?;

                    // Load related tables
                    if !opaque_kinds.contains("table") {
                        for trel in ws_rels.by_type(rel_type::TABLE) {
                            if let Ok(tp) = trel.resolve_internal(Some(&part))
                                && reader.has_part(&tp)
                                && let Ok(tdoc) = reader.read_xml_part(&tp)
                                && let Ok(tbl) = parse_table_xml(&tdoc, &styles)
                            {
                                ws.objects.push(XlsxObject::Table(tbl));
                            }
                        }
                    }

                    // Load related comments/notes
                    if let Some(crel) = ws_rels.first_by_type(rel_type::COMMENTS)
                        && let Ok(cp) = crel.resolve_internal(Some(&part))
                        && reader.has_part(&cp)
                        && let Ok(cdoc) = reader.read_xml_part(&cp)
                        && let Ok(parsed_notes) = parse_comments_xml(&cdoc)
                    {
                        let mut parsed_notes = parsed_notes;
                        // Recover the visibility and size of the note boxes from the VML.
                        for vrel in ws_rels.by_type(rel_type::VML_DRAWING) {
                            if let Ok(vp) = vrel.resolve_internal(Some(&part))
                                && reader.has_part(&vp)
                                && let Ok(vdoc) = reader.read_xml_part(&vp)
                            {
                                apply_comments_vml(&vdoc, &mut parsed_notes);
                            }
                        }
                        for (coord, note) in parsed_notes {
                            ws.notes.insert(coord, note);
                        }
                    }

                    // Load sheet background image (`<picture r:id="..."/>`)
                    if !opaque_kinds.contains("image")
                        && let Some(pic_el) = ws_doc.root.child(Some(SPREADSHEETML), "picture")
                        && let Some(prid) = pic_el.attr_ns(OFFICE_RELS, "id")
                        && let Some(prel) = ws_rels.by_id(prid)
                        && let Ok(mp) = prel.resolve_internal(Some(&part))
                        && reader.has_part(&mp)
                        && let Ok(bytes) = reader.read_part_bytes(&mp)
                    {
                        let media_type = reader
                            .content_type_of(&mp)
                            .unwrap_or("image/png")
                            .to_owned();
                        ws.objects.push(XlsxObject::Image(XlsxImage {
                            name: "background".to_owned(),
                            anchor: XlsxAnchorSpec::Range("A1".to_owned()),
                            data: bytes,
                            media_type,
                            fallback_png: None,
                            alt: None,
                            title: None,
                            link: None,
                            placement: Some("background".to_owned()),
                            decorative: None,
                        }));
                    }

                    // Load related drawing (charts, images, text boxes)
                    if let Some(drel) = ws_rels.first_by_type(rel_type::DRAWING)
                        && let Ok(dp) = drel.resolve_internal(Some(&part))
                        && reader.has_part(&dp)
                        && let Ok(ddoc) = reader.read_xml_part(&dp)
                    {
                        let drels = reader.read_part_rels(&dp).unwrap_or_default();
                        source_part_rels.insert(dp.key(), drels.clone());
                        load_drawing_objects(&reader, &dp, &ddoc, &drels, &mut ws, &opaque_kinds)?;
                    }

                    tabs.push(WorkbookTab::Worksheet(ws));
                } else if ns::rel_type_matches(&rel.rel_type, rel_type::CHARTSHEET) {
                    let part = rel.resolve_internal(Some(&wb_part))?;
                    let cs_rels = reader.read_part_rels(&part)?;
                    source_part_rels.insert(part.key(), cs_rels.clone());
                    let mut chart_opt = None;
                    let mut cache = Vec::new();
                    if let Some(drel) = cs_rels.first_by_type(rel_type::DRAWING)
                        && let Ok(dp) = drel.resolve_internal(Some(&part))
                        && reader.has_part(&dp)
                    {
                        let drels = reader.read_part_rels(&dp)?;
                        source_part_rels.insert(dp.key(), drels.clone());
                        if let Some(crel) = drels.first_by_type(rel_type::CHART)
                            && let Ok(cp) = crel.resolve_internal(Some(&dp))
                            && reader.has_part(&cp)
                        {
                            let cdoc = reader.read_xml_part(&cp)?;
                            cache = extract_chart_caches(&cdoc)?;
                            chart_opt = Some(parse_chart_xml(
                                &cdoc,
                                name.clone(),
                                XlsxAnchorSpec::Range("A1".to_owned()),
                            )?);
                        }
                    }
                    if let Some(chart) = chart_opt {
                        tabs.push(WorkbookTab::ChartSheet(ChartSheet {
                            id,
                            name,
                            visibility,
                            part_name: part,
                            chart,
                            cache,
                        }));
                    } else {
                        tabs.push(WorkbookTab::Opaque(OpaqueTab {
                            id,
                            name,
                            visibility,
                            rel_id: rid,
                        }));
                    }
                } else {
                    tabs.push(WorkbookTab::Opaque(OpaqueTab {
                        id,
                        name,
                        visibility,
                        rel_id: rid,
                    }));
                }
            }
        }

        // Parse definedNames (including print areas & print titles)
        let mut defined_names = Vec::new();
        let tab_names: Vec<String> = tabs.iter().map(|t| t.name().to_owned()).collect();
        let mut print_areas_by_sheet: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut print_area_counts: BTreeMap<usize, usize> = BTreeMap::new();

        if let Some(dns) = wb_doc.root.child(Some(SPREADSHEETML), "definedNames") {
            for dn in dns.children_named(Some(SPREADSHEETML), "definedName") {
                let Some(dn_name) = dn.attr("name").map(str::to_owned) else {
                    continue;
                };
                let local_id = dn
                    .attr("localSheetId")
                    .and_then(|s| s.parse::<usize>().ok());
                let sheet_scope = local_id.and_then(|i| tab_names.get(i).cloned());
                let formula = dn.text_content();
                let comment = dn.attr("comment").map(str::to_owned);
                let hidden = dn
                    .attr("hidden")
                    .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));

                if dn_name.eq_ignore_ascii_case("_xlnm.Print_Area")
                    && let Some(lsid) = local_id
                {
                    *print_area_counts.entry(lsid).or_insert(0) += 1;
                    for area in split_print_area_list(&formula) {
                        print_areas_by_sheet.entry(lsid).or_default().push(area);
                    }
                    continue;
                }
                if dn_name.eq_ignore_ascii_case("_xlnm.Print_Titles")
                    && let Some(lsid) = local_id
                    && let Some(WorkbookTab::Worksheet(ws)) = tabs.get_mut(lsid)
                {
                    parse_print_titles_into_layout(&formula, &mut ws.layout);
                    continue;
                }

                defined_names.push(XlsxDefinedName {
                    name: dn_name,
                    formula,
                    comment,
                    sheet: sheet_scope,
                    hidden,
                });
            }
        }

        for (lsid, areas) in print_areas_by_sheet {
            if let Some(WorkbookTab::Worksheet(ws)) = tabs.get_mut(lsid) {
                ws.layout.print_areas = Some(areas.clone());
                if areas.len() == 1 {
                    ws.layout.print_area = Some(Some(areas[0].clone()));
                }
                if print_area_counts.get(&lsid).copied().unwrap_or(0) > 1 {
                    ws.layout.print_area_encoding = Some("exceljs".to_owned());
                }
            }
        }

        let active_tab = tabs
            .get(active_idx)
            .or_else(|| tabs.first())
            .map(|t| t.name().to_owned())
            .unwrap_or_default();
        if selected_tabs.is_empty() && !active_tab.is_empty() {
            selected_tabs.push(active_tab.clone());
        }

        let package = Package::from_reader(reader);

        Ok(Self {
            package,
            workbook_part: wb_part,
            dialect,
            date_system,
            styles,
            tabs,
            next_sheet_id: max_sheet_id.saturating_add(1),
            active_tab,
            selected_tabs,
            view,
            properties,
            extended_properties: ext_ooxml,
            custom_properties,
            privacy,
            calculation,
            calculation_chain,
            protection,
            initial_protection,
            preserved_protection_attrs,
            original_workbook_doc: Some(wb_doc),
            defined_names,
            theme,
            content_dirty: false,
            is_new: false,
            opaque_kinds,
            source_used_shared_strings,
            removed_sheet_parts: Vec::new(),
            source_workbook_rels: wb_rels,
            source_part_rels,
        })
    }
}

pub(crate) fn parse_workbook_date_system(wb_doc: &XmlDocument) -> DateSystem {
    let is_1904 = wb_doc
        .root
        .child(Some(SPREADSHEETML), "workbookPr")
        .and_then(|e| e.attr("date1904"))
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    if is_1904 {
        DateSystem::Epoch1904
    } else {
        DateSystem::Epoch1900
    }
}

pub(crate) fn parse_workbook_active_tab_index(wb_doc: &XmlDocument) -> usize {
    wb_doc
        .root
        .child(Some(SPREADSHEETML), "bookViews")
        .and_then(|bv| bv.child(Some(SPREADSHEETML), "workbookView"))
        .and_then(|wv| wv.attr("activeTab"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
}

pub(crate) fn parse_workbook_tab_descriptors(
    wb_doc: &XmlDocument,
    wb_rels: &Relationships,
) -> Vec<XlsxTab> {
    let mut tabs = Vec::new();
    let Some(sheets_el) = wb_doc.root.child(Some(SPREADSHEETML), "sheets") else {
        return tabs;
    };
    for (idx, s_el) in sheets_el
        .children_named(Some(SPREADSHEETML), "sheet")
        .enumerate()
    {
        let Some(name) = s_el.attr("name").map(str::to_owned) else {
            continue;
        };
        let id = s_el
            .attr("sheetId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or((idx + 1) as u32);
        let visibility = match s_el.attr("state") {
            Some("hidden") => SheetVisibility::Hidden,
            Some("veryHidden") => SheetVisibility::VeryHidden,
            _ => SheetVisibility::Visible,
        };
        let rid = s_el.attr_ns(OFFICE_RELS, "id").unwrap_or("");
        let kind = match wb_rels.by_id(rid) {
            Some(rel) if ns::rel_type_matches(&rel.rel_type, rel_type::WORKSHEET) => "worksheet",
            Some(rel) if ns::rel_type_matches(&rel.rel_type, rel_type::CHARTSHEET) => "chartsheet",
            _ => "opaque",
        }
        .to_owned();
        tabs.push(XlsxTab {
            id,
            name,
            kind,
            visibility,
        });
    }
    tabs
}

fn parse_workbook_view(wb_doc: &XmlDocument) -> XlsxBookView {
    let Some(wv) = wb_doc
        .root
        .child(Some(SPREADSHEETML), "bookViews")
        .and_then(|bv| bv.child(Some(SPREADSHEETML), "workbookView"))
    else {
        return XlsxBookView::default();
    };
    XlsxBookView {
        x: wv.attr("xWindow").and_then(|s| s.parse::<i32>().ok()),
        y: wv.attr("yWindow").and_then(|s| s.parse::<i32>().ok()),
        width: wv.attr("windowWidth").and_then(|s| s.parse::<u32>().ok()),
        height: wv.attr("windowHeight").and_then(|s| s.parse::<u32>().ok()),
        first_tab: wv.attr("firstSheet").and_then(|s| s.parse::<u32>().ok()),
        visibility: wv.attr("visibility").map(str::to_owned),
    }
}

fn parse_workbook_calc(wb_doc: &XmlDocument) -> XlsxCalculation {
    let Some(cp) = wb_doc.root.child(Some(SPREADSHEETML), "calcPr") else {
        return XlsxCalculation::default();
    };
    let flag = |n: &str| {
        cp.attr(n)
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    };
    XlsxCalculation {
        mode: cp.attr("calcMode").map(str::to_owned),
        full_calc_on_load: flag("fullCalcOnLoad"),
        force_full_calc: flag("forceFullCalc"),
        iterate: flag("iterate"),
        iterate_count: cp.attr("iterateCount").and_then(|s| s.parse::<u32>().ok()),
        iterate_delta: cp.attr("iterateDelta").and_then(|s| s.parse::<f64>().ok()),
    }
}

fn parse_workbook_protection(
    wb_doc: &XmlDocument,
) -> (Option<XlsxWorkbookProtection>, Vec<(String, String)>) {
    let Some(wp) = wb_doc.root.child(Some(SPREADSHEETML), "workbookProtection") else {
        return (None, Vec::new());
    };
    let flag = |n: &str| {
        wp.attr(n)
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    };
    let preserved_attrs: Vec<(String, String)> = wp
        .attributes
        .iter()
        .filter(|a| !matches!(a.name.local.as_str(), "lockStructure" | "lockWindows"))
        .map(|a| (a.name.local.clone(), a.value.clone()))
        .collect();
    (
        Some(XlsxWorkbookProtection {
            lock_structure: flag("lockStructure"),
            lock_windows: flag("lockWindows"),
            password: None,
        }),
        preserved_attrs,
    )
}

fn parse_calc_chain(doc: &XmlDocument) -> Vec<XlsxChainEntry> {
    let mut out = Vec::new();
    let mut last_sheet_id = 1u32;
    for c in doc.root.children_named(Some(SPREADSHEETML), "c") {
        let Some(addr) = c.attr("r").map(str::to_owned) else {
            continue;
        };
        if let Some(i_str) = c.attr("i")
            && let Ok(sid) = i_str.parse::<u32>()
        {
            last_sheet_id = sid;
        }
        let flag = |n: &str| {
            c.attr(n)
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        };
        out.push(XlsxChainEntry {
            sheet_id: last_sheet_id,
            address: addr,
            new_level: flag("l"),
            child_chain: flag("s"),
            new_thread: flag("t"),
            array: flag("a"),
        });
    }
    out
}

fn load_drawing_objects(
    reader: &PackageReader,
    drawing_part: &PartName,
    ddoc: &XmlDocument,
    drels: &Relationships,
    ws: &mut Worksheet,
    opaque_kinds: &BTreeSet<String>,
) -> XlsxResult<()> {
    for anc in ddoc.root.child_elements() {
        let anchor = parse_anchor_element(anc)?;
        let mut loaded = false;

        // Chart frame
        if !opaque_kinds.contains("chart")
            && let Some(gf) = anc.child(Some(SPREADSHEET_DRAWING), "graphicFrame")
            && let Some(crid) = find_chart_rid_in_frame(gf)
            && let Some(crel) = drels.by_id(&crid)
            && let Ok(cp) = crel.resolve_internal(Some(drawing_part))
            && reader.has_part(&cp)
            && let Ok(cdoc) = reader.read_xml_part(&cp)
        {
            let name = gf
                .child(Some(SPREADSHEET_DRAWING), "nvGraphicFramePr")
                .and_then(|nv| nv.child(Some(SPREADSHEET_DRAWING), "cNvPr"))
                .and_then(|c| c.attr("name"))
                .unwrap_or("Chart")
                .to_owned();
            match parse_chart_xml(&cdoc, name, anchor.clone()) {
                Ok(chart) => {
                    ws.objects.push(XlsxObject::Chart(chart));
                    loaded = true;
                }
                // A limit error is not a malformed chart: do not fall back to the opaque path.
                Err(err) if err.code == XlsxErrorCode::Limit => return Err(err),
                Err(_) => {}
            }
        }

        // Image (`xdr:pic`)
        if !opaque_kinds.contains("image")
            && let Some(pic) = anc.child(Some(SPREADSHEET_DRAWING), "pic")
        {
            let cnv = pic
                .child(Some(SPREADSHEET_DRAWING), "nvPicPr")
                .and_then(|nv| nv.child(Some(SPREADSHEET_DRAWING), "cNvPr"));
            let name = cnv
                .and_then(|c| c.attr("name"))
                .unwrap_or("Image")
                .to_owned();
            let alt = cnv.and_then(|c| c.attr("descr")).map(str::to_owned);
            let title = cnv.and_then(|c| c.attr("title")).map(str::to_owned);
            let link = cnv.and_then(|c| parse_hlink_click(c, drels));
            let decorative = cnv
                .and_then(|c| c.to_self_contained_xml(&[]).ok())
                .map(|xml| xml.contains("decorative") && xml.contains("val=\"1\""))
                .filter(|&b| b);

            if let Some(blip) = pic
                .child(Some(SPREADSHEET_DRAWING), "blipFill")
                .and_then(|bf| bf.child(Some(DRAWINGML), "blip"))
            {
                let embed_rid = blip.attr_ns(OFFICE_RELS, "embed");
                // Check SVG extension
                let svg_rid = find_svg_blip_rid(blip);
                if let Some(srid) = svg_rid
                    && let Some(srel) = drels.by_id(&srid)
                    && let Ok(sp) = srel.resolve_internal(Some(drawing_part))
                    && reader.has_part(&sp)
                    && let Ok(svg_bytes) = reader.read_part_bytes(&sp)
                {
                    let fallback_png = embed_rid
                        .and_then(|id| drels.by_id(id))
                        .and_then(|r| r.resolve_internal(Some(drawing_part)).ok())
                        .and_then(|p| reader.read_part_bytes(&p).ok());
                    ws.objects.push(XlsxObject::Image(XlsxImage {
                        name,
                        anchor: anchor.clone(),
                        data: svg_bytes,
                        media_type: "image/svg+xml".to_owned(),
                        fallback_png,
                        alt,
                        title,
                        link,
                        placement: Some("floating".to_owned()),
                        decorative,
                    }));
                    loaded = true;
                } else if let Some(brid) = embed_rid
                    && let Some(brel) = drels.by_id(brid)
                    && let Ok(mp) = brel.resolve_internal(Some(drawing_part))
                    && reader.has_part(&mp)
                    && let Ok(bytes) = reader.read_part_bytes(&mp)
                {
                    let media_type = reader
                        .content_type_of(&mp)
                        .unwrap_or("image/png")
                        .to_owned();
                    ws.objects.push(XlsxObject::Image(XlsxImage {
                        name,
                        anchor: anchor.clone(),
                        data: bytes,
                        media_type,
                        fallback_png: None,
                        alt,
                        title,
                        link,
                        placement: Some("floating".to_owned()),
                        decorative,
                    }));
                    loaded = true;
                }
            }
        }

        // TextBox (`xdr:sp`)
        if !opaque_kinds.contains("textBox")
            && let Some(sp) = anc.child(Some(SPREADSHEET_DRAWING), "sp")
        {
            let cnv = sp
                .child(Some(SPREADSHEET_DRAWING), "nvSpPr")
                .and_then(|nv| nv.child(Some(SPREADSHEET_DRAWING), "cNvPr"));
            let name = cnv
                .and_then(|c| c.attr("name"))
                .unwrap_or("TextBox")
                .to_owned();
            let text_ref = sp
                .attr("textlink")
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let link = cnv.and_then(|c| parse_hlink_click(c, drels));
            let text = sp
                .child(Some(SPREADSHEET_DRAWING), "txBody")
                .map(XmlElement::text_content)
                .unwrap_or_default();
            let (runs, style) = parse_textbox_formatting(sp);
            ws.objects.push(XlsxObject::TextBox(XlsxTextBox {
                name,
                anchor: anchor.clone(),
                text,
                text_ref,
                link,
                runs,
                style,
            }));
            loaded = true;
        }

        if !loaded {
            ws.preserved_drawing_anchors.push(anc.clone());
            ws.preserved_drawing_part = Some(drawing_part.clone());
            ws.preserved_drawing_rels = drels.clone();
        }
    }
    Ok(())
}

pub(super) fn find_chart_rid_in_frame(gf: &XmlElement) -> Option<String> {
    gf.child(Some(DRAWINGML), "graphic")?
        .child(Some(DRAWINGML), "graphicData")?
        .child(Some(CHART), "chart")?
        .attr_ns(OFFICE_RELS, "id")
        .map(str::to_owned)
}

fn find_svg_blip_rid(blip: &XmlElement) -> Option<String> {
    let ext_lst = blip.child(Some(DRAWINGML), "extLst")?;
    for ext in ext_lst.children_named(Some(DRAWINGML), "ext") {
        if let Some(sb) = ext.child(Some(ns::ASVG), "svgBlip")
            && let Some(id) = sb.attr_ns(OFFICE_RELS, "embed")
        {
            return Some(id.to_owned());
        }
    }
    None
}

fn parse_hlink_click(cnv: &XmlElement, drels: &Relationships) -> Option<XlsxLink> {
    let hl = cnv.child(Some(DRAWINGML), "hlinkClick")?;
    let rid = hl.attr_ns(OFFICE_RELS, "id")?;
    let rel = drels.by_id(rid)?;
    let tooltip = hl.attr("tooltip").map(str::to_owned);
    if rel.target_mode == TargetMode::External {
        Some(XlsxLink {
            target: Some(rel.target.clone()),
            location: None,
            tooltip,
        })
    } else {
        Some(XlsxLink {
            target: None,
            location: Some(rel.target.trim_start_matches('#').to_owned()),
            tooltip,
        })
    }
}

pub(super) fn split_formula_areas(formula: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = formula.as_bytes();
    let mut start = 0;
    let mut i = 0;
    let mut in_quote = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' => {
                in_quote = !in_quote;
                i += 1;
            }
            b',' if !in_quote => {
                out.push(&formula[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    out.push(&formula[start..]);
    out
}

fn split_print_area_list(formula: &str) -> Vec<String> {
    let mut out = Vec::new();
    for area in split_formula_areas(formula) {
        let local = split_sheet_qualified_ref(area)
            .map(|(_, l)| l)
            .unwrap_or(area.trim());
        if let Ok(r) = CellRange::parse_a1(local) {
            out.push(r.to_a1());
        }
    }
    out
}

fn parse_print_titles_into_layout(formula: &str, layout: &mut crate::xlsx::types::XlsxLayout) {
    for part in split_formula_areas(formula) {
        let local = split_sheet_qualified_ref(part)
            .map(|(_, l)| l)
            .unwrap_or(part.trim());
        let cleaned = local.replace('$', "");
        if let Some((a, b)) = cleaned.split_once(':') {
            if a.bytes().all(|c| c.is_ascii_digit()) && b.bytes().all(|c| c.is_ascii_digit()) {
                layout.repeat_rows = Some(Some(cleaned));
            } else if a.bytes().all(|c| c.is_ascii_alphabetic())
                && b.bytes().all(|c| c.is_ascii_alphabetic())
            {
                layout.repeat_columns = Some(Some(cleaned));
            }
        }
    }
}
