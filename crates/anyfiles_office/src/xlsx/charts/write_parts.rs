use super::validate::{build_drawingml_color, c_elem, c_val, strip_leading_eq};
use super::write::CellDisplayResolver;
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::address::split_sheet_qualified_ref;
use crate::xlsx::error::XlsxResult;
use crate::xlsx::styles::normalize_color_token;
use crate::xlsx::types::{XlsxChartAxis, XlsxChartMarker, XlsxPointLabel};

#[allow(clippy::too_many_arguments)]
pub(super) fn build_axis_element(
    kind: &str,
    ax_id: u32,
    cross_ax: u32,
    pos: &str,
    cfg: Option<&XlsxChartAxis>,
    literal_title: Option<&str>,
    title_ref: Option<&XlsxPointLabel>,
    delete_axis: bool,
    c_ns: &str,
    a_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let tag = match kind {
        "date" => "dateAx",
        "value" => "valAx",
        "series" => "serAx",
        _ => "catAx",
    };
    let mut ax = c_elem(tag, c_ns);
    ax.children
        .push(XmlNode::Element(c_val("axId", &ax_id.to_string(), c_ns)));

    let mut scaling = c_elem("scaling", c_ns);
    let orient = if cfg.and_then(|c| c.reverse).unwrap_or(false) {
        "maxMin"
    } else {
        "minMax"
    };
    scaling
        .children
        .push(XmlNode::Element(c_val("orientation", orient, c_ns)));
    if let Some(lb) = cfg.and_then(|c| c.log_base) {
        scaling
            .children
            .push(XmlNode::Element(c_val("logBase", &lb.to_string(), c_ns)));
    }
    if let Some(max) = cfg.and_then(|c| c.max) {
        scaling
            .children
            .push(XmlNode::Element(c_val("max", &max.to_string(), c_ns)));
    }
    if let Some(min) = cfg.and_then(|c| c.min) {
        scaling
            .children
            .push(XmlNode::Element(c_val("min", &min.to_string(), c_ns)));
    }
    ax.children.push(XmlNode::Element(scaling));

    ax.children.push(XmlNode::Element(c_val(
        "delete",
        if delete_axis { "1" } else { "0" },
        c_ns,
    )));
    ax.children
        .push(XmlNode::Element(c_val("axPos", pos, c_ns)));

    // Axis title
    let eff_title = literal_title.or_else(|| cfg.and_then(|c| c.title.as_deref()));
    if let Some(tref) = title_ref {
        ax.children
            .push(XmlNode::Element(build_ref_title(tref, c_ns, resolver)));
    } else if let Some(t) = eff_title {
        ax.children
            .push(XmlNode::Element(build_literal_title(t, c_ns, a_ns)));
    }

    if let Some(nf) = cfg.and_then(|c| c.number_format.as_deref()) {
        let mut n = c_elem("numFmt", c_ns);
        n.set_attr(QName::local("formatCode"), nf);
        n.set_attr(QName::local("sourceLinked"), "0");
        ax.children.push(XmlNode::Element(n));
    }

    ax.children.push(XmlNode::Element(c_val(
        "crossAx",
        &cross_ax.to_string(),
        c_ns,
    )));

    if kind == "date" {
        if let Some(btu) = cfg.and_then(|c| c.base_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("baseTimeUnit", btu, c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.major_unit) {
            ax.children
                .push(XmlNode::Element(c_val("majorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mtu) = cfg.and_then(|c| c.major_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("majorTimeUnit", mtu, c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.minor_unit) {
            ax.children
                .push(XmlNode::Element(c_val("minorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mtu) = cfg.and_then(|c| c.minor_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("minorTimeUnit", mtu, c_ns)));
        }
    } else if kind == "value" {
        if let Some(mu) = cfg.and_then(|c| c.major_unit) {
            ax.children
                .push(XmlNode::Element(c_val("majorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.minor_unit) {
            ax.children
                .push(XmlNode::Element(c_val("minorUnit", &mu.to_string(), c_ns)));
        }
    }

    ax
}

pub(super) fn build_literal_title(text: &str, c_ns: &str, a_ns: &str) -> XmlElement {
    let mut title = c_elem("title", c_ns);
    let mut tx = c_elem("tx", c_ns);
    let mut rich = c_elem("rich", c_ns);
    rich.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "bodyPr",
        ))));
    rich.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "lstStyle",
        ))));
    let mut p = XmlElement::new(QName::new(Some(a_ns), Some("a"), "p"));
    let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
    let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
    t.set_text(text);
    r.children.push(XmlNode::Element(t));
    p.children.push(XmlNode::Element(r));
    rich.children.push(XmlNode::Element(p));
    tx.children.push(XmlNode::Element(rich));
    title.children.push(XmlNode::Element(tx));
    title
}

pub(super) fn build_ref_title(
    label: &XlsxPointLabel,
    c_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let mut title = c_elem("title", c_ns);
    let mut tx = c_elem("tx", c_ns);
    tx.children.push(XmlNode::Element(build_str_ref_single(
        label, c_ns, resolver,
    )));
    title.children.push(XmlNode::Element(tx));
    title
}

pub(super) fn build_str_ref_single(
    label: &XlsxPointLabel,
    c_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let f_str = strip_leading_eq(&label.cell);
    let cached_text = label.cached.clone().or_else(|| {
        let res = resolver?;
        let (sheet, local) = split_sheet_qualified_ref(f_str)?;
        res(&sheet, local)
    });
    let mut sref = c_elem("strRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(f_str);
    sref.children.push(XmlNode::Element(f));
    if let Some(text) = cached_text {
        let mut cache = c_elem("strCache", c_ns);
        cache
            .children
            .push(XmlNode::Element(c_val("ptCount", "1", c_ns)));
        let mut pt = c_elem("pt", c_ns);
        pt.set_attr(QName::local("idx"), "0");
        let mut v = c_elem("v", c_ns);
        v.set_text(text);
        pt.children.push(XmlNode::Element(v));
        cache.children.push(XmlNode::Element(pt));
        sref.children.push(XmlNode::Element(cache));
    }
    sref
}

pub(super) fn build_str_ref_cache(
    formula: &str,
    cache: Option<&[Option<String>]>,
    c_ns: &str,
) -> XmlElement {
    let mut sref = c_elem("strRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(formula);
    sref.children.push(XmlNode::Element(f));
    if let Some(items) = cache {
        let mut sc = c_elem("strCache", c_ns);
        sc.children.push(XmlNode::Element(c_val(
            "ptCount",
            &items.len().to_string(),
            c_ns,
        )));
        for (i, item) in items.iter().enumerate() {
            if let Some(text) = item {
                let mut pt = c_elem("pt", c_ns);
                pt.set_attr(QName::local("idx"), i.to_string());
                let mut v = c_elem("v", c_ns);
                v.set_text(text.as_str());
                pt.children.push(XmlNode::Element(v));
                sc.children.push(XmlNode::Element(pt));
            }
        }
        sref.children.push(XmlNode::Element(sc));
    }
    sref
}

pub(super) fn build_num_ref(
    formula: &str,
    cache: Option<&[Option<f64>]>,
    c_ns: &str,
) -> XmlElement {
    let mut nref = c_elem("numRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(formula);
    nref.children.push(XmlNode::Element(f));
    if let Some(items) = cache {
        let mut nc = c_elem("numCache", c_ns);
        let mut fc = c_elem("formatCode", c_ns);
        fc.set_text("General");
        nc.children.push(XmlNode::Element(fc));
        nc.children.push(XmlNode::Element(c_val(
            "ptCount",
            &items.len().to_string(),
            c_ns,
        )));
        for (i, item) in items.iter().enumerate() {
            if let Some(val) = item {
                let mut pt = c_elem("pt", c_ns);
                pt.set_attr(QName::local("idx"), i.to_string());
                let mut v = c_elem("v", c_ns);
                v.set_text(val.to_string());
                pt.children.push(XmlNode::Element(v));
                nc.children.push(XmlNode::Element(pt));
            }
        }
        nref.children.push(XmlNode::Element(nc));
    }
    nref
}

pub(super) fn build_marker_element(
    m: &XlsxChartMarker,
    c_ns: &str,
    a_ns: &str,
) -> XlsxResult<XmlElement> {
    let mut el = c_elem("marker", c_ns);
    el.children
        .push(XmlNode::Element(c_val("symbol", &m.symbol, c_ns)));
    if let Some(sz) = m.size {
        el.children
            .push(XmlNode::Element(c_val("size", &sz.to_string(), c_ns)));
    }
    if m.fill.is_some() || m.border.is_some() {
        let f = m.fill.as_deref().map(normalize_color_token).transpose()?;
        let b = m.border.as_deref().map(normalize_color_token).transpose()?;
        el.children.push(XmlNode::Element(build_sp_pr(
            f.as_deref(),
            b.as_deref(),
            c_ns,
            a_ns,
        )?));
    }
    Ok(el)
}

pub(super) fn build_sp_pr(
    fill_token: Option<&str>,
    border_token: Option<&str>,
    c_ns: &str,
    a_ns: &str,
) -> XlsxResult<XmlElement> {
    let mut sp = c_elem("spPr", c_ns);
    if let Some(tok) = fill_token {
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children
            .push(XmlNode::Element(build_drawingml_color(tok, a_ns)?));
        sp.children.push(XmlNode::Element(sf));
    }
    if let Some(tok) = border_token {
        let mut ln = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ln"));
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children
            .push(XmlNode::Element(build_drawingml_color(tok, a_ns)?));
        ln.children.push(XmlNode::Element(sf));
        sp.children.push(XmlNode::Element(ln));
    }
    Ok(sp)
}
