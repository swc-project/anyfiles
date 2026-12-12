//! Editable XLSX workbook model (`XlsxWorkbook`), metadata-only `inspect_xlsx`,
//! lossless read/edit/save, chartsheets, defined names, and `XlsxXml` element API.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use crate::ooxml::ns::{
    self, CHART, CHART_DRAWING, DRAWINGML, Dialect, OFFICE_RELS, SPREADSHEET_DRAWING,
    SPREADSHEETML, content_type, rel_type,
};
use crate::ooxml::part_name::PartName;
use crate::ooxml::properties::{
    CoreProperties, CustomProperties, CustomPropertyValue, ExtendedProperties,
};
use crate::ooxml::relationships::{Relationships, TargetMode};
use crate::ooxml::spool::SpoolConfig;
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::ooxml::{Package, PackageReader, ZipSource, ZipWriteOptions};
use crate::xlsx::address::{
    CellCoord, CellRange, SheetCollision, quote_sheet_name, resolve_sheet_name, sheet_names_eq,
    split_sheet_qualified_ref, validate_sheet_name,
};
use crate::xlsx::charts::{build_chart_xml, extract_chart_caches, parse_chart_xml, validate_chart};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxLimits, XlsxResult};
use crate::xlsx::formula::{formula_references_sheet, rewrite_formula_on_sheet_rename};
use crate::xlsx::objects::{
    PLACEHOLDER_PNG_1X1, build_chart_frame_element, build_comments_vml, build_comments_xml,
    build_picture_element, build_table_xml, build_textbox_element, hash_excel_password,
    image_extension_for_media_type, intrinsic_image_dimensions, parse_anchor_element,
    parse_comments_xml, parse_table_xml, register_drawing_link, wrap_in_anchor,
};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::{OFFICE_2023_THEME_XML, StyleSheet};
use crate::xlsx::types::{
    ExternalLinksMode, SheetSelector, SheetVisibility, StringStorage, WriteFormulasMode,
    XlsxAnchorSpec, XlsxBookView, XlsxCalculation, XlsxChainEntry, XlsxChart, XlsxChartCache,
    XlsxCoreProps, XlsxCustomPropValue, XlsxDefinedName, XlsxImage, XlsxInfo, XlsxLink, XlsxObject,
    XlsxReadOptions, XlsxTab, XlsxTextBox, XlsxValue, XlsxWorkbookProtection, XlsxWriteOptions,
};
use crate::xlsx::worksheet::{Worksheet, format_print_area_formula, format_print_titles_formula};

/// A dedicated chartsheet tab (`xl/chartsheets/sheetN.xml`).
#[derive(Clone, Debug)]
pub struct ChartSheet {
    /// Persistent numeric `sheetId`.
    pub id: u32,
    /// Tab name.
    pub name: String,
    /// Tab visibility.
    pub visibility: SheetVisibility,
    /// OPC part name of the chartsheet.
    pub part_name: PartName,
    /// Chart definition.
    pub chart: XlsxChart,
    /// Cached series data extracted from the chart part.
    pub cache: Vec<XlsxChartCache>,
}

/// An unmodeled/opaque workbook tab preserved in tab order.
#[derive(Clone, Debug)]
pub struct OpaqueTab {
    /// Persistent numeric `sheetId`.
    pub id: u32,
    /// Tab name.
    pub name: String,
    /// Tab visibility.
    pub visibility: SheetVisibility,
    /// Relationship ID in `workbook.xml`.
    pub rel_id: String,
}

/// Ordered tab entry inside an [`XlsxWorkbook`].
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum WorkbookTab {
    /// Ordinary worksheet.
    Worksheet(Worksheet),
    /// Dedicated chartsheet.
    ChartSheet(ChartSheet),
    /// Preserved opaque tab (e.g. dialog sheet, macro sheet).
    Opaque(OpaqueTab),
}

impl WorkbookTab {
    /// Returns the persistent numeric sheet ID.
    pub fn id(&self) -> u32 {
        match self {
            Self::Worksheet(w) => w.id,
            Self::ChartSheet(c) => c.id,
            Self::Opaque(o) => o.id,
        }
    }

    /// Returns the tab name.
    pub fn name(&self) -> &str {
        match self {
            Self::Worksheet(w) => &w.name,
            Self::ChartSheet(c) => &c.name,
            Self::Opaque(o) => &o.name,
        }
    }

    /// Returns the tab kind string (`"worksheet"`, `"chartsheet"`, or `"opaque"`).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Worksheet(_) => "worksheet",
            Self::ChartSheet(_) => "chartsheet",
            Self::Opaque(_) => "opaque",
        }
    }

    /// Returns the tab visibility.
    pub fn visibility(&self) -> SheetVisibility {
        match self {
            Self::Worksheet(w) => w.visibility,
            Self::ChartSheet(c) => c.visibility,
            Self::Opaque(o) => o.visibility,
        }
    }

    /// Returns an [`XlsxTab`] descriptor.
    pub fn descriptor(&self) -> XlsxTab {
        XlsxTab {
            id: self.id(),
            name: self.name().to_owned(),
            kind: self.kind().to_owned(),
            visibility: self.visibility(),
        }
    }
}

/// Editable in-memory XLSX workbook preserving untouched OPC package parts.
pub struct XlsxWorkbook {
    /// Underlying lossless OPC package (always present; initialized fresh for new workbooks).
    pub package: Package,
    /// Path to `workbook.xml` (usually `/xl/workbook.xml`).
    pub workbook_part: PartName,
    /// OOXML dialect (`Transitional` for new books; preserved from opened books).
    pub dialect: Dialect,
    /// Workbook date system (`1900` default).
    pub date_system: DateSystem,
    /// Stylesheet (`xl/styles.xml`).
    pub styles: StyleSheet,
    /// Ordered tabs (worksheets, chartsheets, opaque tabs).
    pub tabs: Vec<WorkbookTab>,
    /// Next unique numeric sheetId to allocate.
    next_sheet_id: u32,
    /// Active tab name.
    pub active_tab: String,
    /// Selected tab names (always includes `active_tab`).
    pub selected_tabs: Vec<String>,
    /// Workbook window view.
    pub view: XlsxBookView,
    /// Core properties (plus `company` & `manager`).
    pub properties: XlsxCoreProps,
    /// Extended properties (`docProps/app.xml`).
    pub extended_properties: ExtendedProperties,
    /// Custom properties (`docProps/custom.xml`, including linked properties).
    pub custom_properties: BTreeMap<String, XlsxCustomPropValue>,
    /// Workbook filterPrivacy flag.
    pub privacy: bool,
    /// Calculation properties (`<calcPr>`).
    pub calculation: XlsxCalculation,
    /// Loaded calculation chain entries (`xl/calcChain.xml`); cleared on content edits.
    pub calculation_chain: Vec<XlsxChainEntry>,
    /// Workbook structure/window protection.
    pub protection: Option<XlsxWorkbookProtection>,
    /// Initial protection parsed from the source workbook (used to detect caller mutations).
    initial_protection: Option<XlsxWorkbookProtection>,
    /// Preserved password-verification attributes from the source `<workbookProtection>` element.
    preserved_protection_attrs: Vec<(String, String)>,
    /// Original parsed `workbook.xml` document for lossless preservation of unmodeled XML.
    original_workbook_doc: Option<XmlDocument>,
    /// Defined names (both global and sheet-scoped, including hidden names).
    pub defined_names: Vec<XlsxDefinedName>,
    /// DrawingML theme part bytes (`xl/theme/theme1.xml`).
    pub theme: Option<Vec<u8>>,
    /// Whether workbook content has been edited (marks calcNeeded & drops stale calcChain).
    pub content_dirty: bool,
    /// Whether this workbook was newly created (`true`) vs opened from an existing package.
    pub is_new: bool,
    /// Opaque kinds requested on open.
    pub opaque_kinds: BTreeSet<String>,
    /// Whether the source workbook used shared strings (for preserving storage on edit).
    pub source_used_shared_strings: bool,
    /// Original worksheet parts removed via `remove_sheet` (pruned from saved snapshots).
    removed_sheet_parts: Vec<PartName>,
}

impl Default for XlsxWorkbook {
    fn default() -> Self {
        Self::new()
    }
}

impl XlsxWorkbook {
    /// Creates a new empty macro-free Transitional 1900 XLSX workbook.
    pub fn new() -> Self {
        let mut pkg = Package::new(Dialect::Transitional);
        let wb_part = PartName::parse("/xl/workbook.xml").expect("valid");
        pkg.package_rels_mut().expect("writable").add(
            rel_type::OFFICE_DOCUMENT,
            "xl/workbook.xml",
            TargetMode::Internal,
        );

        Self {
            package: pkg,
            workbook_part: wb_part,
            dialect: Dialect::Transitional,
            date_system: DateSystem::Epoch1900,
            styles: StyleSheet::new_default(),
            tabs: Vec::new(),
            next_sheet_id: 1,
            active_tab: String::new(),
            selected_tabs: Vec::new(),
            view: XlsxBookView::default(),
            properties: XlsxCoreProps::default(),
            extended_properties: ExtendedProperties::default(),
            custom_properties: BTreeMap::new(),
            privacy: false,
            calculation: XlsxCalculation::default(),
            calculation_chain: Vec::new(),
            protection: None,
            initial_protection: None,
            preserved_protection_attrs: Vec::new(),
            original_workbook_doc: None,
            defined_names: Vec::new(),
            theme: None,
            content_dirty: false,
            is_new: true,
            opaque_kinds: BTreeSet::new(),
            source_used_shared_strings: false,
            removed_sheet_parts: Vec::new(),
        }
    }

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

        if let Some(sheets_el) = wb_doc.root.child(Some(SPREADSHEETML), "sheets") {
            for s_el in sheets_el.children_named(Some(SPREADSHEETML), "sheet") {
                let Some(name) = s_el.attr("name").map(str::to_owned) else {
                    continue;
                };
                let id = s_el
                    .attr("sheetId")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(max_sheet_id + 1);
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
                        load_drawing_objects(&reader, &dp, &ddoc, &drels, &mut ws, &opaque_kinds)?;
                    }

                    tabs.push(WorkbookTab::Worksheet(ws));
                } else if ns::rel_type_matches(&rel.rel_type, rel_type::CHARTSHEET) {
                    let part = rel.resolve_internal(Some(&wb_part))?;
                    let cs_rels = reader.read_part_rels(&part)?;
                    let mut chart_opt = None;
                    let mut cache = Vec::new();
                    if let Some(drel) = cs_rels.first_by_type(rel_type::DRAWING)
                        && let Ok(dp) = drel.resolve_internal(Some(&part))
                        && reader.has_part(&dp)
                    {
                        let drels = reader.read_part_rels(&dp)?;
                        if let Some(crel) = drels.first_by_type(rel_type::CHART)
                            && let Ok(cp) = crel.resolve_internal(Some(&dp))
                            && reader.has_part(&cp)
                        {
                            let cdoc = reader.read_xml_part(&cp)?;
                            cache = extract_chart_caches(&cdoc);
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
            next_sheet_id: max_sheet_id + 1,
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
        })
    }

    /// Returns ordered descriptors of all tabs (worksheets, chartsheets, opaque tabs).
    pub fn tab_descriptors(&self) -> Vec<XlsxTab> {
        self.tabs.iter().map(WorkbookTab::descriptor).collect()
    }

    /// Returns references to all worksheets in workbook order.
    pub fn worksheets(&self) -> Vec<&Worksheet> {
        self.tabs
            .iter()
            .filter_map(|t| match t {
                WorkbookTab::Worksheet(w) => Some(w),
                _ => None,
            })
            .collect()
    }

    /// Resolves a worksheet selector (0-based worksheet index or name) to its index in `self.tabs`.
    pub fn resolve_worksheet_tab_index(
        &self,
        selector: &SheetSelector,
        exact_name: bool,
    ) -> XlsxResult<usize> {
        let ws_indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| matches!(t, WorkbookTab::Worksheet(_)).then_some(i))
            .collect();
        let avail: Vec<String> = ws_indices
            .iter()
            .map(|&i| self.tabs[i].name().to_owned())
            .collect();

