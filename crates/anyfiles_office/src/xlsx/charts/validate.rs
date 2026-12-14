use crate::ooxml::ns::DRAWINGML;
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::address::parse_internal_single_cell_ref;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::styles::DEFAULT_INDEXED_COLORS;
use crate::xlsx::types::{XlsxCategoryCache, XlsxChart, XlsxChartAxis, XlsxPointLabel};

/// Validates an [`XlsxChart`] specification before writing.
pub fn validate_chart(chart: &XlsxChart) -> XlsxResult<()> {
    if chart.name.is_empty() {
        return Err(XlsxError::value("chart name cannot be empty"));
    }
    if chart.series.is_empty() {
        return Err(XlsxError::value(format!(
            "chart {:?} must have at least one series",
            chart.name
        )));
    }
    if let Some(si) = chart.style_index
        && !(1..=48).contains(&si)
    {
        return Err(XlsxError::value(format!(
            "chart styleIndex {si} must be in 1..=48"
        )));
    }
    if let Some(hs) = chart.hole_size
        && !(10..=90).contains(&hs)
    {
        return Err(XlsxError::value(format!(
            "doughnut holeSize {hs} must be in 10..=90"
        )));
    }
    if chart.title.is_some() && chart.title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal title and titleRef",
        ));
    }
    if chart.x_title.is_some() && chart.x_title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal xTitle and xTitleRef",
        ));
    }
    if chart.y_title.is_some() && chart.y_title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal yTitle and yTitleRef",
        ));
    }
    if let Some(tr) = &chart.title_ref {
        validate_cell_ref_label(tr, "titleRef")?;
    }
    if let Some(tr) = &chart.x_title_ref {
        validate_cell_ref_label(tr, "xTitleRef")?;
    }
    if let Some(tr) = &chart.y_title_ref {
        validate_cell_ref_label(tr, "yTitleRef")?;
    }

    for (axis, label) in [
        (&chart.x_axis, "xAxis"),
        (&chart.y_axis, "yAxis"),
        (&chart.secondary_x_axis, "secondaryXAxis"),
        (&chart.secondary_y_axis, "secondaryYAxis"),
    ] {
        if let Some(axis) = axis {
            validate_axis_numbers(axis, label)?;
        }
    }

    let is_surface = matches!(chart.chart_type.as_str(), "surface3D" | "contour");
    let valid_types = [
        "area",
        "bar",
        "column",
        "line",
        "pie",
        "doughnut",
        "scatter",
        "bubble",
        "radar",
        "stock",
        "surface3D",
        "contour",
    ];
    if !valid_types.contains(&chart.chart_type.as_str()) {
        return Err(XlsxError::value(format!(
            "unsupported chart type {:?}",
            chart.chart_type
        )));
    }

    for s in &chart.series {
        if s.values.trim().is_empty() {
            return Err(XlsxError::value(
                "chart series values reference is required",
            ));
        }
        if s.name.is_some() && s.name_ref.is_some() {
            return Err(XlsxError::value(
                "chart series cannot specify both literal name and nameRef",
            ));
        }
        if let Some(nr) = &s.name_ref {
            validate_cell_ref_label(nr, "series.nameRef")?;
        }
        if is_surface {
            if s.axis.as_deref() == Some("secondary") {
                return Err(XlsxError::value(format!(
                    "secondary axis is not supported on {} charts",
                    chart.chart_type
                )));
            }
            if let Some(st) = &s.series_type
                && st != &chart.chart_type
            {
                return Err(XlsxError::value(format!(
                    "combination series type {st:?} is not supported on {} charts",
                    chart.chart_type
                )));
            }
        }
        if s.category_cache.is_some() && s.categories.is_none() && s.x_values.is_none() {
            return Err(XlsxError::value(
                "series categoryCache requires a matching categories or xValues reference",
            ));
        }
        if let Some(XlsxCategoryCache::Numbers(nums)) = &s.category_cache {
            for v in nums.iter().flatten() {
                if !v.is_finite() {
                    return Err(XlsxError::value(
                        "series categoryCache numeric points must be finite",
                    ));
                }
            }
        }
        if let Some(vals) = &s.value_cache {
            for v in vals.iter().flatten() {
                if !v.is_finite() {
                    return Err(XlsxError::value(
                        "series valueCache numeric points must be finite",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Rejects non-finite axis numbers: Rust spells infinity `inf`, which is not an XML Schema
/// `double`, so such a value cannot be written to the chart part.
fn validate_axis_numbers(axis: &XlsxChartAxis, label: &str) -> XlsxResult<()> {
    for (value, field) in [
        (axis.min, "min"),
        (axis.max, "max"),
        (axis.major_unit, "majorUnit"),
        (axis.minor_unit, "minorUnit"),
        (axis.log_base, "logBase"),
    ] {
        if let Some(v) = value
            && !v.is_finite()
        {
            return Err(XlsxError::value(format!(
                "chart {label}.{field} {v} must be finite"
            )));
        }
    }
    Ok(())
}

fn validate_cell_ref_label(label: &XlsxPointLabel, field: &str) -> XlsxResult<()> {
    let (sheet, _) = parse_internal_single_cell_ref(&label.cell).map_err(|_| {
        XlsxError::value(format!(
            "{field} cell reference {:?} must be a single sheet-qualified cell",
            label.cell
        ))
    })?;
    if sheet.is_none() {
        return Err(XlsxError::value(format!(
            "{field} cell reference {:?} must include a worksheet name",
            label.cell
        )));
    }
    Ok(())
}

const THEME_SCHEME_NAMES: [&str; 12] = [
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

pub(crate) fn build_drawingml_color(token: &str, a_ns: &str) -> XlsxResult<XmlElement> {
    if let Some(rest) = token.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        let idx: usize = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| XlsxError::value(format!("invalid chart theme color {token:?}")))?;
        let scheme = THEME_SCHEME_NAMES.get(idx).ok_or_else(|| {
            XlsxError::value(format!(
                "chart theme color index {idx} is out of range 0..=11"
            ))
        })?;
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "schemeClr"));
        clr.set_attr(QName::local("val"), *scheme);
        if let Some(tint_s) = parts.next()
            && let Ok(tint) = tint_s.parse::<f64>()
            && tint.is_finite()
            && tint != 0.0
        {
            if tint > 0.0 {
                let lum_mod = ((1.0 - tint) * 100_000.0).round() as i64;
                let lum_off = (tint * 100_000.0).round() as i64;
                let mut m = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumMod"));
                m.set_attr(QName::local("val"), lum_mod.to_string());
                clr.children.push(XmlNode::Element(m));
                let mut o = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumOff"));
                o.set_attr(QName::local("val"), lum_off.to_string());
                clr.children.push(XmlNode::Element(o));
            } else {
                let lum_mod = ((1.0 + tint) * 100_000.0).round() as i64;
                let mut m = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumMod"));
                m.set_attr(QName::local("val"), lum_mod.to_string());
                clr.children.push(XmlNode::Element(m));
            }
        }
        return Ok(clr);
    }

    if let Some(rest) = token.strip_prefix("indexed:") {
        let idx: usize = rest
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid chart indexed color {token:?}")))?;
        let rgb = if let Some(entry) = DEFAULT_INDEXED_COLORS.get(idx) {
            &entry[entry.len().saturating_sub(6)..]
        } else if idx == 64 {
            "000000"
        } else if idx == 65 {
            "FFFFFF"
        } else {
            return Err(XlsxError::value(format!(
                "chart indexed color {idx} is out of standard palette range 0..=65"
            )));
        };
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "srgbClr"));
        clr.set_attr(QName::local("val"), rgb);
        return Ok(clr);
    }

    let hex = token.strip_prefix('#').unwrap_or(token);
    if (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let rgb = &hex[hex.len() - 6..];
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "srgbClr"));
        clr.set_attr(QName::local("val"), rgb.to_ascii_uppercase());
        return Ok(clr);
    }

    Err(XlsxError::value(format!(
        "unsupported chart color token {token:?}"
    )))
}

