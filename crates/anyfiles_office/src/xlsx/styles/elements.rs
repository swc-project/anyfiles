use super::{BorderRecord, CellXf};
use crate::ooxml::ns::SPREADSHEETML;
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::types::{XlsxBorder, XlsxBorders, XlsxFill, XlsxFont, XlsxStop, XlsxStyle};

// ---------------------------------------------------------------------------
// XML parsing helpers for styles.xml (and shared string <rPr>)

/// Parses a `<font>` or `<rPr>` XML element into an [`XlsxFont`].
pub fn parse_font_element(el: &XmlElement) -> XlsxFont {
    let mut font = XlsxFont::default();
    for ch in el.child_elements() {
        match ch.name.local.as_str() {
            "name" | "rFont" => {
                font.name = ch.attr("val").map(str::to_owned);
            }
            "sz" => {
                font.size = ch.attr("val").and_then(|s| s.parse::<f64>().ok());
            }
            "b" => {
                font.bold = Some(parse_flag_attr(ch, true));
            }
            "i" => {
                font.italic = Some(parse_flag_attr(ch, true));
            }
            "strike" => {
                font.strike = Some(parse_flag_attr(ch, true));
            }
            "outline" => {
                font.outline = Some(parse_flag_attr(ch, true));
            }
            "shadow" => {
                font.shadow = Some(parse_flag_attr(ch, true));
            }
            "u" => {
                let val = ch.attr("val").unwrap_or("single");
                if val == "none" {
                    font.underline = Some(false);
                } else {
                    font.underline = Some(true);
                    font.underline_style = Some(val.to_owned());
                }
            }
            "vertAlign" => {
                font.script = ch.attr("val").map(str::to_owned);
            }
            "scheme" => {
                font.scheme = ch.attr("val").map(str::to_owned);
            }
            "family" => {
                font.family = ch.attr("val").and_then(|s| s.parse::<u32>().ok());
            }
            "charset" => {
                font.charset = ch.attr("val").and_then(|s| s.parse::<u32>().ok());
            }
            "color" => {
                font.color = parse_color_element(ch);
            }
            _ => {}
        }
    }
    font
}

/// Parses an OOXML color element (`rgb`, `theme`+`tint`, or `indexed`).
pub fn parse_color_element(el: &XmlElement) -> Option<String> {
    if let Some(rgb) = el.attr("rgb") {
        return Some(rgb.to_ascii_uppercase());
    }
    if let Some(theme) = el.attr("theme") {
        if let Some(tint) = el.attr("tint") {
            return Some(format!("theme:{theme}:{tint}"));
        }
        return Some(format!("theme:{theme}"));
    }
    if let Some(idx) = el.attr("indexed") {
        return Some(format!("indexed:{idx}"));
    }
    None
}

/// Builds an OOXML color element (`<color>`, `<fgColor>`, `<bgColor>`) from a normalized color token.
pub fn build_color_element(tag: &str, ns_uri: &str, token: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(ns_uri), None::<&str>, tag));
    if let Some(rest) = token.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        if let Some(idx) = parts.next() {
            el.set_attr(QName::local("theme"), idx);
        }
        if let Some(tint) = parts.next() {
            el.set_attr(QName::local("tint"), tint);
        }
    } else if let Some(rest) = token.strip_prefix("indexed:") {
        el.set_attr(QName::local("indexed"), rest);
    } else {
        let hex = token.strip_prefix('#').unwrap_or(token);
        let argb = if hex.len() == 6 {
            format!("FF{}", hex.to_ascii_uppercase())
        } else {
            hex.to_ascii_uppercase()
        };
        el.set_attr(QName::local("rgb"), argb);
    }
    el
}

/// Builds a `<font>` (for `styles.xml`) or `<rPr>` (for rich text runs when `is_run == true`).
pub fn build_font_element_tagged(font: &XlsxFont, s_ns: &str, is_run: bool) -> XmlElement {
    build_font_element_inner(font, s_ns, is_run, false)
}

