use serde_json::{Map, Value as Json, json};

use super::values::{get_bool, get_f64, get_i32, get_string, get_u8, get_u32};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;

// ---------------------------------------------------------------------------
// Styles

/// Encodes [`XlsxFont`].
pub fn encode_font(f: &XlsxFont) -> Json {
    let mut m = Map::new();
    if let Some(v) = &f.name {
        m.insert("name".into(), json!(v));
    }
    if let Some(v) = f.size {
        m.insert("size".into(), json!(v));
    }
    if let Some(v) = f.bold {
        m.insert("bold".into(), json!(v));
    }
    if let Some(v) = f.italic {
        m.insert("italic".into(), json!(v));
    }
    if let Some(v) = f.underline {
        m.insert("underline".into(), json!(v));
    }
    if let Some(v) = &f.underline_style {
        m.insert("underlineStyle".into(), json!(v));
    }
    if let Some(v) = f.strike {
        m.insert("strike".into(), json!(v));
    }
    if let Some(v) = &f.color {
        m.insert("color".into(), json!(v));
    }
    if let Some(v) = &f.script {
        m.insert("script".into(), json!(v));
    }
    if let Some(v) = f.family {
        m.insert("family".into(), json!(v));
    }
    if let Some(v) = &f.scheme {
        m.insert("scheme".into(), json!(v));
    }
    if let Some(v) = f.charset {
        m.insert("charset".into(), json!(v));
    }
    if let Some(v) = f.outline {
        m.insert("outline".into(), json!(v));
    }
    if let Some(v) = f.shadow {
        m.insert("shadow".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxFont`].
pub fn decode_font(v: &Json) -> XlsxResult<XlsxFont> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("font must be an object"))?;
    Ok(XlsxFont {
        name: get_string(obj, "name"),
        size: get_f64(obj, "size"),
        bold: get_bool(obj, "bold"),
        italic: get_bool(obj, "italic"),
        underline: get_bool(obj, "underline"),
        underline_style: get_string(obj, "underlineStyle"),
        strike: get_bool(obj, "strike"),
        color: get_string(obj, "color"),
        script: get_string(obj, "script"),
        family: get_u32(obj, "family"),
        scheme: get_string(obj, "scheme"),
        charset: get_u32(obj, "charset"),
        outline: get_bool(obj, "outline"),
        shadow: get_bool(obj, "shadow"),
    })
}

/// Encodes [`XlsxBorder`].
pub fn encode_border(b: &XlsxBorder) -> Json {
    let mut m = Map::new();
    m.insert("style".into(), json!(b.style));
    if let Some(c) = &b.color {
        m.insert("color".into(), json!(c));
    }
    Json::Object(m)
}

/// Decodes [`XlsxBorder`].
pub fn decode_border(v: &Json) -> XlsxResult<XlsxBorder> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("border edge must be an object"))?;
    Ok(XlsxBorder {
        style: get_string(obj, "style").unwrap_or_else(|| "thin".to_owned()),
        color: get_string(obj, "color"),
    })
}

/// Encodes [`XlsxBorders`].
pub fn encode_borders(b: &XlsxBorders) -> Json {
    let mut m = Map::new();
    if let Some(e) = &b.top {
        m.insert("top".into(), encode_border(e));
    }
    if let Some(e) = &b.bottom {
        m.insert("bottom".into(), encode_border(e));
    }
    if let Some(e) = &b.left {
        m.insert("left".into(), encode_border(e));
    }
    if let Some(e) = &b.right {
        m.insert("right".into(), encode_border(e));
    }
    if let Some(e) = &b.diagonal {
        m.insert("diagonal".into(), encode_border(e));
    }
    Json::Object(m)
}

/// Decodes [`XlsxBorders`].
pub fn decode_borders(v: &Json) -> XlsxResult<XlsxBorders> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("borders must be an object"))?;
    Ok(XlsxBorders {
        top: obj
            .get("top")
            .filter(|x| !x.is_null())
            .map(decode_border)
            .transpose()?,
        bottom: obj
            .get("bottom")
            .filter(|x| !x.is_null())
            .map(decode_border)
            .transpose()?,
        left: obj
            .get("left")
            .filter(|x| !x.is_null())
            .map(decode_border)
            .transpose()?,
        right: obj
            .get("right")
            .filter(|x| !x.is_null())
            .map(decode_border)
            .transpose()?,
        diagonal: obj
            .get("diagonal")
            .filter(|x| !x.is_null())
            .map(decode_border)
            .transpose()?,
    })
}

/// Encodes [`XlsxFill`].
pub fn encode_fill(f: &XlsxFill) -> Json {
    let mut m = Map::new();
    if let Some(v) = &f.fill_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &f.pattern {
        m.insert("pattern".into(), json!(v));
    }
    if let Some(v) = &f.foreground {
        m.insert("foreground".into(), json!(v));
    }
    if let Some(v) = &f.background {
        m.insert("background".into(), json!(v));
    }
    if let Some(v) = &f.gradient {
        m.insert("gradient".into(), json!(v));
    }
    if let Some(v) = f.degree {
        m.insert("degree".into(), json!(v));
    }
    if let Some(v) = f.left {
        m.insert("left".into(), json!(v));
    }
    if let Some(v) = f.top {
        m.insert("top".into(), json!(v));
    }
    if let Some(v) = f.right {
        m.insert("right".into(), json!(v));
    }
    if let Some(v) = f.bottom {
        m.insert("bottom".into(), json!(v));
    }
    if let Some(stops) = &f.stops {
        m.insert(
            "stops".into(),
            json!(
                stops
                    .iter()
                    .map(|s| json!({"position": s.position, "color": s.color}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

/// Decodes [`XlsxFill`].
pub fn decode_fill(v: &Json) -> XlsxResult<XlsxFill> {
    if let Some(color) = v.as_str() {
        return Ok(XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: Some("solid".to_owned()),
            foreground: Some(color.to_owned()),
            ..Default::default()
        });
    }
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("fill must be a color string or object"))?;
    let stops = match obj.get("stops").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let so = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("gradient stop must be an object"))?;
                out.push(XlsxStop {
                    position: get_f64(so, "position").unwrap_or(0.0),
                    color: get_string(so, "color").unwrap_or_default(),
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxFill {
        fill_type: get_string(obj, "type"),
        pattern: get_string(obj, "pattern"),
        foreground: get_string(obj, "foreground"),
        background: get_string(obj, "background"),
        gradient: get_string(obj, "gradient"),
        degree: get_f64(obj, "degree"),
        left: get_f64(obj, "left"),
        top: get_f64(obj, "top"),
        right: get_f64(obj, "right"),
        bottom: get_f64(obj, "bottom"),
        stops,
    })
}

/// Encodes [`XlsxStyle`].
pub fn encode_style(s: &XlsxStyle) -> Json {
    let mut m = Map::new();
    if let Some(v) = &s.number_format {
        m.insert("numberFormat".into(), json!(v));
    }
    if let Some(v) = s.number_format_id {
        m.insert("numberFormatId".into(), json!(v));
    }
    if let Some(v) = &s.font {
        m.insert("font".into(), encode_font(v));
    }
    if let Some(v) = &s.fill {
        m.insert("fill".into(), json!(v));
    }
    if let Some(v) = &s.fill_pattern {
        m.insert("fillPattern".into(), encode_fill(v));
    }
    if let Some(v) = &s.borders {
        m.insert("borders".into(), encode_borders(v));
    }
    if let Some(v) = s.diagonal_up {
        m.insert("diagonalUp".into(), json!(v));
    }
    if let Some(v) = s.diagonal_down {
        m.insert("diagonalDown".into(), json!(v));
    }
    if let Some(v) = &s.horizontal {
        m.insert("horizontal".into(), json!(v));
    }
    if let Some(v) = &s.vertical {
        m.insert("vertical".into(), json!(v));
    }
    if let Some(v) = s.wrap {
        m.insert("wrap".into(), json!(v));
    }
    if let Some(v) = s.indent {
        m.insert("indent".into(), json!(v));
    }
    if let Some(v) = s.rotation {
        m.insert("rotation".into(), json!(v));
    }
    if let Some(v) = s.shrink_to_fit {
        m.insert("shrinkToFit".into(), json!(v));
    }
    if let Some(v) = s.reading_order {
        m.insert("readingOrder".into(), json!(v));
    }
    if let Some(v) = s.locked {
        m.insert("locked".into(), json!(v));
    }
    if let Some(v) = s.hidden {
        m.insert("hidden".into(), json!(v));
    }
    if let Some(v) = s.quote_prefix {
        m.insert("quotePrefix".into(), json!(v));
    }
    if let Some(v) = s.checkbox {
        m.insert("checkbox".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxStyle`].
pub fn decode_style(v: &Json) -> XlsxResult<XlsxStyle> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("style must be an object"))?;
    let (fill, mut fill_pattern) = match obj.get("fill") {
        None | Some(Json::Null) => (None, None),
        Some(Json::String(c)) => (Some(c.clone()), None),
        Some(other) => (None, Some(decode_fill(other)?)),
    };
    if let Some(fp) = obj.get("fillPattern").filter(|x| !x.is_null()) {
        fill_pattern = Some(decode_fill(fp)?);
    }
    let borders = match obj.get("borders") {
        Some(b) if !b.is_null() => Some(decode_borders(b)?),
        _ => None,
    };
    let font = match obj.get("font") {
        Some(f) if !f.is_null() => Some(decode_font(f)?),
        _ => None,
    };
    let reading_order = obj.get("readingOrder").and_then(|ro| match ro {
        Json::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
        Json::String(s) => match s.as_str() {
            "context" => Some(0),
            "leftToRight" | "ltr" => Some(1),
            "rightToLeft" | "rtl" => Some(2),
            _ => s.parse().ok(),
        },
        _ => None,
    });
    Ok(XlsxStyle {
        number_format: get_string(obj, "numberFormat"),
        number_format_id: get_u32(obj, "numberFormatId"),
        font,
        fill,
        fill_pattern,
        borders,
        diagonal_up: get_bool(obj, "diagonalUp"),
        diagonal_down: get_bool(obj, "diagonalDown"),
        horizontal: get_string(obj, "horizontal"),
        vertical: get_string(obj, "vertical"),
        wrap: get_bool(obj, "wrap"),
        indent: get_u32(obj, "indent"),
        rotation: get_i32(obj, "rotation"),
        shrink_to_fit: get_bool(obj, "shrinkToFit"),
        reading_order,
        locked: get_bool(obj, "locked"),
        hidden: get_bool(obj, "hidden"),
        quote_prefix: get_bool(obj, "quotePrefix"),
        checkbox: get_bool(obj, "checkbox"),
    })
}

