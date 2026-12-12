use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value as Json;

use super::cells::decode_formula_group;
use super::charts::decode_chart;
use super::layout::decode_layout;
use super::objects::{decode_object, decode_rule};
use super::styles::{decode_axis_layout, decode_style};
use super::values::{
    decode_b64, decode_date_system, decode_scalar, decode_sheet_selector, get_bool, get_str,
    get_str_vec, get_string, get_u32, get_u64, parse_json,
};
use super::workbook::{
    decode_book_view, decode_calculation, decode_core_props, decode_custom_prop,
    decode_defined_name, decode_ext_props, decode_wb_protection,
};
use crate::ooxml::{SpoolMode, Zip64Mode};
use crate::xlsx::address::LongTextPolicy;
use crate::xlsx::dates::{
    DateEpochMode, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode, PrecisionMode,
};
use crate::xlsx::error::{XlsxError, XlsxLimits, XlsxResult};
use crate::xlsx::types::*;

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