        match selector {
            SheetSelector::Index(idx) => ws_indices.get(*idx).copied().ok_or_else(|| {
                XlsxError::lookup(
                    RequestedKey::Index(*idx as i64),
                    avail,
                    format!("worksheet index {idx} out of range"),
                )
            }),
            SheetSelector::Name(name) => {
                for &tab_i in &ws_indices {
                    let tname = self.tabs[tab_i].name();
                    let matched = if exact_name {
                        tname == name
                    } else {
                        sheet_names_eq(tname, name)
                    };
                    if matched {
                        return Ok(tab_i);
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

    /// Resolves a worksheet by persistent `sheetId` to its index in `self.tabs`.
    pub fn resolve_worksheet_by_id(&self, id: u32) -> XlsxResult<usize> {
        for (i, tab) in self.tabs.iter().enumerate() {
            if let WorkbookTab::Worksheet(w) = tab
                && w.id == id
            {
                return Ok(i);
            }
        }
        let avail: Vec<String> = self
            .worksheets()
            .into_iter()
            .map(|w| w.name.clone())
            .collect();
        Err(XlsxError::lookup(
            RequestedKey::Index(i64::from(id)),
            avail,
            format!("worksheet with id {id} not found"),
        ))
    }

    /// Returns a shared reference to the worksheet at `tab_index`.
    pub fn worksheet_at(&self, tab_index: usize) -> Option<&Worksheet> {
        match self.tabs.get(tab_index)? {
            WorkbookTab::Worksheet(w) => Some(w),
            _ => None,
        }
    }

    /// Returns a mutable reference to the worksheet at `tab_index`.
    pub fn worksheet_at_mut(&mut self, tab_index: usize) -> Option<&mut Worksheet> {
        match self.tabs.get_mut(tab_index)? {
            WorkbookTab::Worksheet(w) => Some(w),
            _ => None,
        }
    }

    /// Sets the workbook's `dateSystem`. Rejects changing on a populated workbook.
    pub fn set_date_system(&mut self, ds: DateSystem) -> XlsxResult<()> {
        if self.date_system == ds {
            return Ok(());
        }
        let populated = self.tabs.iter().any(|t| match t {
            WorkbookTab::Worksheet(w) => !w.cells.is_empty(),
            _ => false,
        });
        if populated {
            return Err(XlsxError::value(
                "cannot change dateSystem on a populated workbook; pass dateSystem in write options to rebase a snapshot",
            ));
        }
        self.date_system = ds;
        Ok(())
    }

    /// Adds a new worksheet with optional name collision resolution, returning its `sheetId`.
    pub fn add_sheet(&mut self, name: &str, collision: SheetCollision) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        let existing: Vec<String> = self.tabs.iter().map(|t| t.name().to_owned()).collect();
        let final_name = resolve_sheet_name(name, &existing, collision)?;
        let id = self.next_sheet_id;
        self.next_sheet_id += 1;
        let part = self.allocate_worksheet_part();
        let ws = Worksheet::new(id, final_name.clone(), part);
        self.tabs.push(WorkbookTab::Worksheet(ws));
        if self.active_tab.is_empty() {
            self.active_tab = final_name.clone();
            self.selected_tabs = vec![final_name];
        }
        self.content_dirty = true;
        Ok(id)
    }

    /// Adds a dedicated chartsheet tab.
    pub fn add_chart_sheet(&mut self, name: &str, mut chart: XlsxChart) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        validate_sheet_name(name)?;
        if self.tabs.iter().any(|t| sheet_names_eq(t.name(), name)) {
            return Err(XlsxError::value(format!(
                "tab name {name:?} already exists"
            )));
        }
        validate_chart(&chart)?;
        if chart.name.is_empty() {
            chart.name = name.to_owned();
        }
        let id = self.next_sheet_id;
        self.next_sheet_id += 1;
        let part = self.allocate_chartsheet_part();
        self.tabs.push(WorkbookTab::ChartSheet(ChartSheet {
            id,
            name: name.to_owned(),
            visibility: SheetVisibility::Visible,
            part_name: part,
            chart,
            cache: Vec::new(),
        }));
        if self.active_tab.is_empty() {
            self.active_tab = name.to_owned();
            self.selected_tabs = vec![name.to_owned()];
        }
        self.content_dirty = true;
        Ok(id)
    }

    /// Looks up a chartsheet by name (case-insensitive).
    pub fn chart_sheet(&self, name: &str) -> XlsxResult<&ChartSheet> {
        for tab in &self.tabs {
            if let WorkbookTab::ChartSheet(cs) = tab
                && sheet_names_eq(&cs.name, name)
            {
                return Ok(cs);
            }
        }
        let avail: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|t| match t {
                WorkbookTab::ChartSheet(cs) => Some(cs.name.clone()),
                _ => None,
            })
            .collect();
        Err(XlsxError::lookup(
            RequestedKey::Name(name.to_owned()),
            avail,
            format!("chart sheet {name:?} not found"),
        ))
    }

    /// Mutably looks up a chartsheet by name (case-insensitive).
    pub fn chart_sheet_mut(&mut self, name: &str) -> XlsxResult<&mut ChartSheet> {
        let pos = self.tabs.iter().position(
            |t| matches!(t, WorkbookTab::ChartSheet(cs) if sheet_names_eq(&cs.name, name)),
        );
        let Some(pos) = pos else {
            let avail: Vec<String> = self
                .tabs
                .iter()
                .filter_map(|t| match t {
                    WorkbookTab::ChartSheet(cs) => Some(cs.name.clone()),
                    _ => None,
                })
                .collect();
            return Err(XlsxError::lookup(
                RequestedKey::Name(name.to_owned()),
                avail,
                format!("chart sheet {name:?} not found"),
            ));
        };
        match &mut self.tabs[pos] {
            WorkbookTab::ChartSheet(cs) => Ok(cs),
            _ => unreachable!(),
        }
    }

    /// Removes a worksheet by name, rejecting unsafe cross-sheet references atomically.
    pub fn remove_sheet(&mut self, name: &str) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        let tab_idx =
            self.resolve_worksheet_tab_index(&SheetSelector::Name(name.to_owned()), false)?;
        let exact_name = self.tabs[tab_idx].name().to_owned();
        let removed_id = self.tabs[tab_idx].id();

        // Check for formulas and object/chart references on other tabs referencing the removed sheet
        for (i, tab) in self.tabs.iter().enumerate() {
            if i == tab_idx {
                continue;
            }
            match tab {
                WorkbookTab::Worksheet(ws) => {
                    for cell in ws.cells.values() {
                        if let XlsxValue::Formula(f) = &cell.value
                            && formula_references_sheet(&f.formula, &exact_name)
                        {
                            return Err(XlsxError::unsupported(
                                Some(XlsxErrorReason::UnsupportedEdit),
                                format!(
                                    "cannot remove sheet {exact_name:?}: referenced by formula on {:?}",
                                    ws.name
                                ),
                            ));
                        }
                    }
                    for obj in &ws.objects {
                        let referenced = match obj {
                            XlsxObject::Chart(ch) => chart_references_sheet(ch, &exact_name),
                            XlsxObject::TextBox(tb) => tb
                                .text_ref
                                .as_deref()
                                .is_some_and(|r| formula_references_sheet(r, &exact_name)),
                            XlsxObject::Sparkline(sp) => sp
                                .sources
                                .iter()
                                .any(|s| formula_references_sheet(s, &exact_name)),
                            _ => false,
                        };
                        if referenced {
                            return Err(XlsxError::unsupported(
                                Some(XlsxErrorReason::UnsupportedEdit),
                                format!(
                                    "cannot remove sheet {exact_name:?}: referenced by {:?} on {:?}",
                                    obj.name(),
                                    ws.name
                                ),
                            ));
                        }
                    }
                }
                WorkbookTab::ChartSheet(cs) => {
                    if chart_references_sheet(&cs.chart, &exact_name) {
                        return Err(XlsxError::unsupported(
                            Some(XlsxErrorReason::UnsupportedEdit),
                            format!(
                                "cannot remove sheet {exact_name:?}: referenced by chart sheet {:?}",
                                cs.name
                            ),
                        ));
                    }
                }
                WorkbookTab::Opaque(_) => {}
            }
        }
        // Check defined names referencing the removed sheet (other than sheet-local names)
        for dn in &self.defined_names {
            if dn
                .sheet
                .as_deref()
                .is_none_or(|s| !sheet_names_eq(s, &exact_name))
                && formula_references_sheet(&dn.formula, &exact_name)
            {
                return Err(XlsxError::unsupported(
                    Some(XlsxErrorReason::UnsupportedEdit),
                    format!(
                        "cannot remove sheet {exact_name:?}: referenced by defined name {:?}",
                        dn.name
                    ),
                ));
            }
        }

        // Drop sheet-local defined names for removed sheet
        self.defined_names.retain(|dn| {
            dn.sheet
                .as_deref()
                .is_none_or(|s| !sheet_names_eq(s, &exact_name))
        });

        let removed_tab = self.tabs.remove(tab_idx);
        if let WorkbookTab::Worksheet(ws) = removed_tab {
            self.removed_sheet_parts.push(ws.part_name);
        }
        self.selected_tabs
            .retain(|s| !sheet_names_eq(s, &exact_name));
        if sheet_names_eq(&self.active_tab, &exact_name) {
            self.active_tab = self
                .tabs
                .iter()
                .find(|t| t.visibility() == SheetVisibility::Visible)
                .or_else(|| self.tabs.first())
                .map(|t| t.name().to_owned())
                .unwrap_or_default();
            if !self.active_tab.is_empty() && !self.selected_tabs.contains(&self.active_tab) {
                self.selected_tabs.insert(0, self.active_tab.clone());
            }
        }
        self.mark_content_dirty();
        Ok(removed_id)
    }

