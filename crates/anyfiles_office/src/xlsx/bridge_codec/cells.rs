use serde_json::{Map, Value as Json, json};

use super::styles::{decode_axis_layout, decode_style, encode_scanned_row_layout, encode_style};
use super::values::{
    decode_run, decode_value_with_policy, encode_run, encode_value, get_bool, get_f64, get_str,
    get_string, get_u32,
};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;

/// Encodes [`XlsxLink`].
pub fn encode_link(l: &XlsxLink) -> Json {
    let mut m = Map::new();
    if let Some(v) = &l.target {
        m.insert("target".into(), json!(v));
    }
    if let Some(v) = &l.location {
        m.insert("location".into(), json!(v));
    }
    if let Some(v) = &l.tooltip {
        m.insert("tooltip".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxLink`].
pub fn decode_link(v: &Json) -> XlsxResult<XlsxLink> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("link must be an object"))?;
    Ok(XlsxLink {
        target: get_string(obj, "target"),
        location: get_string(obj, "location"),
        tooltip: get_string(obj, "tooltip"),
    })
}

/// Encodes [`XlsxNote`].
pub fn encode_note(n: &XlsxNote) -> Json {
    let mut m = Map::new();
    m.insert("author".into(), json!(n.author));
    m.insert("text".into(), json!(n.text));
    if let Some(runs) = &n.runs {
        m.insert(
            "runs".into(),
            json!(runs.iter().map(encode_run).collect::<Vec<_>>()),
        );
    }
    if let Some(v) = n.visible {
        m.insert("visible".into(), json!(v));
    }
    if let Some(b) = &n.box_geom {
        let mut bm = Map::new();
        if let Some(anc) = &b.anchor {
            bm.insert(
                "anchor".into(),
                encode_anchor_spec(&XlsxAnchorSpec::Anchor(Box::new(anc.clone()))),
            );
        }
        if let Some(v) = b.width {
            bm.insert("width".into(), json!(v));
        }
        if let Some(v) = b.height {
            bm.insert("height".into(), json!(v));
        }
        if let Some(v) = &b.margins {
            bm.insert("margins".into(), super::layout::encode_margins(v));
        }
        if let Some(v) = b.locked {
            bm.insert("locked".into(), json!(v));
        }
        if let Some(v) = b.lock_text {
            bm.insert("lockText".into(), json!(v));
        }
        if let Some(v) = &b.positioning {
            bm.insert("positioning".into(), json!(v));
        }
        m.insert("box".into(), Json::Object(bm));
    }
    if let Some(entries) = &n.entries {
        m.insert(
            "entries".into(),
            json!(
                entries
                    .iter()
                    .map(|e| {
                        let mut em = Map::new();
                        em.insert("author".into(), json!(e.author));
                        em.insert("text".into(), json!(e.text));
                        if let Some(rs) = &e.runs {
                            em.insert(
                                "runs".into(),
                                json!(rs.iter().map(encode_run).collect::<Vec<_>>()),
                            );
                        }
                        Json::Object(em)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

/// Decodes [`XlsxNote`].
pub fn decode_note(v: &Json) -> XlsxResult<XlsxNote> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("note must be an object"))?;
    let runs = match obj.get("runs").and_then(Json::as_array) {
        Some(arr) => Some(arr.iter().map(decode_run).collect::<XlsxResult<Vec<_>>>()?),
        None => None,
    };
    let box_geom = match obj.get("box").and_then(Json::as_object) {
        Some(bo) => {
            let anchor = match bo.get("anchor").filter(|x| !x.is_null()) {
                Some(a) => match decode_anchor_spec(a)? {
                    XlsxAnchorSpec::Anchor(anc) => Some(*anc),
                    XlsxAnchorSpec::Range(r) => Some(XlsxAnchor {
                        from: Some(XlsxMarker {
                            cell: Some(r),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                },
                None => None,
            };
            let margins = bo
                .get("margins")
                .and_then(Json::as_object)
                .map(|mo| XlsxMargins {
                    left: get_f64(mo, "left"),
                    right: get_f64(mo, "right"),
                    top: get_f64(mo, "top"),
                    bottom: get_f64(mo, "bottom"),
                    header: get_f64(mo, "header"),
                    footer: get_f64(mo, "footer"),
                });
            Some(XlsxNoteBox {
                anchor,
                width: get_f64(bo, "width"),
                height: get_f64(bo, "height"),
                margins,
                locked: get_bool(bo, "locked"),
                lock_text: get_bool(bo, "lockText"),
                positioning: get_string(bo, "positioning"),
            })
        }
        None => None,
    };
    let entries = match obj.get("entries").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let eo = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("note entry must be an object"))?;
                let eruns = match eo.get("runs").and_then(Json::as_array) {
                    Some(ra) => Some(ra.iter().map(decode_run).collect::<XlsxResult<Vec<_>>>()?),
                    None => None,
                };
                out.push(XlsxNoteEntry {
                    author: get_string(eo, "author").unwrap_or_default(),
                    text: get_string(eo, "text").unwrap_or_default(),
                    runs: eruns,
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxNote {
        author: get_string(obj, "author").unwrap_or_default(),
        text: get_string(obj, "text").unwrap_or_default(),
        runs,
        visible: get_bool(obj, "visible"),
        box_geom,
        entries,
    })
}

/// Encodes [`XlsxMarker`].
pub fn encode_marker(mk: &XlsxMarker) -> Json {
    let mut m = Map::new();
    if let Some(v) = &mk.cell {
        m.insert("cell".into(), json!(v));
    }
    if let Some(v) = mk.x {
        m.insert("x".into(), json!(v));
    }
    if let Some(v) = mk.y {
        m.insert("y".into(), json!(v));
    }
    if let Some(v) = mk.fraction_x {
        m.insert("fractionX".into(), json!(v));
    }
    if let Some(v) = mk.fraction_y {
        m.insert("fractionY".into(), json!(v));
    }
    if let Some(v) = &mk.fraction_metric {
        m.insert("fractionMetric".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxMarker`].
pub fn decode_marker(v: &Json) -> XlsxResult<XlsxMarker> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("anchor marker must be an object"))?;
    Ok(XlsxMarker {
        cell: get_string(obj, "cell"),
        x: get_f64(obj, "x"),
        y: get_f64(obj, "y"),
        fraction_x: get_f64(obj, "fractionX"),
        fraction_y: get_f64(obj, "fractionY"),
        fraction_metric: get_string(obj, "fractionMetric"),
    })
}