// ---------------------------------------------------------------------------
// Axis, Links, Notes, Anchors, Margins

/// Encodes [`XlsxAxisLayout`].
pub fn encode_axis_layout(a: &XlsxAxisLayout) -> Json {
    let mut m = Map::new();
    if let Some(v) = a.size {
        m.insert("size".into(), json!(v));
    }
    if let Some(v) = a.pixels {
        m.insert("pixels".into(), json!(v));
    }
    if let Some(v) = a.hidden {
        m.insert("hidden".into(), json!(v));
    }
    if let Some(v) = a.outline_level {
        m.insert("outlineLevel".into(), json!(v));
    }
    if let Some(v) = a.collapsed {
        m.insert("collapsed".into(), json!(v));
    }
    if let Some(v) = &a.style {
        m.insert("style".into(), encode_style(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxAxisLayout`].
pub fn decode_axis_layout(v: &Json) -> XlsxResult<XlsxAxisLayout> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("axis layout must be an object"))?;
    Ok(XlsxAxisLayout {
        size: get_f64(obj, "size"),
        pixels: get_f64(obj, "pixels"),
        hidden: get_bool(obj, "hidden"),
        outline_level: get_u8(obj, "outlineLevel"),
        collapsed: get_bool(obj, "collapsed"),
        style: obj
            .get("style")
            .filter(|x| !x.is_null())
            .map(decode_style)
            .transpose()?,
    })
}

/// Encodes [`XlsxScannedRowLayout`].
pub fn encode_scanned_row_layout(a: &XlsxScannedRowLayout) -> Json {
    let mut m = Map::new();
    m.insert("hidden".into(), json!(a.hidden));
    if let Some(v) = a.size {
        m.insert("size".into(), json!(v));
    }
    if let Some(v) = a.pixels {
        m.insert("pixels".into(), json!(v));
    }
    if let Some(v) = a.outline_level {
        m.insert("outlineLevel".into(), json!(v));
    }
    if let Some(v) = a.collapsed {
        m.insert("collapsed".into(), json!(v));
    }
    if let Some(v) = &a.style {
        m.insert("style".into(), encode_style(v));
    }
    Json::Object(m)
}
