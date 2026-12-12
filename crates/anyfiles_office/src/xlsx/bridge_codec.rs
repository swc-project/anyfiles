//! Canonical JSON serialization/deserialization between `serde_json::Value` and `xlsx::types`.
//!
//! Shared by both the Node.js (NAPI-RS) and Python (PyO3) bindings so every type, option,
//! projection, coercion, object, and structured error is 100% consistent across runtimes.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Map, Value as Json, json};

use crate::ooxml::{PartName, SpoolMode, Zip64Mode};
use crate::xlsx::address::{CellCoord, LongTextPolicy, SheetCollision};
use crate::xlsx::dates::{
    DateEpochMode, DateSystem, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode,
    PrecisionMode, TemporalKind,
};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorCode, XlsxLimits, XlsxResult};
use crate::xlsx::types::*;
use crate::xlsx::workbook::{ChartSheet, XlsxXmlTarget};
use crate::xlsx::worksheet::Worksheet;

// ---------------------------------------------------------------------------
// Structured Error JSON

/// Encodes an [`XlsxError`] into a structured JSON string so host bindings can reconstruct
/// `XlsxFailure` (Node.js) or `XlsxDataError`/`XlsxLookupError`/`OSError`/`MemoryError` (Python).
pub fn error_to_json(err: &XlsxError) -> String {
    let mut map = Map::new();
    map.insert("code".into(), json!(err.code.as_str()));
    map.insert("message".into(), json!(err.message));
    if let Some(reason) = err.reason {
        map.insert("reason".into(), json!(reason.as_str()));
    }
    if let Some(sheet) = &err.sheet {
        map.insert("sheet".into(), json!(sheet));
    }
    if let Some(addr) = &err.address {
        map.insert("address".into(), json!(addr));
    }
    if let Some(req) = &err.requested {
        match req {
            RequestedKey::Name(s) => {
                map.insert("requested".into(), json!(s));
            }
            RequestedKey::Index(i) => {
                map.insert("requested".into(), json!(i));
            }
        }
    }
    if let Some(avail) = &err.available {
        map.insert("available".into(), json!(avail));
    }
    if err.code == XlsxErrorCode::Io
        && let Some(io) = &err.io
    {
        map.insert("ioKind".into(), json!(format!("{:?}", io.kind())));
        if let Some(code) = io.raw_os_error() {
            map.insert("rawOsError".into(), json!(code));
        }
    }
    Json::Object(map).to_string()
}

// ---------------------------------------------------------------------------
// Primitive helpers

fn get_str<'a>(obj: &'a Map<String, Json>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Json::as_str)
}

fn get_string(obj: &Map<String, Json>, key: &str) -> Option<String> {
    get_str(obj, key).map(str::to_owned)
}

fn get_bool(obj: &Map<String, Json>, key: &str) -> Option<bool> {
    obj.get(key).and_then(Json::as_bool)
}

fn get_f64(obj: &Map<String, Json>, key: &str) -> Option<f64> {
    obj.get(key).and_then(Json::as_f64)
}

fn get_u32(obj: &Map<String, Json>, key: &str) -> Option<u32> {
    obj.get(key)
        .and_then(Json::as_u64)
        .and_then(|v| u32::try_from(v).ok())
}

fn get_i32(obj: &Map<String, Json>, key: &str) -> Option<i32> {
    obj.get(key)
        .and_then(Json::as_i64)
        .and_then(|v| i32::try_from(v).ok())
}

fn get_u64(obj: &Map<String, Json>, key: &str) -> Option<u64> {
    obj.get(key).and_then(Json::as_u64)
}

fn get_u8(obj: &Map<String, Json>, key: &str) -> Option<u8> {
    obj.get(key)
        .and_then(Json::as_u64)
        .and_then(|v| u8::try_from(v).ok())
}

fn get_str_vec(obj: &Map<String, Json>, key: &str) -> Option<Vec<String>> {
    obj.get(key).and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect()
    })
}

fn parse_json(s: &str) -> XlsxResult<Json> {
    serde_json::from_str(s).map_err(|e| XlsxError::value(format!("invalid JSON payload: {e}")))
}

fn decode_b64(s: &str) -> XlsxResult<Vec<u8>> {
    base64_simd::STANDARD
        .decode_to_vec(s.as_bytes())
        .map_err(|e| XlsxError::value(format!("invalid base64 data: {e}")))
}

fn encode_b64(bytes: &[u8]) -> String {
    base64_simd::STANDARD.encode_to_string(bytes)
}

// ---------------------------------------------------------------------------
// Address & Sheet Selector

/// Parses an address JSON (`"A1"` or `[row, col]`).
pub fn decode_coord(val: &Json) -> XlsxResult<CellCoord> {
    match val {
        Json::String(s) => CellCoord::parse_a1(s),
        Json::Array(arr) if arr.len() == 2 => {
            let r = arr[0]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| XlsxError::value("address row must be a positive integer"))?;
            let c = arr[1]
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| XlsxError::value("address column must be a positive integer"))?;
            CellCoord::new(r, c)
        }
        _ => Err(XlsxError::value(
            "address must be an A1 string or [row, column] pair",
        )),
    }
}

/// Parses an address from a JSON string.
pub fn decode_coord_str(s: &str) -> XlsxResult<CellCoord> {
    let v = parse_json(s)?;
    decode_coord(&v)
}

/// Parses a sheet selector (`"Sheet1"` or `0`).
pub fn decode_sheet_selector(val: &Json) -> XlsxResult<SheetSelector> {
    match val {
        Json::String(s) => Ok(SheetSelector::Name(s.clone())),
        Json::Number(n) => {
            let idx = n
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(|| XlsxError::value("sheet index must be a non-negative integer"))?;
            Ok(SheetSelector::Index(idx))
        }
        _ => Err(XlsxError::value("sheet key must be a string or integer")),
    }
}

/// Parses a [`DateSystem`] string (`"1900"` or `"1904"`).
pub fn decode_date_system(s: &str) -> XlsxResult<DateSystem> {
    match s {
        "1900" => Ok(DateSystem::Epoch1900),
        "1904" => Ok(DateSystem::Epoch1904),
        other => Err(XlsxError::value(format!(
            "invalid dateSystem {other:?}; expected '1900' or '1904'"
        ))),
    }
}

/// Parses a [`SheetCollision`] string.
pub fn decode_collision(s: Option<&str>) -> XlsxResult<SheetCollision> {
    match s {
        None | Some("error") => Ok(SheetCollision::Error),
        Some("number") => Ok(SheetCollision::Number),
        Some("appendNumber") => Ok(SheetCollision::AppendNumber),
        Some(other) => Err(XlsxError::value(format!(
            "invalid sheet collision policy {other:?}"
        ))),
    }
}

/// Parses [`XlsxXmlTarget`] from JSON.
pub fn decode_xml_target(s: &str) -> XlsxResult<XlsxXmlTarget> {
    let v = parse_json(s)?;
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("xml target must be an object"))?;
    let part_str =
        get_str(obj, "part").ok_or_else(|| XlsxError::value("xml target missing 'part'"))?;
    Ok(XlsxXmlTarget {
        part: PartName::parse(part_str)?,
        base_path: get_string(obj, "basePath"),
    })
}

/// Encodes [`XlsxXmlTarget`] to JSON.
pub fn encode_xml_target(t: &XlsxXmlTarget) -> Json {
    json!({
        "part": t.part.as_str(),
        "basePath": t.base_path,
    })
}

// ---------------------------------------------------------------------------
// Scalar & Value Encoding / Decoding

/// Encodes an [`XlsxScalar`] to tagged JSON.
pub fn encode_scalar(s: &XlsxScalar) -> Json {
    match s {
        XlsxScalar::Null => Json::Null,
        XlsxScalar::String(v) => Json::String(v.clone()),
        XlsxScalar::Bool(b) => Json::Bool(*b),
        XlsxScalar::Number(n) => {
            if n.is_nan() {
                json!({"$t": "nan"})
            } else if n.is_infinite() {
                if n.is_sign_positive() {
                    json!({"$t": "inf"})
                } else {
                    json!({"$t": "-inf"})
                }
            } else {
                json!(n)
            }
        }
        XlsxScalar::Temporal(t) => json!({
            "$t": "temporal",
            "kind": t.kind.as_str(),
            "serial": t.serial,
        }),
        XlsxScalar::Error(e) => json!({
            "$t": "error",
            "error": e.error,
        }),
        XlsxScalar::NumberToken(tok) => json!({
            "$t": "numtok",
            "numberText": tok.number_text,
        }),
        XlsxScalar::NativeDateMillis(ms) => json!({
            "$t": "date",
            "ms": ms,
        }),
        XlsxScalar::InvalidNativeDate => json!({"$t": "invalidDate"}),
        XlsxScalar::NativeDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            microsecond,
            kind,
        } => json!({
            "$t": "dt",
            "y": year,
            "m": month,
            "d": day,
            "H": hour,
            "M": minute,
            "S": second,
            "us": microsecond,
            "kind": kind.as_str(),
        }),
        XlsxScalar::NativeDurationMicros(us) => json!({
            "$t": "dur",
            "us": us,
        }),
    }
}

/// Checks whether a JSON integer is representable losslessly as IEEE 754 binary64.
fn json_number_to_f64(n: &serde_json::Number, round_large_integers: bool) -> XlsxResult<f64> {
    if !round_large_integers {
        if let Some(i) = n.as_i64() {
            let u = i.unsigned_abs();
            if u != 0 && (u >> u.trailing_zeros()) >= (1u64 << 53) {
                return Err(XlsxError::value(format!(
                    "integer {i} cannot be represented exactly as an IEEE 754 double (set largeIntegers: \"round\" to allow rounding)"
                )));
            }
        } else if let Some(u) = n.as_u64() {
            if u != 0 && (u >> u.trailing_zeros()) >= (1u64 << 53) {
                return Err(XlsxError::value(format!(
                    "integer {u} cannot be represented exactly as an IEEE 754 double (set largeIntegers: \"round\" to allow rounding)"
                )));
            }
        }
    }
    n.as_f64()
        .ok_or_else(|| XlsxError::value("number out of f64 range"))
}

/// Decodes an [`XlsxScalar`] from tagged JSON using the default `largeIntegers: "reject"` policy.
pub fn decode_scalar(v: &Json) -> XlsxResult<XlsxScalar> {
    decode_scalar_with_policy(v, false)
}

/// Decodes an [`XlsxScalar`] from tagged JSON with an explicit `round_large_integers` policy.
pub fn decode_scalar_with_policy(v: &Json, round_large_integers: bool) -> XlsxResult<XlsxScalar> {
    match v {
        Json::Null => Ok(XlsxScalar::Null),
        Json::Bool(b) => Ok(XlsxScalar::Bool(*b)),
        Json::String(s) => Ok(XlsxScalar::String(s.clone())),
        Json::Number(n) => Ok(XlsxScalar::Number(json_number_to_f64(
            n,
            round_large_integers,
        )?)),
        Json::Object(obj) => match get_str(obj, "$t") {
            Some("nan") => Ok(XlsxScalar::Number(f64::NAN)),
            Some("inf") => Ok(XlsxScalar::Number(f64::INFINITY)),
            Some("-inf") => Ok(XlsxScalar::Number(f64::NEG_INFINITY)),
            Some("temporal") => {
                let kind = TemporalKind::parse(
                    get_str(obj, "kind")
                        .ok_or_else(|| XlsxError::value("temporal missing kind"))?,
                )?;
                let serial = get_f64(obj, "serial")
                    .ok_or_else(|| XlsxError::value("temporal missing finite serial"))?;
                Ok(XlsxScalar::Temporal(XlsxTemporal { kind, serial }))
            }
            Some("error") => {
                let error = get_string(obj, "error")
                    .ok_or_else(|| XlsxError::value("error value missing error string"))?;
                Ok(XlsxScalar::Error(XlsxErrorValue { error }))
            }
            Some("numtok") => {
                let text = get_string(obj, "numberText")
                    .ok_or_else(|| XlsxError::value("numberToken missing numberText"))?;
                Ok(XlsxScalar::NumberToken(XlsxNumberToken::parse(text)?))
            }
            Some("date") => {
                let ms = obj
                    .get("ms")
                    .and_then(Json::as_i64)
                    .ok_or_else(|| XlsxError::value("date missing ms"))?;
                Ok(XlsxScalar::NativeDateMillis(ms))
            }
            Some("invalidDate") => Ok(XlsxScalar::InvalidNativeDate),
            Some("dt") => {
                let kind = TemporalKind::parse(get_str(obj, "kind").unwrap_or("datetime"))?;
                Ok(XlsxScalar::NativeDateTime {
                    year: get_i32(obj, "y").unwrap_or(1900),
                    month: get_u32(obj, "m").unwrap_or(1),
                    day: get_u32(obj, "d").unwrap_or(1),
                    hour: get_u32(obj, "H").unwrap_or(0),
                    minute: get_u32(obj, "M").unwrap_or(0),
                    second: get_u32(obj, "S").unwrap_or(0),
                    microsecond: get_u32(obj, "us").unwrap_or(0),
                    kind,
                })
            }
            Some("dur") => {
                let us = obj
                    .get("us")
                    .and_then(Json::as_i64)
                    .ok_or_else(|| XlsxError::value("duration missing us"))?;
                Ok(XlsxScalar::NativeDurationMicros(us))
            }
            _ => Err(XlsxError::value(format!("unsupported scalar JSON: {v}"))),
        },
        _ => Err(XlsxError::value(format!("unsupported scalar JSON: {v}"))),
    }
}

/// Encodes an [`XlsxValue`] to tagged JSON.
pub fn encode_value(v: &XlsxValue) -> Json {
    match v {
        XlsxValue::Scalar(s) => encode_scalar(s),
        XlsxValue::Formula(f) => {
            let mut m = Map::new();
            m.insert("$t".into(), json!("formula"));
            m.insert("formula".into(), json!(f.formula));
            if let Some(c) = &f.cached {
                m.insert("cached".into(), encode_scalar(c));
            }
            if let Some(r) = &f.range {
                m.insert("range".into(), json!(r));
            }
            if f.kind != XlsxFormulaKind::Normal {
                m.insert("kind".into(), json!(f.kind.as_str()));
            }
            Json::Object(m)
        }
        XlsxValue::RichText(runs) => json!({
            "$t": "rich",
            "runs": runs.iter().map(encode_run).collect::<Vec<_>>(),
        }),
    }
}