fn build_font_element_inner(
    font: &XlsxFont,
    s_ns: &str,
    is_run: bool,
    emit_false_flags: bool,
) -> XmlElement {
    let tag = if is_run { "rPr" } else { "font" };
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, tag));

    let push_bool_flag = |el: &mut XmlElement, flag: Option<bool>, name: &str| {
        if flag == Some(true) {
            el.children
                .push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(s_ns),
                    None::<&str>,
                    name,
                ))));
        } else if emit_false_flags && flag == Some(false) {
            let mut child = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name));
            child.set_attr(QName::local("val"), "0");
            el.children.push(XmlNode::Element(child));
        }
    };

    push_bool_flag(&mut el, font.bold, "b");
    push_bool_flag(&mut el, font.italic, "i");
    push_bool_flag(&mut el, font.strike, "strike");
    push_bool_flag(&mut el, font.outline, "outline");
    push_bool_flag(&mut el, font.shadow, "shadow");

    if let Some(us) = &font.underline_style {
        if us != "none" || emit_false_flags {
            let mut u = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "u"));
            if us != "single" {
                u.set_attr(QName::local("val"), us);
            }
            el.children.push(XmlNode::Element(u));
        }
    } else if font.underline == Some(true) {
        el.children
            .push(XmlNode::Element(XmlElement::new(QName::new(
                Some(s_ns),
                None::<&str>,
                "u",
            ))));
    } else if emit_false_flags && font.underline == Some(false) {
        let mut u = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "u"));
        u.set_attr(QName::local("val"), "none");
        el.children.push(XmlNode::Element(u));
    }
    if let Some(script) = &font.script {
        let mut va = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "vertAlign"));
        va.set_attr(QName::local("val"), script);
        el.children.push(XmlNode::Element(va));
    }
    if let Some(sz) = font.size {
        let mut s = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sz"));
        s.set_attr(QName::local("val"), sz.to_string());
        el.children.push(XmlNode::Element(s));
    }
    if let Some(color) = &font.color {
        el.children
            .push(XmlNode::Element(build_color_element("color", s_ns, color)));
    }
    if let Some(name) = &font.name {
        let name_tag = if is_run { "rFont" } else { "name" };
        let mut n = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name_tag));
        n.set_attr(QName::local("val"), name);
        el.children.push(XmlNode::Element(n));
    }
    if let Some(family) = font.family {
        let mut fam = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "family"));
        fam.set_attr(QName::local("val"), family.to_string());
        el.children.push(XmlNode::Element(fam));
    }
    if let Some(charset) = font.charset {
        let mut cs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "charset"));
        cs.set_attr(QName::local("val"), charset.to_string());
        el.children.push(XmlNode::Element(cs));
    }
    if let Some(scheme) = &font.scheme {
        let mut sc = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "scheme"));
        sc.set_attr(QName::local("val"), scheme);
        el.children.push(XmlNode::Element(sc));
    }
    el
}

pub(super) fn build_font_element(font: &XlsxFont, s_ns: &str) -> XmlElement {
    build_font_element_tagged(font, s_ns, false)
}

pub(super) fn parse_fill_element(el: &XmlElement) -> XlsxFill {
    if let Some(pf) = el.child(Some(SPREADSHEETML), "patternFill") {
        let mut fill = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: pf.attr("patternType").map(str::to_owned),
            ..XlsxFill::default()
        };
        if let Some(fg) = pf.child(Some(SPREADSHEETML), "fgColor") {
            fill.foreground = parse_color_element(fg);
        }
        if let Some(bg) = pf.child(Some(SPREADSHEETML), "bgColor") {
            fill.background = parse_color_element(bg);
        }
        return fill;
    }
    if let Some(gf) = el.child(Some(SPREADSHEETML), "gradientFill") {
        let mut fill = XlsxFill {
            fill_type: Some("gradient".to_owned()),
            gradient: Some(gf.attr("type").unwrap_or("linear").to_owned()),
            degree: gf.attr("degree").and_then(|s| s.parse::<f64>().ok()),
            left: gf.attr("left").and_then(|s| s.parse::<f64>().ok()),
            top: gf.attr("top").and_then(|s| s.parse::<f64>().ok()),
            right: gf.attr("right").and_then(|s| s.parse::<f64>().ok()),
            bottom: gf.attr("bottom").and_then(|s| s.parse::<f64>().ok()),
            ..XlsxFill::default()
        };
        let mut stops = Vec::new();
        for st in gf.children_named(Some(SPREADSHEETML), "stop") {
            if let Some(pos) = st.attr("position").and_then(|s| s.parse::<f64>().ok())
                && let Some(c_el) = st.child(Some(SPREADSHEETML), "color")
                && let Some(color) = parse_color_element(c_el)
            {
                stops.push(XlsxStop {
                    position: pos,
                    color,
                });
            }
        }
        if !stops.is_empty() {
            fill.stops = Some(stops);
        }
        return fill;
    }
    XlsxFill::default()
}

