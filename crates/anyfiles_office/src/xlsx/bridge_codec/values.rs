use serde_json::{Map, Value as Json, json};

use super::styles::{decode_font, encode_font};
use crate::ooxml::PartName;
use crate::xlsx::address::{CellCoord, SheetCollision};
use crate::xlsx::dates::{DateSystem, TemporalKind};
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorCode, XlsxResult};
use crate::xlsx::types::*;
use crate::xlsx::workbook::XlsxXmlTarget;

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

pub(super) fn get_str<'a>(obj: &'a Map<String, Json>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Json::as_str)
}

pub(super) fn get_string(obj: &Map<String, Json>, key: &str) -> Option<String> {
    get_str(obj, key).map(str::to_owned)
}

pub(super) fn get_bool(obj: &Map<String, Json>, key: &str) -> Option<bool> {
    obj.get(key).and_then(Json::as_bool)
}

pub(super) fn get_f64(obj: &Map<String, Json>, key: &str) -> Option<f64> {
    obj.get(key).and_then(Json::as_f64)
}

pub(super) fn get_u32(obj: &Map<String, Json>, key: &str) -> Option<u32> {
    obj.get(key)
        .and_then(Json::as_u64)
        .and_then(|v| u32::try_from(v).ok())
}

pub(super) fn get_i32(obj: &Map<String, Json>, key: &str) -> Option<i32> {
    obj.get(key)
        .and_then(Json::as_i64)
        .and_then(|v| i32::try_from(v).ok())
}

pub(super) fn get_u64(obj: &Map<String, Json>, key: &str) -> Option<u64> {
    obj.get(key).and_then(Json::as_u64)
}

pub(super) fn get_u8(obj: &Map<String, Json>, key: &str) -> Option<u8> {
    obj.get(key)
        .and_then(Json::as_u64)
        .and_then(|v| u8::try_from(v).ok())
}

pub(super) fn get_str_vec(obj: &Map<String, Json>, key: &str) -> Option<Vec<String>> {
    obj.get(key).and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect()
    })
}

pub(super) fn parse_json(s: &str) -> XlsxResult<Json> {
    serde_json::from_str(s).map_err(|e| XlsxError::value(format!("invalid JSON payload: {e}")))
}

pub(super) fn decode_b64(s: &str) -> XlsxResult<Vec<u8>> {
    base64_simd::STANDARD
        .decode_to_vec(s.as_bytes())
        .map_err(|e| XlsxError::value(format!("invalid base64 data: {e}")))
}

pub(super) fn encode_b64(bytes: &[u8]) -> String {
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
        } else if let Some(u) = n.as_u64()
            && u != 0
            && (u >> u.trailing_zeros()) >= (1u64 << 53)
        {
            return Err(XlsxError::value(format!(
                "integer {u} cannot be represented exactly as an IEEE 754 double (set largeIntegers: \"round\" to allow rounding)"
            )));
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
