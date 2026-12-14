//! Editable XLSX workbook model (`XlsxWorkbook`), metadata-only `inspect_xlsx`,
//! lossless read/edit/save, chartsheets, defined names, and `XlsxXml` element API.

mod open;
mod save;
mod sheets;
mod workbook_xml;
mod xml_escape;

use std::collections::{BTreeMap, BTreeSet};

use crate::ooxml::ns::{self, Dialect, SPREADSHEETML, rel_type};
use crate::ooxml::part_name::{PartKey, PartName};
use crate::ooxml::properties::ExtendedProperties;
use crate::ooxml::relationships::{Relationships, TargetMode};
use crate::ooxml::spool::SpoolConfig;
use crate::ooxml::xml::XmlDocument;
use crate::ooxml::{Package, PackageReader, ZipWriteOptions};
use crate::xlsx::address::sheet_names_eq;
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetSelector, SheetVisibility, XlsxBookView, XlsxCalculation, XlsxChainEntry, XlsxChart,
    XlsxChartCache, XlsxCoreProps, XlsxCustomPropValue, XlsxDefinedName, XlsxObject, XlsxTab,
    XlsxWorkbookProtection, XlsxWriteOptions,
};
use crate::xlsx::worksheet::Worksheet;

pub(crate) use open::{
    parse_workbook_active_tab_index, parse_workbook_date_system, parse_workbook_tab_descriptors,
};
pub(crate) use workbook_xml::{map_to_ooxml_custom, split_core_and_ext};
pub use xml_escape::XlsxXmlTarget;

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
    /// Relationships of the source workbook part, read once on open. A save derives the parts
    /// that it removes on purpose from them, because rereading the package can fail.
    source_workbook_rels: Relationships,
    /// Relationships of the worksheet, chart sheet, and drawing parts, read once on open. A save
    /// uses them to find the parts that a removed sheet owns, when the sheet or its related parts
    /// can no longer be read.
    source_part_rels: BTreeMap<PartKey, Relationships>,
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
            source_workbook_rels: Relationships::new(),
            source_part_rels: BTreeMap::new(),
        }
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

    pub(super) fn allocate_worksheet_part(&self) -> PartName {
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

    pub(super) fn allocate_chartsheet_part(&self) -> PartName {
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
}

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

/// Builds minimal `xl/metadata.xml` declaring `XLDAPR` dynamic-array cell metadata.
pub fn build_dynamic_array_metadata_xml(dialect: Dialect) -> Vec<u8> {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><metadata xmlns="{s_ns}" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{{BDBB8CDC-FA1E-496E-A857-3C3F30C029C3}}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#
    )
    .into_bytes()
}
