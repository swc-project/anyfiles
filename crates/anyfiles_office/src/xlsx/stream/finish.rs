use std::collections::BTreeSet;
use std::io::Write;

use super::formula_groups::{
    filter_formula_groups_for_range, merge_spool_with_formula_groups,
    write_standalone_formula_groups,
};
use super::sheet_xml::{
    build_stream_sheet_header, build_stream_sheet_trailer, build_stream_workbook_xml,
};
use super::{StreamTabEntry, StreamWorkbookBuilder};
use crate::ooxml::PackageBuilder;
use crate::ooxml::ns::{
    self, CHART, DRAWINGML, Dialect, OFFICE_RELS, SPREADSHEET_DRAWING, SPREADSHEETML, content_type,
    rel_type,
};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::TargetMode;
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange, sheet_names_eq};
use crate::xlsx::charts::build_chart_xml;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxResult};
use crate::xlsx::objects::{
    PLACEHOLDER_PNG_1X1, build_chart_frame_element, build_comments_vml, build_comments_xml,
    build_picture_element, build_table_xml, build_textbox_element, image_extension_for_media_type,
    intrinsic_image_dimensions, register_drawing_link, wrap_in_anchor,
};
use crate::xlsx::types::{
    SheetVisibility, WriteFormulasMode, XlsxAnchorSpec, XlsxCustomPropValue, XlsxFormulaGroup,
    XlsxLink, XlsxNote, XlsxObject,
};
use crate::xlsx::workbook::{
    build_dynamic_array_metadata_xml, map_to_ooxml_custom, split_core_and_ext,
};
use crate::xlsx::worksheet::{format_print_area_formula, format_print_titles_formula};

impl StreamWorkbookBuilder {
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
            let Some(idx) = self.tabs.iter().position(|t| sheet_names_eq(t.name(), at)) else {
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
                            &build_comments_vml(&notes_vec)?,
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