/// Decodes an [`XlsxValue`] from tagged JSON.
pub fn decode_value(v: &Json) -> XlsxResult<XlsxValue> {
    decode_value_with_policy(v, false)
}

/// Decodes an [`XlsxValue`] from tagged JSON with an explicit `round_large_integers` policy.
pub fn decode_value_with_policy(v: &Json, round_large_integers: bool) -> XlsxResult<XlsxValue> {
    if let Some(obj) = v.as_object() {
        match get_str(obj, "$t") {
            Some("formula") => {
                let formula = get_string(obj, "formula")
                    .ok_or_else(|| XlsxError::value("formula missing formula string"))?;
                let cached = match obj.get("cached") {
                    None => None,
                    Some(c) => Some(Box::new(decode_scalar_with_policy(
                        c,
                        round_large_integers,
                    )?)),
                };
                let range = get_string(obj, "range");
                let kind = match get_str(obj, "kind") {
                    None => XlsxFormulaKind::Normal,
                    Some(k) => XlsxFormulaKind::parse(k)?,
                };
                return Ok(XlsxValue::Formula(XlsxFormula {
                    formula,
                    cached,
                    range,
                    kind,
                }));
            }
            Some("rich") => {
                let arr = obj
                    .get("runs")
                    .and_then(Json::as_array)
                    .ok_or_else(|| XlsxError::value("rich text missing runs array"))?;
                let mut runs = Vec::with_capacity(arr.len());
                for r in arr {
                    runs.push(decode_run(r)?);
                }
                return Ok(XlsxValue::RichText(runs));
            }
            _ => {}
        }
    }
    Ok(XlsxValue::Scalar(decode_scalar_with_policy(
        v,
        round_large_integers,
    )?))
}

/// Encodes [`XlsxRun`].
pub fn encode_run(r: &XlsxRun) -> Json {
    let mut m = Map::new();
    m.insert("text".into(), json!(r.text));
    if let Some(f) = &r.font {
        m.insert("font".into(), encode_font(f));
    }
    Json::Object(m)
}

/// Decodes [`XlsxRun`].
pub fn decode_run(v: &Json) -> XlsxResult<XlsxRun> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("run must be an object"))?;
    let text = get_string(obj, "text").unwrap_or_default();
    let font = match obj.get("font") {
        Some(f) if !f.is_null() => Some(decode_font(f)?),
        _ => None,
    };
    Ok(XlsxRun { text, font })
}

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

// ---------------------------------------------------------------------------
// Objects (Table, Chart, Image, Rule, TextBox, Sparkline)