/// Encodes [`XlsxAnchorSpec`].
pub fn encode_anchor_spec(a: &XlsxAnchorSpec) -> Json {
    match a {
        XlsxAnchorSpec::Range(r) => json!(r),
        XlsxAnchorSpec::Anchor(anc) => {
            let mut m = Map::new();
            if let Some(v) = &anc.from {
                m.insert("from".into(), encode_marker(v));
            }
            if let Some(v) = &anc.to {
                m.insert("to".into(), encode_marker(v));
            }
            if let Some(v) = anc.x {
                m.insert("x".into(), json!(v));
            }
            if let Some(v) = anc.y {
                m.insert("y".into(), json!(v));
            }
            if let Some(v) = anc.width {
                m.insert("width".into(), json!(v));
            }
            if let Some(v) = anc.height {
                m.insert("height".into(), json!(v));
            }
            if let Some(v) = &anc.positioning {
                m.insert("positioning".into(), json!(v));
            }
            Json::Object(m)
        }
    }
}

/// Decodes [`XlsxAnchorSpec`].
pub fn decode_anchor_spec(v: &Json) -> XlsxResult<XlsxAnchorSpec> {
    if let Some(s) = v.as_str() {
        return Ok(XlsxAnchorSpec::Range(s.to_owned()));
    }
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("anchor must be a range string or anchor object"))?;
    Ok(XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
        from: obj
            .get("from")
            .filter(|x| !x.is_null())
            .map(decode_marker)
            .transpose()?,
        to: obj
            .get("to")
            .filter(|x| !x.is_null())
            .map(decode_marker)
            .transpose()?,
        x: get_f64(obj, "x"),
        y: get_f64(obj, "y"),
        width: get_f64(obj, "width"),
        height: get_f64(obj, "height"),
        positioning: get_string(obj, "positioning"),
    })))
}