pub(super) fn parse_solid_fill_color(sf: &XmlElement) -> Option<String> {
    if let Some(srgb) = sf.child(Some(DRAWINGML), "srgbClr")
        && let Some(val) = srgb.attr("val")
    {
        return Some(val.to_owned());
    }
    if let Some(scheme) = sf.child(Some(DRAWINGML), "schemeClr")
        && let Some(val) = scheme.attr("val")
        && let Some(idx) = THEME_SCHEME_NAMES.iter().position(|&n| n == val)
    {
        return Some(format!("theme:{idx}"));
    }
    None
}

/// Reads a DrawingML `a:solidFill` color as a color token, keeping the tint of a theme color that
/// [`build_drawingml_color`] writes as `lumMod` and `lumOff`.
pub(crate) fn parse_drawingml_fill_token(sf: &XmlElement) -> Option<String> {
    let token = parse_solid_fill_color(sf)?;
    let Some(scheme) = sf.child(Some(DRAWINGML), "schemeClr") else {
        return Some(token);
    };
    let val = |name: &str| {
        scheme
            .child(Some(DRAWINGML), name)
            .and_then(|e| e.attr("val"))
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v / 100_000.0)
    };
    let tint = match (val("lumMod"), val("lumOff")) {
        (Some(_), Some(off)) if off > 0.0 => off,
        (Some(m), None) if m < 1.0 => m - 1.0,
        _ => return Some(token),
    };
    Some(format!("{token}:{}", (tint * 1e5).round() / 1e5))
}

pub(super) fn c_elem(local: &str, c_ns: &str) -> XmlElement {
    XmlElement::new(QName::new(Some(c_ns), Some("c"), local))
}

pub(super) fn c_val(local: &str, val: &str, c_ns: &str) -> XmlElement {
    let mut el = c_elem(local, c_ns);
    el.set_attr(QName::local("val"), val);
    el
}

pub(super) fn strip_leading_eq(s: &str) -> &str {
    s.strip_prefix('=').unwrap_or(s)
}