pub(super) fn build_fill_element(fill: &XlsxFill, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "fill"));
    if fill.fill_type.as_deref() == Some("gradient") {
        let mut gf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "gradientFill"));
        if let Some(g) = &fill.gradient
            && g != "linear"
        {
            gf.set_attr(QName::local("type"), g);
        }
        if let Some(deg) = fill.degree {
            gf.set_attr(QName::local("degree"), deg.to_string());
        }
        if let Some(v) = fill.left {
            gf.set_attr(QName::local("left"), v.to_string());
        }
        if let Some(v) = fill.right {
            gf.set_attr(QName::local("right"), v.to_string());
        }
        if let Some(v) = fill.top {
            gf.set_attr(QName::local("top"), v.to_string());
        }
        if let Some(v) = fill.bottom {
            gf.set_attr(QName::local("bottom"), v.to_string());
        }
        if let Some(stops) = &fill.stops {
            for s in stops {
                let mut st = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "stop"));
                st.set_attr(QName::local("position"), s.position.to_string());
                st.children.push(XmlNode::Element(build_color_element(
                    "color", s_ns, &s.color,
                )));
                gf.children.push(XmlNode::Element(st));
            }
        }
        el.children.push(XmlNode::Element(gf));
    } else {
        let mut pf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "patternFill"));
        pf.set_attr(
            QName::local("patternType"),
            fill.pattern.as_deref().unwrap_or("none"),
        );
        if let Some(fg) = &fill.foreground {
            pf.children
                .push(XmlNode::Element(build_color_element("fgColor", s_ns, fg)));
        }
        if let Some(bg) = &fill.background {
            pf.children
                .push(XmlNode::Element(build_color_element("bgColor", s_ns, bg)));
        }
        el.children.push(XmlNode::Element(pf));
    }
    el
}

pub(super) fn parse_border_element(el: &XmlElement) -> BorderRecord {
    let parse_side = |name: &str| -> Option<XlsxBorder> {
        let side = el.child(Some(SPREADSHEETML), name)?;
        let style = side.attr("style")?.to_owned();
        if style == "none" {
            return None;
        }
        let color = side
            .child(Some(SPREADSHEETML), "color")
            .and_then(parse_color_element);
        Some(XlsxBorder { style, color })
    };
    BorderRecord {
        borders: XlsxBorders {
            left: parse_side("left"),
            right: parse_side("right"),
            top: parse_side("top"),
            bottom: parse_side("bottom"),
            diagonal: parse_side("diagonal"),
        },
        diagonal_up: parse_opt_bool(el.attr("diagonalUp")).unwrap_or(false),
        diagonal_down: parse_opt_bool(el.attr("diagonalDown")).unwrap_or(false),
    }
}

pub(super) fn build_border_element(rec: &BorderRecord, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "border"));
    if rec.diagonal_up {
        el.set_attr(QName::local("diagonalUp"), "1");
    }
    if rec.diagonal_down {
        el.set_attr(QName::local("diagonalDown"), "1");
    }
    let build_side = |name: &str, b: Option<&XlsxBorder>| -> XmlElement {
        let mut side = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name));
        if let Some(border) = b {
            side.set_attr(QName::local("style"), &border.style);
            if let Some(c) = &border.color {
                side.children
                    .push(XmlNode::Element(build_color_element("color", s_ns, c)));
            }
        }
        side
    };
    el.children.push(XmlNode::Element(build_side(
        "left",
        rec.borders.left.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "right",
        rec.borders.right.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "top",
        rec.borders.top.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "bottom",
        rec.borders.bottom.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "diagonal",
        rec.borders.diagonal.as_ref(),
    )));
    el
}