// ---------------------------------------------------------------------------
// StoredCell, CellWrite, RowWrite, Row, Record, FormulaGroup

/// Encodes [`XlsxStoredCell`].
pub fn encode_stored_cell(c: &XlsxStoredCell) -> Json {
    let mut m = Map::new();
    m.insert("address".into(), json!(c.address));
    m.insert("index".into(), json!(c.index));
    m.insert("column".into(), json!(c.column));
    m.insert("value".into(), encode_value(&c.value));
    if let Some(fg) = &c.formula_group {
        let mut fm = Map::new();
        fm.insert("master".into(), json!(fg.master));
        fm.insert("range".into(), json!(fg.range));
        fm.insert("kind".into(), json!(fg.kind));
        if let Some(v) = &fg.formula {
            fm.insert("formula".into(), json!(v));
        }
        if let Some(v) = &fg.input1 {
            fm.insert("input1".into(), json!(v));
        }
        if let Some(v) = &fg.input2 {
            fm.insert("input2".into(), json!(v));
        }
        if let Some(v) = fg.row_input {
            fm.insert("rowInput".into(), json!(v));
        }
        if let Some(v) = fg.two_dimensional {
            fm.insert("twoDimensional".into(), json!(v));
        }
        if let Some(v) = fg.deleted1 {
            fm.insert("deleted1".into(), json!(v));
        }
        if let Some(v) = fg.deleted2 {
            fm.insert("deleted2".into(), json!(v));
        }
        m.insert("formulaGroup".into(), Json::Object(fm));
    }
    if let Some(s) = &c.style {
        m.insert("style".into(), encode_style(s));
    }
    if let Some(sn) = &c.style_name {
        m.insert("styleName".into(), json!(sn));
    }
    if let Some(idx) = c.shared_string_index {
        m.insert("sharedStringIndex".into(), json!(idx));
    }
    if let Some(l) = &c.link {
        m.insert("link".into(), encode_link(l));
    }
    if let Some(n) = &c.note {
        m.insert("note".into(), encode_note(n));
    }
    Json::Object(m)
}

/// Decodes [`XlsxCellWrite`].
pub fn decode_cell_write(v: &Json) -> XlsxResult<XlsxCellWrite> {
    decode_cell_write_with_policy(v, false)
}

/// Decodes [`XlsxCellWrite`] with an explicit `round_large_integers` policy.
pub fn decode_cell_write_with_policy(
    v: &Json,
    round_large_integers: bool,
) -> XlsxResult<XlsxCellWrite> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("cell write must be an object"))?;
    let value = match obj.get("value") {
        None => None,
        Some(vv) => Some(decode_value_with_policy(vv, round_large_integers)?),
    };
    Ok(XlsxCellWrite {
        value,
        style: obj
            .get("style")
            .filter(|x| !x.is_null())
            .map(decode_style)
            .transpose()?,
        style_name: get_string(obj, "styleName"),
        link: obj
            .get("link")
            .filter(|x| !x.is_null())
            .map(decode_link)
            .transpose()?,
        note: obj
            .get("note")
            .filter(|x| !x.is_null())
            .map(decode_note)
            .transpose()?,
        skip: get_bool(obj, "skip").unwrap_or(false),
        row_span: get_u32(obj, "rowSpan"),
        column_span: get_u32(obj, "columnSpan"),
        span_borders: get_string(obj, "spanBorders"),
        height: get_f64(obj, "height"),
    })
}

/// Decodes [`XlsxInputCell`].
pub fn decode_input_cell(v: &Json) -> XlsxResult<XlsxInputCell> {
    decode_input_cell_with_policy(v, false)
}

