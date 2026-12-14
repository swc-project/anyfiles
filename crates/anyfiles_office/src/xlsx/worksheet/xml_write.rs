use std::collections::{BTreeMap, BTreeSet};

use super::cell_xml::serialize_cell_element;
use super::{ColAxisData, Worksheet, s_elem};
use crate::ooxml::ns::{self, Dialect, OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::relationships::Relationships;
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, default_page_break_max};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::objects::{
    build_autofilter_element, build_conditional_formattings_avoiding, build_data_validations,
    build_sheet_protection_element, build_sparklines_ext,
    merge_preserved_x14_conditional_formattings, preserved_x14_rule_ids,
};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    DateStorage, StringStorage, WriteFormulasMode, XlsxFilter, XlsxObject, XlsxPageBreak, XlsxRule,
};

impl Worksheet {
    /// Serializes this worksheet to a SpreadsheetML `<worksheet>` [`XmlDocument`].
    #[allow(clippy::too_many_arguments)]
    pub fn to_xml_document(
        &self,
        dialect: Dialect,
        src_date_system: DateSystem,
        target_date_system: DateSystem,
        string_storage: StringStorage,
        date_storage: DateStorage,
        formulas_mode: WriteFormulasMode,
        selected_range: Option<CellRange>,
        sst: &mut SharedStringTable,
        styles: &mut StyleSheet,
        rels: &mut Relationships,
        drawing_rid: Option<&str>,
        vml_rid: Option<&str>,
        bg_picture_rid: Option<&str>,
        table_rids: &[String],
    ) -> XlsxResult<XmlDocument> {
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
        let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

        let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "worksheet"));
        root.ensure_ns_decl(None, s_ns);
        root.ensure_ns_decl(Some("r"), r_ns);

        // 1. <sheetPr>
        let has_fit = self.layout.fit_width.is_some() || self.layout.fit_height.is_some();
        if self.layout.tab_color.is_some()
            || self.layout.summary_below.is_some()
            || self.layout.summary_right.is_some()
            || has_fit
        {
            let mut spr = s_elem("sheetPr", s_ns);
            if let Some(tc) = &self.layout.tab_color
                && let Ok(norm) = crate::xlsx::styles::normalize_color_token(tc)
            {
                spr.children
                    .push(XmlNode::Element(crate::xlsx::styles::build_color_element(
                        "tabColor", s_ns, &norm,
                    )));
            }
            if self.layout.summary_below.is_some() || self.layout.summary_right.is_some() {
                let mut op = s_elem("outlinePr", s_ns);
                if let Some(sb) = self.layout.summary_below {
                    op.set_attr(QName::local("summaryBelow"), if sb { "1" } else { "0" });
                }
                if let Some(sr) = self.layout.summary_right {
                    op.set_attr(QName::local("summaryRight"), if sr { "1" } else { "0" });
                }
                spr.children.push(XmlNode::Element(op));
            }
            if has_fit {
                let mut psp = s_elem("pageSetUpPr", s_ns);
                psp.set_attr(QName::local("fitToPage"), "1");
                spr.children.push(XmlNode::Element(psp));
            }
            root.children.push(XmlNode::Element(spr));
        }

        // 2. <dimension>
        let dim = selected_range
            .or(self.declared_range)
            .or_else(|| self.used_range());
        if let Some(d) = dim {
            let mut dim_el = s_elem("dimension", s_ns);
            dim_el.set_attr(QName::local("ref"), d.to_a1());
            root.children.push(XmlNode::Element(dim_el));
        }

        // 3. <sheetViews>
        {
            let mut svs = s_elem("sheetViews", s_ns);
            let mut sv = s_elem("sheetView", s_ns);
            sv.set_attr(QName::local("workbookViewId"), "0");
            if let Some(gl) = self.layout.grid_lines {
                sv.set_attr(QName::local("showGridLines"), if gl { "1" } else { "0" });
            }
            if let Some(v) = &self.layout.view {
                if let Some(m) = &v.mode {
                    sv.set_attr(QName::local("view"), m);
                }
                if let Some(sh) = v.show_headings {
                    sv.set_attr(
                        QName::local("showRowColHeaders"),
                        if sh { "1" } else { "0" },
                    );
                }
                if let Some(sr) = v.show_ruler {
                    sv.set_attr(QName::local("showRuler"), if sr { "1" } else { "0" });
                }
                if let Some(sz) = v.show_zeros {
                    sv.set_attr(QName::local("showZeros"), if sz { "1" } else { "0" });
                }
                if let Some(tl) = &v.top_left {
                    sv.set_attr(QName::local("topLeftCell"), tl);
                }
                if let Some(z) = v.zoom {
                    sv.set_attr(QName::local("zoomScale"), (z.round() as u32).to_string());
                }
                if let Some(nz) = v.normal_zoom {
                    sv.set_attr(
                        QName::local("zoomScaleNormal"),
                        (nz.round() as u32).to_string(),
                    );
                }
                if let Some(rtl) = v.right_to_left {
                    sv.set_attr(QName::local("rightToLeft"), if rtl { "1" } else { "0" });
                }
            }

            let fr = self.layout.freeze_rows.unwrap_or(0);
            let fc = self.layout.freeze_columns.unwrap_or(0);
            if fr > 0 || fc > 0 {
                let mut pane = s_elem("pane", s_ns);
                if fc > 0 {
                    pane.set_attr(QName::local("xSplit"), fc.to_string());
                }
                if fr > 0 {
                    pane.set_attr(QName::local("ySplit"), fr.to_string());
                }
                let tl = CellCoord {
                    row: fr + 1,
                    col: fc + 1,
                };
                pane.set_attr(QName::local("topLeftCell"), tl.to_a1());
                let active_pane = if fr > 0 && fc > 0 {
                    "bottomRight"
                } else if fr > 0 {
                    "bottomLeft"
                } else {
                    "topRight"
                };
                pane.set_attr(QName::local("activePane"), active_pane);
                pane.set_attr(QName::local("state"), "frozen");
                sv.children.push(XmlNode::Element(pane));
            } else if let Some(v) = &self.layout.view
                && (v.split_x.is_some() || v.split_y.is_some() || v.state.is_some())
            {
                let mut pane = s_elem("pane", s_ns);
                if let Some(x) = v.split_x {
                    pane.set_attr(QName::local("xSplit"), x.to_string());
                }
                if let Some(y) = v.split_y {
                    pane.set_attr(QName::local("ySplit"), y.to_string());
                }
                if let Some(tl) = &v.pane_top_left {
                    pane.set_attr(QName::local("topLeftCell"), tl);
                }
                if let Some(ap) = &v.active_pane {
                    pane.set_attr(QName::local("activePane"), ap);
                }
                if let Some(st) = &v.state {
                    pane.set_attr(QName::local("state"), st);
                }
                sv.children.push(XmlNode::Element(pane));
            }

            if let Some(v) = &self.layout.view
                && (v.active_cell.is_some() || v.selection.is_some())
            {
                let mut sel = s_elem("selection", s_ns);
                if let Some(ac) = &v.active_cell {
                    sel.set_attr(QName::local("activeCell"), ac);
                }
                if let Some(sq) = &v.selection {
                    sel.set_attr(QName::local("sqref"), sq);
                }
                sv.children.push(XmlNode::Element(sel));
            }

            svs.children.push(XmlNode::Element(sv));
            root.children.push(XmlNode::Element(svs));
        }

        // 4. <sheetFormatPr>
        {
            let mut sfp = s_elem("sheetFormatPr", s_ns);
            sfp.set_attr(
                QName::local("defaultRowHeight"),
                self.layout.default_row_height.unwrap_or(15.0).to_string(),
            );
            if let Some(dcw) = self.layout.default_column_width {
                sfp.set_attr(QName::local("defaultColWidth"), dcw.to_string());
            }
            if self.layout.default_rows_hidden == Some(true) {
                sfp.set_attr(QName::local("zeroHeight"), "1");
            }
            root.children.push(XmlNode::Element(sfp));
        }

        // 5. <cols> (coalesce contiguous columns with identical settings into min..=max runs)
        if !self.col_axes.is_empty() {
            let mut cols_el = s_elem("cols", s_ns);
            let mut current_run: Option<(u32, u32, &ColAxisData)> = None;
            let flush_run = |cols_el: &mut XmlElement, run: (u32, u32, &ColAxisData)| {
                let (min_c, max_c, ax) = run;
                let mut col_el = s_elem("col", s_ns);
                col_el.set_attr(QName::local("min"), min_c.to_string());
                col_el.set_attr(QName::local("max"), max_c.to_string());
                if let Some(w) = ax.width {
                    col_el.set_attr(QName::local("width"), w.to_string());
                    col_el.set_attr(QName::local("customWidth"), "1");
                }
                if ax.hidden == Some(true) {
                    col_el.set_attr(QName::local("hidden"), "1");
                }
                if let Some(ol) = ax.outline_level
                    && ol > 0
                {
                    col_el.set_attr(QName::local("outlineLevel"), ol.to_string());
                }
                if ax.collapsed == Some(true) {
                    col_el.set_attr(QName::local("collapsed"), "1");
                }
                if let Some(sid) = ax.style_id {
                    col_el.set_attr(QName::local("style"), sid.to_string());
                }
                cols_el.children.push(XmlNode::Element(col_el));
            };
            for (&col_idx, ax) in &self.col_axes {
                if let Some(sr) = selected_range
                    && (col_idx < sr.start.col || col_idx > sr.end.col)
                {
                    continue;
                }
                match current_run {
                    Some((min_c, max_c, prev_ax)) if col_idx == max_c + 1 && prev_ax == ax => {
                        current_run = Some((min_c, col_idx, prev_ax));
                    }
                    Some(prev) => {
                        flush_run(&mut cols_el, prev);
                        current_run = Some((col_idx, col_idx, ax));
                    }
                    None => {
                        current_run = Some((col_idx, col_idx, ax));
                    }
                }
            }
            if let Some(last) = current_run {
                flush_run(&mut cols_el, last);
            }
            if !cols_el.children.is_empty() {
                root.children.push(XmlNode::Element(cols_el));
            }
        }

        // 6. <sheetData>
        {
            let mut sd = s_elem("sheetData", s_ns);
            // Collect all rows that either have cells or row axis settings
            let mut row_nums: BTreeSet<u32> = BTreeSet::new();
            for &coord in self.cells.keys() {
                if selected_range.is_none_or(|sr| sr.contains(coord)) {
                    row_nums.insert(coord.row);
                }
            }
            for &r in self.row_axes.keys() {
                if selected_range.is_none_or(|sr| r >= sr.start.row && r <= sr.end.row) {
                    row_nums.insert(r);
                }
            }

            // Assign shared-formula `si` indices only for groups fully contained in
            // `selected_range`; partially selected shared groups materialize as standalone formulas.
            let mut shared_si: BTreeMap<CellCoord, u32> = BTreeMap::new();
            let mut next_si = 0u32;
            for (&master, grp) in &self.formula_groups {
                if grp.kind == "shared" {
                    let fully_selected = match selected_range {
                        None => true,
                        Some(sr) => {
                            sr.contains(master)
                                && CellRange::parse_a1(&grp.range)
                                    .is_ok_and(|gr| sr.contains_range(gr))
                        }
                    };
                    if fully_selected {
                        shared_si.insert(master, next_si);
                        next_si += 1;
                    }
                }
            }

            for row_num in row_nums {
                let mut row_el = s_elem("row", s_ns);
                row_el.set_attr(QName::local("r"), row_num.to_string());
                if let Some(ax) = self.row_axes.get(&row_num) {
                    if let Some(h) = ax.height {
                        row_el.set_attr(QName::local("ht"), h.to_string());
                        row_el.set_attr(QName::local("customHeight"), "1");
                    }
                    if let Some(hid) = ax.hidden {
                        row_el.set_attr(QName::local("hidden"), if hid { "1" } else { "0" });
                    }
                    if let Some(ol) = ax.outline_level
                        && ol > 0
                    {
                        row_el.set_attr(QName::local("outlineLevel"), ol.to_string());
                    }
                    if ax.collapsed == Some(true) {
                        row_el.set_attr(QName::local("collapsed"), "1");
                    }
                    if let Some(sid) = ax.style_id {
                        row_el.set_attr(QName::local("s"), sid.to_string());
                        row_el.set_attr(QName::local("customFormat"), "1");
                    }
                }

                let row_start = CellCoord {
                    row: row_num,
                    col: selected_range.map_or(1, |sr| sr.start.col),
                };
                let row_end = CellCoord {
                    row: row_num,
                    col: selected_range.map_or(MAX_COL, |sr| sr.end.col),
                };

                for (&coord, cell) in self.cells.range(row_start..=row_end) {
                    let effective_sid = self.effective_style_id(coord);
                    let c_el = serialize_cell_element(
                        coord,
                        cell,
                        effective_sid,
                        self.layout.default_date_format.as_deref(),
                        &self.name,
                        &self.formula_groups,
                        &shared_si,
                        src_date_system,
                        target_date_system,
                        string_storage,
                        date_storage,
                        formulas_mode,
                        sst,
                        styles,
                        s_ns,
                    )?;
                    row_el.children.push(XmlNode::Element(c_el));
                }

                sd.children.push(XmlNode::Element(row_el));
            }
            root.children.push(XmlNode::Element(sd));
        }

        // 7. <sheetProtection>
        if let Some(Some(prot)) = &self.layout.protection {
            root.children
                .push(XmlNode::Element(build_sheet_protection_element(prot, s_ns)));
            if let Some(ers) = &prot.editable_ranges
                && !ers.is_empty()
            {
                let mut pr = s_elem("protectedRanges", s_ns);
                for er in ers {
                    // Reuse the loaded element of a range of the same name to keep its other
                    // attributes, such as password hashes, also when only its reference changed.
                    let loaded = self
                        .protected_range_sources
                        .iter()
                        .find(|src| {
                            src.attr("name") == Some(er.name.as_str())
                                && src.attr("sqref") == Some(er.range.as_str())
                        })
                        .or_else(|| {
                            self.protected_range_sources
                                .iter()
                                .find(|src| src.attr("name") == Some(er.name.as_str()))
                        });
                    let r_el = if let Some(src) = loaded {
                        let mut r_el = src.clone();
                        if r_el.attr("sqref") != Some(er.range.as_str()) {
                            r_el.set_attr(QName::local("sqref"), &er.range);
                        }
                        r_el
                    } else {
                        let mut r_el = s_elem("protectedRange", s_ns);
                        r_el.set_attr(QName::local("name"), &er.name);
                        r_el.set_attr(QName::local("sqref"), &er.range);
                        r_el
                    };
                    pr.children.push(XmlNode::Element(r_el));
                }
                root.children.push(XmlNode::Element(pr));
            }
        } else if self.layout.protection.is_none() && !self.protected_range_sources.is_empty() {
            // The source had `<protectedRanges>` without `<sheetProtection>`.
            let mut pr = s_elem("protectedRanges", s_ns);
            for src in &self.protected_range_sources {
                pr.children.push(XmlNode::Element(src.clone()));
            }
            root.children.push(XmlNode::Element(pr));
        }

        // 8. <autoFilter>
        if let Some(af) = &self.layout.filter {
            root.children
                .push(XmlNode::Element(build_autofilter_element(af, s_ns)?));
        } else if let Some(Some(af_range)) = &self.layout.auto_filter {
            let f = XlsxFilter {
                range: af_range.clone(),
                columns: None,
                sort: None,
            };
            root.children
                .push(XmlNode::Element(build_autofilter_element(&f, s_ns)?));
        }

        // 9. <mergeCells>
        let filtered_merges: Vec<CellRange> = if let Some(sr) = selected_range {
            let mut kept = Vec::new();
            for &m in &self.merges {
                if sr.contains_range(m) {
                    kept.push(m);
                } else if m.intersects(sr) {
                    return Err(XlsxError::value(format!(
                        "sheetRange {} partially intersects merge {}",
                        sr.to_a1(),
                        m.to_a1()
                    ))
                    .with_sheet(&self.name));
                }
            }
            kept
        } else {
            self.merges.clone()
        };
        if !filtered_merges.is_empty() {
            let mut mcs = s_elem("mergeCells", s_ns);
            mcs.set_attr(QName::local("count"), filtered_merges.len().to_string());
            for m in &filtered_merges {
                let mut mc = s_elem("mergeCell", s_ns);
                mc.set_attr(QName::local("ref"), m.to_a1());
                mcs.children.push(XmlNode::Element(mc));
            }
            root.children.push(XmlNode::Element(mcs));
        }

        // 10. <conditionalFormatting>
        let cf_rules: Vec<&XlsxRule> = self
            .objects
            .iter()
            .filter_map(|o| match o {
                XlsxObject::Rule(r) if r.kind == "conditionalFormat" => Some(r),
                _ => None,
            })
            .collect();
        let mut ext_children: Vec<XmlElement> = Vec::new();
        if !cf_rules.is_empty() {
            let reserved_ids = preserved_x14_rule_ids(&self.preserved_extensions);
            let (cf_els, x14_cf) =
                build_conditional_formattings_avoiding(&cf_rules, styles, s_ns, &reserved_ids)?;
            for el in cf_els {
                root.children.push(XmlNode::Element(el));
            }
            if let Some(ext) = x14_cf {
                ext_children.push(ext);
            }
        }

        // 11. <dataValidations>
        let dv_rules: Vec<&XlsxRule> = self
            .objects
            .iter()
            .filter_map(|o| match o {
                XlsxObject::Rule(r) if r.kind == "validation" => Some(r),
                _ => None,
            })
            .collect();
        if !dv_rules.is_empty() {
            root.children
                .push(XmlNode::Element(build_data_validations(&dv_rules, s_ns)?));
        }

        // Re-emit preserved opaque XML (e.g. opaque validations/CFs)
        for op in &self.opaque_xml {
            root.children.push(XmlNode::Element(op.clone()));
        }

        // 12. <hyperlinks>
        if !self.links.is_empty() {
            let mut hls = s_elem("hyperlinks", s_ns);
            for (&coord, link) in &self.links {
                if let Some(sr) = selected_range
                    && !sr.contains(coord)
                {
                    continue;
                }
                let mut hl = s_elem("hyperlink", s_ns);
                hl.set_attr(QName::local("ref"), coord.to_a1());
                if let Some(target) = &link.target {
                    let rel_type = ns::rel_type_for_dialect(ns::rel_type::HYPERLINK, dialect);
                    let rid =
                        rels.add(rel_type, target.clone(), crate::ooxml::TargetMode::External);
                    hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), rid);
                }
                if let Some(loc) = &link.location {
                    hl.set_attr(QName::local("location"), loc);
                }
                if let Some(tt) = &link.tooltip {
                    hl.set_attr(QName::local("tooltip"), tt);
                }
                hls.children.push(XmlNode::Element(hl));
            }
            if !hls.children.is_empty() {
                root.children.push(XmlNode::Element(hls));
            }
        }

        // 13. <printOptions>
        if self.layout.print_grid_lines.is_some()
            || self.layout.print_headings.is_some()
            || self.layout.center_horizontal.is_some()
            || self.layout.center_vertical.is_some()
        {
            let mut po = s_elem("printOptions", s_ns);
            if let Some(v) = self.layout.center_horizontal {
                po.set_attr(
                    QName::local("horizontalCentered"),
                    if v { "1" } else { "0" },
                );
            }
            if let Some(v) = self.layout.center_vertical {
                po.set_attr(QName::local("verticalCentered"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.print_headings {
                po.set_attr(QName::local("headings"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.print_grid_lines {
                po.set_attr(QName::local("gridLines"), if v { "1" } else { "0" });
            }
            root.children.push(XmlNode::Element(po));
        }

        // 14. <pageMargins>
        if let Some(m) = &self.layout.margins {
            let mut pm = s_elem("pageMargins", s_ns);
            pm.set_attr(QName::local("left"), m.left.unwrap_or(0.7).to_string());
            pm.set_attr(QName::local("right"), m.right.unwrap_or(0.7).to_string());
            pm.set_attr(QName::local("top"), m.top.unwrap_or(0.75).to_string());
            pm.set_attr(QName::local("bottom"), m.bottom.unwrap_or(0.75).to_string());
            pm.set_attr(QName::local("header"), m.header.unwrap_or(0.3).to_string());
            pm.set_attr(QName::local("footer"), m.footer.unwrap_or(0.3).to_string());
            root.children.push(XmlNode::Element(pm));
        }

        // 15. <pageSetup>
        if self.layout.orientation.is_some()
            || self.layout.paper_size.is_some()
            || self.layout.scale.is_some()
            || self.layout.fit_width.is_some()
            || self.layout.fit_height.is_some()
            || self.layout.page_order.is_some()
            || self.layout.first_page_number.is_some()
            || self.layout.black_and_white.is_some()
            || self.layout.draft_quality.is_some()
            || self.layout.horizontal_dpi.is_some()
            || self.layout.vertical_dpi.is_some()
            || self.layout.print_errors.is_some()
            || self.layout.cell_comments.is_some()
        {
            let mut ps = s_elem("pageSetup", s_ns);
            if let Some(v) = self.layout.paper_size {
                ps.set_attr(QName::local("paperSize"), v.to_string());
            }
            if let Some(v) = self.layout.scale {
                ps.set_attr(QName::local("scale"), v.to_string());
            }
            if let Some(v) = self.layout.first_page_number {
                ps.set_attr(QName::local("firstPageNumber"), v.to_string());
                ps.set_attr(QName::local("useFirstPageNumber"), "1");
            }
            if let Some(v) = self.layout.fit_width {
                ps.set_attr(QName::local("fitToWidth"), v.to_string());
            }
            if let Some(v) = self.layout.fit_height {
                ps.set_attr(QName::local("fitToHeight"), v.to_string());
            }
            if let Some(v) = &self.layout.page_order {
                ps.set_attr(QName::local("pageOrder"), v);
            }
            if let Some(v) = &self.layout.orientation {
                ps.set_attr(QName::local("orientation"), v);
            }
            if let Some(v) = self.layout.black_and_white {
                ps.set_attr(QName::local("blackAndWhite"), if v { "1" } else { "0" });
            }
            if let Some(v) = self.layout.draft_quality {
                ps.set_attr(QName::local("draft"), if v { "1" } else { "0" });
            }
            if let Some(v) = &self.layout.cell_comments {
                ps.set_attr(QName::local("cellComments"), v);
            }
            if let Some(v) = self.layout.horizontal_dpi {
                ps.set_attr(QName::local("horizontalDpi"), v.to_string());
            }
            if let Some(v) = self.layout.vertical_dpi {
                ps.set_attr(QName::local("verticalDpi"), v.to_string());
            }
            if let Some(v) = &self.layout.print_errors {
                ps.set_attr(QName::local("errors"), v);
            }
            root.children.push(XmlNode::Element(ps));
        }

        // 16. <headerFooter>
        if let Some(hf) = &self.layout.headers {
            let mut hf_el = s_elem("headerFooter", s_ns);
            if hf.different_odd_even == Some(true) {
                hf_el.set_attr(QName::local("differentOddEven"), "1");
            }
            if hf.different_first == Some(true) {
                hf_el.set_attr(QName::local("differentFirst"), "1");
            }
            for (tag, val) in [
                ("oddHeader", &hf.odd_header),
                ("oddFooter", &hf.odd_footer),
                ("evenHeader", &hf.even_header),
                ("evenFooter", &hf.even_footer),
                ("firstHeader", &hf.first_header),
                ("firstFooter", &hf.first_footer),
            ] {
                if let Some(text) = val {
                    let mut ch = s_elem(tag, s_ns);
                    ch.set_text(text.as_str());
                    hf_el.children.push(XmlNode::Element(ch));
                }
            }
            root.children.push(XmlNode::Element(hf_el));
        }

        // 17. <rowBreaks> & <colBreaks>
        if let Some(spans) = &self.layout.row_break_spans {
            if !spans.is_empty() {
                root.children.push(XmlNode::Element(build_page_breaks(
                    "rowBreaks",
                    spans,
                    s_ns,
                )));
            }
        } else if let Some(nums) = &self.layout.row_breaks
            && !nums.is_empty()
        {
            let spans: Vec<XlsxPageBreak> = nums
                .iter()
                .map(|&n| XlsxPageBreak {
                    after: n,
                    first: None,
                    last: None,
                })
                .collect();
            root.children.push(XmlNode::Element(build_page_breaks(
                "rowBreaks",
                &spans,
                s_ns,
            )));
        }

        if let Some(spans) = &self.layout.column_break_spans {
            if !spans.is_empty() {
                root.children.push(XmlNode::Element(build_page_breaks(
                    "colBreaks",
                    spans,
                    s_ns,
                )));
            }
        } else if let Some(nums) = &self.layout.column_breaks
            && !nums.is_empty()
        {
            let spans: Vec<XlsxPageBreak> = nums
                .iter()
                .map(|&n| XlsxPageBreak {
                    after: n,
                    first: None,
                    last: None,
                })
                .collect();
            root.children.push(XmlNode::Element(build_page_breaks(
                "colBreaks",
                &spans,
                s_ns,
            )));
        }

        // 18. <ignoredErrors>
        if let Some(ies) = &self.layout.ignored_errors
            && !ies.is_empty()
        {
            let mut ies_el = s_elem("ignoredErrors", s_ns);
            for ie in ies {
                let mut el = s_elem("ignoredError", s_ns);
                el.set_attr(QName::local("sqref"), &ie.range);
                for tok in &ie.types {
                    el.set_attr(QName::local(tok), "1");
                }
                ies_el.children.push(XmlNode::Element(el));
            }
            root.children.push(XmlNode::Element(ies_el));
        }

        // 19. <drawing>, <legacyDrawing>, <picture>, <tableParts>
        if let Some(drid) = drawing_rid {
            let mut el = s_elem("drawing", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), drid);
            root.children.push(XmlNode::Element(el));
        }
        if let Some(vrid) = vml_rid {
            let mut el = s_elem("legacyDrawing", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), vrid);
            root.children.push(XmlNode::Element(el));
        }
        if let Some(prid) = bg_picture_rid {
            let mut el = s_elem("picture", s_ns);
            el.set_attr(QName::new(Some(r_ns), Some("r"), "id"), prid);
            root.children.push(XmlNode::Element(el));
        }
        if !table_rids.is_empty() {
            let mut tps = s_elem("tableParts", s_ns);
            tps.set_attr(QName::local("count"), table_rids.len().to_string());
            for trid in table_rids {
                let mut tp = s_elem("tablePart", s_ns);
                tp.set_attr(QName::new(Some(r_ns), Some("r"), "id"), trid);
                tps.children.push(XmlNode::Element(tp));
            }
            root.children.push(XmlNode::Element(tps));
        }

        // 20. Sparklines & <extLst>
        let sparklines: Vec<&crate::xlsx::types::XlsxSparkline> = self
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
        let generated_uris: BTreeSet<String> = ext_children
            .iter()
            .filter_map(|e| e.attr("uri").map(str::to_ascii_lowercase))
            .collect();
        for preserved in &self.preserved_extensions {
            let duplicated = preserved
                .attr("uri")
                .is_some_and(|u| generated_uris.contains(&u.to_ascii_lowercase()));
            if duplicated {
                // Generated rules and rules that were read share one extension.
                merge_preserved_x14_conditional_formattings(&mut ext_children, preserved);
            } else {
                ext_children.push(preserved.clone());
            }
        }
        if !ext_children.is_empty() {
            let mut ext_lst = s_elem("extLst", s_ns);
            for ext in ext_children {
                ext_lst.children.push(XmlNode::Element(ext));
            }
            root.children.push(XmlNode::Element(ext_lst));
        }

        // Preserved unmodeled worksheet elements
        for extra in &self.preserved_extra {
            root.children.push(XmlNode::Element(extra.clone()));
        }

        Ok(XmlDocument::new(root))
    }
}

fn build_page_breaks(tag: &str, spans: &[XlsxPageBreak], s_ns: &str) -> XmlElement {
    let mut el = s_elem(tag, s_ns);
    el.set_attr(QName::local("count"), spans.len().to_string());
    el.set_attr(QName::local("manualBreakCount"), spans.len().to_string());
    for sp in spans {
        let mut brk = s_elem("brk", s_ns);
        brk.set_attr(QName::local("id"), sp.after.to_string());
        if let Some(f) = sp.first {
            brk.set_attr(QName::local("min"), f.to_string());
        }
        brk.set_attr(
            QName::local("max"),
            sp.last.map_or_else(
                || default_page_break_max(tag).to_string(),
                |l| l.to_string(),
            ),
        );
        brk.set_attr(QName::local("man"), "1");
        el.children.push(XmlNode::Element(brk));
    }
    el
}
