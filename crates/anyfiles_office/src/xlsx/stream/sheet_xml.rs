use std::io::Write;

use super::StreamSheetState;
use crate::ooxml::ns::{self, Dialect, OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode, XmlWriter};
use crate::xlsx::address::{CellCoord, default_page_break_max, sheet_names_eq};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::objects::{
    build_autofilter_element, build_conditional_formattings, build_data_validations,
    build_sheet_protection_element, build_sparklines_ext, hash_excel_password,
};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetVisibility, XlsxDefinedName, XlsxFilter, XlsxLink, XlsxObject, XlsxPageBreak, XlsxRule,
    XlsxWriteOptions,
};

pub(super) fn build_stream_sheet_header(
    ws: &StreamSheetState,
    tab_selected: bool,
    s_ns: &str,
    r_ns: &str,
) -> XlsxResult<Vec<u8>> {
    let mut buf = Vec::new();
    let mut w = XmlWriter::new(&mut buf);
    w.write_xml_decl(Some(true))?;
    let mut root = w.start_element("worksheet")?;
    root.ns(None, s_ns)?;
    root.ns(Some("r"), r_ns)?;
    root.finish()?;

    let has_fit = ws.layout.fit_width.is_some() || ws.layout.fit_height.is_some();
    if ws.layout.tab_color.is_some()
        || ws.layout.summary_below.is_some()
        || ws.layout.summary_right.is_some()
        || has_fit
    {
        w.start_element("sheetPr")?.finish()?;
        if let Some(tc) = &ws.layout.tab_color
            && let Ok(norm) = crate::xlsx::styles::normalize_color_token(tc)
        {
            let el = crate::xlsx::styles::build_color_element("tabColor", s_ns, &norm);
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
        }
        if ws.layout.summary_below.is_some() || ws.layout.summary_right.is_some() {
            let mut op = w.start_element("outlinePr")?;
            if let Some(sb) = ws.layout.summary_below {
                op.attr("summaryBelow", if sb { "1" } else { "0" })?;
            }
            if let Some(sr) = ws.layout.summary_right {
                op.attr("summaryRight", if sr { "1" } else { "0" })?;
            }
            op.finish_empty()?;
        }
        if has_fit {
            let mut psp = w.start_element("pageSetUpPr")?;
            psp.attr("fitToPage", "1")?;
            psp.finish_empty()?;
        }
        w.end_element("sheetPr")?;
    }

    if let Some(dim) = ws.selected_range.or(ws.used_range) {
        let mut d = w.start_element("dimension")?;
        d.attr("ref", &dim.to_a1())?;
        d.finish_empty()?;
    }

    // <sheetViews>
    w.start_element("sheetViews")?.finish()?;
    let mut sv = w.start_element("sheetView")?;
    if tab_selected {
        sv.attr("tabSelected", "1")?;
    }
    sv.attr("workbookViewId", "0")?;
    if let Some(gl) = ws.layout.grid_lines {
        sv.attr("showGridLines", if gl { "1" } else { "0" })?;
    }
    if let Some(v) = &ws.layout.view {
        if let Some(m) = &v.mode {
            sv.attr("view", m)?;
        }
        if let Some(sh) = v.show_headings {
            sv.attr("showRowColHeaders", if sh { "1" } else { "0" })?;
        }
        if let Some(sr) = v.show_ruler {
            sv.attr("showRuler", if sr { "1" } else { "0" })?;
        }
        if let Some(sz) = v.show_zeros {
            sv.attr("showZeros", if sz { "1" } else { "0" })?;
        }
        if let Some(z) = v.zoom {
            sv.attr("zoomScale", &(z.round() as u32).to_string())?;
        }
        if let Some(rtl) = v.right_to_left {
            sv.attr("rightToLeft", if rtl { "1" } else { "0" })?;
        }
    }
    let fr = ws.layout.freeze_rows.unwrap_or(0);
    let fc = ws.layout.freeze_columns.unwrap_or(0);
    if fr > 0 || fc > 0 {
        sv.finish()?;
        let mut pane = w.start_element("pane")?;
        if fc > 0 {
            pane.attr("xSplit", &fc.to_string())?;
        }
        if fr > 0 {
            pane.attr("ySplit", &fr.to_string())?;
        }
        pane.attr(
            "topLeftCell",
            &CellCoord {
                row: fr + 1,
                col: fc + 1,
            }
            .to_a1(),
        )?;
        pane.attr("state", "frozen")?;
        pane.finish_empty()?;
        w.end_element("sheetView")?;
    } else {
        sv.finish_empty()?;
    }
    w.end_element("sheetViews")?;

    // <sheetFormatPr>
    let mut sfp = w.start_element("sheetFormatPr")?;
    sfp.attr(
        "defaultRowHeight",
        &ws.layout.default_row_height.unwrap_or(15.0).to_string(),
    )?;
    if let Some(dcw) = ws.layout.default_column_width {
        sfp.attr("defaultColWidth", &dcw.to_string())?;
    }
    if ws.layout.default_rows_hidden == Some(true) {
        sfp.attr("zeroHeight", "1")?;
    }
    sfp.finish_empty()?;

    // <cols>
    if !ws.col_axes.is_empty() {
        w.start_element("cols")?.finish()?;
        for (&c, ax) in &ws.col_axes {
            let mut cel = w.start_element("col")?;
            cel.attr("min", &c.to_string())?;
            cel.attr("max", &c.to_string())?;
            if let Some(width) = ax.width {
                cel.attr("width", &width.to_string())?;
                cel.attr("customWidth", "1")?;
            }
            if ax.hidden == Some(true) {
                cel.attr("hidden", "1")?;
            }
            if let Some(ol) = ax.outline_level
                && ol > 0
            {
                cel.attr("outlineLevel", &ol.to_string())?;
            }
            if ax.collapsed == Some(true) {
                cel.attr("collapsed", "1")?;
            }
            if let Some(sid) = ax.style_id {
                cel.attr("style", &sid.to_string())?;
            }
            cel.finish_empty()?;
        }
        w.end_element("cols")?;
    }

    Ok(buf)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_stream_sheet_trailer(
    ws: &StreamSheetState,
    styles: &mut StyleSheet,
    link_rids: &[(CellCoord, Option<String>, &XlsxLink)],
    drawing_rid: Option<&str>,
    vml_rid: Option<&str>,
    bg_picture_rid: Option<&str>,
    table_rids: &[String],
    s_ns: &str,
    r_ns: &str,
) -> XlsxResult<Vec<u8>> {
    let mut buf = Vec::new();
    let mut w = XmlWriter::new(&mut buf);

    if let Some(Some(prot)) = &ws.layout.protection {
        let el = build_sheet_protection_element(prot, s_ns);
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
        if let Some(ers) = &prot.editable_ranges
            && !ers.is_empty()
        {
            w.start_element("protectedRanges")?.finish()?;
            for er in ers {
                let mut r_el = w.start_element("protectedRange")?;
                r_el.attr("name", &er.name)?;
                r_el.attr("sqref", &er.range)?;
                r_el.finish_empty()?;
            }
            w.end_element("protectedRanges")?;
        }
    }

    if let Some(af) = &ws.layout.filter {
        let el = build_autofilter_element(af, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
    } else if let Some(Some(r)) = &ws.layout.auto_filter {
        let f = XlsxFilter {
            range: r.clone(),
            columns: None,
            sort: None,
        };
        let el = build_autofilter_element(&f, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &el)?;
    }

    // Like the editable writer: keep merges inside the selected range, drop merges outside it,
    // and reject merges that the range cuts.
    let mut merges: Vec<crate::xlsx::address::CellRange> = Vec::with_capacity(ws.merges.len());
    for &m in &ws.merges {
        match ws.selected_range {
            Some(sr) if !sr.contains_range(m) => {
                if m.intersects(sr) {
                    return Err(XlsxError::value(format!(
                        "sheetRange {} partially intersects merge {}",
                        sr.to_a1(),
                        m.to_a1()
                    ))
                    .with_sheet(&ws.name));
                }
            }
            _ => merges.push(m),
        }
    }
    if !merges.is_empty() {
        let mut mcs = w.start_element("mergeCells")?;
        mcs.attr("count", &merges.len().to_string())?;
        mcs.finish()?;
        for m in &merges {
            let mut mc = w.start_element("mergeCell")?;
            mc.attr("ref", &m.to_a1())?;
            mc.finish_empty()?;
        }
        w.end_element("mergeCells")?;
    }

    let mut ext_children = Vec::new();
    let cf_rules: Vec<&XlsxRule> = ws
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) if r.kind == "conditionalFormat" => Some(r),
            _ => None,
        })
        .collect();
    if !cf_rules.is_empty() {
        let (cfs, x14_cf) = build_conditional_formattings(&cf_rules, styles, s_ns)?;
        for cf in cfs {
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &cf)?;
        }
        if let Some(ext) = x14_cf {
            ext_children.push(ext);
        }
    }

    let dv_rules: Vec<&XlsxRule> = ws
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) if r.kind == "validation" => Some(r),
            _ => None,
        })
        .collect();
    if !dv_rules.is_empty() {
        let dvs = build_data_validations(&dv_rules, s_ns)?;
        crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &dvs)?;
    }

    if !link_rids.is_empty() {
        w.start_element("hyperlinks")?.finish()?;
        for (coord, rid, link) in link_rids {
            let mut hl = w.start_element("hyperlink")?;
            hl.attr("ref", &coord.to_a1())?;
            if let Some(r) = rid {
                hl.attr("r:id", r)?;
            }
            if let Some(loc) = &link.location {
                hl.attr("location", loc)?;
            }
            if let Some(tt) = &link.tooltip {
                hl.attr("tooltip", tt)?;
            }
            hl.finish_empty()?;
        }
        w.end_element("hyperlinks")?;
    }

    if ws.layout.print_grid_lines.is_some()
        || ws.layout.print_headings.is_some()
        || ws.layout.center_horizontal.is_some()
        || ws.layout.center_vertical.is_some()
    {
        let mut po = w.start_element("printOptions")?;
        if let Some(v) = ws.layout.center_horizontal {
            po.attr("horizontalCentered", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.center_vertical {
            po.attr("verticalCentered", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.print_headings {
            po.attr("headings", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.print_grid_lines {
            po.attr("gridLines", if v { "1" } else { "0" })?;
        }
        po.finish_empty()?;
    }

    if let Some(m) = &ws.layout.margins {
        let mut pm = w.start_element("pageMargins")?;
        pm.attr("left", &m.left.unwrap_or(0.7).to_string())?;
        pm.attr("right", &m.right.unwrap_or(0.7).to_string())?;
        pm.attr("top", &m.top.unwrap_or(0.75).to_string())?;
        pm.attr("bottom", &m.bottom.unwrap_or(0.75).to_string())?;
        pm.attr("header", &m.header.unwrap_or(0.3).to_string())?;
        pm.attr("footer", &m.footer.unwrap_or(0.3).to_string())?;
        pm.finish_empty()?;
    }

    if ws.layout.orientation.is_some()
        || ws.layout.paper_size.is_some()
        || ws.layout.scale.is_some()
        || ws.layout.fit_width.is_some()
        || ws.layout.fit_height.is_some()
        || ws.layout.page_order.is_some()
        || ws.layout.first_page_number.is_some()
        || ws.layout.black_and_white.is_some()
        || ws.layout.draft_quality.is_some()
        || ws.layout.horizontal_dpi.is_some()
        || ws.layout.vertical_dpi.is_some()
        || ws.layout.print_errors.is_some()
        || ws.layout.cell_comments.is_some()
    {
        let mut ps = w.start_element("pageSetup")?;
        if let Some(v) = ws.layout.paper_size {
            ps.attr("paperSize", &v.to_string())?;
        }
        if let Some(v) = ws.layout.scale {
            ps.attr("scale", &v.to_string())?;
        }
        if let Some(v) = ws.layout.first_page_number {
            ps.attr("firstPageNumber", &v.to_string())?;
            ps.attr("useFirstPageNumber", "1")?;
        }
        if let Some(v) = ws.layout.fit_width {
            ps.attr("fitToWidth", &v.to_string())?;
        }
        if let Some(v) = ws.layout.fit_height {
            ps.attr("fitToHeight", &v.to_string())?;
        }
        if let Some(v) = &ws.layout.page_order {
            ps.attr("pageOrder", v)?;
        }
        if let Some(v) = &ws.layout.orientation {
            ps.attr("orientation", v)?;
        }
        if let Some(v) = ws.layout.black_and_white {
            ps.attr("blackAndWhite", if v { "1" } else { "0" })?;
        }
        if let Some(v) = ws.layout.draft_quality {
            ps.attr("draft", if v { "1" } else { "0" })?;
        }
        if let Some(v) = &ws.layout.cell_comments {
            ps.attr("cellComments", v)?;
        }
        if let Some(v) = ws.layout.horizontal_dpi {
            ps.attr("horizontalDpi", &v.to_string())?;
        }
        if let Some(v) = ws.layout.vertical_dpi {
            ps.attr("verticalDpi", &v.to_string())?;
        }
        if let Some(v) = &ws.layout.print_errors {
            ps.attr("errors", v)?;
        }
        ps.finish_empty()?;
    }

    if let Some(hf) = &ws.layout.headers {
        let mut hf_el = w.start_element("headerFooter")?;
        if hf.different_odd_even == Some(true) {
            hf_el.attr("differentOddEven", "1")?;
        }
        if hf.different_first == Some(true) {
            hf_el.attr("differentFirst", "1")?;
        }
        hf_el.finish()?;
        for (tag, val) in [
            ("oddHeader", &hf.odd_header),
            ("oddFooter", &hf.odd_footer),
            ("evenHeader", &hf.even_header),
            ("evenFooter", &hf.even_footer),
            ("firstHeader", &hf.first_header),
            ("firstFooter", &hf.first_footer),
        ] {
            if let Some(text) = val {
                let ch = w.start_element(tag)?;
                ch.finish()?;
                w.write_text(text)?;
                w.end_element(tag)?;
            }
        }
        w.end_element("headerFooter")?;
    }

    if let Some(spans) = &ws.layout.row_break_spans
        && !spans.is_empty()
    {
        write_stream_page_breaks(&mut w, "rowBreaks", spans)?;
    } else if let Some(nums) = &ws.layout.row_breaks
        && !nums.is_empty()
    {
        let spans: Vec<XlsxPageBreak> = nums
            .iter()
            .map(|&a| XlsxPageBreak {
                after: a,
                first: None,
                last: None,
            })
            .collect();
        write_stream_page_breaks(&mut w, "rowBreaks", &spans)?;
    }
    if let Some(spans) = &ws.layout.column_break_spans
        && !spans.is_empty()
    {
        write_stream_page_breaks(&mut w, "colBreaks", spans)?;
    } else if let Some(nums) = &ws.layout.column_breaks
        && !nums.is_empty()
    {
        let spans: Vec<XlsxPageBreak> = nums
            .iter()
            .map(|&a| XlsxPageBreak {
                after: a,
                first: None,
                last: None,
            })
            .collect();
        write_stream_page_breaks(&mut w, "colBreaks", &spans)?;
    }

    if let Some(drid) = drawing_rid {
        let mut el = w.start_element("drawing")?;
        el.attr("r:id", drid)?;
        el.finish_empty()?;
    }
    if let Some(vrid) = vml_rid {
        let mut el = w.start_element("legacyDrawing")?;
        el.attr("r:id", vrid)?;
        el.finish_empty()?;
    }
    if let Some(prid) = bg_picture_rid {
        let mut el = w.start_element("picture")?;
        el.attr("r:id", prid)?;
        el.finish_empty()?;
    }
    if !table_rids.is_empty() {
        let mut tps = w.start_element("tableParts")?;
        tps.attr("count", &table_rids.len().to_string())?;
        tps.finish()?;
        for trid in table_rids {
            let mut tp = w.start_element("tablePart")?;
            tp.attr("r:id", trid)?;
            tp.finish_empty()?;
        }
        w.end_element("tableParts")?;
    }

    let sparklines: Vec<&crate::xlsx::types::XlsxSparkline> = ws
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
    if !ext_children.is_empty() {
        w.start_element("extLst")?.finish()?;
        for ext in ext_children {
            crate::xlsx::shared_strings::write_xml_element_raw(&mut w, &ext)?;
        }
        w.end_element("extLst")?;
    }

    let _ = r_ns;
    Ok(buf)
}

fn write_stream_page_breaks<W: Write>(
    w: &mut XmlWriter<W>,
    tag: &str,
    spans: &[XlsxPageBreak],
) -> XlsxResult<()> {
    let mut el = w.start_element(tag)?;
    el.attr("count", &spans.len().to_string())?;
    el.attr("manualBreakCount", &spans.len().to_string())?;
    el.finish()?;
    for sp in spans {
        let mut b = w.start_element("brk")?;
        b.attr("id", &sp.after.to_string())?;
        if let Some(f) = sp.first {
            b.attr("min", &f.to_string())?;
        }
        b.attr(
            "max",
            &sp.last
                .unwrap_or_else(|| default_page_break_max(tag))
                .to_string(),
        )?;
        b.attr("man", "1")?;
        b.finish_empty()?;
    }
    w.end_element(tag)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_stream_workbook_xml(
    dialect: Dialect,
    date_system: DateSystem,
    options: &XlsxWriteOptions,
    active_tab_idx: usize,
    sheets: &[(u32, String, SheetVisibility, String)],
    defined_names: &[XlsxDefinedName],
    print_defined_names: &[(usize, String, String)],
    tab_names: &[String],
) -> XlsxResult<Vec<u8>> {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

    let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbook"));
    root.ensure_ns_decl(None, s_ns);
    root.ensure_ns_decl(Some("r"), r_ns);

    if date_system == DateSystem::Epoch1904 || options.privacy == Some(true) {
        let mut wpr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookPr"));
        if date_system == DateSystem::Epoch1904 {
            wpr.set_attr(QName::local("date1904"), "1");
        }
        if options.privacy == Some(true) {
            wpr.set_attr(QName::local("filterPrivacy"), "1");
        }
        root.children.push(XmlNode::Element(wpr));
    }

    if let Some(Some(prot)) = &options.protection {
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
        }
        root.children.push(XmlNode::Element(wp));
    }

    // <bookViews>
    {
        let mut bvs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "bookViews"));
        let mut wv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookView"));
        if let Some(v) = &options.view {
            if let Some(x) = v.x {
                wv.set_attr(QName::local("xWindow"), x.to_string());
            }
            if let Some(y) = v.y {
                wv.set_attr(QName::local("yWindow"), y.to_string());
            }
            if let Some(w) = v.width {
                wv.set_attr(QName::local("windowWidth"), w.to_string());
            }
            if let Some(h) = v.height {
                wv.set_attr(QName::local("windowHeight"), h.to_string());
            }
            if let Some(ft) = v.first_tab {
                wv.set_attr(QName::local("firstSheet"), ft.to_string());
            }
            if let Some(vis) = &v.visibility {
                wv.set_attr(QName::local("visibility"), vis);
            }
        }
        if active_tab_idx > 0 {
            wv.set_attr(QName::local("activeTab"), active_tab_idx.to_string());
        }
        bvs.children.push(XmlNode::Element(wv));
        root.children.push(XmlNode::Element(bvs));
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
        root.children.push(XmlNode::Element(shs));
    }

    // <definedNames>
    if !defined_names.is_empty() || !print_defined_names.is_empty() {
        let mut dns = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedNames"));
        for dn in defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), &dn.name);
            if let Some(sh) = &dn.sheet
                && let Some(idx) = tab_names.iter().position(|t| sheet_names_eq(t, sh))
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
        root.children.push(XmlNode::Element(dns));
    }

    // <calcPr>
    if let Some(calc) = &options.calculation {
        let mut cp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "calcPr"));
        cp.set_attr(QName::local("calcId"), "191029");
        if let Some(m) = &calc.mode {
            cp.set_attr(QName::local("calcMode"), m);
        }
        if calc.full_calc_on_load == Some(true) {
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
        root.children.push(XmlNode::Element(cp));
    }

    Ok(XmlDocument::new(root).to_bytes()?)
}