pub(super) fn parse_xf_element(el: &XmlElement) -> CellXf {
    let mut xf = CellXf {
        num_fmt_id: el
            .attr("numFmtId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        font_id: el
            .attr("fontId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        fill_id: el
            .attr("fillId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        border_id: el
            .attr("borderId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        xf_id: el.attr("xfId").and_then(|s| s.parse::<u32>().ok()),
        apply_number_format: parse_opt_bool(el.attr("applyNumberFormat")),
        apply_font: parse_opt_bool(el.attr("applyFont")),
        apply_fill: parse_opt_bool(el.attr("applyFill")),
        apply_border: parse_opt_bool(el.attr("applyBorder")),
        apply_alignment: parse_opt_bool(el.attr("applyAlignment")),
        apply_protection: parse_opt_bool(el.attr("applyProtection")),
        quote_prefix: parse_opt_bool(el.attr("quotePrefix")).unwrap_or(false),
        ..CellXf::default()
    };

    if let Some(al) = el.child(Some(SPREADSHEETML), "alignment") {
        xf.horizontal = al.attr("horizontal").map(str::to_owned);
        xf.vertical = al.attr("vertical").map(str::to_owned);
        xf.wrap = parse_opt_bool(al.attr("wrapText"));
        xf.shrink_to_fit = parse_opt_bool(al.attr("shrinkToFit"));
        xf.indent = al.attr("indent").and_then(|s| s.parse::<u32>().ok());
        xf.reading_order = al.attr("readingOrder").and_then(|s| s.parse::<u32>().ok());
        xf.rotation = al
            .attr("textRotation")
            .and_then(|s| s.parse::<u32>().ok())
            .map(ooxml_to_signed_rotation);
    }

    if let Some(pr) = el.child(Some(SPREADSHEETML), "protection") {
        xf.locked = parse_opt_bool(pr.attr("locked"));
        xf.hidden = parse_opt_bool(pr.attr("hidden"));
    }

    // Preserve extension lists (including checkbox featurePropertyBag extensions)
    for ch in el.child_elements() {
        if ch.name.local == "extLst" {
            let xml_str = ch.to_self_contained_xml(&[]).unwrap_or_default();
            if xml_str.contains("Checkbox") || xml_str.contains("xfComplement") {
                xf.checkbox = true;
            }
            xf.raw_ext.push(XmlNode::Element(ch.clone()));
        }
    }

    xf
}

pub(super) fn build_xf_element(xf: &CellXf, s_ns: &str, include_xf_id: bool) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "xf"));
    el.set_attr(QName::local("numFmtId"), xf.num_fmt_id.to_string());
    el.set_attr(QName::local("fontId"), xf.font_id.to_string());
    el.set_attr(QName::local("fillId"), xf.fill_id.to_string());
    el.set_attr(QName::local("borderId"), xf.border_id.to_string());
    if include_xf_id {
        el.set_attr(QName::local("xfId"), xf.xf_id.unwrap_or(0).to_string());
    }
    if xf.quote_prefix {
        el.set_attr(QName::local("quotePrefix"), "1");
    }
    if let Some(v) = xf.apply_number_format {
        el.set_attr(QName::local("applyNumberFormat"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_font {
        el.set_attr(QName::local("applyFont"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_fill {
        el.set_attr(QName::local("applyFill"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_border {
        el.set_attr(QName::local("applyBorder"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_alignment {
        el.set_attr(QName::local("applyAlignment"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_protection {
        el.set_attr(QName::local("applyProtection"), if v { "1" } else { "0" });
    }

    if xf.horizontal.is_some()
        || xf.vertical.is_some()
        || xf.wrap.is_some()
        || xf.shrink_to_fit.is_some()
        || xf.rotation.is_some()
        || xf.indent.is_some()
        || xf.reading_order.is_some()
    {
        let mut al = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "alignment"));
        if let Some(h) = &xf.horizontal {
            al.set_attr(QName::local("horizontal"), h);
        }
        if let Some(v) = &xf.vertical {
            al.set_attr(QName::local("vertical"), v);
        }
        if let Some(rot) = xf.rotation {
            al.set_attr(
                QName::local("textRotation"),
                signed_to_ooxml_rotation(rot).to_string(),
            );
        }
        if let Some(w) = xf.wrap {
            al.set_attr(QName::local("wrapText"), if w { "1" } else { "0" });
        }
        if let Some(ind) = xf.indent {
            al.set_attr(QName::local("indent"), ind.to_string());
        }
        if let Some(stf) = xf.shrink_to_fit {
            al.set_attr(QName::local("shrinkToFit"), if stf { "1" } else { "0" });
        }
        if let Some(ro) = xf.reading_order {
            al.set_attr(QName::local("readingOrder"), ro.to_string());
        }
        el.children.push(XmlNode::Element(al));
    }

    if xf.locked.is_some() || xf.hidden.is_some() {
        let mut pr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "protection"));
        if let Some(l) = xf.locked {
            pr.set_attr(QName::local("locked"), if l { "1" } else { "0" });
        }
        if let Some(h) = xf.hidden {
            pr.set_attr(QName::local("hidden"), if h { "1" } else { "0" });
        }
        el.children.push(XmlNode::Element(pr));
    }

    let mut reconciled_ext = xf.raw_ext.clone();
    reconcile_checkbox_raw_ext(&mut reconciled_ext, xf.checkbox, s_ns);
    if !reconciled_ext.is_empty() {
        el.children.extend(reconciled_ext);
    }

    el
}

fn is_checkbox_ext(ext: &XmlElement) -> bool {
    if ext
        .attr("uri")
        .is_some_and(|u| u.eq_ignore_ascii_case("{C7286773-470A-42A8-94C5-96B5CB345126}"))
    {
        return true;
    }
    let xml_str = ext.to_self_contained_xml(&[]).unwrap_or_default();
    xml_str.contains("Checkbox") || xml_str.contains("xfComplement")
}

fn build_checkbox_ext_element() -> Option<XmlElement> {
    let ext_xml = r#"<ext xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" uri="{C7286773-470A-42A8-94C5-96B5CB345126}" xmlns:xfpb="http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag"><xfpb:xfComplement i="0"/></ext>"#;
    XmlElement::parse_fragment(ext_xml, &[], 32).ok()
}

pub(super) fn reconcile_checkbox_raw_ext(raw_ext: &mut Vec<XmlNode>, checkbox: bool, s_ns: &str) {
    if !checkbox {
        for node in raw_ext.iter_mut() {
            if let XmlNode::Element(ext_lst) = node
                && ext_lst.name.local == "extLst"
            {
                ext_lst.children.retain(|ch| {
                    !matches!(ch, XmlNode::Element(ext) if ext.name.local == "ext" && is_checkbox_ext(ext))
                });
            }
        }
        raw_ext.retain(|node| {
            !matches!(
                node,
                XmlNode::Element(ext_lst)
                    if ext_lst.name.local == "extLst" && ext_lst.child_elements().next().is_none()
            )
        });
        return;
    }

    let has_checkbox_ext = raw_ext.iter().any(|node| {
        matches!(
            node,
            XmlNode::Element(ext_lst)
                if ext_lst.name.local == "extLst"
                    && ext_lst
                        .child_elements()
                        .any(|ext| ext.name.local == "ext" && is_checkbox_ext(ext))
        )
    });
    if has_checkbox_ext {
        return;
    }

    let Some(cb_ext) = build_checkbox_ext_element() else {
        return;
    };
    if let Some(XmlNode::Element(ext_lst)) = raw_ext
        .iter_mut()
        .find(|node| matches!(node, XmlNode::Element(e) if e.name.local == "extLst"))
    {
        ext_lst.children.push(XmlNode::Element(cb_ext));
    } else {
        let mut ext_lst = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "extLst"));
        ext_lst.children.push(XmlNode::Element(cb_ext));
        raw_ext.push(XmlNode::Element(ext_lst));
    }
}

pub(super) fn parse_dxf_element(el: &XmlElement) -> XlsxStyle {
    let mut style = XlsxStyle::default();
    if let Some(f) = el.child(Some(SPREADSHEETML), "font") {
        style.font = Some(parse_font_element(f));
    }
    if let Some(nf) = el.child(Some(SPREADSHEETML), "numFmt") {
        style.number_format = nf.attr("formatCode").map(str::to_owned);
        style.number_format_id = nf.attr("numFmtId").and_then(|s| s.parse::<u32>().ok());
    }
    if let Some(fl) = el.child(Some(SPREADSHEETML), "fill") {
        let fill = parse_fill_element(fl);
        if fill.pattern.as_deref() == Some("solid") && fill.background.is_none() {
            style.fill = fill.foreground.or(fill.background);
        } else if fill.fill_type.is_some() {
            style.fill_pattern = Some(fill);
        }
    }
    if let Some(b) = el.child(Some(SPREADSHEETML), "border") {
        let rec = parse_border_element(b);
        style.borders = Some(rec.borders);
        if rec.diagonal_up {
            style.diagonal_up = Some(true);
        }
        if rec.diagonal_down {
            style.diagonal_down = Some(true);
        }
    }
    if let Some(al) = el.child(Some(SPREADSHEETML), "alignment") {
        style.horizontal = al.attr("horizontal").map(str::to_owned);
        style.vertical = al.attr("vertical").map(str::to_owned);
        style.wrap = parse_opt_bool(al.attr("wrapText"));
        style.shrink_to_fit = parse_opt_bool(al.attr("shrinkToFit"));
        style.indent = al.attr("indent").and_then(|s| s.parse::<u32>().ok());
        style.reading_order = al.attr("readingOrder").and_then(|s| s.parse::<u32>().ok());
        style.rotation = al
            .attr("textRotation")
            .and_then(|s| s.parse::<u32>().ok())
            .map(ooxml_to_signed_rotation);
    }
    if let Some(pr) = el.child(Some(SPREADSHEETML), "protection") {
        style.locked = parse_opt_bool(pr.attr("locked"));
        style.hidden = parse_opt_bool(pr.attr("hidden"));
    }
    style
}

pub(super) fn build_dxf_element(style: &XlsxStyle, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dxf"));
    if let Some(font) = &style.font {
        el.children.push(XmlNode::Element(build_font_element_inner(
            font, s_ns, false, true,
        )));
    }
    if let Some(code) = style.number_format.as_deref().or_else(|| {
        style
            .number_format_id
            .and_then(crate::xlsx::numfmt::builtin_number_format)
    }) {
        let mut nf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "numFmt"));
        nf.set_attr(
            QName::local("numFmtId"),
            style.number_format_id.unwrap_or(164).to_string(),
        );
        nf.set_attr(QName::local("formatCode"), code);
        el.children.push(XmlNode::Element(nf));
    }
    if let Some(fp) = &style.fill_pattern {
        el.children
            .push(XmlNode::Element(build_fill_element(fp, s_ns)));
    } else if let Some(solid) = &style.fill {
        let fill = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: Some("solid".to_owned()),
            foreground: Some(solid.clone()),
            ..XlsxFill::default()
        };
        el.children
            .push(XmlNode::Element(build_fill_element(&fill, s_ns)));
    }
    if style.horizontal.is_some()
        || style.vertical.is_some()
        || style.wrap.is_some()
        || style.shrink_to_fit.is_some()
        || style.rotation.is_some()
        || style.indent.is_some()
        || style.reading_order.is_some()
    {
        let mut al = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "alignment"));
        if let Some(h) = &style.horizontal {
            al.set_attr(QName::local("horizontal"), h);
        }
        if let Some(v) = &style.vertical {
            al.set_attr(QName::local("vertical"), v);
        }
        if let Some(rot) = style.rotation {
            al.set_attr(
                QName::local("textRotation"),
                signed_to_ooxml_rotation(rot).to_string(),
            );
        }
        if let Some(w) = style.wrap {
            al.set_attr(QName::local("wrapText"), if w { "1" } else { "0" });
        }
        if let Some(ind) = style.indent {
            al.set_attr(QName::local("indent"), ind.to_string());
        }
        if let Some(stf) = style.shrink_to_fit {
            al.set_attr(QName::local("shrinkToFit"), if stf { "1" } else { "0" });
        }
        if let Some(ro) = style.reading_order {
            al.set_attr(QName::local("readingOrder"), ro.to_string());
        }
        el.children.push(XmlNode::Element(al));
    }
    if let Some(borders) = &style.borders {
        let rec = BorderRecord {
            borders: borders.clone(),
            diagonal_up: style.diagonal_up.unwrap_or(false),
            diagonal_down: style.diagonal_down.unwrap_or(false),
        };
        el.children
            .push(XmlNode::Element(build_border_element(&rec, s_ns)));
    }
    if style.locked.is_some() || style.hidden.is_some() {
        let mut pr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "protection"));
        if let Some(l) = style.locked {
            pr.set_attr(QName::local("locked"), if l { "1" } else { "0" });
        }
        if let Some(h) = style.hidden {
            pr.set_attr(QName::local("hidden"), if h { "1" } else { "0" });
        }
        el.children.push(XmlNode::Element(pr));
    }
    el
}

fn ooxml_to_signed_rotation(v: u32) -> i32 {
    if v == 255 {
        255
    } else if v > 90 && v <= 180 {
        -(v as i32 - 90)
    } else {
        v as i32
    }
}

fn signed_to_ooxml_rotation(v: i32) -> u32 {
    if v == 255 {
        255
    } else if v < 0 {
        (90 - v) as u32
    } else {
        v as u32
    }
}

fn parse_flag_attr(el: &XmlElement, default_if_absent: bool) -> bool {
    match el.attr("val") {
        None => default_if_absent,
        Some("1" | "true" | "TRUE") => true,
        Some("0" | "false" | "FALSE") => false,
        _ => default_if_absent,
    }
}

fn parse_opt_bool(s: Option<&str>) -> Option<bool> {
    match s? {
        "1" | "true" | "TRUE" => Some(true),
        "0" | "false" | "FALSE" => Some(false),
        _ => None,
    }
}