/// Encodes [`XlsxFilter`].
pub fn encode_filter(f: &XlsxFilter) -> Json {
    let mut m = Map::new();
    m.insert("range".into(), json!(f.range));
    if let Some(cols) = &f.columns {
        m.insert(
            "columns".into(),
            json!(cols.iter().map(encode_filter_column).collect::<Vec<_>>()),
        );
    }
    if let Some(sort) = &f.sort {
        m.insert(
            "sort".into(),
            json!(
                sort.iter()
                    .map(|s| {
                        let mut sm = Map::new();
                        if let Some(c) = s.column {
                            sm.insert("column".into(), json!(c));
                        }
                        if let Some(d) = s.descending {
                            sm.insert("descending".into(), json!(d));
                        }
                        Json::Object(sm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn encode_filter_column(fc: &XlsxFilterColumn) -> Json {
    let mut m = Map::new();
    if let Some(v) = fc.column {
        m.insert("column".into(), json!(v));
    }
    if let Some(v) = &fc.filter_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &fc.values {
        m.insert("values".into(), json!(v));
    }
    if let Some(v) = &fc.operator {
        m.insert("operator".into(), json!(v));
    }
    if let Some(v) = &fc.value {
        m.insert("value".into(), json!(v));
    }
    if let Some(v) = &fc.second_operator {
        m.insert("secondOperator".into(), json!(v));
    }
    if let Some(v) = &fc.second_value {
        m.insert("secondValue".into(), json!(v));
    }
    if let Some(v) = &fc.join {
        m.insert("join".into(), json!(v));
    }
    if let Some(v) = fc.blank {
        m.insert("blank".into(), json!(v));
    }
    if let Some(dgs) = &fc.date_groups {
        m.insert(
            "dateGroups".into(),
            json!(
                dgs.iter()
                    .map(|d| {
                        let mut dm = Map::new();
                        dm.insert("unit".into(), json!(d.unit));
                        dm.insert("year".into(), json!(d.year));
                        if let Some(v) = d.month {
                            dm.insert("month".into(), json!(v));
                        }
                        if let Some(v) = d.day {
                            dm.insert("day".into(), json!(v));
                        }
                        if let Some(v) = d.hour {
                            dm.insert("hour".into(), json!(v));
                        }
                        if let Some(v) = d.minute {
                            dm.insert("minute".into(), json!(v));
                        }
                        if let Some(v) = d.second {
                            dm.insert("second".into(), json!(v));
                        }
                        Json::Object(dm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

/// Decodes [`XlsxFilter`].
pub fn decode_filter(v: &Json) -> XlsxResult<XlsxFilter> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("filter must be an object"))?;
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("filter column must be an object"))?;
                let val_str = |k: &str| {
                    co.get(k).and_then(|x| match x {
                        Json::String(s) => Some(s.clone()),
                        Json::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                };
                let date_groups = match co.get("dateGroups").and_then(Json::as_array) {
                    Some(darr) => {
                        let mut dout = Vec::with_capacity(darr.len());
                        for di in darr {
                            let dob = di
                                .as_object()
                                .ok_or_else(|| XlsxError::value("dateGroup must be an object"))?;
                            dout.push(XlsxDateGroup {
                                unit: get_string(dob, "unit").unwrap_or_else(|| "day".to_owned()),
                                year: get_i32(dob, "year").unwrap_or(2000),
                                month: get_u32(dob, "month"),
                                day: get_u32(dob, "day"),
                                hour: get_u32(dob, "hour"),
                                minute: get_u32(dob, "minute"),
                                second: get_u32(dob, "second"),
                            });
                        }
                        Some(dout)
                    }
                    None => None,
                };
                out.push(XlsxFilterColumn {
                    column: get_u32(co, "column"),
                    filter_type: get_string(co, "type"),
                    values: get_str_vec(co, "values"),
                    operator: get_string(co, "operator"),
                    value: val_str("value"),
                    second_operator: get_string(co, "secondOperator"),
                    second_value: val_str("secondValue"),
                    join: get_string(co, "join"),
                    blank: get_bool(co, "blank"),
                    date_groups,
                });
            }
            Some(out)
        }
        None => None,
    };
    let sort = obj.get("sort").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(Json::as_object)
            .map(|so| XlsxSortKey {
                column: get_u32(so, "column"),
                descending: get_bool(so, "descending"),
            })
            .collect()
    });
    Ok(XlsxFilter {
        range: get_string(obj, "range").ok_or_else(|| XlsxError::value("filter missing range"))?,
        columns,
        sort,
    })
}

fn encode_point_label(lb: &XlsxPointLabel) -> Json {
    let mut m = Map::new();
    m.insert("cell".into(), json!(lb.cell));
    if let Some(v) = &lb.cached {
        m.insert("cached".into(), json!(v));
    }
    if let Some(v) = &lb.position {
        m.insert("position".into(), json!(v));
    }
    Json::Object(m)
}

fn decode_point_label(v: &Json) -> XlsxResult<XlsxPointLabel> {
    if let Some(s) = v.as_str() {
        return Ok(XlsxPointLabel {
            cell: s.to_owned(),
            cached: None,
            position: None,
        });
    }
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("point label must be a string or object"))?;
    Ok(XlsxPointLabel {
        cell: get_string(obj, "cell")
            .ok_or_else(|| XlsxError::value("point label missing cell"))?,
        cached: get_string(obj, "cached"),
        position: get_string(obj, "position"),
    })
}

/// Encodes [`XlsxChart`].
pub fn encode_chart(c: &XlsxChart) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("chart"));
    m.insert("name".into(), json!(c.name));
    m.insert("type".into(), json!(c.chart_type));
    m.insert("anchor".into(), encode_anchor_spec(&c.anchor));
    m.insert(
        "series".into(),
        json!(c.series.iter().map(encode_series).collect::<Vec<_>>()),
    );
    if let Some(v) = &c.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &c.title_ref {
        m.insert("titleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.legend {
        m.insert("legend".into(), json!(v));
    }
    if let Some(v) = &c.grouping {
        m.insert("grouping".into(), json!(v));
    }
    if let Some(v) = &c.x_title {
        m.insert("xTitle".into(), json!(v));
    }
    if let Some(v) = &c.x_title_ref {
        m.insert("xTitleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.y_title {
        m.insert("yTitle".into(), json!(v));
    }
    if let Some(v) = &c.y_title_ref {
        m.insert("yTitleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.x_axis {
        m.insert("xAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.y_axis {
        m.insert("yAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.secondary_x_axis {
        m.insert("secondaryXAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.secondary_y_axis {
        m.insert("secondaryYAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.display_blanks {
        m.insert("displayBlanks".into(), json!(v));
    }
    if let Some(v) = c.show_hidden_data {
        m.insert("showHiddenData".into(), json!(v));
    }
    if let Some(v) = c.hole_size {
        m.insert("holeSize".into(), json!(v));
    }
    if let Some(v) = c.wireframe {
        m.insert("wireframe".into(), json!(v));
    }
    if let Some(v) = c.style_index {
        m.insert("styleIndex".into(), json!(v));
    }
    if let Some(dt) = &c.data_table {
        let mut dtm = Map::new();
        if let Some(v) = dt.horizontal {
            dtm.insert("horizontal".into(), json!(v));
        }
        if let Some(v) = dt.vertical {
            dtm.insert("vertical".into(), json!(v));
        }
        if let Some(v) = dt.outline {
            dtm.insert("outline".into(), json!(v));
        }
        if let Some(v) = dt.legend_keys {
            dtm.insert("legendKeys".into(), json!(v));
        }
        m.insert("dataTable".into(), Json::Object(dtm));
    }
    Json::Object(m)
}

fn encode_series(s: &XlsxSeries) -> Json {
    let mut m = Map::new();
    m.insert("values".into(), json!(s.values));
    if let Some(v) = &s.name {
        m.insert("name".into(), json!(v));
    }
    if let Some(v) = &s.name_ref {
        m.insert("nameRef".into(), encode_point_label(v));
    }
    if let Some(v) = &s.categories {
        m.insert("categories".into(), json!(v));
    }
    if let Some(v) = &s.x_values {
        m.insert("xValues".into(), json!(v));
    }
    if let Some(v) = &s.bubble_sizes {
        m.insert("bubbleSizes".into(), json!(v));
    }
    if let Some(v) = &s.axis {
        m.insert("axis".into(), json!(v));
    }
    if let Some(v) = &s.series_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &s.color {
        m.insert("color".into(), json!(v));
    }
    if let Some(l) = &s.labels {
        let mut lm = Map::new();
        if let Some(v) = l.value {
            lm.insert("value".into(), json!(v));
        }
        if let Some(v) = l.percentage {
            lm.insert("percentage".into(), json!(v));
        }
        if let Some(v) = l.category {
            lm.insert("category".into(), json!(v));
        }
        if let Some(v) = l.series {
            lm.insert("series".into(), json!(v));
        }
        if let Some(v) = &l.position {
            lm.insert("position".into(), json!(v));
        }
        if let Some(v) = &l.number_format {
            lm.insert("numberFormat".into(), json!(v));
        }
        m.insert("labels".into(), Json::Object(lm));
    }
    if let Some(tr) = &s.trendline {
        let mut tm = Map::new();
        if let Some(v) = &tr.trend_type {
            tm.insert("type".into(), json!(v));
        }
        if let Some(v) = tr.order {
            tm.insert("order".into(), json!(v));
        }
        if let Some(v) = tr.period {
            tm.insert("period".into(), json!(v));
        }
        m.insert("trendline".into(), Json::Object(tm));
    }
    if let Some(mk) = &s.marker {
        let mut mm = Map::new();
        mm.insert("symbol".into(), json!(mk.symbol));
        if let Some(v) = mk.size {
            mm.insert("size".into(), json!(v));
        }
        if let Some(v) = &mk.fill {
            mm.insert("fill".into(), json!(v));
        }
        if let Some(v) = &mk.border {
            mm.insert("border".into(), json!(v));
        }
        m.insert("marker".into(), Json::Object(mm));
    }
    if let Some(ebs) = &s.error_bars {
        m.insert(
            "errorBars".into(),
            json!(
                ebs.iter()
                    .map(|eb| {
                        let mut em = Map::new();
                        em.insert("axis".into(), json!(eb.axis));
                        em.insert("type".into(), json!(eb.err_type));
                        if let Some(v) = &eb.direction {
                            em.insert("direction".into(), json!(v));
                        }
                        if let Some(v) = eb.value {
                            em.insert("value".into(), json!(v));
                        }
                        if let Some(v) = &eb.plus {
                            em.insert("plus".into(), json!(v));
                        }
                        if let Some(v) = &eb.minus {
                            em.insert("minus".into(), json!(v));
                        }
                        Json::Object(em)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(pts) = &s.points {
        m.insert(
            "points".into(),
            json!(
                pts.iter()
                    .map(|p| {
                        let mut pm = Map::new();
                        pm.insert("index".into(), json!(p.index));
                        if let Some(lb) = &p.label {
                            pm.insert("label".into(), encode_point_label(lb));
                        }
                        if let Some(v) = &p.fill {
                            pm.insert("fill".into(), json!(v));
                        }
                        if let Some(v) = &p.border {
                            pm.insert("border".into(), json!(v));
                        }
                        Json::Object(pm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(cc) = &s.category_cache {
        match cc {
            XlsxCategoryCache::Strings(v) => {
                m.insert("categoryCache".into(), json!(v));
            }
            XlsxCategoryCache::Numbers(v) => {
                m.insert("categoryCache".into(), json!(v));
            }
        }
    }
    if let Some(vc) = &s.value_cache {
        m.insert("valueCache".into(), json!(vc));
    }
    Json::Object(m)
}

fn encode_chart_axis(a: &XlsxChartAxis) -> Json {
    let mut m = Map::new();
    if let Some(v) = &a.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &a.axis_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &a.base_time_unit {
        m.insert("baseTimeUnit".into(), json!(v));
    }
    if let Some(v) = &a.major_time_unit {
        m.insert("majorTimeUnit".into(), json!(v));
    }
    if let Some(v) = &a.minor_time_unit {
        m.insert("minorTimeUnit".into(), json!(v));
    }
    if let Some(v) = a.min {
        m.insert("min".into(), json!(v));
    }
    if let Some(v) = a.max {
        m.insert("max".into(), json!(v));
    }
    if let Some(v) = a.major_unit {
        m.insert("majorUnit".into(), json!(v));
    }
    if let Some(v) = a.minor_unit {
        m.insert("minorUnit".into(), json!(v));
    }
    if let Some(v) = a.log_base {
        m.insert("logBase".into(), json!(v));
    }
    if let Some(v) = a.reverse {
        m.insert("reverse".into(), json!(v));
    }
    if let Some(v) = &a.number_format {
        m.insert("numberFormat".into(), json!(v));
    }
    Json::Object(m)
}

fn decode_chart_axis(v: &Json) -> XlsxResult<XlsxChartAxis> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart axis must be an object"))?;
    Ok(XlsxChartAxis {
        title: get_string(obj, "title"),
        axis_type: get_string(obj, "type"),
        base_time_unit: get_string(obj, "baseTimeUnit").or_else(|| get_string(obj, "baseUnit")),
        major_time_unit: get_string(obj, "majorTimeUnit"),
        minor_time_unit: get_string(obj, "minorTimeUnit"),
        min: get_f64(obj, "min"),
        max: get_f64(obj, "max"),
        major_unit: get_f64(obj, "majorUnit"),
        minor_unit: get_f64(obj, "minorUnit"),
        log_base: get_f64(obj, "logBase"),
        reverse: get_bool(obj, "reverse").or_else(|| get_bool(obj, "reversed")),
        number_format: get_string(obj, "numberFormat"),
    })
}

/// Decodes [`XlsxChart`].
pub fn decode_chart(v: &Json) -> XlsxResult<XlsxChart> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart must be an object"))?;
    let series_arr = obj
        .get("series")
        .and_then(Json::as_array)
        .ok_or_else(|| XlsxError::value("chart missing series array"))?;
    let mut series = Vec::with_capacity(series_arr.len());
    for item in series_arr {
        series.push(decode_series(item)?);
    }
    let anchor = match obj.get("anchor") {
        Some(a) if !a.is_null() => decode_anchor_spec(a)?,
        _ => XlsxAnchorSpec::Range("A1:H15".to_owned()),
    };
    let data_table = match obj.get("dataTable") {
        Some(Json::Bool(true)) => Some(XlsxChartDataTable {
            horizontal: Some(true),
            vertical: Some(true),
            outline: Some(true),
            legend_keys: Some(true),
        }),
        Some(Json::Object(dto)) => Some(XlsxChartDataTable {
            horizontal: get_bool(dto, "horizontal"),
            vertical: get_bool(dto, "vertical"),
            outline: get_bool(dto, "outline"),
            legend_keys: get_bool(dto, "legendKeys"),
        }),
        _ => None,
    };
    Ok(XlsxChart {
        name: get_string(obj, "name").unwrap_or_else(|| "Chart".to_owned()),
        chart_type: get_string(obj, "type")
            .ok_or_else(|| XlsxError::value("chart missing type"))?,
        anchor,
        series,
        title: get_string(obj, "title"),
        title_ref: obj
            .get("titleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        legend: get_string(obj, "legend"),
        grouping: get_string(obj, "grouping"),
        x_title: get_string(obj, "xTitle"),
        x_title_ref: obj
            .get("xTitleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        y_title: get_string(obj, "yTitle"),
        y_title_ref: obj
            .get("yTitleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        x_axis: obj
            .get("xAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        y_axis: obj
            .get("yAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        secondary_x_axis: obj
            .get("secondaryXAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        secondary_y_axis: obj
            .get("secondaryYAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        display_blanks: get_string(obj, "displayBlanks"),
        show_hidden_data: get_bool(obj, "showHiddenData"),
        hole_size: get_u32(obj, "holeSize"),
        wireframe: get_bool(obj, "wireframe"),
        style_index: get_u32(obj, "styleIndex"),
        data_table,
    })
}

fn decode_series(v: &Json) -> XlsxResult<XlsxSeries> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart series must be an object"))?;
    let labels = obj
        .get("labels")
        .and_then(Json::as_object)
        .map(|lo| XlsxLabel {
            value: get_bool(lo, "value").or_else(|| get_bool(lo, "showValue")),
            percentage: get_bool(lo, "percentage").or_else(|| get_bool(lo, "showPercent")),
            category: get_bool(lo, "category").or_else(|| get_bool(lo, "showCategory")),
            series: get_bool(lo, "series").or_else(|| get_bool(lo, "showSeries")),
            position: get_string(lo, "position"),
            number_format: get_string(lo, "numberFormat"),
        });
    let trendline = obj
        .get("trendline")
        .and_then(Json::as_object)
        .map(|to| XlsxTrendline {
            trend_type: get_string(to, "type"),
            order: get_u32(to, "order"),
            period: get_u32(to, "period"),
        });
    let marker = obj
        .get("marker")
        .and_then(Json::as_object)
        .map(|mo| XlsxChartMarker {
            symbol: get_string(mo, "symbol").unwrap_or_else(|| "circle".to_owned()),
            size: get_u32(mo, "size"),
            fill: get_string(mo, "fill"),
            border: get_string(mo, "border"),
        });
    let parse_eb = |eo: &Map<String, Json>| XlsxErrorBars {
        axis: get_string(eo, "axis").unwrap_or_else(|| "y".to_owned()),
        err_type: get_string(eo, "type").unwrap_or_else(|| "fixed".to_owned()),
        direction: get_string(eo, "direction"),
        value: get_f64(eo, "value"),
        plus: get_string(eo, "plus"),
        minus: get_string(eo, "minus"),
    };
    let error_bars = match obj.get("errorBars") {
        Some(Json::Array(arr)) => Some(
            arr.iter()
                .filter_map(Json::as_object)
                .map(parse_eb)
                .collect::<Vec<_>>(),
        ),
        Some(Json::Object(eo)) => Some(vec![parse_eb(eo)]),
        _ => None,
    };
    let points = match obj.get("points").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let po = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("series point must be an object"))?;
                let label = po
                    .get("label")
                    .filter(|x| !x.is_null())
                    .map(decode_point_label)
                    .transpose()?;
                out.push(XlsxSeriesPoint {
                    index: get_u32(po, "index").unwrap_or(0),
                    label,
                    fill: get_string(po, "fill"),
                    border: get_string(po, "border"),
                });
            }
            Some(out)
        }
        None => None,
    };
    let category_cache = match obj.get("categoryCache").and_then(Json::as_array) {
        Some(arr) => {
            let all_nums = arr.iter().all(|x| x.is_number() || x.is_null());
            if all_nums && arr.iter().any(Json::is_number) {
                Some(XlsxCategoryCache::Numbers(
                    arr.iter().map(Json::as_f64).collect(),
                ))
            } else {
                Some(XlsxCategoryCache::Strings(
                    arr.iter()
                        .map(|x| match x {
                            Json::Null => None,
                            Json::String(s) => Some(s.clone()),
                            Json::Number(n) => Some(n.to_string()),
                            other => Some(other.to_string()),
                        })
                        .collect(),
                ))
            }
        }
        None => None,
    };
    let value_cache = obj
        .get("valueCache")
        .and_then(Json::as_array)
        .map(|arr| arr.iter().map(Json::as_f64).collect::<Vec<_>>());
    Ok(XlsxSeries {
        name: get_string(obj, "name"),
        name_ref: obj
            .get("nameRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        values: get_string(obj, "values")
            .ok_or_else(|| XlsxError::value("chart series missing values"))?,
        categories: get_string(obj, "categories"),
        x_values: get_string(obj, "xValues"),
        bubble_sizes: get_string(obj, "bubbleSizes"),
        axis: get_string(obj, "axis"),
        series_type: get_string(obj, "type"),
        color: get_string(obj, "color"),
        labels,
        trendline,
        marker,
        error_bars,
        points,
        category_cache,
        value_cache,
    })
}

/// Encodes [`XlsxChartCache`].
pub fn encode_chart_cache(cc: &XlsxChartCache) -> Json {
    let mut m = Map::new();
    m.insert("name".into(), json!(cc.name));
    if let Some(c) = &cc.categories {
        m.insert(
            "categories".into(),
            json!(c.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    if let Some(v) = &cc.values {
        m.insert(
            "values".into(),
            json!(v.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    if let Some(x) = &cc.x_values {
        m.insert(
            "xValues".into(),
            json!(x.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    Json::Object(m)
}

/// Encodes [`XlsxObject`].
pub fn encode_object(o: &XlsxObject) -> Json {
    match o {
        XlsxObject::Table(t) => encode_table(t),
        XlsxObject::Chart(c) => encode_chart(c),
        XlsxObject::Image(i) => encode_image(i),
        XlsxObject::Rule(r) => encode_rule(r),
        XlsxObject::TextBox(tb) => encode_textbox(tb),
        XlsxObject::Sparkline(sp) => encode_sparkline(sp),
    }
}

fn encode_table(t: &XlsxTable) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("table"));
    m.insert("name".into(), json!(t.name));
    m.insert("range".into(), json!(t.range));
    if let Some(v) = t.totals {
        m.insert("totals".into(), json!(v));
    }
    if let Some(v) = t.header {
        m.insert("header".into(), json!(v));
    }
    if let Some(v) = &t.style {
        m.insert("style".into(), json!(v));
    }
    if let Some(v) = t.filter {
        m.insert("filter".into(), json!(v));
    }
    if let Some(v) = &t.filter_settings {
        m.insert("filterSettings".into(), encode_filter(v));
    }
    if let Some(v) = t.stripes {
        m.insert("stripes".into(), json!(v));
    }
    if let Some(v) = t.row_bands {
        m.insert("rowBands".into(), json!(v));
    }
    if let Some(v) = t.column_bands {
        m.insert("columnBands".into(), json!(v));
    }
    if let Some(v) = t.first_column {
        m.insert("firstColumn".into(), json!(v));
    }
    if let Some(v) = t.last_column {
        m.insert("lastColumn".into(), json!(v));
    }
    m.insert(
        "columns".into(),
        json!(
            t.columns
                .iter()
                .map(|c| {
                    let mut cm = Map::new();
                    cm.insert("name".into(), json!(c.name));
                    if let Some(v) = &c.formula {
                        cm.insert("formula".into(), json!(v));
                    }
                    if let Some(v) = &c.total_function {
                        cm.insert("totalFunction".into(), json!(v));
                    }
                    if let Some(v) = &c.total_label {
                        cm.insert("totalLabel".into(), json!(v));
                    }
                    if let Some(v) = &c.total_formula {
                        cm.insert("totalFormula".into(), json!(v));
                    }
                    if let Some(v) = &c.total_cached {
                        cm.insert("totalCached".into(), encode_scalar(v));
                    }
                    if let Some(v) = c.filter_button {
                        cm.insert("filterButton".into(), json!(v));
                    }
                    if let Some(v) = &c.body_style {
                        cm.insert("bodyStyle".into(), encode_style(v));
                    }
                    Json::Object(cm)
                })
                .collect::<Vec<_>>()
        ),
    );
    Json::Object(m)
}

fn encode_image(i: &XlsxImage) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("image"));
    m.insert("name".into(), json!(i.name));
    m.insert("anchor".into(), encode_anchor_spec(&i.anchor));
    m.insert("dataBase64".into(), json!(encode_b64(&i.data)));
    m.insert("mediaType".into(), json!(i.media_type));
    if let Some(fb) = &i.fallback_png {
        m.insert("fallbackPngBase64".into(), json!(encode_b64(fb)));
    }
    if let Some(v) = &i.alt {
        m.insert("alt".into(), json!(v));
    }
    if let Some(v) = &i.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &i.link {
        m.insert("link".into(), encode_link(v));
    }
    if let Some(v) = &i.placement {
        m.insert("placement".into(), json!(v));
    }
    if let Some(v) = i.decorative {
        m.insert("decorative".into(), json!(v));
    }
    Json::Object(m)
}

fn encode_condition(c: &XlsxCondition) -> Json {
    let mut m = Map::new();
    if let Some(th) = &c.thresholds {
        m.insert(
            "thresholds".into(),
            json!(
                th.iter()
                    .map(|t| {
                        let mut tm = Map::new();
                        tm.insert("type".into(), json!(t.threshold_type));
                        if let Some(v) = &t.value {
                            tm.insert("value".into(), json!(v));
                        }
                        if let Some(v) = &t.color {
                            tm.insert("color".into(), json!(v));
                        }
                        Json::Object(tm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(v) = &c.colors {
        m.insert("colors".into(), json!(v));
    }
    if let Some(v) = &c.icon_set {
        m.insert("iconSet".into(), json!(v));
    }
    if let Some(v) = c.reverse {
        m.insert("reverse".into(), json!(v));
    }
    if let Some(v) = c.icons_only {
        m.insert("iconsOnly".into(), json!(v));
    }
    if let Some(v) = c.show_value {
        m.insert("showValue".into(), json!(v));
    }
    if let Some(v) = &c.bar_color {
        m.insert("barColor".into(), json!(v));
    }
    if let Some(v) = &c.negative_color {
        m.insert("negativeColor".into(), json!(v));
    }
    if let Some(v) = &c.axis_color {
        m.insert("axisColor".into(), json!(v));
    }
    if let Some(v) = &c.axis_position {
        m.insert("axisPosition".into(), json!(v));
    }
    if let Some(v) = &c.border_color {
        m.insert("borderColor".into(), json!(v));
    }
    if let Some(v) = c.bar_border {
        m.insert("barBorder".into(), json!(v));
    }
    if let Some(v) = &c.direction {
        m.insert("direction".into(), json!(v));
    }
    if let Some(v) = c.gradient {
        m.insert("gradient".into(), json!(v));
    }
    if let Some(v) = c.min_length {
        m.insert("minLength".into(), json!(v));
    }
    if let Some(v) = c.max_length {
        m.insert("maxLength".into(), json!(v));
    }
    if let Some(v) = c.rank {
        m.insert("rank".into(), json!(v));
    }
    if let Some(v) = c.percent {
        m.insert("percent".into(), json!(v));
    }
    if let Some(v) = c.bottom {
        m.insert("bottom".into(), json!(v));
    }
    if let Some(v) = &c.text {
        m.insert("text".into(), json!(v));
    }
    if let Some(v) = &c.time_period {
        m.insert("timePeriod".into(), json!(v));
    }
    if let Some(v) = c.above_average {
        m.insert("aboveAverage".into(), json!(v));
    }
    if let Some(v) = c.equal_average {
        m.insert("equalAverage".into(), json!(v));
    }
    if let Some(v) = c.std_dev {
        m.insert("stdDev".into(), json!(v));
    }
    Json::Object(m)
}

fn encode_rule(r: &XlsxRule) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!(r.kind));
    m.insert("name".into(), json!(r.name));
    m.insert("range".into(), json!(r.range));
    m.insert("type".into(), json!(r.rule_type));
    if let Some(v) = &r.operator {
        m.insert("operator".into(), json!(v));
    }
    if !r.formulas.is_empty() {
        m.insert("formulas".into(), json!(r.formulas));
    }
    if let Some(v) = &r.style {
        m.insert("style".into(), encode_style(v));
    }
    if let Some(v) = r.allow_blank {
        m.insert("allowBlank".into(), json!(v));
    }
    if let Some(v) = r.show_dropdown {
        m.insert("showDropdown".into(), json!(v));
    }
    if let Some(v) = r.priority {
        m.insert("priority".into(), json!(v));
    }
    if let Some(v) = r.stop_if_true {
        m.insert("stopIfTrue".into(), json!(v));
    }
    if let Some(v) = &r.prompt_title {
        m.insert("promptTitle".into(), json!(v));
    }
    if let Some(v) = &r.prompt {
        m.insert("prompt".into(), json!(v));
    }
    if let Some(v) = &r.message {
        m.insert("message".into(), json!(v));
    }
    if let Some(v) = &r.error_title {
        m.insert("errorTitle".into(), json!(v));
    }
    if let Some(v) = &r.error_text {
        m.insert("errorText".into(), json!(v));
    }
    if let Some(v) = &r.error_style {
        m.insert("errorStyle".into(), json!(v));
    }
    if let Some(v) = r.show_prompt {
        m.insert("showPrompt".into(), json!(v));
    }
    if let Some(v) = r.show_error {
        m.insert("showError".into(), json!(v));
    }
    if let Some(v) = &r.condition {
        m.insert("condition".into(), encode_condition(v));
    }
    Json::Object(m)
}

fn encode_textbox(tb: &XlsxTextBox) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("textBox"));
    m.insert("name".into(), json!(tb.name));
    m.insert("anchor".into(), encode_anchor_spec(&tb.anchor));
    m.insert("text".into(), json!(tb.text));
    if let Some(v) = &tb.text_ref {
        m.insert("textRef".into(), json!(v));
    }
    if let Some(v) = &tb.link {
        m.insert("link".into(), encode_link(v));
    }
    if let Some(rs) = &tb.runs {
        m.insert(
            "runs".into(),
            json!(rs.iter().map(encode_run).collect::<Vec<_>>()),
        );
    }
    if let Some(v) = &tb.style {
        m.insert("style".into(), encode_style(v));
    }
    Json::Object(m)
}

fn encode_sparkline(sp: &XlsxSparkline) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("sparkline"));
    m.insert("name".into(), json!(sp.name));
    if let Some(v) = &sp.range {
        m.insert("range".into(), json!(v));
    }
    m.insert("targets".into(), json!(sp.targets));
    m.insert("sources".into(), json!(sp.sources));
    if let Some(v) = &sp.sparkline_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &sp.color {
        m.insert("color".into(), json!(v));
    }
    if let Some(v) = &sp.negative_color {
        m.insert("negativeColor".into(), json!(v));
    }
    if let Some(v) = sp.highlight_negative {
        m.insert("highlightNegative".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxObject`] from JSON (with optional out-of-band `binary_data` for images).
pub fn decode_object(v: &Json, binary_data: Option<Vec<u8>>) -> XlsxResult<XlsxObject> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("object must be a JSON object"))?;
    let kind = get_str(obj, "kind").ok_or_else(|| XlsxError::value("object missing kind"))?;
    match kind {
        "table" => {
            let cols = match obj.get("columns").and_then(Json::as_array) {
                Some(arr) => {
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let co = item
                            .as_object()
                            .ok_or_else(|| XlsxError::value("table column must be an object"))?;
                        out.push(XlsxTableColumn {
                            name: get_string(co, "name").unwrap_or_default(),
                            formula: get_string(co, "formula"),
                            total_function: get_string(co, "totalFunction"),
                            total_label: get_string(co, "totalLabel"),
                            total_formula: get_string(co, "totalFormula"),
                            total_cached: co
                                .get("totalCached")
                                .filter(|x| !x.is_null())
                                .map(decode_scalar)
                                .transpose()?,
                            filter_button: get_bool(co, "filterButton"),
                            body_style: co
                                .get("bodyStyle")
                                .filter(|x| !x.is_null())
                                .map(decode_style)
                                .transpose()?,
                        });
                    }
                    out
                }
                None => Vec::new(),
            };
            Ok(XlsxObject::Table(XlsxTable {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("table missing name"))?,
                range: get_string(obj, "range")
                    .ok_or_else(|| XlsxError::value("table missing range"))?,
                totals: get_bool(obj, "totals"),
                header: get_bool(obj, "header"),
                style: get_string(obj, "style"),
                filter: get_bool(obj, "filter"),
                filter_settings: obj
                    .get("filterSettings")
                    .filter(|x| !x.is_null())
                    .map(decode_filter)
                    .transpose()?,
                stripes: get_bool(obj, "stripes"),
                row_bands: get_bool(obj, "rowBands"),
                column_bands: get_bool(obj, "columnBands"),
                first_column: get_bool(obj, "firstColumn"),
                last_column: get_bool(obj, "lastColumn"),
                columns: cols,
            }))
        }
        "chart" => Ok(XlsxObject::Chart(decode_chart(v)?)),
        "image" => {
            let data = if let Some(b) = binary_data {
                b
            } else if let Some(b64) = get_str(obj, "dataBase64") {
                decode_b64(b64)?
            } else {
                return Err(XlsxError::value("image missing data"));
            };
            let fallback_png = match get_str(obj, "fallbackPngBase64") {
                Some(b64) => Some(decode_b64(b64)?),
                None => None,
            };
            let anchor = match obj.get("anchor") {
                Some(a) if !a.is_null() => decode_anchor_spec(a)?,
                _ => XlsxAnchorSpec::Range("A1".to_owned()),
            };
            Ok(XlsxObject::Image(XlsxImage {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("image missing name"))?,
                anchor,
                data,
                media_type: get_string(obj, "mediaType")
                    .ok_or_else(|| XlsxError::value("image missing mediaType"))?,
                fallback_png,
                alt: get_string(obj, "alt"),
                title: get_string(obj, "title"),
                link: obj
                    .get("link")
                    .filter(|x| !x.is_null())
                    .map(decode_link)
                    .transpose()?,
                placement: get_string(obj, "placement"),
                decorative: get_bool(obj, "decorative"),
            }))
        }
        "validation" | "conditionalFormat" => Ok(XlsxObject::Rule(decode_rule(v)?)),
        "textBox" => {
            let runs = match obj.get("runs").and_then(Json::as_array) {
                Some(arr) => Some(arr.iter().map(decode_run).collect::<XlsxResult<Vec<_>>>()?),
                None => None,
            };
            let anchor = match obj.get("anchor") {
                Some(a) if !a.is_null() => decode_anchor_spec(a)?,
                _ => XlsxAnchorSpec::Range("A1:D4".to_owned()),
            };
            Ok(XlsxObject::TextBox(XlsxTextBox {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("textBox missing name"))?,
                anchor,
                text: get_string(obj, "text").unwrap_or_default(),
                text_ref: get_string(obj, "textRef"),
                link: obj
                    .get("link")
                    .filter(|x| !x.is_null())
                    .map(decode_link)
                    .transpose()?,
                runs,
                style: obj
                    .get("style")
                    .filter(|x| !x.is_null())
                    .map(decode_style)
                    .transpose()?,
            }))
        }
        "sparkline" => Ok(XlsxObject::Sparkline(XlsxSparkline {
            name: get_string(obj, "name")
                .ok_or_else(|| XlsxError::value("sparkline missing name"))?,
            range: get_string(obj, "range"),
            targets: get_str_vec(obj, "targets").unwrap_or_default(),
            sources: get_str_vec(obj, "sources").unwrap_or_default(),
            sparkline_type: get_string(obj, "type"),
            color: get_string(obj, "color"),
            negative_color: get_string(obj, "negativeColor"),
            highlight_negative: get_bool(obj, "highlightNegative"),
        })),
        other => Err(XlsxError::value(format!("unknown object kind {other:?}"))),
    }
}

/// Decodes [`XlsxRule`].
pub fn decode_rule(v: &Json) -> XlsxResult<XlsxRule> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("rule must be an object"))?;
    let condition = match obj.get("condition").and_then(Json::as_object) {
        Some(co) => {
            let thresholds = match co.get("thresholds").and_then(Json::as_array) {
                Some(arr) => {
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let to = item
                            .as_object()
                            .ok_or_else(|| XlsxError::value("threshold must be an object"))?;
                        let val_str = to.get("value").and_then(|x| match x {
                            Json::String(s) => Some(s.clone()),
                            Json::Number(n) => Some(n.to_string()),
                            _ => None,
                        });
                        out.push(XlsxThreshold {
                            threshold_type: get_string(to, "type")
                                .unwrap_or_else(|| "min".to_owned()),
                            value: val_str,
                            color: get_string(to, "color"),
                        });
                    }
                    Some(out)
                }
                None => None,
            };
            Some(XlsxCondition {
                thresholds,
                colors: get_str_vec(co, "colors"),
                icon_set: get_string(co, "iconSet"),
                reverse: get_bool(co, "reverse"),
                icons_only: get_bool(co, "iconsOnly"),
                show_value: get_bool(co, "showValue"),
                bar_color: get_string(co, "barColor"),
                negative_color: get_string(co, "negativeColor"),
                axis_color: get_string(co, "axisColor"),
                axis_position: get_string(co, "axisPosition"),
                border_color: get_string(co, "borderColor"),
                bar_border: get_bool(co, "barBorder"),
                direction: get_string(co, "direction"),
                gradient: get_bool(co, "gradient"),
                min_length: get_f64(co, "minLength"),
                max_length: get_f64(co, "maxLength"),
                rank: get_f64(co, "rank"),
                percent: get_bool(co, "percent"),
                bottom: get_bool(co, "bottom"),
                text: get_string(co, "text"),
                time_period: get_string(co, "timePeriod"),
                above_average: get_bool(co, "aboveAverage"),
                equal_average: get_bool(co, "equalAverage"),
                std_dev: get_f64(co, "stdDev"),
            })
        }
        None => None,
    };
    Ok(XlsxRule {
        kind: get_string(obj, "kind").ok_or_else(|| XlsxError::value("rule missing kind"))?,
        name: get_string(obj, "name").ok_or_else(|| XlsxError::value("rule missing name"))?,
        range: get_string(obj, "range").ok_or_else(|| XlsxError::value("rule missing range"))?,
        rule_type: get_string(obj, "type").ok_or_else(|| XlsxError::value("rule missing type"))?,
        operator: get_string(obj, "operator"),
        formulas: get_str_vec(obj, "formulas").unwrap_or_default(),
        style: obj
            .get("style")
            .filter(|x| !x.is_null())
            .map(decode_style)
            .transpose()?,
        allow_blank: get_bool(obj, "allowBlank"),
        show_dropdown: get_bool(obj, "showDropdown"),
        priority: get_u32(obj, "priority"),
        stop_if_true: get_bool(obj, "stopIfTrue"),
        prompt_title: get_string(obj, "promptTitle"),
        prompt: get_string(obj, "prompt"),
        message: get_string(obj, "message"),
        error_title: get_string(obj, "errorTitle"),
        error_text: get_string(obj, "errorText").or_else(|| get_string(obj, "error")),
        error_style: get_string(obj, "errorStyle"),
        show_prompt: get_bool(obj, "showPrompt"),
        show_error: get_bool(obj, "showError"),
        condition,
    })
}

/// Decodes [`XlsxTableEdit`].
pub fn decode_table_edit(v: &Json) -> XlsxResult<XlsxTableEdit> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("table edit must be an object"))?;
    let rows = match obj.get("rows").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for row in arr {
                out.push(decode_row_write(row)?);
            }
            Some(out)
        }
        None => None,
    };
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("table column must be an object"))?;
                out.push(XlsxTableColumn {
                    name: get_string(co, "name").unwrap_or_default(),
                    formula: get_string(co, "formula"),
                    total_function: get_string(co, "totalFunction"),
                    total_label: get_string(co, "totalLabel"),
                    total_formula: get_string(co, "totalFormula"),
                    total_cached: co
                        .get("totalCached")
                        .filter(|x| !x.is_null())
                        .map(decode_scalar)
                        .transpose()?,
                    filter_button: get_bool(co, "filterButton"),
                    body_style: co
                        .get("bodyStyle")
                        .filter(|x| !x.is_null())
                        .map(decode_style)
                        .transpose()?,
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxTableEdit {
        index: get_u32(obj, "index"),
        append: get_bool(obj, "append"),
        delete_count: get_u32(obj, "deleteCount"),
        rows,
        columns,
    })
}

// ---------------------------------------------------------------------------
// Sheet Layout

/// Encodes [`XlsxLayout`].
pub fn encode_layout(l: &XlsxLayout) -> Json {
    let mut m = Map::new();
    if let Some(v) = l.freeze_rows {
        m.insert("freezeRows".into(), json!(v));
    }
    if let Some(v) = l.freeze_columns {
        m.insert("freezeColumns".into(), json!(v));
    }
    if let Some(v) = &l.auto_filter {
        m.insert("autoFilter".into(), json!(v));
    }
    if let Some(v) = &l.filter {
        m.insert("filter".into(), encode_filter(v));
    }
    if let Some(v) = &l.orientation {
        m.insert("orientation".into(), json!(v));
    }
    if let Some(v) = l.paper_size {
        m.insert("paperSize".into(), json!(v));
    }
    if let Some(v) = &l.print_area {
        m.insert("printArea".into(), json!(v));
    }
    if let Some(v) = &l.print_areas {
        m.insert("printAreas".into(), json!(v));
    }
    if let Some(v) = &l.print_area_encoding {
        m.insert("printAreaEncoding".into(), json!(v));
    }
    if let Some(v) = &l.repeat_rows {
        m.insert("repeatRows".into(), json!(v));
    }
    if let Some(v) = &l.repeat_columns {
        m.insert("repeatColumns".into(), json!(v));
    }
    if let Some(v) = l.grid_lines {
        m.insert("gridLines".into(), json!(v));
    }
    if let Some(v) = l.fit_width {
        m.insert("fitWidth".into(), json!(v));
    }
    if let Some(v) = l.fit_height {
        m.insert("fitHeight".into(), json!(v));
    }
    if let Some(v) = l.scale {
        m.insert("scale".into(), json!(v));
    }
    if let Some(v) = l.print_grid_lines {
        m.insert("printGridLines".into(), json!(v));
    }
    if let Some(v) = l.print_headings {
        m.insert("printHeadings".into(), json!(v));
    }
    if let Some(v) = l.black_and_white {
        m.insert("blackAndWhite".into(), json!(v));
    }
    if let Some(v) = l.draft_quality {
        m.insert("draftQuality".into(), json!(v));
    }
    if let Some(v) = l.horizontal_dpi {
        m.insert("horizontalDpi".into(), json!(v));
    }
    if let Some(v) = l.vertical_dpi {
        m.insert("verticalDpi".into(), json!(v));
    }
    if let Some(v) = &l.print_errors {
        m.insert("printErrors".into(), json!(v));
    }
    if let Some(v) = &l.cell_comments {
        m.insert("cellComments".into(), json!(v));
    }
    if let Some(v) = l.first_page_number {
        m.insert("firstPageNumber".into(), json!(v));
    }
    if let Some(v) = &l.page_order {
        m.insert("pageOrder".into(), json!(v));
    }
    if let Some(v) = l.center_horizontal {
        m.insert("centerHorizontal".into(), json!(v));
    }
    if let Some(v) = l.center_vertical {
        m.insert("centerVertical".into(), json!(v));
    }
    if let Some(mg) = &l.margins {
        let mut mm = Map::new();
        if let Some(v) = mg.left {
            mm.insert("left".into(), json!(v));
        }
        if let Some(v) = mg.right {
            mm.insert("right".into(), json!(v));
        }
        if let Some(v) = mg.top {
            mm.insert("top".into(), json!(v));
        }
        if let Some(v) = mg.bottom {
            mm.insert("bottom".into(), json!(v));
        }
        if let Some(v) = mg.header {
            mm.insert("header".into(), json!(v));
        }
        if let Some(v) = mg.footer {
            mm.insert("footer".into(), json!(v));
        }
        m.insert("margins".into(), Json::Object(mm));
    }
    if let Some(h) = &l.headers {
        let mut hm = Map::new();
        if let Some(v) = &h.odd_header {
            hm.insert("oddHeader".into(), json!(v));
        }
        if let Some(v) = &h.odd_footer {
            hm.insert("oddFooter".into(), json!(v));
        }
        if let Some(v) = &h.even_header {
            hm.insert("evenHeader".into(), json!(v));
        }
        if let Some(v) = &h.even_footer {
            hm.insert("evenFooter".into(), json!(v));
        }
        if let Some(v) = &h.first_header {
            hm.insert("firstHeader".into(), json!(v));
        }
        if let Some(v) = &h.first_footer {
            hm.insert("firstFooter".into(), json!(v));
        }
        if let Some(v) = h.different_odd_even {
            hm.insert("differentOddEven".into(), json!(v));
        }
        if let Some(v) = h.different_first {
            hm.insert("differentFirst".into(), json!(v));
        }
        m.insert("headers".into(), Json::Object(hm));
    }
    if let Some(his) = &l.headers_images {
        m.insert(
            "headersImages".into(),
            json!(
                his.iter()
                    .map(|hi| {
                        let mut him = Map::new();
                        him.insert("section".into(), json!(hi.section));
                        him.insert("page".into(), json!(hi.page));
                        him.insert("dataBase64".into(), json!(encode_b64(&hi.data)));
                        him.insert("mediaType".into(), json!(hi.media_type));
                        if let Some(v) = hi.width {
                            him.insert("width".into(), json!(v));
                        }
                        if let Some(v) = hi.height {
                            him.insert("height".into(), json!(v));
                        }
                        Json::Object(him)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(v) = &l.row_breaks {
        m.insert("rowBreaks".into(), json!(v));
    }
    if let Some(v) = &l.column_breaks {
        m.insert("columnBreaks".into(), json!(v));
    }
    if let Some(v) = &l.row_break_spans {
        m.insert("rowBreakSpans".into(), encode_page_breaks(v));
    }
    if let Some(v) = &l.column_break_spans {
        m.insert("columnBreakSpans".into(), encode_page_breaks(v));
    }
    if let Some(v) = &l.tab_color {
        m.insert("tabColor".into(), json!(v));
    }
    if let Some(v) = l.default_row_height {
        m.insert("defaultRowHeight".into(), json!(v));
    }
    if let Some(v) = l.default_rows_hidden {
        m.insert("defaultRowsHidden".into(), json!(v));
    }
    if let Some(v) = l.default_column_width {
        m.insert("defaultColumnWidth".into(), json!(v));
    }
    if let Some(v) = l.summary_below {
        m.insert("summaryBelow".into(), json!(v));
    }
    if let Some(v) = l.summary_right {
        m.insert("summaryRight".into(), json!(v));
    }
    if let Some(v) = &l.default_date_format {
        m.insert("defaultDateFormat".into(), json!(v));
    }
    if let Some(v) = &l.view {
        m.insert("view".into(), encode_view(v));
    }
    if let Some(p_opt) = &l.protection {
        match p_opt {
            None => {
                m.insert("protection".into(), Json::Null);
            }
            Some(p) => {
                m.insert("protection".into(), encode_protection(p));
            }
        }
    }
    if let Some(ies) = &l.ignored_errors {
        m.insert(
            "ignoredErrors".into(),
            json!(
                ies.iter()
                    .map(|e| json!({"range": e.range, "types": e.types}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn encode_page_breaks(pbs: &[XlsxPageBreak]) -> Json {
    json!(
        pbs.iter()
            .map(|pb| {
                let mut m = Map::new();
                m.insert("after".into(), json!(pb.after));
                if let Some(v) = pb.first {
                    m.insert("first".into(), json!(v));
                }
                if let Some(v) = pb.last {
                    m.insert("last".into(), json!(v));
                }
                Json::Object(m)
            })
            .collect::<Vec<_>>()
    )
}

fn decode_page_breaks(arr: &[Json]) -> XlsxResult<Vec<XlsxPageBreak>> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| XlsxError::value("page break must be an object"))?;
        out.push(XlsxPageBreak {
            after: get_u32(obj, "after")
                .ok_or_else(|| XlsxError::value("page break missing after"))?,
            first: get_u32(obj, "first"),
            last: get_u32(obj, "last"),
        });
    }
    Ok(out)
}

fn encode_view(v: &XlsxView) -> Json {
    let mut m = Map::new();
    if let Some(x) = &v.mode {
        m.insert("mode".into(), json!(x));
    }
    if let Some(x) = v.zoom {
        m.insert("zoom".into(), json!(x));
    }
    if let Some(x) = v.normal_zoom {
        m.insert("normalZoom".into(), json!(x));
    }
    if let Some(x) = v.right_to_left {
        m.insert("rightToLeft".into(), json!(x));
    }
    if let Some(x) = v.show_headings {
        m.insert("showHeadings".into(), json!(x));
    }
    if let Some(x) = v.show_ruler {
        m.insert("showRuler".into(), json!(x));
    }
    if let Some(x) = v.show_zeros {
        m.insert("showZeros".into(), json!(x));
    }
    if let Some(x) = &v.top_left {
        m.insert("topLeft".into(), json!(x));
    }
    if let Some(x) = &v.pane_top_left {
        m.insert("paneTopLeft".into(), json!(x));
    }
    if let Some(x) = &v.active_cell {
        m.insert("activeCell".into(), json!(x));
    }
    if let Some(x) = &v.selection {
        m.insert("selection".into(), json!(x));
    }
    if let Some(x) = v.split_x {
        m.insert("splitX".into(), json!(x));
    }
    if let Some(x) = v.split_y {
        m.insert("splitY".into(), json!(x));
    }
    if let Some(x) = &v.active_pane {
        m.insert("activePane".into(), json!(x));
    }
    if let Some(x) = &v.state {
        m.insert("state".into(), json!(x));
    }
    Json::Object(m)
}

fn decode_view(v: &Json) -> XlsxResult<XlsxView> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("view must be an object"))?;
    Ok(XlsxView {
        mode: get_string(obj, "mode"),
        zoom: get_f64(obj, "zoom"),
        normal_zoom: get_f64(obj, "normalZoom"),
        right_to_left: get_bool(obj, "rightToLeft"),
        show_headings: get_bool(obj, "showHeadings"),
        show_ruler: get_bool(obj, "showRuler"),
        show_zeros: get_bool(obj, "showZeros"),
        top_left: get_string(obj, "topLeft"),
        pane_top_left: get_string(obj, "paneTopLeft"),
        active_cell: get_string(obj, "activeCell"),
        selection: get_string(obj, "selection"),
        split_x: get_f64(obj, "splitX"),
        split_y: get_f64(obj, "splitY"),
        active_pane: get_string(obj, "activePane"),
        state: get_string(obj, "state"),
    })
}

fn encode_protection(p: &XlsxProtection) -> Json {
    let mut m = Map::new();
    if let Some(v) = &p.allowed {
        m.insert("allowed".into(), json!(v));
    }
    if let Some(v) = p.spin_count {
        m.insert("spinCount".into(), json!(v));
    }
    if let Some(ers) = &p.editable_ranges {
        m.insert(
            "editableRanges".into(),
            json!(
                ers.iter()
                    .map(|e| json!({"name": e.name, "range": e.range}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn decode_protection(v: &Json) -> XlsxResult<XlsxProtection> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("protection must be an object"))?;
    let editable_ranges = match obj.get("editableRanges").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let eo = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("editableRange must be an object"))?;
                out.push(XlsxEditableRange {
                    name: get_string(eo, "name").unwrap_or_default(),
                    range: get_string(eo, "range").unwrap_or_default(),
                    password: get_string(eo, "password"),
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxProtection {
        password: get_string(obj, "password"),
        hash_algorithm: None,
        hash_value: None,
        salt_value: None,
        spin_count: get_u32(obj, "spinCount"),
        allowed: get_str_vec(obj, "allowed").or_else(|| get_str_vec(obj, "allow")),
        editable_ranges,
    })
}

/// Decodes [`XlsxLayout`].
pub fn decode_layout(v: &Json) -> XlsxResult<XlsxLayout> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("layout must be an object"))?;
    let opt_opt_str = |k: &str| -> Option<Option<String>> {
        obj.get(k).map(|val| val.as_str().map(str::to_owned))
    };
    let margins = obj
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
    let headers = obj
        .get("headers")
        .and_then(Json::as_object)
        .map(|ho| XlsxHeaders {
            odd_header: get_string(ho, "oddHeader"),
            odd_footer: get_string(ho, "oddFooter"),
            even_header: get_string(ho, "evenHeader"),
            even_footer: get_string(ho, "evenFooter"),
            first_header: get_string(ho, "firstHeader"),
            first_footer: get_string(ho, "firstFooter"),
            different_odd_even: get_bool(ho, "differentOddEven"),
            different_first: get_bool(ho, "differentFirst"),
        });
    let headers_images = match obj.get("headersImages").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let ho = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("headerImage must be an object"))?;
                let b64 = get_str(ho, "dataBase64")
                    .ok_or_else(|| XlsxError::value("headerImage missing dataBase64"))?;
                out.push(XlsxHeaderImage {
                    section: get_string(ho, "section").unwrap_or_else(|| "center".to_owned()),
                    page: get_string(ho, "page").unwrap_or_else(|| "oddHeader".to_owned()),
                    data: decode_b64(b64)?,
                    media_type: get_string(ho, "mediaType")
                        .unwrap_or_else(|| "image/png".to_owned()),
                    width: get_f64(ho, "width"),
                    height: get_f64(ho, "height"),
                });
            }
            Some(out)
        }
        None => None,
    };
    let row_breaks = obj.get("rowBreaks").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_u64().and_then(|v| u32::try_from(v).ok()))
            .collect()
    });
    let column_breaks = obj.get("columnBreaks").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_u64().and_then(|v| u32::try_from(v).ok()))
            .collect()
    });
    let row_break_spans = match obj.get("rowBreakSpans").and_then(Json::as_array) {
        Some(arr) => Some(decode_page_breaks(arr)?),
        None => None,
    };
    let column_break_spans = match obj.get("columnBreakSpans").and_then(Json::as_array) {
        Some(arr) => Some(decode_page_breaks(arr)?),
        None => None,
    };
    let protection = match obj.get("protection") {
        None => None,
        Some(Json::Null) => Some(None),
        Some(p) => Some(Some(decode_protection(p)?)),
    };
    let ignored_errors = obj
        .get("ignoredErrors")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_object)
                .map(|eo| XlsxIgnoredError {
                    range: get_string(eo, "range").unwrap_or_default(),
                    types: get_str_vec(eo, "types")
                        .or_else(|| get_str_vec(eo, "errors"))
                        .unwrap_or_default(),
                })
                .collect()
        });
    Ok(XlsxLayout {
        freeze_rows: get_u32(obj, "freezeRows"),
        freeze_columns: get_u32(obj, "freezeColumns"),
        auto_filter: opt_opt_str("autoFilter"),
        filter: obj
            .get("filter")
            .filter(|x| !x.is_null())
            .map(decode_filter)
            .transpose()?,
        orientation: get_string(obj, "orientation"),
        paper_size: get_u32(obj, "paperSize"),
        print_area: opt_opt_str("printArea"),
        print_areas: get_str_vec(obj, "printAreas"),
        print_area_encoding: get_string(obj, "printAreaEncoding"),
        repeat_rows: opt_opt_str("repeatRows"),
        repeat_columns: opt_opt_str("repeatColumns"),
        grid_lines: get_bool(obj, "gridLines"),
        fit_width: get_u32(obj, "fitWidth"),
        fit_height: get_u32(obj, "fitHeight"),
        scale: get_u32(obj, "scale"),
        print_grid_lines: get_bool(obj, "printGridLines"),
        print_headings: get_bool(obj, "printHeadings"),
        black_and_white: get_bool(obj, "blackAndWhite"),
        draft_quality: get_bool(obj, "draftQuality"),
        horizontal_dpi: get_u32(obj, "horizontalDpi"),
        vertical_dpi: get_u32(obj, "verticalDpi"),
        print_errors: get_string(obj, "printErrors"),
        cell_comments: get_string(obj, "cellComments"),
        first_page_number: get_u32(obj, "firstPageNumber"),
        page_order: get_string(obj, "pageOrder"),
        center_horizontal: get_bool(obj, "centerHorizontal"),
        center_vertical: get_bool(obj, "centerVertical"),
        margins,
        headers,
        headers_images,
        row_breaks,
        column_breaks,
        row_break_spans,
        column_break_spans,
        tab_color: get_string(obj, "tabColor"),
        default_row_height: get_f64(obj, "defaultRowHeight"),
        default_rows_hidden: get_bool(obj, "defaultRowsHidden"),
        default_column_width: get_f64(obj, "defaultColumnWidth"),
        summary_below: get_bool(obj, "summaryBelow"),
        summary_right: get_bool(obj, "summaryRight"),
        default_date_format: get_string(obj, "defaultDateFormat"),
        view: obj
            .get("view")
            .filter(|x| !x.is_null())
            .map(decode_view)
            .transpose()?,
        protection,
        ignored_errors,
    })
}

// ---------------------------------------------------------------------------
// Workbook Properties, Views, Calculation, Defined Names, Tabs

/// Encodes [`XlsxTab`].
pub fn encode_tab(t: &XlsxTab) -> Json {
    json!({
        "id": t.id,
        "name": t.name,
        "kind": t.kind,
        "visibility": t.visibility.as_str(),
    })
}

/// Encodes [`XlsxBookView`].
pub fn encode_book_view(v: &XlsxBookView) -> Json {
    let mut m = Map::new();
    if let Some(x) = v.x {
        m.insert("x".into(), json!(x));
    }
    if let Some(x) = v.y {
        m.insert("y".into(), json!(x));
    }
    if let Some(x) = v.width {
        m.insert("width".into(), json!(x));
    }
    if let Some(x) = v.height {
        m.insert("height".into(), json!(x));
    }
    if let Some(x) = v.first_tab {
        m.insert("firstTab".into(), json!(x));
    }
    if let Some(x) = &v.visibility {
        m.insert("visibility".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxBookView`].
pub fn decode_book_view(v: &Json) -> XlsxResult<XlsxBookView> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("book view must be an object"))?;
    Ok(XlsxBookView {
        x: get_i32(obj, "x"),
        y: get_i32(obj, "y"),
        width: get_u32(obj, "width"),
        height: get_u32(obj, "height"),
        first_tab: get_u32(obj, "firstTab"),
        visibility: get_string(obj, "visibility"),
    })
}

/// Encodes [`XlsxCalculation`].
pub fn encode_calculation(c: &XlsxCalculation) -> Json {
    let mut m = Map::new();
    if let Some(x) = &c.mode {
        m.insert("mode".into(), json!(x));
    }
    if let Some(x) = c.full_calc_on_load {
        m.insert("fullCalcOnLoad".into(), json!(x));
    }
    if let Some(x) = c.force_full_calc {
        m.insert("forceFullCalc".into(), json!(x));
    }
    if let Some(x) = c.iterate {
        m.insert("iterate".into(), json!(x));
    }
    if let Some(x) = c.iterate_count {
        m.insert("iterateCount".into(), json!(x));
    }
    if let Some(x) = c.iterate_delta {
        m.insert("iterateDelta".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxCalculation`].
pub fn decode_calculation(v: &Json) -> XlsxResult<XlsxCalculation> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("calculation must be an object"))?;
    Ok(XlsxCalculation {
        mode: get_string(obj, "mode"),
        full_calc_on_load: get_bool(obj, "fullCalcOnLoad"),
        force_full_calc: get_bool(obj, "forceFullCalc"),
        iterate: get_bool(obj, "iterate"),
        iterate_count: get_u32(obj, "iterateCount"),
        iterate_delta: get_f64(obj, "iterateDelta"),
    })
}

/// Encodes [`XlsxWorkbookProtection`].
pub fn encode_wb_protection(p: &XlsxWorkbookProtection) -> Json {
    let mut m = Map::new();
    if let Some(x) = p.lock_structure {
        m.insert("lockStructure".into(), json!(x));
    }
    if let Some(x) = p.lock_windows {
        m.insert("lockWindows".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxWorkbookProtection`].
pub fn decode_wb_protection(v: &Json) -> XlsxResult<XlsxWorkbookProtection> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("workbook protection must be an object"))?;
    Ok(XlsxWorkbookProtection {
        lock_structure: get_bool(obj, "lockStructure"),
        lock_windows: get_bool(obj, "lockWindows"),
        password: get_string(obj, "password"),
    })
}

/// Encodes [`XlsxDefinedName`].
pub fn encode_defined_name(dn: &XlsxDefinedName) -> Json {
    let mut m = Map::new();
    m.insert("name".into(), json!(dn.name));
    m.insert("formula".into(), json!(dn.formula));
    if let Some(s) = &dn.sheet {
        m.insert("sheet".into(), json!(s));
    }
    if let Some(h) = dn.hidden {
        m.insert("hidden".into(), json!(h));
    }
    if let Some(c) = &dn.comment {
        m.insert("comment".into(), json!(c));
    }
    Json::Object(m)
}

/// Decodes [`XlsxDefinedName`].
pub fn decode_defined_name(v: &Json) -> XlsxResult<XlsxDefinedName> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("defined name must be an object"))?;
    Ok(XlsxDefinedName {
        name: get_string(obj, "name")
            .ok_or_else(|| XlsxError::value("definedName missing name"))?,
        formula: get_string(obj, "formula")
            .ok_or_else(|| XlsxError::value("definedName missing formula"))?,
        sheet: get_string(obj, "sheet"),
        hidden: get_bool(obj, "hidden"),
        comment: get_string(obj, "comment"),
    })
}

/// Encodes [`XlsxCoreProps`].
pub fn encode_core_props(p: &XlsxCoreProps) -> Json {
    let mut m = Map::new();
    let mut put = |k: &str, v: &Option<String>| {
        if let Some(s) = v {
            m.insert(k.into(), json!(s));
        }
    };
    put("title", &p.title);
    put("subject", &p.subject);
    put("creator", &p.creator);
    put("lastModifiedBy", &p.last_modified_by);
    put("description", &p.description);
    put("keywords", &p.keywords);
    put("category", &p.category);
    put("company", &p.company);
    put("manager", &p.manager);
    put("status", &p.status);
    put("identifier", &p.identifier);
    put("language", &p.language);
    put("version", &p.version);
    put("revision", &p.revision);
    if let Some(dt) = p.created {
        m.insert("created".into(), json!(dt.to_rfc3339()));
    }
    if let Some(dt) = p.modified {
        m.insert("modified".into(), json!(dt.to_rfc3339()));
    }
    if let Some(dt) = p.last_printed {
        m.insert("lastPrinted".into(), json!(dt.to_rfc3339()));
    }
    Json::Object(m)
}

fn parse_utc_dt(s: Option<String>) -> Option<chrono::DateTime<chrono::Utc>> {
    s.and_then(|raw| {
        chrono::DateTime::parse_from_rfc3339(&raw)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .ok()
    })
}

/// Decodes [`XlsxCoreProps`].
pub fn decode_core_props(v: &Json) -> XlsxResult<XlsxCoreProps> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("properties must be an object"))?;
    Ok(XlsxCoreProps {
        title: get_string(obj, "title"),
        subject: get_string(obj, "subject"),
        creator: get_string(obj, "creator"),
        last_modified_by: get_string(obj, "lastModifiedBy"),
        description: get_string(obj, "description"),
        keywords: get_string(obj, "keywords"),
        category: get_string(obj, "category"),
        company: get_string(obj, "company"),
        manager: get_string(obj, "manager"),
        status: get_string(obj, "status"),
        identifier: get_string(obj, "identifier"),
        language: get_string(obj, "language"),
        version: get_string(obj, "version"),
        revision: get_string(obj, "revision"),
        created: parse_utc_dt(get_string(obj, "created")),
        modified: parse_utc_dt(get_string(obj, "modified")),
        last_printed: parse_utc_dt(get_string(obj, "lastPrinted")),
    })
}

/// Encodes [`crate::ooxml::ExtendedProperties`].
pub fn encode_ext_props(p: &crate::ooxml::ExtendedProperties) -> Json {
    let mut m = Map::new();
    if let Some(v) = &p.application {
        m.insert("application".into(), json!(v));
    }
    if let Some(v) = &p.app_version {
        m.insert("appVersion".into(), json!(v));
    }
    if let Some(v) = p.shared_doc {
        m.insert("sharedDoc".into(), json!(v));
    }
    if let Some(v) = p.links_up_to_date {
        m.insert("linksUpToDate".into(), json!(v));
    }
    if let Some(v) = p.hyperlinks_changed {
        m.insert("hyperlinksChanged".into(), json!(v));
    }
    if let Some(v) = p.scale_crop {
        m.insert("scaleCrop".into(), json!(v));
    }
    if let Some(v) = p.doc_security {
        m.insert("docSecurity".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`crate::ooxml::ExtendedProperties`].
pub fn decode_ext_props(v: &Json) -> XlsxResult<crate::ooxml::ExtendedProperties> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("extendedProperties must be an object"))?;
    Ok(crate::ooxml::ExtendedProperties {
        application: get_string(obj, "application"),
        app_version: get_string(obj, "appVersion"),
        company: None,
        manager: None,
        shared_doc: get_bool(obj, "sharedDoc"),
        links_up_to_date: get_bool(obj, "linksUpToDate"),
        hyperlinks_changed: get_bool(obj, "hyperlinksChanged"),
        scale_crop: get_bool(obj, "scaleCrop"),
        doc_security: get_i32(obj, "docSecurity"),
    })
}

/// Encodes [`XlsxCustomPropValue`].
pub fn encode_custom_prop(v: &XlsxCustomPropValue) -> Json {
    match v {
        XlsxCustomPropValue::String(s) => json!(s),
        XlsxCustomPropValue::Bool(b) => json!(b),
        XlsxCustomPropValue::I4(i) => json!({"$t": "propNum", "type": "i4", "value": i}),
        XlsxCustomPropValue::R8(f) => json!({"$t": "propNum", "type": "r8", "value": f}),
        XlsxCustomPropValue::DateTime(dt) => json!({"$t": "propDate", "iso": dt.to_rfc3339()}),
        XlsxCustomPropValue::Linked {
            link_target,
            cached,
        } => {
            let mut m = Map::new();
            m.insert("$t".into(), json!("linkedProp"));
            m.insert("linkTarget".into(), json!(link_target));
            if let Some(c) = cached {
                m.insert("cached".into(), encode_custom_prop(c));
            }
            Json::Object(m)
        }
    }
}

/// Decodes [`XlsxCustomPropValue`].
pub fn decode_custom_prop(v: &Json) -> XlsxResult<XlsxCustomPropValue> {
    match v {
        Json::String(s) => Ok(XlsxCustomPropValue::String(s.clone())),
        Json::Bool(b) => Ok(XlsxCustomPropValue::Bool(*b)),
        Json::Number(n) => {
            let f = n
                .as_f64()
                .ok_or_else(|| XlsxError::value("custom property number out of range"))?;
            if f.fract() == 0.0 && f >= f64::from(i32::MIN) && f <= f64::from(i32::MAX) {
                Ok(XlsxCustomPropValue::I4(f as i32))
            } else {
                Ok(XlsxCustomPropValue::R8(f))
            }
        }
        Json::Object(obj) => match get_str(obj, "$t") {
            Some("propNum") => {
                let f = get_f64(obj, "value")
                    .ok_or_else(|| XlsxError::value("propertyNumber missing value"))?;
                match get_str(obj, "type") {
                    Some("i4") => {
                        if !f.is_finite()
                            || f.fract() != 0.0
                            || f < f64::from(i32::MIN)
                            || f > f64::from(i32::MAX)
                        {
                            return Err(XlsxError::value(
                                "i4 custom property must be a 32-bit integer",
                            ));
                        }
                        Ok(XlsxCustomPropValue::I4(f as i32))
                    }
                    Some("r8") => {
                        if !f.is_finite() {
                            return Err(XlsxError::value("r8 custom property must be finite"));
                        }
                        Ok(XlsxCustomPropValue::R8(f))
                    }
                    other => Err(XlsxError::value(format!(
                        "invalid propertyNumber type {other:?}"
                    ))),
                }
            }
            Some("propDate") => {
                let iso = get_string(obj, "iso")
                    .ok_or_else(|| XlsxError::value("propDate missing iso"))?;
                let dt = parse_utc_dt(Some(iso))
                    .ok_or_else(|| XlsxError::value("invalid RFC3339 date in custom property"))?;
                Ok(XlsxCustomPropValue::DateTime(dt))
            }
            Some("linkedProp") => {
                let link_target = get_string(obj, "linkTarget")
                    .ok_or_else(|| XlsxError::value("linkedProperty missing linkTarget"))?;
                let cached = obj
                    .get("cached")
                    .filter(|x| !x.is_null())
                    .map(|c| decode_custom_prop(c).map(Box::new))
                    .transpose()?;
                Ok(XlsxCustomPropValue::Linked {
                    link_target,
                    cached,
                })
            }
            _ => Err(XlsxError::value(format!("invalid custom property: {v}"))),
        },
        _ => Err(XlsxError::value(format!("invalid custom property: {v}"))),
    }
}

/// Encodes [`XlsxInfo`].
pub fn encode_info(info: &XlsxInfo) -> Json {
    let mut cprops = Map::new();
    for (k, v) in &info.custom_properties {
        cprops.insert(k.clone(), encode_custom_prop(v));
    }
    json!({
        "tabs": info.tabs.iter().map(encode_tab).collect::<Vec<_>>(),
        "activeTab": info.active_tab,
        "dateSystem": info.date_system.as_str(),
        "properties": encode_core_props(&info.properties),
        "extendedProperties": encode_ext_props(&info.extended_properties),
        "customProperties": Json::Object(cprops),
    })
}

/// Encodes [`XlsxChainEntry`].
pub fn encode_chain_entry(e: &XlsxChainEntry) -> Json {
    let mut m = Map::new();
    m.insert("sheetId".into(), json!(e.sheet_id));
    m.insert("address".into(), json!(e.address));
    if let Some(v) = e.new_level {
        m.insert("newLevel".into(), json!(v));
    }
    if let Some(v) = e.child_chain {
        m.insert("childChain".into(), json!(v));
    }
    if let Some(v) = e.new_thread {
        m.insert("newThread".into(), json!(v));
    }
    if let Some(v) = e.array {
        m.insert("array".into(), json!(v));
    }
    Json::Object(m)
}

/// Encodes [`XlsxSharedStringEntry`].
pub fn encode_shared_string_entry(e: &XlsxSharedStringEntry) -> Json {
    let mut m = Map::new();
    m.insert("index".into(), json!(e.index));
    m.insert("text".into(), json!(e.text));
    if let Some(runs) = &e.runs {
        m.insert(
            "runs".into(),
            json!(runs.iter().map(encode_run).collect::<Vec<_>>()),
        );
    }
    Json::Object(m)
}

/// Encodes a [`ChartSheet`] snapshot.
pub fn encode_chart_sheet(cs: &ChartSheet) -> Json {
    json!({
        "id": cs.id,
        "name": cs.name,
        "chart": encode_chart(&cs.chart),
        "cache": cs.cache.iter().map(encode_chart_cache).collect::<Vec<_>>(),
    })
}

/// Encodes a [`Worksheet`] metadata snapshot.
pub fn encode_sheet_meta(ws: &Worksheet) -> Json {
    json!({
        "id": ws.id,
        "name": ws.name,
        "visibility": ws.visibility.as_str(),
        "usedRange": ws.used_range().map(|r| r.to_a1()),
        "declaredRange": ws.declared_range.map(|r| r.to_a1()),
        "merges": ws.merges.iter().map(|r| r.to_a1()).collect::<Vec<_>>(),
        "layout": encode_layout(&ws.layout),
        "objects": ws.objects.iter().map(encode_object).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// Options Decoders (Limits, Read, Write, Projection, Record, Coercion, Scan, Stream)

/// Decodes [`XlsxLimits`].
pub fn decode_limits(v: &Json) -> XlsxResult<XlsxLimits> {
    let mut out = XlsxLimits::default();
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    if let Some(n) = get_u64(obj, "maxInputBytes") {
        out.max_input_bytes = n;
    }
    if let Some(n) = get_u64(obj, "maxExpandedBytes") {
        out.max_expanded_bytes = n;
    }
    if let Some(n) = get_u64(obj, "maxCells") {
        out.max_cells = n;
    }
    Ok(out)
}

fn decode_spool_mode(s: Option<&str>) -> XlsxResult<SpoolMode> {
    match s {
        None | Some("auto") => Ok(SpoolMode::Auto),
        Some("memory") => Ok(SpoolMode::Memory),
        Some("disk") => Ok(SpoolMode::Disk),
        Some(other) => Err(XlsxError::value(format!("invalid spool mode {other:?}"))),
    }
}

/// Decodes [`XlsxReadOptions`].
pub fn decode_read_options(s: Option<&str>) -> XlsxResult<XlsxReadOptions> {
    let mut out = XlsxReadOptions::default();
    let Some(raw) = s else {
        return Ok(out);
    };
    let v = parse_json(raw)?;
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    if let Some(lim) = obj.get("limits").filter(|x| !x.is_null()) {
        out.limits = decode_limits(lim)?;
    }
    if let Some(op) = get_str_vec(obj, "opaque") {
        out.opaque = op;
    }
    if let Some(sp) = get_str(obj, "spool") {
        out.spool = decode_spool_mode(Some(sp))?;
    }
    Ok(out)
}

/// Decodes [`XlsxProjection`].
pub fn decode_projection(v: &Json) -> XlsxResult<XlsxProjection> {
    let mut out = XlsxProjection::default();
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    out.range = get_string(obj, "range");
    if let Some(s) = get_str(obj, "formulas") {
        out.formulas = match s {
            "formula" => FormulaProjection::Formula,
            "cached" => FormulaProjection::Cached,
            other => return Err(XlsxError::value(format!("invalid formulas mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "dates") {
        out.dates = match s {
            "serial" => DateProjection::Serial,
            "native" => DateProjection::Native,
            "number" => DateProjection::Number,
            other => return Err(XlsxError::value(format!("invalid dates mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "numbers") {
        out.numbers = match s {
            "native" => NumberProjection::Native,
            "text" => NumberProjection::Text,
            "token" => NumberProjection::Token,
            other => return Err(XlsxError::value(format!("invalid numbers mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "displayFormat") {
        out.display_format = Some(match s {
            "excel" => DisplayFormatMode::Excel,
            "numeric" => DisplayFormatMode::Numeric,
            other => {
                return Err(XlsxError::value(format!("invalid displayFormat {other:?}")));
            }
        });
    }
    out.date_format = get_string(obj, "dateFormat");
    if let Some(s) = get_str(obj, "richText") {
        out.flatten_rich_text = match s {
            "runs" => false,
            "text" => true,
            other => return Err(XlsxError::value(format!("invalid richText mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "errors") {
        out.errors_as_null = match s {
            "preserve" | "value" => false,
            "null" => true,
            other => return Err(XlsxError::value(format!("invalid errors mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "text") {
        out.trim_text = match s {
            "preserve" | "raw" => false,
            "trim" => true,
            other => return Err(XlsxError::value(format!("invalid text mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "blanks") {
        out.blanks_as_null = match s {
            "preserve" => false,
            "null" => true,
            other => return Err(XlsxError::value(format!("invalid blanks mode {other:?}"))),
        };
    }
    if let Some(b) = get_bool(obj, "visibleOnly") {
        out.visible_only = b;
    }
    if let Some(s) = get_str(obj, "precision") {
        out.precision = Some(match s {
            "millisecond" => PrecisionMode::Millisecond,
            "microsecond" => PrecisionMode::Microsecond,
            "jsMillisecond" => PrecisionMode::JsMillisecond,
            "sheetjsMillisecond" => PrecisionMode::SheetJsMillisecond,
            other => return Err(XlsxError::value(format!("invalid precision {other:?}"))),
        });
    }
    if let Some(s) = get_str(obj, "dateEpoch") {
        out.date_epoch = match s {
            "excel" => DateEpochMode::Excel,
            "linear1900" => DateEpochMode::Linear1900,
            other => return Err(XlsxError::value(format!("invalid dateEpoch {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "isoTimeAnchor") {
        out.iso_time_anchor = match s {
            "workbook" => IsoTimeAnchor::Workbook,
            "1899-12-31" | "fixed18991231" => IsoTimeAnchor::Fixed18991231,
            other => {
                return Err(XlsxError::value(format!("invalid isoTimeAnchor {other:?}")));
            }
        };
    }
    if let Some(s) = get_str(obj, "width") {
        out.width = match s {
            "ragged" | "used" => WidthMode::Ragged,
            "declared" => WidthMode::Declared,
            other => return Err(XlsxError::value(format!("invalid width mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "leapDay1900") {
        out.leap_day_1900 = match s {
            "convert" => LeapDay1900Mode::Convert,
            "number" => LeapDay1900Mode::Number,
            "temporalNumber" => LeapDay1900Mode::TemporalNumber,
            other => return Err(XlsxError::value(format!("invalid leapDay1900 {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "invalidDates") {
        out.invalid_dates = match s {
            "raise" => InvalidDatesMode::Raise,
            "error" => InvalidDatesMode::Error,
            "serial" => InvalidDatesMode::Serial,
            "invalidDate" => InvalidDatesMode::InvalidDate,
            other => return Err(XlsxError::value(format!("invalid invalidDates {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "durations") {
        out.durations = match s {
            "serial" => DurationMode::Serial,
            "nativeDate" => DurationMode::NativeDate,
            other => return Err(XlsxError::value(format!("invalid durations {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "dateFields") {
        out.local_date_fields = match s {
            "utc" => false,
            "local" => true,
            other => return Err(XlsxError::value(format!("invalid dateFields {other:?}"))),
        };
    }
    if let Some(b) = get_bool(obj, "emptyRows") {
        out.empty_rows = b;
    }
    Ok(out)
}

/// Decodes `XlsxRowOptions` (combining top-level `range`/`formulas`/`emptyRows` + nested `projection`).
pub fn decode_row_options(s: Option<&str>) -> XlsxResult<XlsxProjection> {
    let Some(raw) = s else {
        return Ok(XlsxProjection::default());
    };
    let v = parse_json(raw)?;
    let Some(obj) = v.as_object() else {
        return Ok(XlsxProjection::default());
    };
    let mut proj = match obj.get("projection") {
        Some(p) if !p.is_null() => decode_projection(p)?,
        _ => XlsxProjection::default(),
    };
    if let Some(r) = get_string(obj, "range") {
        proj.range = Some(r);
    }
    if let Some(f) = get_str(obj, "formulas") {
        proj.formulas = match f {
            "formula" => FormulaProjection::Formula,
            "cached" => FormulaProjection::Cached,
            other => return Err(XlsxError::value(format!("invalid formulas mode {other:?}"))),
        };
    }
    if let Some(e) = get_bool(obj, "emptyRows") {
        proj.empty_rows = e;
    }
    Ok(proj)
}

/// Decodes [`XlsxRecordOptions`].
pub fn decode_record_options(s: Option<&str>) -> XlsxResult<XlsxRecordOptions> {
    let mut out = XlsxRecordOptions::default();
    let Some(raw) = s else {
        return Ok(out);
    };
    let v = parse_json(raw)?;
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    out.range = get_string(obj, "range");
    out.header_row = get_u32(obj, "headerRow");
    out.headers = get_str_vec(obj, "headers");
    if let Some(s) = get_str(obj, "headerMode") {
        out.header_mode = match s {
            "disambiguate" => HeaderMode::Disambiguate,
            "sheetjs" => HeaderMode::SheetJs,
            "letters" => HeaderMode::Letters,
            other => return Err(XlsxError::value(format!("invalid headerMode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "valuePolicy") {
        out.value_policy = match s {
            "native" | "projection" => RecordValuePolicy::Native,
            "sheetjs" => RecordValuePolicy::SheetJs,
            other => return Err(XlsxError::value(format!("invalid valuePolicy {other:?}"))),
        };
    }
    out.duplicate_headers = get_string(obj, "duplicateHeaders");
    if let Some(al) = obj.get("aliases").and_then(Json::as_object) {
        for (k, val) in al {
            if let Some(sv) = val.as_str() {
                out.aliases.insert(k.clone(), sv.to_owned());
            }
        }
    }
    if let Some(s) = get_str(obj, "missing") {
        out.missing_as_null = match s {
            "omit" => false,
            "null" => true,
            other => {
                return Err(XlsxError::value(format!(
                    "invalid missing policy {other:?}"
                )));
            }
        };
    }
    if let Some(s) = get_str(obj, "blanks") {
        out.blanks_as_null = match s {
            "omit" => false,
            "null" => true,
            other => return Err(XlsxError::value(format!("invalid blanks policy {other:?}"))),
        };
    }
    if let Some(fb) = obj.get("fallback") {
        out.fallback = Some(decode_scalar(fb)?);
    }
    if let Some(p) = obj.get("projection").filter(|x| !x.is_null()) {
        out.projection = decode_projection(p)?;
    }
    if let Some(b) = get_bool(obj, "visibleOnly") {
        out.visible_only = b;
    }
    Ok(out)
}

/// Decodes [`XlsxCoercion`].
pub fn decode_coercion(s: Option<&str>) -> XlsxResult<XlsxCoercion> {
    let Some(raw) = s else {
        return Ok(XlsxCoercion::default());
    };
    let v = parse_json(raw)?;
    decode_coercion_val(&v)
}

/// Decodes [`XlsxCoercion`] from a JSON value.
pub fn decode_coercion_val(v: &Json) -> XlsxResult<XlsxCoercion> {
    let mut out = XlsxCoercion::default();
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    if let Some(s) = get_str(obj, "emptyString") {
        out.empty_string_blank = match s {
            "preserve" => false,
            "blank" => true,
            other => return Err(XlsxError::value(format!("invalid emptyString {other:?}"))),
        };
    }
    if let Some(b) = get_bool(obj, "stringsToNumbers") {
        out.strings_to_numbers = b;
    }
    if let Some(b) = get_bool(obj, "stringsToFormulas") {
        out.strings_to_formulas = b;
    }
    if let Some(v) = obj.get("legacyArrayFormulas") {
        if let Some(b) = v.as_bool() {
            out.legacy_array_formulas = b;
        } else if let Some(s) = v.as_str() {
            out.legacy_array_formulas = match s {
                "literal" => false,
                "parse" => true,
                other => {
                    return Err(XlsxError::value(format!(
                        "invalid legacyArrayFormulas {other:?}"
                    )));
                }
            };
        }
    }
    if let Some(s) = get_str(obj, "futureFunctions") {
        out.expand_future_functions = match s {
            "preserve" => false,
            "expand" => true,
            other => {
                return Err(XlsxError::value(format!(
                    "invalid futureFunctions {other:?}"
                )));
            }
        };
    }
    if let Some(s) = get_str(obj, "dynamicFunctions") {
        out.detect_dynamic_functions = match s {
            "preserve" | "manual" => false,
            "detect" => true,
            other => {
                return Err(XlsxError::value(format!(
                    "invalid dynamicFunctions {other:?}"
                )));
            }
        };
    }
    if let Some(b) = get_bool(obj, "stringsToUrls") {
        out.strings_to_urls = b;
    }
    if let Some(b) = get_bool(obj, "hyperlinkStyle") {
        out.hyperlink_style = b;
    }
    if let Some(fc) = obj.get("formulaCache") {
        out.formula_cache = Some(decode_scalar(fc)?);
    }
    if let Some(s) = get_str(obj, "nonFinite") {
        out.non_finite = match s {
            "reject" => NonFinitePolicy::Reject,
            "error" => NonFinitePolicy::ErrorFormula,
            "nativeError" => NonFinitePolicy::NativeError,
            other => return Err(XlsxError::value(format!("invalid nonFinite {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "largeIntegers") {
        out.round_large_integers = match s {
            "reject" => false,
            "round" => true,
            other => {
                return Err(XlsxError::value(format!("invalid largeIntegers {other:?}")));
            }
        };
    }
    if let Some(s) = get_str(obj, "timezone") {
        out.strip_timezone = match s {
            "reject" => false,
            "strip" => true,
            other => return Err(XlsxError::value(format!("invalid timezone {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "longText") {
        out.long_text = match s {
            "reject" => LongTextPolicy::Reject,
            "truncate" => LongTextPolicy::Truncate,
            "truncateUtf16" => LongTextPolicy::TruncateUtf16,
            other => return Err(XlsxError::value(format!("invalid longText {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "xmlCharacters") {
        out.xml_characters = match s {
            "preserve" => XmlCharactersPolicy::Preserve,
            "strip" => XmlCharactersPolicy::Strip,
            "stripDiscouraged" => XmlCharactersPolicy::StripDiscouraged,
            other => {
                return Err(XlsxError::value(format!("invalid xmlCharacters {other:?}")));
            }
        };
    }
    if let Some(s) = get_str(obj, "nulls") {
        out.nulls = match s {
            "clear" => NullWritePolicy::Clear,
            "skip" => NullWritePolicy::Skip,
            "error" => NullWritePolicy::Error,
            "stub" => NullWritePolicy::Stub,
            other => return Err(XlsxError::value(format!("invalid nulls {other:?}"))),
        };
    }
    if let Some(b) = get_bool(obj, "oneBasedRows") {
        out.one_based_rows = b;
    }
    if let Some(s) = get_str(obj, "appendAfter") {
        out.append_after = match s {
            "value" => AppendAfterPolicy::Value,
            "stored" => AppendAfterPolicy::Stored,
            "declared" => AppendAfterPolicy::Declared,
            other => return Err(XlsxError::value(format!("invalid appendAfter {other:?}"))),
        };
    }
    out.date_format = get_string(obj, "dateFormat");
    if let Some(s) = get_str(obj, "dateFields") {
        out.local_date_fields = match s {
            "utc" => false,
            "local" => true,
            other => return Err(XlsxError::value(format!("invalid dateFields {other:?}"))),
        };
    }
    Ok(out)
}

/// Decodes [`XlsxWriteOptions`].
pub fn decode_write_options(s: Option<&str>) -> XlsxResult<XlsxWriteOptions> {
    let mut out = XlsxWriteOptions::default();
    let Some(raw) = s else {
        return Ok(out);
    };
    let v = parse_json(raw)?;
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    if let Some(s) = get_str(obj, "strings") {
        out.strings = Some(match s {
            "inline" => StringStorage::Inline,
            "shared" => StringStorage::Shared,
            other => return Err(XlsxError::value(format!("invalid strings mode {other:?}"))),
        });
    }
    if let Some(s) = get_str(obj, "dateStorage") {
        out.date_storage = match s {
            "serial" => DateStorage::Serial,
            "iso" => DateStorage::Iso,
            other => return Err(XlsxError::value(format!("invalid dateStorage {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "dateSystem") {
        out.date_system = Some(decode_date_system(s)?);
    }
    if let Some(s) = get_str(obj, "formulas") {
        out.formulas = match s {
            "preserve" => WriteFormulasMode::Preserve,
            "cachedValues" => WriteFormulasMode::CachedValues,
            other => return Err(XlsxError::value(format!("invalid formulas mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "externalLinks") {
        out.external_links = match s {
            "preserve" => ExternalLinksMode::Preserve,
            "remove" => ExternalLinksMode::Remove,
            other => {
                return Err(XlsxError::value(format!("invalid externalLinks {other:?}")));
            }
        };
    }
    if let Some(n) = obj.get("compression").and_then(Json::as_i64) {
        if !(0..=9).contains(&n) {
            return Err(XlsxError::value(format!(
                "compression must be an integer 0..=9, got {n}"
            )));
        }
        out.compression = Some(n as u32);
    }
    if let Some(s) = get_str(obj, "zip64") {
        out.zip64 = match s {
            "auto" => Zip64Mode::Auto,
            "always" => Zip64Mode::Always,
            "never" => Zip64Mode::Never,
            other => return Err(XlsxError::value(format!("invalid zip64 mode {other:?}"))),
        };
    }
    if let Some(s) = get_str(obj, "spool") {
        out.spool = decode_spool_mode(Some(s))?;
    }
    if let Some(dir) = get_string(obj, "spoolDirectory") {
        out.spool_directory = Some(PathBuf::from(dir));
    }
    if let Some(p) = obj.get("properties").filter(|x| !x.is_null()) {
        out.properties = Some(decode_core_props(p)?);
    }
    if let Some(p) = obj.get("extendedProperties").filter(|x| !x.is_null()) {
        out.extended_properties = Some(decode_ext_props(p)?);
    }
    if let Some(cp) = obj.get("customProperties").and_then(Json::as_object) {
        let mut map = BTreeMap::new();
        for (k, val) in cp {
            map.insert(k.clone(), decode_custom_prop(val)?);
        }
        out.custom_properties = Some(map);
    }
    if let Some(c) = obj.get("coercion").filter(|x| !x.is_null()) {
        out.coercion = Some(decode_coercion_val(c)?);
    }
    if let Some(c) = obj.get("calculation").filter(|x| !x.is_null()) {
        out.calculation = Some(decode_calculation(c)?);
    }
    if let Some(v) = obj.get("view").filter(|x| !x.is_null()) {
        out.view = Some(decode_book_view(v)?);
    }
    out.active_tab = get_string(obj, "activeTab");
    out.selected_tabs = get_str_vec(obj, "selectedTabs");
    if let Some(pr) = obj.get("protection") {
        out.protection = if pr.is_null() {
            Some(None)
        } else {
            Some(Some(decode_wb_protection(pr)?))
        };
    }
    out.privacy = get_bool(obj, "privacy");
    if let Some(ds) = obj.get("defaultStyle").filter(|x| !x.is_null()) {
        out.default_style = Some(decode_style(ds)?);
    }
    if let Some(ns) = obj.get("namedStyles").and_then(Json::as_object) {
        let mut map = BTreeMap::new();
        for (k, val) in ns {
            map.insert(k.clone(), decode_style(val)?);
        }
        out.named_styles = Some(map);
    }
    if let Some(dns) = obj.get("definedNames").and_then(Json::as_array) {
        let mut list = Vec::with_capacity(dns.len());
        for item in dns {
            list.push(decode_defined_name(item)?);
        }
        out.defined_names = Some(list);
    }
    if let Some(sr) = obj.get("sheetRanges").and_then(Json::as_object) {
        let mut map = BTreeMap::new();
        for (k, val) in sr {
            let rs = val
                .as_str()
                .ok_or_else(|| XlsxError::value("sheetRanges values must be A1 range strings"))?;
            map.insert(k.clone(), rs.to_owned());
        }
        out.sheet_ranges = Some(map);
    }
    if let Some(b64) = get_str(obj, "themeBase64") {
        out.theme = Some(decode_b64(b64)?);
    }
    Ok(out)
}

/// Decodes [`XlsxScanOptions`].
pub fn decode_scan_options(s: Option<&str>) -> XlsxResult<XlsxScanOptions> {
    let mut out = XlsxScanOptions::default();
    let Some(raw) = s else {
        return Ok(out);
    };
    let v = parse_json(raw)?;
    let Some(obj) = v.as_object() else {
        return Ok(out);
    };
    if let Some(sh) = obj.get("sheet").filter(|x| !x.is_null()) {
        out.sheet = Some(decode_sheet_selector(sh)?);
    }
    if let Some(b) = get_bool(obj, "exactName") {
        out.exact_name = b;
    }
    if let Some(b) = get_bool(obj, "active") {
        out.active = b;
    }
    if let Some(b) = get_bool(obj, "metadata") {
        out.metadata = b;
    }
    if let Some(lim) = obj.get("limits").filter(|x| !x.is_null()) {
        out.limits = decode_limits(lim)?;
    }
    if let Some(sp) = get_str(obj, "spool") {
        out.spool = decode_spool_mode(Some(sp))?;
    }
    out.range = get_string(obj, "range");
    if let Some(f) = get_str(obj, "formulas") {
        out.formulas = Some(match f {
            "formula" => FormulaProjection::Formula,
            "cached" => FormulaProjection::Cached,
            other => return Err(XlsxError::value(format!("invalid formulas mode {other:?}"))),
        });
    }
    out.empty_rows = get_bool(obj, "emptyRows");
    if let Some(p) = obj.get("projection").filter(|x| !x.is_null()) {
        out.projection = decode_projection(p)?;
    }
    Ok(out)
}

/// Decodes [`XlsxStreamSheet`].
pub fn decode_stream_sheet(v: &Json) -> XlsxResult<XlsxStreamSheet> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("stream sheet must be an object"))?;
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("columnSpan must be an object"))?;
                let layout_val = co.get("layout").unwrap_or(item);
                out.push(XlsxColumnSpan {
                    first: get_u32(co, "first").unwrap_or(1),
                    last: get_u32(co, "last").unwrap_or(1),
                    layout: decode_axis_layout(layout_val)?,
                });
            }
            out
        }
        None => Vec::new(),
    };
    let rules = match obj.get("rules").and_then(Json::as_array) {
        Some(arr) => arr
            .iter()
            .map(decode_rule)
            .collect::<XlsxResult<Vec<_>>>()?,
        None => Vec::new(),
    };
    let objects = match obj.get("objects").and_then(Json::as_array) {
        Some(arr) => arr
            .iter()
            .map(|o| decode_object(o, None))
            .collect::<XlsxResult<Vec<_>>>()?,
        None => Vec::new(),
    };
    let formula_groups = match obj.get("formulaGroups").and_then(Json::as_array) {
        Some(arr) => arr
            .iter()
            .map(decode_formula_group)
            .collect::<XlsxResult<Vec<_>>>()?,
        None => Vec::new(),
    };
    let mut styles = BTreeMap::new();
    if let Some(sm) = obj.get("styles").and_then(Json::as_object) {
        for (k, val) in sm {
            styles.insert(k.clone(), decode_style(val)?);
        }
    }
    let merges = get_str_vec(obj, "merges").unwrap_or_default();
    let visibility = match get_str(obj, "visibility") {
        None => SheetVisibility::Visible,
        Some(s) => SheetVisibility::parse(s)?,
    };
    Ok(XlsxStreamSheet {
        name: get_string(obj, "name")
            .ok_or_else(|| XlsxError::value("stream sheet missing name"))?,
        visibility,
        layout: obj
            .get("layout")
            .filter(|x| !x.is_null())
            .map(decode_layout)
            .transpose()?,
        merges,
        columns,
        styles,
        rules,
        objects,
        formula_groups,
    })
}

/// Decodes [`XlsxStreamChartSheet`].
pub fn decode_stream_chart_sheet(v: &Json) -> XlsxResult<XlsxStreamChartSheet> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("stream chartSheet must be an object"))?;
    let chart = decode_chart(
        obj.get("chart")
            .ok_or_else(|| XlsxError::value("stream chartSheet missing chart"))?,
    )?;
    let visibility = match get_str(obj, "visibility") {
        None => SheetVisibility::Visible,
        Some(s) => SheetVisibility::parse(s)?,
    };
    Ok(XlsxStreamChartSheet {
        name: get_string(obj, "name")
            .ok_or_else(|| XlsxError::value("stream chartSheet missing name"))?,
        chart,
        visibility,
    })
}

/// Decodes [`XlsxSheetEnd`].
pub fn decode_sheet_end(v: &Json) -> XlsxResult<XlsxSheetEnd> {
    let Some(obj) = v.as_object() else {
        return Ok(XlsxSheetEnd::default());
    };
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("columnSpan must be an object"))?;
                let layout_val = co.get("layout").unwrap_or(item);
                out.push(XlsxColumnSpan {
                    first: get_u32(co, "first").unwrap_or(1),
                    last: get_u32(co, "last").unwrap_or(1),
                    layout: decode_axis_layout(layout_val)?,
                });
            }
            Some(out)
        }
        None => None,
    };
    let formula_groups = match obj.get("formulaGroups").and_then(Json::as_array) {
        Some(arr) => Some(
            arr.iter()
                .map(decode_formula_group)
                .collect::<XlsxResult<Vec<_>>>()?,
        ),
        None => None,
    };
    let defined_names = match obj.get("definedNames").and_then(Json::as_array) {
        Some(arr) => Some(
            arr.iter()
                .map(decode_defined_name)
                .collect::<XlsxResult<Vec<_>>>()?,
        ),
        None => None,
    };
    let rules = match obj.get("rules").and_then(Json::as_array) {
        Some(arr) => Some(
            arr.iter()
                .map(decode_rule)
                .collect::<XlsxResult<Vec<_>>>()?,
        ),
        None => None,
    };
    let objects = match obj.get("objects").and_then(Json::as_array) {
        Some(arr) => Some(
            arr.iter()
                .map(|o| decode_object(o, None))
                .collect::<XlsxResult<Vec<_>>>()?,
        ),
        None => None,
    };
    Ok(XlsxSheetEnd {
        columns,
        formula_groups,
        layout: obj
            .get("layout")
            .filter(|x| !x.is_null())
            .map(decode_layout)
            .transpose()?,
        defined_names,
        auto_filter: get_string(obj, "autoFilter"),
        rules,
        objects,
    })
}