/// Decodes [`XlsxInputCell`] with an explicit `round_large_integers` policy.
pub fn decode_input_cell_with_policy(
    v: &Json,
    round_large_integers: bool,
) -> XlsxResult<XlsxInputCell> {
    if let Some(obj) = v.as_object() {
        match get_str(obj, "$t") {
            Some("skip") => return Ok(XlsxInputCell::Skip),
            Some("cell") => {
                return Ok(XlsxInputCell::Write(Box::new(
                    decode_cell_write_with_policy(v, round_large_integers)?,
                )));
            }
            _ => {}
        }
    }
    Ok(XlsxInputCell::Value(decode_value_with_policy(
        v,
        round_large_integers,
    )?))
}

/// Decodes [`XlsxRowWrite`].
pub fn decode_row_write(v: &Json) -> XlsxResult<XlsxRowWrite> {
    decode_row_write_with_policy(v, false)
}

/// Decodes [`XlsxRowWrite`] with an explicit `round_large_integers` policy.
pub fn decode_row_write_with_policy(
    v: &Json,
    round_large_integers: bool,
) -> XlsxResult<XlsxRowWrite> {
    if let Some(arr) = v.as_array() {
        let mut values = Vec::with_capacity(arr.len());
        for item in arr {
            values.push(decode_input_cell_with_policy(item, round_large_integers)?);
        }
        return Ok(XlsxRowWrite {
            index: None,
            layout: None,
            values,
        });
    }
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("row write must be an array or object"))?;
    let arr = obj
        .get("values")
        .and_then(Json::as_array)
        .ok_or_else(|| XlsxError::value("row write missing values array"))?;
    let mut values = Vec::with_capacity(arr.len());
    for item in arr {
        values.push(decode_input_cell_with_policy(item, round_large_integers)?);
    }
    Ok(XlsxRowWrite {
        index: get_u32(obj, "index"),
        layout: obj
            .get("layout")
            .filter(|x| !x.is_null())
            .map(decode_axis_layout)
            .transpose()?,
        values,
    })
}

/// Encodes [`XlsxRow`].
pub fn encode_row(r: &XlsxRow) -> Json {
    let mut m = Map::new();
    m.insert("index".into(), json!(r.index));
    m.insert("dateSystem".into(), json!(r.date_system.as_str()));
    m.insert(
        "values".into(),
        json!(r.values.iter().map(encode_value).collect::<Vec<_>>()),
    );
    if let Some(cells) = &r.cells {
        m.insert(
            "cells".into(),
            json!(cells.iter().map(encode_stored_cell).collect::<Vec<_>>()),
        );
    }
    if let Some(layout) = &r.layout {
        m.insert("layout".into(), encode_scanned_row_layout(layout));
    }
    Json::Object(m)
}

/// Encodes [`XlsxRecord`].
pub fn encode_record(r: &XlsxRecord) -> Json {
    let mut vals = Map::new();
    for (k, v) in &r.values {
        vals.insert(k.clone(), encode_value(v));
    }
    json!({
        "index": r.index,
        "values": Json::Object(vals),
    })
}

/// Decodes [`XlsxFormulaGroup`].
pub fn decode_formula_group(v: &Json) -> XlsxResult<XlsxFormulaGroup> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("formula group must be an object"))?;
    let range =
        get_string(obj, "range").ok_or_else(|| XlsxError::value("formula group missing range"))?;
    let master = get_string(obj, "master")
        .unwrap_or_else(|| range.split(':').next().unwrap_or(&range).to_owned());
    Ok(XlsxFormulaGroup {
        master,
        range,
        kind: get_string(obj, "kind").unwrap_or_else(|| "shared".to_owned()),
        formula: get_string(obj, "formula"),
        input1: get_string(obj, "input1"),
        input2: get_string(obj, "input2"),
        row_input: get_bool(obj, "rowInput"),
        two_dimensional: get_bool(obj, "twoDimensional"),
        deleted1: get_bool(obj, "deleted1"),
        deleted2: get_bool(obj, "deleted2"),
    })
}