    /// Moves worksheet `name` to zero-based worksheet position `target_ws_index`.
    pub fn move_sheet(&mut self, name: &str, target_ws_index: usize) -> XlsxResult<()> {
        self.package.ensure_writable()?;
        let cur_tab_idx =
            self.resolve_worksheet_tab_index(&SheetSelector::Name(name.to_owned()), false)?;
        let ws_positions: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| matches!(t, WorkbookTab::Worksheet(_)).then_some(i))
            .collect();
        if target_ws_index >= ws_positions.len() {
            return Err(XlsxError::value(format!(
                "moveSheet target index {target_ws_index} out of range (0..{})",
                ws_positions.len()
            )));
        }
        let target_tab_idx = ws_positions[target_ws_index];
        let item = self.tabs.remove(cur_tab_idx);
        let clamped = target_tab_idx.min(self.tabs.len());
        self.tabs.insert(clamped, item);
        self.content_dirty = true;
        Ok(())
    }

    /// Renames a worksheet by `sheet_id`, rewriting supported formulas, defined names, chart
    /// series references, and internal hyperlinks across the workbook atomically.
    pub fn rename_sheet(&mut self, sheet_id: u32, new_name: &str) -> XlsxResult<()> {
        self.package.ensure_writable()?;
        validate_sheet_name(new_name)?;
        let tab_idx = self.resolve_worksheet_by_id(sheet_id)?;
        let old_name = self.tabs[tab_idx].name().to_owned();
        if old_name == new_name {
            return Ok(());
        }
        // Check collision with any other tab
        for (i, t) in self.tabs.iter().enumerate() {
            if i != tab_idx && sheet_names_eq(t.name(), new_name) {
                return Err(XlsxError::value(format!(
                    "cannot rename sheet {old_name:?} to {new_name:?}: name already exists"
                )));
            }
        }

        // Update sheet name
        if let WorkbookTab::Worksheet(ws) = &mut self.tabs[tab_idx] {
            ws.name = new_name.to_owned();
            ws.dirty = true;
        }
        if sheet_names_eq(&self.active_tab, &old_name) {
            self.active_tab = new_name.to_owned();
        }
        for sel in &mut self.selected_tabs {
            if sheet_names_eq(sel, &old_name) {
                *sel = new_name.to_owned();
            }
        }

        // Rewrite formulas, chart series, textBox textRef, sparklines, and internal links on all tabs
        for tab in &mut self.tabs {
            match tab {
                WorkbookTab::Worksheet(ws) => {
                    for cell in ws.cells.values_mut() {
                        if let XlsxValue::Formula(f) = &mut cell.value {
                            let updated =
                                rewrite_formula_on_sheet_rename(&f.formula, &old_name, new_name);
                            if updated != f.formula {
                                f.formula = updated;
                                ws.dirty = true;
                            }
                        }
                    }
                    for link in ws.links.values_mut() {
                        if let Some(loc) = &mut link.location
                            && let Some((sh, local)) = split_sheet_qualified_ref(loc)
                            && sheet_names_eq(&sh, &old_name)
                        {
                            *loc = format!("{}!{local}", quote_sheet_name(new_name));
                            ws.dirty = true;
                        }
                    }
                    for obj in &mut ws.objects {
                        rewrite_object_on_rename(obj, &old_name, new_name);
                    }
                }
                WorkbookTab::ChartSheet(cs) => {
                    rewrite_chart_on_rename(&mut cs.chart, &old_name, new_name);
                }
                WorkbookTab::Opaque(_) => {}
            }
        }

        // Rewrite defined names (both scope and formula)
        for dn in &mut self.defined_names {
            if let Some(sc) = &mut dn.sheet
                && sheet_names_eq(sc, &old_name)
            {
                *sc = new_name.to_owned();
            }
            dn.formula = rewrite_formula_on_sheet_rename(&dn.formula, &old_name, new_name);
        }

        self.mark_content_dirty();
        Ok(())
    }

    /// Copies a worksheet from `source_book` (or self) into `self` under `new_name`.
    pub fn copy_sheet_from(
        &mut self,
        source_ws: &Worksheet,
        source_styles: &StyleSheet,
        source_date_system: DateSystem,
        new_name: &str,
    ) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        validate_sheet_name(new_name)?;
        if self.tabs.iter().any(|t| sheet_names_eq(t.name(), new_name)) {
            return Err(XlsxError::value(format!(
                "tab name {new_name:?} already exists"
            )));
        }

        let id = self.next_sheet_id;
        self.next_sheet_id += 1;
        let part = self.allocate_worksheet_part();
        let mut cloned = source_ws.clone();
        cloned.id = id;
        cloned.name = new_name.to_owned();
        cloned.part_name = part;
        cloned.dirty = true;

        // Rebase calendar serials when copying across 1900 <-> 1904 workbooks,
        // before remapping style IDs into the destination stylesheet.
        if source_date_system != self.date_system {
            use crate::xlsx::dates::{TemporalKind, rebase_calendar_serial};
            use crate::xlsx::types::XlsxScalar;
            let rebase_scalar = |sc: &mut XlsxScalar, is_cal_fmt: bool| -> XlsxResult<()> {
                match sc {
                    XlsxScalar::Temporal(t)
                        if matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime) =>
                    {
                        t.serial =
                            rebase_calendar_serial(t.serial, source_date_system, self.date_system)?;
                    }
                    XlsxScalar::Number(n) if is_cal_fmt => {
                        *n = rebase_calendar_serial(*n, source_date_system, self.date_system)?;
                    }
                    XlsxScalar::NumberToken(tok) if is_cal_fmt => {
                        if let Ok(n) = tok.number_text.trim().parse::<f64>() {
                            let rebased =
                                rebase_calendar_serial(n, source_date_system, self.date_system)?;
                            tok.number_text = crate::xlsx::numfmt::format_general_number(rebased);
                        }
                    }
                    _ => {}
                }
                Ok(())
            };
            for (coord, cell) in &mut cloned.cells {
                let eff_sid = source_ws.effective_style_id(*coord);
                let (num_fmt_id, custom_code) = eff_sid
                    .map(|sid| source_styles.num_fmt_of_xf(sid))
                    .unwrap_or((0, None));
                let is_cal_fmt = matches!(
                    crate::xlsx::numfmt::classify_temporal_format(
                        Some(num_fmt_id),
                        custom_code,
                        None,
                    ),
                    Some(TemporalKind::Date | TemporalKind::DateTime)
                );
                match &mut cell.value {
                    XlsxValue::Scalar(sc) => rebase_scalar(sc, is_cal_fmt)?,
                    XlsxValue::Formula(f) => {
                        if let Some(cached) = &mut f.cached {
                            rebase_scalar(cached, is_cal_fmt)?;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Remap style indices into destination workbook stylesheet!
        for cell in cloned.cells.values_mut() {
            cell.shared_string_index = None;
            if let Some(old_sid) = cell.style_id {
                let st = source_styles.resolve_xf(old_sid);
                cell.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }
        for ax in cloned.row_axes.values_mut() {
            if let Some(old_sid) = ax.style_id {
                let st = source_styles.resolve_xf(old_sid);
                ax.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }
        for ax in cloned.col_axes.values_mut() {
            if let Some(old_sid) = ax.style_id {
                let st = source_styles.resolve_xf(old_sid);
                ax.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }

        // Remap table names to remain unique across destination workbook
        let mut existing_tables: BTreeSet<String> = self
            .tabs
            .iter()
            .flat_map(|t| match t {
                WorkbookTab::Worksheet(w) => w
                    .objects
                    .iter()
                    .filter_map(|o| match o {
                        XlsxObject::Table(tb) => Some(tb.name.to_ascii_lowercase()),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        let mut table_renames: Vec<(String, String)> = Vec::new();
        for obj in &mut cloned.objects {
            if let XlsxObject::Table(tb) = obj {
                if existing_tables.contains(&tb.name.to_ascii_lowercase()) {
                    let old_name = tb.name.clone();
                    let mut n = 2u32;
                    loop {
                        let cand = format!("{old_name}_{n}");
                        if !existing_tables.contains(&cand.to_ascii_lowercase()) {
                            existing_tables.insert(cand.to_ascii_lowercase());
                            tb.name = cand.clone();
                            table_renames.push((old_name, cand));
                            break;
                        }
                        n += 1;
                    }
                } else {
                    existing_tables.insert(tb.name.to_ascii_lowercase());
                }
            }
        }
        if !table_renames.is_empty() {
            for cell in cloned.cells.values_mut() {
                if let XlsxValue::Formula(f) = &mut cell.value {
                    f.formula = rewrite_formula_table_names(&f.formula, &table_renames);
                }
            }
            for grp in cloned.formula_groups.values_mut() {
                if let Some(f) = &mut grp.formula {
                    *f = rewrite_formula_table_names(f, &table_renames);
                }
            }
            for obj in &mut cloned.objects {
                match obj {
                    XlsxObject::Table(tb) => {
                        for col in &mut tb.columns {
                            if let Some(f) = &mut col.formula {
                                *f = rewrite_formula_table_names(f, &table_renames);
                            }
                            if let Some(tf) = &mut col.total_formula {
                                *tf = rewrite_formula_table_names(tf, &table_renames);
                            }
                        }
                    }
                    XlsxObject::Rule(r) => {
                        for f in &mut r.formulas {
                            *f = rewrite_formula_table_names(f, &table_renames);
                        }
                    }
                    _ => {}
                }
            }
        }

        self.tabs.push(WorkbookTab::Worksheet(cloned));
        self.content_dirty = true;
        Ok(id)
    }

    /// Sets `activeTab` by tab name (must exist and be visible).
    pub fn set_active_tab(&mut self, name: &str) -> XlsxResult<()> {
        let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), name)) else {
            return Err(XlsxError::lookup(
                RequestedKey::Name(name.to_owned()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("tab {name:?} not found"),
            ));
        };
        if tab.visibility() != SheetVisibility::Visible {
            return Err(XlsxError::value(format!(
                "activeTab {name:?} must be a visible tab"
            )));
        }
        let exact = tab.name().to_owned();
        self.active_tab = exact.clone();
        if !self.selected_tabs.iter().any(|s| sheet_names_eq(s, &exact)) {
            self.selected_tabs.push(exact);
        }
        Ok(())
    }

    /// Sets `selectedTabs`, automatically ensuring `activeTab` is included.
    pub fn set_selected_tabs(&mut self, names: &[String]) -> XlsxResult<()> {
        let mut resolved = Vec::new();
        for n in names {
            let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), n)) else {
                return Err(XlsxError::lookup(
                    RequestedKey::Name(n.clone()),
                    self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                    format!("selected tab {n:?} not found"),
                ));
            };
            let exact = tab.name().to_owned();
            if !resolved.contains(&exact) {
                resolved.push(exact);
            }
        }
        if !self.active_tab.is_empty() && !resolved.contains(&self.active_tab) {
            resolved.insert(0, self.active_tab.clone());
        }
        self.selected_tabs = resolved;
        Ok(())
    }

    /// Applies the Office 2023 theme preset (`applyTheme("office2023")`).
    pub fn apply_theme(&mut self, preset: &str) -> XlsxResult<()> {
        if preset != "office2023" {
            return Err(XlsxError::value(format!(
                "unsupported theme preset {preset:?}; expected 'office2023'"
            )));
        }
        self.theme = Some(OFFICE_2023_THEME_XML.as_bytes().to_vec());
        self.styles.apply_office_2023_preset();
        for tab in &mut self.tabs {
            if let WorkbookTab::Worksheet(ws) = tab {
                if ws.layout.default_row_height.is_none() {
                    ws.layout.default_row_height = Some(15.0);
                }
                if ws.layout.default_column_width.is_none() {
                    ws.layout.default_column_width = Some(8.43);
                }
            }
        }
        Ok(())
    }

    /// Upserts a defined name (workbook-global or sheet-scoped).
    pub fn put_name(&mut self, def: XlsxDefinedName) -> XlsxResult<()> {
        if def.name.trim().is_empty() {
            return Err(XlsxError::value("defined name cannot be empty"));
        }
        if let Some(sh) = &def.sheet
            && !self.tabs.iter().any(|t| sheet_names_eq(t.name(), sh))
        {
            return Err(XlsxError::lookup(
                RequestedKey::Name(sh.clone()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("defined name scope sheet {sh:?} not found"),
            ));
        }
        let clean = XlsxDefinedName {
            formula: def
                .formula
                .strip_prefix('=')
                .unwrap_or(&def.formula)
                .to_owned(),
            ..def
        };
        if let Some(pos) = self.defined_names.iter().position(|d| {
            d.name.eq_ignore_ascii_case(&clean.name)
                && match (&d.sheet, &clean.sheet) {
                    (None, None) => true,
                    (Some(a), Some(b)) => sheet_names_eq(a, b),
                    _ => false,
                }
        }) {
            self.defined_names[pos] = clean;
        } else {
            self.defined_names.push(clean);
        }
        self.content_dirty = true;
        Ok(())
    }

    /// Deletes a defined name by `(name, optional sheet)`.
    pub fn delete_name(&mut self, name: &str, sheet: Option<&str>) {
        self.defined_names.retain(|d| {
            let name_match = d.name.eq_ignore_ascii_case(name);
            let scope_match = match (&d.sheet, sheet) {
                (None, None) => true,
                (Some(a), Some(b)) => sheet_names_eq(a, b),
                _ => false,
            };
            !(name_match && scope_match)
        });
        self.content_dirty = true;
    }

    /// Convenience workbook-scope `names` map.
    pub fn global_names_map(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for dn in &self.defined_names {
            if dn.sheet.is_none() {
                out.insert(dn.name.clone(), dn.formula.clone());
            }
        }
        out
    }

    /// Convenience `defineName(name, formula | null)`.
    pub fn define_name(&mut self, name: &str, formula: Option<&str>) -> XlsxResult<()> {
        match formula {
            Some(f) => self.put_name(XlsxDefinedName {
                name: name.to_owned(),
                formula: f.to_owned(),
                comment: None,
                sheet: None,
                hidden: None,
            }),
            None => {
                self.delete_name(name, None);
                Ok(())
            }
        }
    }

    /// Returns all defined names whose formula encloses `(sheet, coord)`, resolving multi-area lists.
    pub fn names_at(&self, sheet: &str, coord: CellCoord) -> Vec<XlsxDefinedName> {
        let mut out = Vec::new();
        for dn in &self.defined_names {
            if let Some(scope) = &dn.sheet
                && !sheet_names_eq(scope, sheet)
            {
                continue;
            }
            for area in split_formula_areas(&dn.formula) {
                let area = area.trim().trim_matches(|c| c == '(' || c == ')');
                if let Some((sh, local)) = split_sheet_qualified_ref(area)
                    && sheet_names_eq(&sh, sheet)
                    && let Ok(range) = CellRange::parse_a1(local)
                    && range.contains(coord)
                {
                    out.push(dn.clone());
                    break;
                }
            }
        }
        out
    }

    /// Marks workbook content dirty, invalidating any stale calculation chain.
    pub fn mark_content_dirty(&mut self) {
        self.content_dirty = true;
        self.calculation_chain.clear();
    }

    /// Returns `true` if either workbook-level metadata or any worksheet has content edits.
    pub fn has_content_edits(&self) -> bool {
        self.content_dirty
            || self
                .tabs
                .iter()
                .any(|t| matches!(t, WorkbookTab::Worksheet(w) if w.dirty))
    }

    /// Checks table name uniqueness across the workbook before inserting/updating `table_name` on `sheet_id`.
    pub fn check_table_name_unique(&self, sheet_id: u32, table_name: &str) -> XlsxResult<()> {
        for tab in &self.tabs {
            if let WorkbookTab::Worksheet(ws) = tab
                && ws.id != sheet_id
            {
                for obj in &ws.objects {
                    if let XlsxObject::Table(tb) = obj
                        && tb.name.eq_ignore_ascii_case(table_name)
                    {
                        return Err(XlsxError::value(format!(
                            "table name {table_name:?} already exists on sheet {:?}",
                            ws.name
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn allocate_worksheet_part(&self) -> PartName {
        let mut n = 1u32;
        loop {
            let p = PartName::parse(&format!("/xl/worksheets/sheet{n}.xml")).expect("valid");
            let used = self.package.has_part(&p)
                || self.tabs.iter().any(|t| match t {
                    WorkbookTab::Worksheet(w) => w.part_name.eq_ignore_ascii_case(&p),
                    _ => false,
                });
            if !used {
                return p;
            }
            n += 1;
        }
    }

    fn allocate_chartsheet_part(&self) -> PartName {
        let mut n = 1u32;
        loop {
            let p = PartName::parse(&format!("/xl/chartsheets/sheet{n}.xml")).expect("valid");
            let used = self.package.has_part(&p)
                || self.tabs.iter().any(|t| match t {
                    WorkbookTab::ChartSheet(c) => c.part_name.eq_ignore_ascii_case(&p),
                    _ => false,
                });
            if !used {
                return p;
            }
            n += 1;
        }
    }

    /// Builds an independent serialized OPC [`Package`] snapshot applying `options`, without mutating `self`.
    pub fn build_save_package(&self, options: &XlsxWriteOptions) -> XlsxResult<Package> {
        self.package.ensure_writable()?;
        if self.tabs.is_empty() {
            return Err(XlsxError::value(
                "cannot save a workbook with no worksheets or tabs",
            ));
        }
        let has_visible = self
            .tabs
            .iter()
            .any(|t| t.visibility() == SheetVisibility::Visible);
        if !has_visible {
            return Err(XlsxError::value(
                "saving a workbook requires at least one visible tab",
            ));
        }

        // Validate sheetRanges before writing
        let mut parsed_sheet_ranges: BTreeMap<String, CellRange> = BTreeMap::new();
        if let Some(sr_map) = &options.sheet_ranges {
            for (sname, rstr) in sr_map {
                let parsed = CellRange::parse_a1(rstr)?;
                parsed_sheet_ranges.insert(sname.to_lowercase(), parsed);
            }
        }

        let target_date_system = options.date_system.unwrap_or(self.date_system);
        let effective_string_storage = options.strings.unwrap_or(if self.is_new {
            StringStorage::Inline
        } else if self.source_used_shared_strings {
            StringStorage::Shared
        } else {
            StringStorage::Inline
        });

        // Resolve effective workbook metadata overrides
        let eff_defined_names =
            merge_defined_names(&self.defined_names, options.defined_names.as_deref());
        let eff_custom_props =
            merge_custom_props(&self.custom_properties, options.custom_properties.as_ref());

        // Validate linked custom properties against defined names!
        for (pname, pval) in &eff_custom_props {
            if let XlsxCustomPropValue::Linked { link_target, .. } = pval {
                let matches: Vec<&XlsxDefinedName> = eff_defined_names
                    .iter()
                    .filter(|d| d.name.eq_ignore_ascii_case(link_target))
                    .collect();
                if matches.is_empty() {
                    return Err(XlsxError::lookup(
                        RequestedKey::Name(link_target.clone()),
                        eff_defined_names.iter().map(|d| d.name.clone()).collect(),
                        format!(
                            "linked custom property {pname:?} targets missing defined name {link_target:?}"
                        ),
                    ));
                }
                if matches.len() > 1 {
                    return Err(XlsxError::lookup(
                        RequestedKey::Name(link_target.clone()),
                        eff_defined_names.iter().map(|d| d.name.clone()).collect(),
                        format!(
                            "linked custom property {pname:?} targets ambiguous defined name {link_target:?}"
                        ),
                    ));
                }
            }
        }

        // Clone base package parts into a fresh snapshot Package so `self` stays untouched!
        let mut snap = Package::new(self.dialect);
        // Copy untouched parts from `self.package`
        for part_name in self.package.part_names() {
            if part_name.is_rels_part() {
                continue;
            }
            if let Ok(bytes) = self.package.read_part_bytes(&part_name) {
                let ct = self
                    .package
                    .content_types()
                    .content_type_of(&part_name)
                    .unwrap_or(content_type::XML)
                    .to_owned();
                snap.set_part_bytes(part_name.clone(), &ct, bytes)?;
                let prels = self.package.part_rels(&part_name)?;
                if !prels.is_empty() {
                    *snap.part_rels_mut(&part_name)? = prels;
                }
            }
        }
        *snap.package_rels_mut()? = self.package.package_rels().clone();
        if snap
            .package_rels()
            .first_by_type(rel_type::OFFICE_DOCUMENT)
            .is_none()
        {
            let rt = ns::rel_type_for_dialect(rel_type::OFFICE_DOCUMENT, self.dialect);
            snap.package_rels_mut()?.add(
                rt,
                self.workbook_part.relative_to(None),
                TargetMode::Internal,
            );
        }

        let mut styles = self.styles.clone();
        if let Some(ds) = &options.default_style {
            styles.set_default_style(ds)?;
        }
        if let Some(ns_map) = &options.named_styles {
            styles.set_named_styles(ns_map)?;
        }

        let mut sst = SharedStringTable::new();
        let mut wb_rels = snap.part_rels(&self.workbook_part)?;
        // Remove stale sheet / styles / sharedStrings / calcChain / theme rels we are regenerating
        wb_rels.remove_by_type(rel_type::WORKSHEET);
        wb_rels.remove_by_type(rel_type::CHARTSHEET);
        wb_rels.remove_by_type(rel_type::STYLES);
        wb_rels.remove_by_type(rel_type::SHARED_STRINGS);
        wb_rels.remove_by_type(rel_type::THEME);
        wb_rels.remove_by_type(rel_type::METADATA);

        // Remove stale calcChain on content edits (including worksheet mutations) or cachedValues mode
        let content_dirty = self.has_content_edits();
        if content_dirty || options.formulas == WriteFormulasMode::CachedValues {
            for rel in wb_rels.remove_by_type(rel_type::CALC_CHAIN) {
                if let Ok(p) = rel.resolve_internal(Some(&self.workbook_part)) {
                    snap.remove_part(&p)?;
                }
            }
        }

        // Remove external links if requested (`externalLinks: 'remove'`)
        if options.external_links == ExternalLinksMode::Remove {
            for rel in wb_rels.remove_by_type(rel_type::EXTERNAL_LINK) {
                if let Ok(p) = rel.resolve_internal(Some(&self.workbook_part)) {
                    snap.remove_part(&p)?;
                }
            }
        }

        let mut any_dynamic_array = false;
        let mut next_table_id = 1u32;
        let mut next_chart_num = 1u32;
        let mut next_drawing_num = 1u32;
        let mut next_comment_num = 1u32;
        let mut next_media_num = 1u32;

        // Cell display resolver for chart titles/names/labels
        let resolve_cell_display = |sheet_name: &str, local_addr: &str| -> Option<String> {
            let coord = CellCoord::parse_a1(local_addr).ok()?;
            let ws = self.tabs.iter().find_map(|t| match t {
                WorkbookTab::Worksheet(w) if sheet_names_eq(&w.name, sheet_name) => Some(w),
                _ => None,
            })?;
            let proj = crate::xlsx::types::XlsxProjection {
                display_format: Some(crate::xlsx::types::DisplayFormatMode::Excel),
                ..crate::xlsx::types::XlsxProjection::default()
            };
            ws.get(coord, &proj, target_date_system, &self.styles, true)
                .ok()
                .and_then(|v| v.as_plain_text())
        };

        let eff_selected_tabs: Vec<String> = if let Some(sel) = &options.selected_tabs {
            let mut out = Vec::with_capacity(sel.len());
            for name in sel {
                let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), name)) else {
                    return Err(XlsxError::lookup(
                        RequestedKey::Name(name.clone()),
                        self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                        format!("selected tab {name:?} not found"),
                    ));
                };
                out.push(tab.name().to_owned());
            }
            out
        } else {
            self.selected_tabs.clone()
        };

        let mut sheet_entries: Vec<(u32, String, SheetVisibility, String)> = Vec::new();
        let mut print_defined_names: Vec<(usize, String, String)> = Vec::new();

        for (tab_idx, tab) in self.tabs.iter().enumerate() {
            match tab {
                WorkbookTab::Worksheet(ws) => {
                    let sel_range = parsed_sheet_ranges.get(&ws.name.to_lowercase()).copied();

                    // Check dynamic arrays
                    if options.formulas != WriteFormulasMode::CachedValues
                        && ws.cells.values().any(|c| {
                            matches!(
                                &c.value,
                                crate::xlsx::types::XlsxValue::Formula(f)
                                    if f.kind == crate::xlsx::types::XlsxFormulaKind::Dynamic
                            )
                        })
                    {
                        any_dynamic_array = true;
                    }

                    // Build worksheet relationships fresh (preserving unknown rels like printerSettings,
                    // plus opaque table / drawing / background image relationships when skipped on load)
                    let mut ws_rels = if snap.has_part(&ws.part_name) {
                        snap.part_rels(&ws.part_name)?
                    } else {
                        Relationships::new()
                    };
                    let preserve_opaque_tables = self.opaque_kinds.contains("table");
                    let preserve_opaque_bg_image = self.opaque_kinds.contains("image");
                    let preserved_drawing_rel_id = if !ws.preserved_drawing_anchors.is_empty() {
                        ws_rels
                            .first_by_type(rel_type::DRAWING)
                            .map(|r| r.id.clone())
                    } else {
                        None
                    };
                    ws_rels.remove_by_type(rel_type::HYPERLINK);
                    if !preserve_opaque_tables {
                        ws_rels.remove_by_type(rel_type::TABLE);
                    }
                    if preserved_drawing_rel_id.is_none() {
                        ws_rels.remove_by_type(rel_type::DRAWING);
                    }
                    ws_rels.remove_by_type(rel_type::COMMENTS);
                    ws_rels.remove_by_type(rel_type::VML_DRAWING);
                    if !preserve_opaque_bg_image {
                        ws_rels.remove_by_type(rel_type::IMAGE);
                    }

                    // 1. Tables
                    let mut table_rids: Vec<String> = if preserve_opaque_tables {
                        ws_rels
                            .by_type(rel_type::TABLE)
                            .map(|r| r.id.clone())
                            .collect()
                    } else {
                        Vec::new()
                    };
                    for obj in &ws.objects {
                        if let XlsxObject::Table(tbl) = obj {
                            let tr = CellRange::parse_a1(&tbl.range)?;
                            if let Some(sr) = sel_range {
                                if !sr.intersects(tr) {
                                    continue;
                                }
                                if !sr.contains_range(tr) {
                                    return Err(XlsxError::value(format!(
                                        "sheetRange partially intersects table {:?}",
                                        tbl.name
                                    ))
                                    .with_sheet(&ws.name));
                                }
                            }
                            let mut tbl_to_write = tbl.clone();
                            if options.formulas == WriteFormulasMode::CachedValues {
                                for col in &mut tbl_to_write.columns {
                                    col.formula = None;
                                    col.total_formula = None;
                                }
                            }
                            while preserve_opaque_tables
                                && snap.has_part(&PartName::parse(&format!(
                                    "/xl/tables/table{next_table_id}.xml"
                                ))?)
                            {
                                next_table_id += 1;
                            }
                            let tdoc = build_table_xml(
                                &tbl_to_write,
                                next_table_id,
                                &mut styles,
                                self.dialect,
                            )?;
                            let tpart =
                                PartName::parse(&format!("/xl/tables/table{next_table_id}.xml"))?;
                            next_table_id += 1;
                            snap.set_part_xml(tpart.clone(), content_type::TABLE, tdoc)?;
                            let rt = ns::rel_type_for_dialect(rel_type::TABLE, self.dialect);
                            let rid = ws_rels.add(
                                rt,
                                tpart.relative_to(Some(&ws.part_name)),
                                TargetMode::Internal,
                            );
                            table_rids.push(rid);
                        }
                    }

                    // 2. Comments/notes + VML
                    let mut vml_rid = None;
                    let filtered_notes: Vec<(CellCoord, &crate::xlsx::types::XlsxNote)> = ws
                        .notes
                        .iter()
                        .filter(|&(&c, _)| sel_range.is_none_or(|sr| sr.contains(c)))
                        .map(|(&c, n)| (c, n))
                        .collect();
                    if !filtered_notes.is_empty() {
                        let cdoc = build_comments_xml(&filtered_notes, self.dialect);
                        let cpart =
                            PartName::parse(&format!("/xl/comments{next_comment_num}.xml"))?;
                        let vpart = PartName::parse(&format!(
                            "/xl/drawings/vmlDrawing{next_comment_num}.vml"
                        ))?;
                        next_comment_num += 1;
                        snap.set_part_xml(cpart.clone(), content_type::COMMENTS, cdoc)?;
                        let vml_bytes = build_comments_vml(&filtered_notes);
                        snap.set_part_bytes(vpart.clone(), content_type::VML_DRAWING, vml_bytes)?;
                        let crt = ns::rel_type_for_dialect(rel_type::COMMENTS, self.dialect);
                        ws_rels.add(
                            crt,
                            cpart.relative_to(Some(&ws.part_name)),
                            TargetMode::Internal,
                        );
                        let vrt = ns::rel_type_for_dialect(rel_type::VML_DRAWING, self.dialect);
                        vml_rid = Some(ws_rels.add(
                            vrt,
                            vpart.relative_to(Some(&ws.part_name)),
                            TargetMode::Internal,
                        ));
                    }

                    // 3. Drawings (charts, floating/inCell images, text boxes) & background image
                    let mut bg_picture_rid = if preserve_opaque_bg_image {
                        ws_rels.first_by_type(rel_type::IMAGE).map(|r| r.id.clone())
                    } else {
                        None
                    };
                    let mut drawing_anchors: Vec<XmlElement> = ws.preserved_drawing_anchors.clone();
                    let has_preserved_drawing = !ws.preserved_drawing_anchors.is_empty();
                    let dpart = if let Some(ref orig_dp) = ws.preserved_drawing_part
                        && has_preserved_drawing
                    {
                        orig_dp.clone()
                    } else {
                        while !self.opaque_kinds.is_empty()
                            && snap.has_part(&PartName::parse(&format!(
                                "/xl/drawings/drawing{next_drawing_num}.xml"
                            ))?)
                        {
                            next_drawing_num += 1;
                        }
                        PartName::parse(&format!("/xl/drawings/drawing{next_drawing_num}.xml"))?
                    };
                    let mut drels = if has_preserved_drawing {
                        ws.preserved_drawing_rels.clone()
                    } else {
                        Relationships::new()
                    };
                    let xdr_ns = ns::uri_for_dialect(SPREADSHEET_DRAWING, self.dialect);
                    let a_ns = ns::uri_for_dialect(DRAWINGML, self.dialect);
                    let c_ns = ns::uri_for_dialect(CHART, self.dialect);
                    let r_ns = ns::uri_for_dialect(OFFICE_RELS, self.dialect);
                    let mut obj_id = 2u32 + drawing_anchors.len() as u32;
                    let mut added_typed_drawing = false;

                    for obj in &ws.objects {
                        match obj {
                            XlsxObject::Chart(ch) => {
                                added_typed_drawing = true;
                                while !self.opaque_kinds.is_empty()
                                    && snap.has_part(&PartName::parse(&format!(
                                        "/xl/charts/chart{next_chart_num}.xml"
                                    ))?)
                                {
                                    next_chart_num += 1;
                                }
                                let cdoc =
                                    build_chart_xml(ch, self.dialect, Some(&resolve_cell_display))?;
                                let cpart = PartName::parse(&format!(
                                    "/xl/charts/chart{next_chart_num}.xml"
                                ))?;
                                next_chart_num += 1;
                                snap.set_part_xml(cpart.clone(), content_type::CHART, cdoc)?;
                                let rt = ns::rel_type_for_dialect(rel_type::CHART, self.dialect);
                                let crid = drels.add(
                                    rt,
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
                                    while !self.opaque_kinds.is_empty()
                                        && snap.has_part(&PartName::parse(&format!(
                                            "/xl/media/image{next_media_num}.{ext}"
                                        ))?)
                                    {
                                        next_media_num += 1;
                                    }
                                    let mpart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.{ext}"
                                    ))?;
                                    next_media_num += 1;
                                    snap.set_part_bytes(
                                        mpart.clone(),
                                        &img.media_type,
                                        img.data.clone(),
                                    )?;
                                    let rt =
                                        ns::rel_type_for_dialect(rel_type::IMAGE, self.dialect);
                                    bg_picture_rid = Some(ws_rels.add(
                                        rt,
                                        mpart.relative_to(Some(&ws.part_name)),
                                        TargetMode::Internal,
                                    ));
                                    continue;
                                }

                                added_typed_drawing = true;
                                let (blip_rid, svg_rid) = if img.media_type == "image/svg+xml" {
                                    let fallback = img
                                        .fallback_png
                                        .clone()
                                        .unwrap_or_else(|| PLACEHOLDER_PNG_1X1.to_vec());
                                    while !self.opaque_kinds.is_empty()
                                        && snap.has_part(&PartName::parse(&format!(
                                            "/xl/media/image{next_media_num}.png"
                                        ))?)
                                    {
                                        next_media_num += 1;
                                    }
                                    let png_part = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.png"
                                    ))?;
                                    next_media_num += 1;
                                    snap.set_part_bytes(
                                        png_part.clone(),
                                        content_type::PNG,
                                        fallback,
                                    )?;
                                    while !self.opaque_kinds.is_empty()
                                        && snap.has_part(&PartName::parse(&format!(
                                            "/xl/media/image{next_media_num}.svg"
                                        ))?)
                                    {
                                        next_media_num += 1;
                                    }
                                    let svg_part = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.svg"
                                    ))?;
                                    next_media_num += 1;
                                    snap.set_part_bytes(
                                        svg_part.clone(),
                                        content_type::SVG,
                                        img.data.clone(),
                                    )?;
                                    let rt =
                                        ns::rel_type_for_dialect(rel_type::IMAGE, self.dialect);
                                    let b_id = drels.add(
                                        rt.clone(),
                                        png_part.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    let s_id = drels.add(
                                        rt,
                                        svg_part.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    (b_id, Some(s_id))
                                } else {
                                    let ext = image_extension_for_media_type(&img.media_type);
                                    while !self.opaque_kinds.is_empty()
                                        && snap.has_part(&PartName::parse(&format!(
                                            "/xl/media/image{next_media_num}.{ext}"
                                        ))?)
                                    {
                                        next_media_num += 1;
                                    }
                                    let mpart = PartName::parse(&format!(
                                        "/xl/media/image{next_media_num}.{ext}"
                                    ))?;
                                    next_media_num += 1;
                                    snap.set_part_bytes(
                                        mpart.clone(),
                                        &img.media_type,
                                        img.data.clone(),
                                    )?;
                                    let rt =
                                        ns::rel_type_for_dialect(rel_type::IMAGE, self.dialect);
                                    let b_id = drels.add(
                                        rt,
                                        mpart.relative_to(Some(&dpart)),
                                        TargetMode::Internal,
                                    );
                                    (b_id, None)
                                };

                                let link_rid = img.link.as_ref().and_then(|l| {
                                    register_drawing_link(&mut drels, l, self.dialect)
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
                                let intrinsic =
                                    intrinsic_image_dimensions(&img.data, &img.media_type);
                                drawing_anchors.push(wrap_in_anchor(
                                    &img.anchor,
                                    pic,
                                    Some(intrinsic),
                                    xdr_ns,
                                )?);
                            }
                            XlsxObject::TextBox(tb) => {
                                added_typed_drawing = true;
                                let link_rid = tb.link.as_ref().and_then(|l| {
                                    register_drawing_link(&mut drels, l, self.dialect)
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

                    let drawing_rid = if has_preserved_drawing && !added_typed_drawing {
                        preserved_drawing_rel_id
                    } else if !drawing_anchors.is_empty() {
                        if !has_preserved_drawing {
                            next_drawing_num += 1;
                        }
                        let mut droot =
                            XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "wsDr"));
                        droot.ensure_ns_decl(Some("xdr"), xdr_ns);
                        droot.ensure_ns_decl(Some("a"), a_ns);
                        droot.ensure_ns_decl(Some("r"), r_ns);
                        for anc in drawing_anchors {
                            droot.children.push(XmlNode::Element(anc));
                        }
                        snap.set_part_xml(
                            dpart.clone(),
                            content_type::DRAWING,
                            XmlDocument::new(droot),
                        )?;
                        if !drels.is_empty() {
                            *snap.part_rels_mut(&dpart)? = drels;
                        }
                        if let Some(existing_rid) = preserved_drawing_rel_id {
                            Some(existing_rid)
                        } else {
                            let rt = ns::rel_type_for_dialect(rel_type::DRAWING, self.dialect);
                            Some(ws_rels.add(
                                rt,
                                dpart.relative_to(Some(&ws.part_name)),
                                TargetMode::Internal,
                            ))
                        }
                    } else {
                        None
                    };

                    // 4. Serialize worksheet XML
                    let mut ws_doc = ws.to_xml_document(
                        self.dialect,
                        self.date_system,
                        target_date_system,
                        effective_string_storage,
                        options.date_storage,
                        options.formulas,
                        sel_range,
                        &mut sst,
                        &mut styles,
                        &mut ws_rels,
                        drawing_rid.as_deref(),
                        vml_rid.as_deref(),
                        bg_picture_rid.as_deref(),
                        &table_rids,
                    )?;
                    let is_selected = eff_selected_tabs
                        .iter()
                        .any(|s| sheet_names_eq(s, &ws.name));
                    if let Some(svs) = ws_doc.root.child_mut(Some(SPREADSHEETML), "sheetViews")
                        && let Some(sv) = svs.child_mut(Some(SPREADSHEETML), "sheetView")
                    {
                        if is_selected {
                            sv.set_attr(QName::local("tabSelected"), "1");
                        } else {
                            sv.remove_attr(None, "tabSelected");
                        }
                    }
                    snap.set_part_xml(ws.part_name.clone(), content_type::WORKSHEET, ws_doc)?;
                    *snap.part_rels_mut(&ws.part_name)? = ws_rels;

                    let ws_rt = ns::rel_type_for_dialect(rel_type::WORKSHEET, self.dialect);
                    let rid = wb_rels.add(
                        ws_rt,
                        ws.part_name.relative_to(Some(&self.workbook_part)),
                        TargetMode::Internal,
                    );
                    sheet_entries.push((ws.id, ws.name.clone(), ws.visibility, rid));

                    // Collect print areas & print titles defined names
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
                    }
                    let rr = ws.layout.repeat_rows.as_ref().and_then(|o| o.as_deref());
                    let rc = ws.layout.repeat_columns.as_ref().and_then(|o| o.as_deref());
                    if let Some(pt_formula) = format_print_titles_formula(&ws.name, rr, rc)? {
                        print_defined_names.push((
                            tab_idx,
                            "_xlnm.Print_Titles".to_owned(),
                            pt_formula,
                        ));
                    }
                }
                WorkbookTab::ChartSheet(cs) => {
                    let cdoc =
                        build_chart_xml(&cs.chart, self.dialect, Some(&resolve_cell_display))?;
                    let cpart = PartName::parse(&format!("/xl/charts/chart{next_chart_num}.xml"))?;
                    next_chart_num += 1;
                    snap.set_part_xml(cpart.clone(), content_type::CHART, cdoc)?;

                    let dpart =
                        PartName::parse(&format!("/xl/drawings/drawing{next_drawing_num}.xml"))?;
                    next_drawing_num += 1;
                    let mut drels = Relationships::new();
                    let crt = ns::rel_type_for_dialect(rel_type::CHART, self.dialect);
                    let crid =
                        drels.add(crt, cpart.relative_to(Some(&dpart)), TargetMode::Internal);

                    // Chartsheet drawing root (`<xdr:wsDr>` with chart frame)
                    let xdr_ns = ns::uri_for_dialect(SPREADSHEET_DRAWING, self.dialect);
                    let a_ns = ns::uri_for_dialect(DRAWINGML, self.dialect);
                    let c_ns = ns::uri_for_dialect(CHART, self.dialect);
                    let r_ns = ns::uri_for_dialect(OFFICE_RELS, self.dialect);
                    let _ = CHART_DRAWING;
                    let mut droot = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "wsDr"));
                    droot.ensure_ns_decl(Some("xdr"), xdr_ns);
                    droot.ensure_ns_decl(Some("a"), a_ns);
                    droot.ensure_ns_decl(Some("r"), r_ns);
                    let gf = build_chart_frame_element(
                        2,
                        &cs.chart.name,
                        &crid,
                        xdr_ns,
                        a_ns,
                        c_ns,
                        r_ns,
                    );
                    droot.children.push(XmlNode::Element(wrap_in_anchor(
                        &XlsxAnchorSpec::Range("A1:J20".to_owned()),
                        gf,
                        None,
                        xdr_ns,
                    )?));
                    snap.set_part_xml(
                        dpart.clone(),
                        content_type::DRAWING,
                        XmlDocument::new(droot),
                    )?;
                    *snap.part_rels_mut(&dpart)? = drels;

                    let mut cs_rels = Relationships::new();
                    let drt = ns::rel_type_for_dialect(rel_type::DRAWING, self.dialect);
                    let drid = cs_rels.add(
                        drt,
                        dpart.relative_to(Some(&cs.part_name)),
                        TargetMode::Internal,
                    );
                    let s_ns = ns::uri_for_dialect(SPREADSHEETML, self.dialect);
                    let mut cs_root =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "chartsheet"));
                    cs_root.ensure_ns_decl(None, s_ns);
                    cs_root.ensure_ns_decl(Some("r"), r_ns);
                    let mut svs =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheetViews"));
                    let mut sv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheetView"));
                    sv.set_attr(QName::local("workbookViewId"), "0");
                    svs.children.push(XmlNode::Element(sv));
                    cs_root.children.push(XmlNode::Element(svs));
                    let mut dr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "drawing"));
                    dr.set_attr(QName::new(Some(r_ns), Some("r"), "id"), drid);
                    cs_root.children.push(XmlNode::Element(dr));
                    snap.set_part_xml(
                        cs.part_name.clone(),
                        content_type::CHARTSHEET,
                        XmlDocument::new(cs_root),
                    )?;
                    *snap.part_rels_mut(&cs.part_name)? = cs_rels;

                    let cs_rt = ns::rel_type_for_dialect(rel_type::CHARTSHEET, self.dialect);
                    let rid = wb_rels.add(
                        cs_rt,
                        cs.part_name.relative_to(Some(&self.workbook_part)),
                        TargetMode::Internal,
                    );
                    sheet_entries.push((cs.id, cs.name.clone(), cs.visibility, rid));
                }
                WorkbookTab::Opaque(op) => {
                    sheet_entries.push((op.id, op.name.clone(), op.visibility, op.rel_id.clone()));
                }
            }
        }

        // Write `xl/styles.xml`
        let styles_part = PartName::parse("/xl/styles.xml")?;
        let styles_doc = styles.to_xml_document(self.dialect);
        snap.set_part_xml(styles_part.clone(), content_type::STYLES, styles_doc)?;
        let st_rt = ns::rel_type_for_dialect(rel_type::STYLES, self.dialect);
        wb_rels.add(
            st_rt,
            styles_part.relative_to(Some(&self.workbook_part)),
            TargetMode::Internal,
        );

        // Write `xl/sharedStrings.xml` if shared strings were used
        if !sst.is_empty() {
            let sst_part = PartName::parse("/xl/sharedStrings.xml")?;
            let sst_bytes = sst.to_bytes(self.dialect)?;
            snap.set_part_bytes(sst_part.clone(), content_type::SHARED_STRINGS, sst_bytes)?;
            let sst_rt = ns::rel_type_for_dialect(rel_type::SHARED_STRINGS, self.dialect);
            wb_rels.add(
                sst_rt,
                sst_part.relative_to(Some(&self.workbook_part)),
                TargetMode::Internal,
            );
        }

        // Write `xl/theme/theme1.xml` if present
        let eff_theme = options.theme.as_ref().or(self.theme.as_ref());
        if let Some(theme_bytes) = eff_theme {
            let tpart = PartName::parse("/xl/theme/theme1.xml")?;
            snap.set_part_bytes(tpart.clone(), content_type::THEME, theme_bytes.clone())?;
            let trt = ns::rel_type_for_dialect(rel_type::THEME, self.dialect);
            wb_rels.add(
                trt,
                tpart.relative_to(Some(&self.workbook_part)),
                TargetMode::Internal,
            );
        }

        // Write `xl/metadata.xml` if dynamic arrays exist
        if any_dynamic_array {
            let mpart = PartName::parse("/xl/metadata.xml")?;
            snap.set_part_bytes(
                mpart.clone(),
                content_type::METADATA,
                build_dynamic_array_metadata_xml(self.dialect),
            )?;
            let mrt = ns::rel_type_for_dialect(rel_type::METADATA, self.dialect);
            wb_rels.add(
                mrt,
                mpart.relative_to(Some(&self.workbook_part)),
                TargetMode::Internal,
            );
        }

        // Write `xl/workbook.xml`
        let eff_active_tab = options.active_tab.as_deref().unwrap_or(&self.active_tab);
        let active_tab_idx = self
            .tabs
            .iter()
            .position(|t| sheet_names_eq(t.name(), eff_active_tab))
            .unwrap_or(0);
        let eff_view = options.view.as_ref().unwrap_or(&self.view);
        let eff_calc = options.calculation.as_ref().unwrap_or(&self.calculation);
        let (eff_prot, preserved_prot_attrs): (
            Option<&XlsxWorkbookProtection>,
            &[(String, String)],
        ) = match &options.protection {
            Some(p) => (p.as_ref(), &[]),
            None => {
                let attrs = if self.protection == self.initial_protection {
                    self.preserved_protection_attrs.as_slice()
                } else {
                    &[]
                };
                (self.protection.as_ref(), attrs)
            }
        };
        let eff_privacy = options.privacy.unwrap_or(self.privacy);

        let wb_doc = build_workbook_xml(
            self.dialect,
            target_date_system,
            eff_privacy,
            eff_prot,
            preserved_prot_attrs,
            eff_view,
            active_tab_idx,
            &sheet_entries,
            &eff_defined_names,
            &print_defined_names,
            &self.tabs,
            eff_calc,
            content_dirty,
            self.original_workbook_doc.as_ref(),
            options.external_links == ExternalLinksMode::Remove,
        );
        snap.set_part_xml(self.workbook_part.clone(), content_type::WORKBOOK, wb_doc)?;
        *snap.part_rels_mut(&self.workbook_part)? = wb_rels;

        // Prune removed worksheet parts and any exclusively owned related parts from `snap`.
        if !self.removed_sheet_parts.is_empty() {
            let mut live_parts: BTreeSet<PartName> = BTreeSet::new();
            let mut queue: Vec<PartName> = vec![self.workbook_part.clone()];
            while let Some(part) = queue.pop() {
                if !live_parts.insert(part.clone()) {
                    continue;
                }
                if let Ok(rels) = snap.part_rels(&part) {
                    for rel in rels.all() {
                        if rel.target_mode == TargetMode::Internal
                            && let Ok(target) = rel.resolve_internal(Some(&part))
                            && !live_parts.contains(&target)
                        {
                            queue.push(target);
                        }
                    }
                }
            }

            let mut to_remove: BTreeSet<PartName> = BTreeSet::new();
            let mut rm_queue: Vec<PartName> = self.removed_sheet_parts.clone();
            while let Some(part) = rm_queue.pop() {
                if live_parts.contains(&part) || !to_remove.insert(part.clone()) {
                    continue;
                }
                if let Ok(rels) = snap.part_rels(&part) {
                    for rel in rels.all() {
                        if rel.target_mode == TargetMode::Internal
                            && let Ok(target) = rel.resolve_internal(Some(&part))
                            && !live_parts.contains(&target)
                            && !to_remove.contains(&target)
                        {
                            rm_queue.push(target);
                        }
                    }
                }
            }

            for part in to_remove {
                if snap.has_part(&part) {
                    let _ = snap.remove_part(&part);
                }
            }
        }

        // Write document properties (`core.xml`, `app.xml`, `custom.xml`)
        let eff_core_props = merge_core_props(&self.properties, options.properties.as_ref());
        let (core_ooxml, mut ext_ooxml) = split_core_and_ext(
            &eff_core_props,
            options
                .extended_properties
                .as_ref()
                .unwrap_or(&self.extended_properties),
        );
        if !core_ooxml.is_empty() {
            snap.set_core_properties(&core_ooxml)?;
        }
        if !ext_ooxml.is_empty() {
            snap.set_extended_properties(&ext_ooxml)?;
        } else {
            ext_ooxml.application = Some("anyfiles".to_owned());
            snap.set_extended_properties(&ext_ooxml)?;
        }
        let cp = map_to_ooxml_custom(&eff_custom_props);
        snap.set_custom_properties(&cp)?;

        Ok(snap)
    }

    /// Serializes an independent snapshot to owned XLSX bytes.
    pub fn save_to_bytes(&self, options: &XlsxWriteOptions) -> XlsxResult<Vec<u8>> {
        let zip_opts = make_zip_write_options(options)?;
        let snap = self.build_save_package(options)?;
        Ok(snap.save_to_bytes(&zip_opts)?)
    }

    /// Serializes an independent snapshot to any `Write` sink.
    pub fn save_to_writer<W: Write>(&self, writer: W, options: &XlsxWriteOptions) -> XlsxResult<W> {
        let zip_opts = make_zip_write_options(options)?;
        let snap = self.build_save_package(options)?;
        Ok(snap.save_to_writer(writer, &zip_opts)?)
    }

    /// Atomically publishes an independent snapshot to `path`.
    pub fn save_to_file(
        &self,
        path: impl AsRef<Path>,
        options: &XlsxWriteOptions,
    ) -> XlsxResult<()> {
        let zip_opts = make_zip_write_options(options)?;
        let snap = self.build_save_package(options)?;
        Ok(snap.save_to_file(path, &zip_opts)?)
    }

    // -----------------------------------------------------------------------
    // Lossless `XlsxXml` API (`book.xml(part?)` / `sheet.xml(kind?, key?)`)

    /// Synchronizes current in-memory model into `self.package` so `XlsxXml` sees all typed edits.
    pub fn sync_model_to_package(&mut self) -> XlsxResult<()> {
        let snap = self.build_save_package(&XlsxWriteOptions::default())?;
        self.package = snap;
        Ok(())
    }

    /// Reloads typed workbook/sheet state from `self.package` after an `XlsxXml` mutation.
    pub fn reload_model_from_package(&mut self) -> XlsxResult<()> {
        let bytes = self.package.save_to_bytes(&ZipWriteOptions::default())?;
        let reloaded = Self::open(
            ZipSource::from_bytes(bytes),
            &XlsxReadOptions {
                limits: XlsxLimits::default(),
                opaque: self.opaque_kinds.iter().cloned().collect(),
                spool: crate::ooxml::SpoolMode::Memory,
            },
        )?;
        *self = reloaded;
        Ok(())
    }

    /// Resolves `sheet.xml(kind?, key?)` to `(PartName, optional_base_qname_prefix)`.
    pub fn resolve_sheet_xml_target(
        &mut self,
        sheet_id: u32,
        kind: Option<&str>,
        key: Option<&str>,
    ) -> XlsxResult<(PartName, Option<String>)> {
        self.sync_model_to_package()?;
        let tab_idx = self.resolve_worksheet_by_id(sheet_id)?;
        let ws_part = match &self.tabs[tab_idx] {
            WorkbookTab::Worksheet(w) => w.part_name.clone(),
            _ => unreachable!(),
        };

        let Some(kind) = kind else {
            return Ok((ws_part, None));
        };

        match kind {
            "cell" => {
                let addr = key.ok_or_else(|| {
                    XlsxError::value("sheet.xml('cell', address) requires an A1 address")
                })?;
                let coord = CellCoord::parse_a1(addr)?;
                // Find row & cell 1-based position in worksheet XML
                let doc = self.package.part_xml(&ws_part)?;
                if let Some(sd) = doc.root.child(Some(SPREADSHEETML), "sheetData") {
                    for (ri, r_el) in sd.children_named(Some(SPREADSHEETML), "row").enumerate() {
                        if r_el.attr("r").and_then(|s| s.parse::<u32>().ok()) == Some(coord.row) {
                            for (ci, c_el) in
                                r_el.children_named(Some(SPREADSHEETML), "c").enumerate()
                            {
                                if c_el
                                    .attr("r")
                                    .is_some_and(|r| r.eq_ignore_ascii_case(&coord.to_a1()))
                                {
                                    return Ok((
                                        ws_part,
                                        Some(format!(
                                            "s:sheetData/s:row[{}]/s:c[{}]",
                                            ri + 1,
                                            ci + 1
                                        )),
                                    ));
                                }
                            }
                        }
                    }
                }
                Err(XlsxError::lookup(
                    RequestedKey::Name(coord.to_a1()),
                    vec![],
                    format!("cell {} not found in worksheet XML", coord.to_a1()),
                ))
            }
            "style" => {
                let addr = key.ok_or_else(|| {
                    XlsxError::value("sheet.xml('style', address) requires an A1 address")
                })?;
                let coord = CellCoord::parse_a1(addr)?;
                let sid = match &self.tabs[tab_idx] {
                    WorkbookTab::Worksheet(w) => {
                        w.cells.get(&coord).and_then(|c| c.style_id).unwrap_or(0)
                    }
                    _ => 0,
                };
                let styles_part = PartName::parse("/xl/styles.xml")?;
                Ok((styles_part, Some(format!("s:cellXfs/s:xf[{}]", sid + 1))))
            }
            "sheetView" => {
                let idx: usize = key.unwrap_or("0").parse().map_err(|_| {
                    XlsxError::value("sheetView key must be a zero-based integer string")
                })?;
                Ok((
                    ws_part,
                    Some(format!("s:sheetViews/s:sheetView[{}]", idx + 1)),
                ))
            }
            "table" => {
                let name = key.ok_or_else(|| XlsxError::value("table key required"))?;
                let ws_rels = self.package.part_rels(&ws_part)?;
                for trel in ws_rels.by_type(rel_type::TABLE) {
                    let tp = trel.resolve_internal(Some(&ws_part))?;
                    let tdoc = self.package.part_xml(&tp)?;
                    if tdoc.root.attr("name") == Some(name) {
                        return Ok((tp, None));
                    }
                }
                Err(XlsxError::lookup(
                    RequestedKey::Name(name.to_owned()),
                    vec![],
                    format!("table {name:?} not found"),
                ))
            }
            "chart" => {
                let name = key.ok_or_else(|| XlsxError::value("chart key required"))?;
                let ws_rels = self.package.part_rels(&ws_part)?;
                if let Some(drel) = ws_rels.first_by_type(rel_type::DRAWING) {
                    let dp = drel.resolve_internal(Some(&ws_part))?;
                    let drels = self.package.part_rels(&dp)?;
                    let ddoc = self.package.part_xml(&dp)?;
                    for anc in ddoc.root.child_elements() {
                        if let Some(gf) = anc.child(Some(SPREADSHEET_DRAWING), "graphicFrame")
                            && let Some(nv) =
                                gf.child(Some(SPREADSHEET_DRAWING), "nvGraphicFramePr")
                            && let Some(cnv) = nv.child(Some(SPREADSHEET_DRAWING), "cNvPr")
                            && cnv.attr("name") == Some(name)
                            && let Some(crid) = find_chart_rid_in_frame(gf)
                            && let Some(crel) = drels.by_id(&crid)
                        {
                            let cp = crel.resolve_internal(Some(&dp))?;
                            return Ok((cp, None));
                        }
                    }
                }
                Err(XlsxError::lookup(
                    RequestedKey::Name(name.to_owned()),
                    vec![],
                    format!("chart {name:?} not found"),
                ))
            }
            "image" => {
                let name = key.ok_or_else(|| XlsxError::value("image key required"))?;
                let ws_rels = self.package.part_rels(&ws_part)?;
                if let Some(drel) = ws_rels.first_by_type(rel_type::DRAWING) {
                    let dp = drel.resolve_internal(Some(&ws_part))?;
                    let ddoc = self.package.part_xml(&dp)?;
                    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
                    for anc in ddoc.root.child_elements() {
                        let occ = counts.entry(anc.name.local.clone()).or_insert(0);
                        *occ += 1;
                        let occ_idx = *occ;
                        if let Some(pic) = anc.child(Some(SPREADSHEET_DRAWING), "pic")
                            && let Some(nv) = pic.child(Some(SPREADSHEET_DRAWING), "nvPicPr")
                            && let Some(cnv) = nv.child(Some(SPREADSHEET_DRAWING), "cNvPr")
                            && cnv.attr("name") == Some(name)
                        {
                            let anc_local = &anc.name.local;
                            return Ok((dp, Some(format!("xdr:{anc_local}[{occ_idx}]/xdr:pic"))));
                        }
                    }
                }
                Err(XlsxError::lookup(
                    RequestedKey::Name(name.to_owned()),
                    vec![],
                    format!("image {name:?} not found"),
                ))
            }
            "validation" => {
                let name = key.ok_or_else(|| XlsxError::value("validation key required"))?;
                let ws = match &self.tabs[tab_idx] {
                    WorkbookTab::Worksheet(w) => w,
                    _ => unreachable!(),
                };
                let dv_pos = ws
                    .objects
                    .iter()
                    .filter(|o| o.kind() == "validation")
                    .position(|o| o.name() == name)
                    .ok_or_else(|| {
                        XlsxError::lookup(
                            RequestedKey::Name(name.to_owned()),
                            vec![],
                            format!("validation {name:?} not found"),
                        )
                    })?;
                Ok((
                    ws_part,
                    Some(format!(
                        "s:dataValidations/s:dataValidation[{}]",
                        dv_pos + 1
                    )),
                ))
            }
            "conditionalFormat" => {
                let name = key.ok_or_else(|| XlsxError::value("conditionalFormat key required"))?;
                let ws = match &self.tabs[tab_idx] {
                    WorkbookTab::Worksheet(w) => w,
                    _ => unreachable!(),
                };
                let cf_pos = ws
                    .objects
                    .iter()
                    .filter(|o| o.kind() == "conditionalFormat")
                    .position(|o| o.name() == name)
                    .ok_or_else(|| {
                        XlsxError::lookup(
                            RequestedKey::Name(name.to_owned()),
                            vec![],
                            format!("conditionalFormat {name:?} not found"),
                        )
                    })?;
                Ok((
                    ws_part,
                    Some(format!(
                        "s:conditionalFormatting[{}]/s:cfRule[1]",
                        cf_pos + 1
                    )),
                ))
            }
            other => Err(XlsxError::value(format!(
                "unsupported sheet.xml kind {other:?}"
            ))),
        }
    }

    /// Resolves `book.xml(part?)` to a package part name.
    pub fn resolve_book_xml_target(&mut self, part: Option<&str>) -> XlsxResult<XlsxXmlTarget> {
        self.sync_model_to_package()?;
        let part_name = match part {
            None => self.workbook_part.clone(),
            Some(p) => {
                let normalized = if p.starts_with('/') {
                    p.to_owned()
                } else {
                    format!("/{p}")
                };
                PartName::parse(&normalized)?
            }
        };
        if !self.package.has_part(&part_name) {
            return Err(XlsxError::lookup(
                RequestedKey::Name(part_name.as_str().to_owned()),
                self.package
                    .part_names()
                    .into_iter()
                    .map(|p| p.as_str().to_owned())
                    .collect(),
                format!("package part {:?} not found", part_name.as_str()),
            ));
        }
        Ok(XlsxXmlTarget {
            part: part_name,
            base_path: None,
        })
    }

    /// Reads an attribute or text value via QName path relative to `target`.
    pub fn xml_read(&mut self, target: &XlsxXmlTarget, path: &str) -> XlsxResult<Option<String>> {
        self.sync_model_to_package()?;
        let full_path = target.join_path(path);
        let doc = self.package.part_xml(&target.part)?;
        Ok(crate::ooxml::xml::path::read(
            &doc.root,
            &[],
            &full_path,
            self.dialect,
        )?)
    }

    /// Returns serialized XML strings for all elements matching `path` relative to `target`.
    pub fn xml_nodes(&mut self, target: &XlsxXmlTarget, path: &str) -> XlsxResult<Vec<String>> {
        self.sync_model_to_package()?;
        let full_path = target.join_path(path);
        let doc = self.package.part_xml(&target.part)?;
        Ok(crate::ooxml::xml::path::nodes(
            &doc.root,
            &[],
            &full_path,
            self.dialect,
        )?)
    }

    /// Sets or removes an attribute or text value at `path` relative to `target`, then reloads model state.
    pub fn xml_set(
        &mut self,
        target: &XlsxXmlTarget,
        path: &str,
        value: Option<&str>,
    ) -> XlsxResult<()> {
        self.sync_model_to_package()?;
        let full_path = target.join_path(path);
        let mut doc = self.package.part_xml(&target.part)?.clone();
        crate::ooxml::xml::path::set(&mut doc.root, &[], &full_path, value, self.dialect)?;
        let ct = self
            .package
            .content_types()
            .content_type_of(&target.part)
            .unwrap_or(content_type::XML)
            .to_owned();
        self.package.set_part_xml(target.part.clone(), &ct, doc)?;
        self.reload_model_from_package()
    }

    /// Appends a well-formed XML element fragment under `parent_path` relative to `target`.
    pub fn xml_append(
        &mut self,
        target: &XlsxXmlTarget,
        parent_path: &str,
        xml: &str,
    ) -> XlsxResult<()> {
        self.sync_model_to_package()?;
        let full_parent = target.join_path(parent_path);
        let mut doc = self.package.part_xml(&target.part)?.clone();
        crate::ooxml::xml::path::append(&mut doc.root, &[], &full_parent, xml, self.dialect, None)?;
        let ct = self
            .package
            .content_types()
            .content_type_of(&target.part)
            .unwrap_or(content_type::XML)
            .to_owned();
        self.package.set_part_xml(target.part.clone(), &ct, doc)?;
        self.reload_model_from_package()
    }

    /// Replaces or removes the first element matching `path` relative to `target`.
    pub fn xml_replace(
        &mut self,
        target: &XlsxXmlTarget,
        path: &str,
        xml: Option<&str>,
    ) -> XlsxResult<()> {
        self.sync_model_to_package()?;
        let full_path = target.join_path(path);
        let mut doc = self.package.part_xml(&target.part)?.clone();
        crate::ooxml::xml::path::replace(&mut doc.root, &[], &full_path, xml, self.dialect)?;
        let ct = self
            .package
            .content_types()
            .content_type_of(&target.part)
            .unwrap_or(content_type::XML)
            .to_owned();
        self.package.set_part_xml(target.part.clone(), &ct, doc)?;
        self.reload_model_from_package()
    }

    /// Resolves a relationship ID from `target.part` to its related XML part target.
    pub fn xml_related(
        &mut self,
        target: &XlsxXmlTarget,
        rel_id: &str,
    ) -> XlsxResult<XlsxXmlTarget> {
        self.sync_model_to_package()?;
        let rels = self.package.part_rels(&target.part)?;
        let rel = rels.by_id(rel_id).ok_or_else(|| {
            XlsxError::lookup(
                RequestedKey::Name(rel_id.to_owned()),
                rels.all().iter().map(|r| r.id.clone()).collect(),
                format!(
                    "relationship {rel_id:?} not found on {}",
                    target.part.as_str()
                ),
            )
        })?;
        let related_part = rel.resolve_internal(Some(&target.part))?;
        if !self.package.has_part(&related_part) {
            return Err(XlsxError::lookup(
                RequestedKey::Name(related_part.as_str().to_owned()),
                vec![],
                format!("related part {:?} not found", related_part.as_str()),
            ));
        }
        Ok(XlsxXmlTarget {
            part: related_part,
            base_path: None,
        })
    }

    /// Attaches a new binary or XML part related to `target.part` and returns its relationship ID.
    pub fn xml_attach(
        &mut self,
        target: &XlsxXmlTarget,
        rel_type_uri: &str,
        media_type: &str,
        data: Vec<u8>,
    ) -> XlsxResult<String> {
        self.sync_model_to_package()?;
        let ext = match media_type {
            "application/xml" | "text/xml" => "xml",
            "image/png" => "png",
            "image/jpeg" => "jpeg",
            "image/gif" => "gif",
            "image/svg+xml" => "svg",
            _ if media_type.ends_with("+xml") => "xml",
            _ => "bin",
        };
        let mut idx = 1u32;
        let new_part = loop {
            let candidate = PartName::parse(&format!("/xl/attached/part{idx}.{ext}"))?;
            if !self.package.has_part(&candidate) {
                break candidate;
            }
            idx += 1;
        };
        self.package
            .set_part_bytes(new_part.clone(), media_type, data)?;
        let rel_target = new_part.relative_to(Some(&target.part));
        let rid = self.package.part_rels_mut(&target.part)?.add(
            rel_type_uri.to_owned(),
            rel_target,
            TargetMode::Internal,
        );
        Ok(rid)
    }
}

/// A resolved target for `book.xml(part?)` or `sheet.xml(kind?, key?)`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxXmlTarget {
    /// OPC part name in the workbook package.
    pub part: PartName,
    /// Optional base QName path relative to the part's root element.
    pub base_path: Option<String>,
}

impl XlsxXmlTarget {
    /// Joins a caller-provided relative QName path onto `self.base_path`.
    #[must_use]
    pub fn join_path(&self, rel: &str) -> String {
        match &self.base_path {
            None => rel.to_owned(),
            Some(base) if rel == "." => base.clone(),
            Some(base) => format!("{base}/{rel}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Helper functions

/// Resolves the main workbook OPC part (`/xl/workbook.xml`) via package relationships.
pub fn resolve_workbook_part(reader: &PackageReader) -> XlsxResult<PartName> {
    if let Some(p) = reader.resolve_package_rel(rel_type::OFFICE_DOCUMENT)? {
        return Ok(p);
    }
    let fallback = PartName::parse("/xl/workbook.xml")?;
    if reader.has_part(&fallback) {
        return Ok(fallback);
    }
    Err(XlsxError::invalid(
        Some(XlsxErrorReason::InvalidZip),
        "XLSX package has no workbook relationship or /xl/workbook.xml",
    ))
}

/// Converts [`XlsxWriteOptions`] into [`ZipWriteOptions`].
pub fn make_zip_write_options(options: &XlsxWriteOptions) -> XlsxResult<ZipWriteOptions> {
    let opts = ZipWriteOptions {
        compression: options.compression.unwrap_or(6),
        zip64: options.zip64,
        spool: SpoolConfig {
            mode: options.spool,
            directory: options.spool_directory.clone(),
            spill_threshold: None,
        },
    };
    opts.validate()?;
    Ok(opts)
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
        let anchor = parse_anchor_element(anc);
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
            if let Ok(chart) = parse_chart_xml(&cdoc, name, anchor.clone()) {
                ws.objects.push(XlsxObject::Chart(chart));
                loaded = true;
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
            ws.objects.push(XlsxObject::TextBox(XlsxTextBox {
                name,
                anchor: anchor.clone(),
                text,
                text_ref,
                link,
                runs: None,
                style: None,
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

fn find_chart_rid_in_frame(gf: &XmlElement) -> Option<String> {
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

#[allow(clippy::too_many_arguments)]
fn build_workbook_xml(
    dialect: Dialect,
    date_system: DateSystem,
    privacy: bool,
    protection: Option<&XlsxWorkbookProtection>,
    preserved_protection_attrs: &[(String, String)],
    view: &XlsxBookView,
    active_tab_idx: usize,
    sheets: &[(u32, String, SheetVisibility, String)],
    defined_names: &[XlsxDefinedName],
    print_defined_names: &[(usize, String, String)],
    tabs: &[WorkbookTab],
    calc: &XlsxCalculation,
    content_dirty: bool,
    original_doc: Option<&XmlDocument>,
    remove_external_links: bool,
) -> XmlDocument {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

    let mut root = if let Some(orig) = original_doc {
        let mut r = orig.root.clone();
        r.ensure_ns_decl(None, s_ns);
        r.ensure_ns_decl(Some("r"), r_ns);
        r
    } else {
        let mut r = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbook"));
        r.ensure_ns_decl(None, s_ns);
        r.ensure_ns_decl(Some("r"), r_ns);
        r
    };

    // Preserve unmodeled attributes on `<workbookPr>` if one existed in the source document.
    let existing_wpr = root.child(Some(SPREADSHEETML), "workbookPr").cloned();

    // Strip modeled elements (and externalReferences when explicitly removing external links)
    // so we can re-insert updated modeled elements in OOXML CT_Workbook schema order while
    // keeping all unmodeled elements (such as <fileVersion>, <externalReferences>, <extLst>).
    root.children.retain(|node| {
        let XmlNode::Element(el) = node else {
            return true;
        };
        if remove_external_links && el.name.local == "externalReferences" {
            return false;
        }
        !matches!(
            el.name.local.as_str(),
            "workbookPr"
                | "workbookProtection"
                | "bookViews"
                | "sheets"
                | "definedNames"
                | "calcPr"
        )
    });

    // <workbookPr>
    if date_system == DateSystem::Epoch1904 || privacy || existing_wpr.is_some() {
        let mut wpr = existing_wpr
            .unwrap_or_else(|| XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookPr")));
        if date_system == DateSystem::Epoch1904 {
            wpr.set_attr(QName::local("date1904"), "1");
        } else {
            wpr.remove_attr(None, "date1904");
        }
        if privacy {
            wpr.set_attr(QName::local("filterPrivacy"), "1");
        } else {
            wpr.remove_attr(None, "filterPrivacy");
        }
        if !wpr.attributes.is_empty() || !wpr.children.is_empty() {
            insert_workbook_child(&mut root, wpr);
        }
    }

    // <workbookProtection>
    if let Some(prot) = protection {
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
        } else {
            for (k, v) in preserved_protection_attrs {
                wp.set_attr(QName::local(k), v);
            }
        }
        insert_workbook_child(&mut root, wp);
    }

    // <bookViews>
    {
        let mut bvs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "bookViews"));
        let mut wv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookView"));
        if let Some(x) = view.x {
            wv.set_attr(QName::local("xWindow"), x.to_string());
        }
        if let Some(y) = view.y {
            wv.set_attr(QName::local("yWindow"), y.to_string());
        }
        if let Some(w) = view.width {
            wv.set_attr(QName::local("windowWidth"), w.to_string());
        }
        if let Some(h) = view.height {
            wv.set_attr(QName::local("windowHeight"), h.to_string());
        }
        if let Some(ft) = view.first_tab {
            wv.set_attr(QName::local("firstSheet"), ft.to_string());
        }
        if let Some(vis) = &view.visibility {
            wv.set_attr(QName::local("visibility"), vis);
        }
        if active_tab_idx > 0 {
            wv.set_attr(QName::local("activeTab"), active_tab_idx.to_string());
        }
        bvs.children.push(XmlNode::Element(wv));
        insert_workbook_child(&mut root, bvs);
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
        insert_workbook_child(&mut root, shs);
    }

    // <definedNames>
    if !defined_names.is_empty() || !print_defined_names.is_empty() {
        let mut dns = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedNames"));
        for dn in defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), &dn.name);
            if let Some(sh) = &dn.sheet
                && let Some(idx) = tabs.iter().position(|t| sheet_names_eq(t.name(), sh))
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
        insert_workbook_child(&mut root, dns);
    }

    // <calcPr>
    {
        let mut cp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "calcPr"));
        cp.set_attr(QName::local("calcId"), "191029");
        if let Some(mode) = &calc.mode {
            cp.set_attr(QName::local("calcMode"), mode);
        }
        let full_calc = calc.full_calc_on_load.unwrap_or(content_dirty);
        if full_calc {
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
        insert_workbook_child(&mut root, cp);
    }

    XmlDocument::new(root)
}

fn workbook_child_rank(local: &str) -> u8 {
    match local {
        "fileVersion" => 0,
        "fileSharing" => 1,
        "workbookPr" => 2,
        "workbookProtection" => 3,
        "bookViews" => 4,
        "sheets" => 5,
        "functionGroups" => 6,
        "externalReferences" => 7,
        "definedNames" => 8,
        "calcPr" => 9,
        "oleSize" => 10,
        "customWorkbookViews" => 11,
        "pivotCaches" => 12,
        "smartTagPr" => 13,
        "smartTagTypes" => 14,
        "webPublishing" => 15,
        "fileRecoveryPr" => 16,
        "webPublishObjects" => 17,
        "extLst" => 18,
        _ => 19,
    }
}

fn insert_workbook_child(root: &mut XmlElement, el: XmlElement) {
    let rank = workbook_child_rank(&el.name.local);
    let pos = root
        .children
        .iter()
        .position(|n| matches!(n, XmlNode::Element(c) if workbook_child_rank(&c.name.local) > rank))
        .unwrap_or(root.children.len());
    root.children.insert(pos, XmlNode::Element(el));
}

/// Builds minimal `xl/metadata.xml` declaring `XLDAPR` dynamic-array cell metadata.
pub fn build_dynamic_array_metadata_xml(dialect: Dialect) -> Vec<u8> {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><metadata xmlns="{s_ns}" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{{BDBB8CDC-FA1E-496E-A857-3C3F30C029C3}}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#
    )
    .into_bytes()
}

pub(crate) fn combine_core_props(core: &CoreProperties, ext: &ExtendedProperties) -> XlsxCoreProps {
    XlsxCoreProps {
        title: core.title.clone(),
        subject: core.subject.clone(),
        creator: core.creator.clone(),
        last_modified_by: core.last_modified_by.clone(),
        description: core.description.clone(),
        keywords: core.keywords.clone(),
        category: core.category.clone(),
        status: core.status.clone(),
        identifier: core.identifier.clone(),
        language: core.language.clone(),
        revision: core.revision.clone(),
        version: core.version.clone(),
        created: core.created,
        modified: core.modified,
        last_printed: core.last_printed,
        company: ext.company.clone(),
        manager: ext.manager.clone(),
    }
}

pub(crate) fn split_core_and_ext(
    props: &XlsxCoreProps,
    base_ext: &ExtendedProperties,
) -> (CoreProperties, ExtendedProperties) {
    let core = CoreProperties {
        title: props.title.clone(),
        subject: props.subject.clone(),
        creator: props.creator.clone(),
        last_modified_by: props.last_modified_by.clone(),
        description: props.description.clone(),
        keywords: props.keywords.clone(),
        category: props.category.clone(),
        status: props.status.clone(),
        identifier: props.identifier.clone(),
        language: props.language.clone(),
        revision: props.revision.clone(),
        version: props.version.clone(),
        created: props.created,
        modified: props.modified,
        last_printed: props.last_printed,
    };
    let mut ext = base_ext.clone();
    if props.company.is_some() {
        ext.company = props.company.clone();
    }
    if props.manager.is_some() {
        ext.manager = props.manager.clone();
    }
    (core, ext)
}

pub(crate) fn ooxml_custom_to_map(cp: &CustomProperties) -> BTreeMap<String, XlsxCustomPropValue> {
    let mut out = BTreeMap::new();
    for p in &cp.properties {
        let base_val = match &p.value {
            CustomPropertyValue::String(s) => XlsxCustomPropValue::String(s.clone()),
            CustomPropertyValue::I4(n) => XlsxCustomPropValue::I4(*n),
            CustomPropertyValue::R8(n) => XlsxCustomPropValue::R8(*n),
            CustomPropertyValue::Bool(b) => XlsxCustomPropValue::Bool(*b),
            CustomPropertyValue::DateTime(dt) => XlsxCustomPropValue::DateTime(*dt),
            CustomPropertyValue::Raw(el) => XlsxCustomPropValue::String(el.text_content()),
        };
        let val = if let Some(lt) = &p.link_target {
            XlsxCustomPropValue::Linked {
                link_target: lt.clone(),
                cached: Some(Box::new(base_val)),
            }
        } else {
            base_val
        };
        out.insert(p.name.clone(), val);
    }
    out
}

pub(crate) fn map_to_ooxml_custom(map: &BTreeMap<String, XlsxCustomPropValue>) -> CustomProperties {
    let mut cp = CustomProperties::new();
    for (k, v) in map {
        match v {
            XlsxCustomPropValue::Linked {
                link_target,
                cached,
            } => {
                let inner = match cached.as_deref() {
                    Some(XlsxCustomPropValue::String(s)) => CustomPropertyValue::String(s.clone()),
                    Some(XlsxCustomPropValue::I4(n)) => CustomPropertyValue::I4(*n),
                    Some(XlsxCustomPropValue::R8(n)) => CustomPropertyValue::R8(*n),
                    Some(XlsxCustomPropValue::Bool(b)) => CustomPropertyValue::Bool(*b),
                    Some(XlsxCustomPropValue::DateTime(dt)) => CustomPropertyValue::DateTime(*dt),
                    _ => CustomPropertyValue::String(String::new()),
                };
                cp.set(k.clone(), inner, Some(link_target.clone()));
            }
            XlsxCustomPropValue::String(s) => {
                cp.set(k.clone(), CustomPropertyValue::String(s.clone()), None)
            }
            XlsxCustomPropValue::I4(n) => cp.set(k.clone(), CustomPropertyValue::I4(*n), None),
            XlsxCustomPropValue::R8(n) => cp.set(k.clone(), CustomPropertyValue::R8(*n), None),
            XlsxCustomPropValue::Bool(b) => cp.set(k.clone(), CustomPropertyValue::Bool(*b), None),
            XlsxCustomPropValue::DateTime(dt) => {
                cp.set(k.clone(), CustomPropertyValue::DateTime(*dt), None)
            }
        }
    }
    cp
}

fn merge_core_props(base: &XlsxCoreProps, patch: Option<&XlsxCoreProps>) -> XlsxCoreProps {
    let Some(p) = patch else {
        return base.clone();
    };
    XlsxCoreProps {
        title: p.title.clone().or_else(|| base.title.clone()),
        subject: p.subject.clone().or_else(|| base.subject.clone()),
        creator: p.creator.clone().or_else(|| base.creator.clone()),
        last_modified_by: p
            .last_modified_by
            .clone()
            .or_else(|| base.last_modified_by.clone()),
        description: p.description.clone().or_else(|| base.description.clone()),
        keywords: p.keywords.clone().or_else(|| base.keywords.clone()),
        category: p.category.clone().or_else(|| base.category.clone()),
        status: p.status.clone().or_else(|| base.status.clone()),
        identifier: p.identifier.clone().or_else(|| base.identifier.clone()),
        language: p.language.clone().or_else(|| base.language.clone()),
        revision: p.revision.clone().or_else(|| base.revision.clone()),
        version: p.version.clone().or_else(|| base.version.clone()),
        created: p.created.or(base.created),
        modified: p.modified.or(base.modified),
        last_printed: p.last_printed.or(base.last_printed),
        company: p.company.clone().or_else(|| base.company.clone()),
        manager: p.manager.clone().or_else(|| base.manager.clone()),
    }
}

fn merge_defined_names(
    base: &[XlsxDefinedName],
    overrides: Option<&[XlsxDefinedName]>,
) -> Vec<XlsxDefinedName> {
    let mut out = base.to_vec();
    if let Some(ovs) = overrides {
        for dn in ovs {
            if let Some(pos) = out.iter().position(|e| {
                e.name.eq_ignore_ascii_case(&dn.name)
                    && match (&e.sheet, &dn.sheet) {
                        (None, None) => true,
                        (Some(a), Some(b)) => sheet_names_eq(a, b),
                        _ => false,
                    }
            }) {
                out[pos] = dn.clone();
            } else {
                out.push(dn.clone());
            }
        }
    }
    out
}

fn merge_custom_props(
    base: &BTreeMap<String, XlsxCustomPropValue>,
    overrides: Option<&BTreeMap<String, XlsxCustomPropValue>>,
) -> BTreeMap<String, XlsxCustomPropValue> {
    let mut out = base.clone();
    if let Some(ovs) = overrides {
        for (k, v) in ovs {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn rewrite_object_on_rename(obj: &mut XlsxObject, old_name: &str, new_name: &str) {
    match obj {
        XlsxObject::Chart(ch) => rewrite_chart_on_rename(ch, old_name, new_name),
        XlsxObject::TextBox(tb) => {
            if let Some(tref) = &mut tb.text_ref {
                *tref = rewrite_formula_on_sheet_rename(tref, old_name, new_name);
            }
        }
        XlsxObject::Sparkline(sp) => {
            for s in &mut sp.sources {
                *s = rewrite_formula_on_sheet_rename(s, old_name, new_name);
            }
        }
        XlsxObject::Rule(r) => {
            for f in &mut r.formulas {
                *f = rewrite_formula_on_sheet_rename(f, old_name, new_name);
            }
        }
        _ => {}
    }
}

fn rewrite_chart_on_rename(ch: &mut XlsxChart, old_name: &str, new_name: &str) {
    if let Some(tr) = &mut ch.title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    if let Some(tr) = &mut ch.x_title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    if let Some(tr) = &mut ch.y_title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    for s in &mut ch.series {
        s.values = rewrite_formula_on_sheet_rename(&s.values, old_name, new_name);
        if let Some(c) = &mut s.categories {
            *c = rewrite_formula_on_sheet_rename(c, old_name, new_name);
        }
        if let Some(x) = &mut s.x_values {
            *x = rewrite_formula_on_sheet_rename(x, old_name, new_name);
        }
        if let Some(b) = &mut s.bubble_sizes {
            *b = rewrite_formula_on_sheet_rename(b, old_name, new_name);
        }
        if let Some(nr) = &mut s.name_ref {
            nr.cell = rewrite_formula_on_sheet_rename(&nr.cell, old_name, new_name);
        }
    }
}

fn split_formula_areas(formula: &str) -> Vec<&str> {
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

fn chart_references_sheet(chart: &XlsxChart, sheet_name: &str) -> bool {
    let check_opt =
        |opt: Option<&str>| opt.is_some_and(|r| formula_references_sheet(r, sheet_name));
    if check_opt(chart.title_ref.as_ref().map(|r| r.cell.as_str()))
        || check_opt(chart.x_title_ref.as_ref().map(|r| r.cell.as_str()))
        || check_opt(chart.y_title_ref.as_ref().map(|r| r.cell.as_str()))
    {
        return true;
    }
    for ser in &chart.series {
        if formula_references_sheet(&ser.values, sheet_name)
            || check_opt(ser.categories.as_deref())
            || check_opt(ser.x_values.as_deref())
            || check_opt(ser.bubble_sizes.as_deref())
            || check_opt(ser.name_ref.as_ref().map(|r| r.cell.as_str()))
        {
            return true;
        }
        if let Some(ebs) = &ser.error_bars {
            for eb in ebs {
                if check_opt(eb.plus.as_deref()) || check_opt(eb.minus.as_deref()) {
                    return true;
                }
            }
        }
        if let Some(pts) = &ser.points {
            for pt in pts {
                if check_opt(pt.label.as_ref().map(|r| r.cell.as_str())) {
                    return true;
                }
            }
        }
    }
    false
}

fn rewrite_formula_table_names(expr: &str, renames: &[(String, String)]) -> String {
    let mut out = String::with_capacity(expr.len());
    let bytes = expr.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let is_ident_char = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '\\';

    while i < len {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'"' {
                        i += 1;
                        if i < len && bytes[i] == b'"' {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                out.push_str(&expr[start..i]);
            }
            b'\'' => {
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'\'' {
                        i += 1;
                        if i < len && bytes[i] == b'\'' {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                out.push_str(&expr[start..i]);
            }
            _ => {
                let ch = expr[i..].chars().next().expect("valid char");
                let prev_ch = out.chars().next_back();
                let boundary_ok = prev_ch.is_none_or(|p| !is_ident_char(p) && p != '!' && p != ']');
                if boundary_ok && (ch.is_alphabetic() || ch == '_' || ch == '\\') {
                    let start = i;
                    i += ch.len_utf8();
                    while i < len {
                        let next = expr[i..].chars().next().expect("valid char");
                        if is_ident_char(next) {
                            i += next.len_utf8();
                        } else {
                            break;
                        }
                    }
                    let ident = &expr[start..i];
                    if i < len
                        && bytes[i] == b'['
                        && let Some((_, new_name)) = renames
                            .iter()
                            .find(|(old, _)| old.eq_ignore_ascii_case(ident))
                    {
                        out.push_str(new_name);
                    } else {
                        out.push_str(ident);
                    }
                } else {
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
        }
    }
    out
}
