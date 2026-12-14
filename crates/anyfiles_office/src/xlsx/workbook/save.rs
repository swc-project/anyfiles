use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

use super::workbook_xml::{
    build_workbook_xml, map_to_ooxml_custom, merge_core_props, merge_custom_props,
    merge_defined_names, split_core_and_ext,
};
use super::{WorkbookTab, XlsxWorkbook, build_dynamic_array_metadata_xml, make_zip_write_options};
use crate::ooxml::ns::{
    self, CHART, CHART_DRAWING, DRAWINGML, OFFICE_RELS, SPREADSHEET_DRAWING, SPREADSHEETML,
    content_type, rel_type,
};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::{Relationships, TargetMode};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::ooxml::{Package, ZipSource, ZipWriteOptions};
use crate::xlsx::address::{CellCoord, CellRange, sheet_names_eq};
use crate::xlsx::charts::build_chart_xml;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxLimits, XlsxResult};
use crate::xlsx::objects::{
    PLACEHOLDER_PNG_1X1, build_chart_frame_element, build_comments_vml, build_comments_xml,
    build_picture_element, build_table_xml, build_textbox_element, image_extension_for_media_type,
    intrinsic_image_dimensions, register_drawing_link, wrap_in_anchor,
};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::types::{
    ExternalLinksMode, SheetVisibility, StringStorage, WriteFormulasMode, XlsxAnchorSpec,
    XlsxCustomPropValue, XlsxDefinedName, XlsxObject, XlsxReadOptions, XlsxWorkbookProtection,
    XlsxWriteOptions,
};
use crate::xlsx::worksheet::{format_print_area_formula, format_print_titles_formula};

impl XlsxWorkbook {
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

        // Parts that preserved worksheet drawings keep under their original names. New chart and
        // drawing parts must not reuse these names, whatever the tab order is.
        let mut preserved_parts: BTreeSet<PartName> = BTreeSet::new();
        for tab in &self.tabs {
            if let WorkbookTab::Worksheet(ws) = tab
                && !ws.preserved_drawing_anchors.is_empty()
                && let Some(dp) = &ws.preserved_drawing_part
            {
                for rel in ws.preserved_drawing_rels.all() {
                    if rel.target_mode == TargetMode::Internal
                        && let Ok(target) = rel.resolve_internal(Some(dp))
                    {
                        preserved_parts.insert(target);
                    }
                }
                preserved_parts.insert(dp.clone());
            }
        }
        let part_is_taken = |snap: &Package, part: &PartName| {
            preserved_parts.contains(part) || (!self.opaque_kinds.is_empty() && snap.has_part(part))
        };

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
                        let vml_bytes = build_comments_vml(&filtered_notes)?;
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
                        while part_is_taken(
                            &snap,
                            &PartName::parse(&format!(
                                "/xl/drawings/drawing{next_drawing_num}.xml"
                            ))?,
                        ) {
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
                                while part_is_taken(
                                    &snap,
                                    &PartName::parse(&format!(
                                        "/xl/charts/chart{next_chart_num}.xml"
                                    ))?,
                                ) {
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
                    // The chart sheet regenerates its drawing and chart below. Drop the parts it
                    // referenced before, so that they do not stay behind as orphans (and block
                    // the names they used) on every save.
                    let mut stale: Vec<PartName> = Vec::new();
                    let mut stale_queue: Vec<PartName> = vec![cs.part_name.clone()];
                    while let Some(part) = stale_queue.pop() {
                        let Ok(rels) = snap.part_rels(&part) else {
                            continue;
                        };
                        for rel in rels.all() {
                            if rel.target_mode == TargetMode::Internal
                                && let Ok(target) = rel.resolve_internal(Some(&part))
                                && target != self.workbook_part
                                && !preserved_parts.contains(&target)
                                && !stale.contains(&target)
                                && !self.tabs.iter().any(|t| match t {
                                    WorkbookTab::Worksheet(w) => w.part_name == target,
                                    WorkbookTab::ChartSheet(c) => c.part_name == target,
                                    WorkbookTab::Opaque(_) => false,
                                })
                            {
                                stale.push(target.clone());
                                stale_queue.push(target);
                            }
                        }
                    }
                    for part in stale {
                        snap.remove_part(&part)?;
                    }
                    while part_is_taken(
                        &snap,
                        &PartName::parse(&format!("/xl/charts/chart{next_chart_num}.xml"))?,
                    ) {
                        next_chart_num += 1;
                    }
                    let cpart = PartName::parse(&format!("/xl/charts/chart{next_chart_num}.xml"))?;
                    next_chart_num += 1;
                    snap.set_part_xml(cpart.clone(), content_type::CHART, cdoc)?;

                    while part_is_taken(
                        &snap,
                        &PartName::parse(&format!("/xl/drawings/drawing{next_drawing_num}.xml"))?,
                    ) {
                        next_drawing_num += 1;
                    }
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
        self.mark_content_dirty();
        Ok(())
    }
}
