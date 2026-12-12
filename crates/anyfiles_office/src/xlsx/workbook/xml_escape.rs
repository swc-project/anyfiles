use std::collections::BTreeMap;

use super::open::find_chart_rid_in_frame;
use super::{WorkbookTab, XlsxWorkbook};
use crate::ooxml::ns::{SPREADSHEET_DRAWING, SPREADSHEETML, content_type, rel_type};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::TargetMode;
use crate::xlsx::address::CellCoord;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};

impl XlsxWorkbook {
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
