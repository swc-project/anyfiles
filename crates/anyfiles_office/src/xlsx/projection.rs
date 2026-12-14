//! Shared cell value projection, record building, and bulk input coercion engines.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use chrono::{Datelike, NaiveDateTime, Timelike};

use crate::ooxml::xml::chars::{strip_discouraged_xml_chars, strip_illegal_xml_chars};
use crate::xlsx::address::{CellCoord, MAX_COL, apply_long_text_policy, col_to_letters};
use crate::xlsx::dates::{
    DateSystem, DurationMode, InvalidDatesMode, LeapDay1900Mode, NativeDateValue,
    ParsedIsoTemporal, PrecisionMode, TemporalKind, is_1900_leap_day, iso_temporal_to_serial,
    iso_time_anchor_date, parse_iso_temporal, serial_to_duration, serial_to_native_datetime,
};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::formula::{
    contains_dynamic_function, expand_future_functions, unwrap_legacy_array_formula,
};
use crate::xlsx::numfmt::{
    builtin_display_format, classify_temporal_format, format_excel_number, format_excel_text,
};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    DateProjection, DisplayFormatMode, FormulaProjection, HeaderMode, NonFinitePolicy,
    NullWritePolicy, NumberProjection, RecordValuePolicy, XlsxCoercion, XlsxErrorValue, XlsxFont,
    XlsxFormula, XlsxFormulaKind, XlsxLink, XlsxNumberToken, XlsxProjection, XlsxRecord,
    XlsxRecordOptions, XlsxRun, XlsxScalar, XlsxStyle, XlsxTemporal, XlsxValue,
    XmlCharactersPolicy,
};

/// Context for projecting a single stored cell value.
pub struct ProjectCellContext<'a> {
    /// Workbook date system.
    pub date_system: DateSystem,
    /// Optional style index (`s` attribute).
    pub style_id: Option<u32>,
    /// Stylesheet for number-format lookup.
    pub styles: &'a StyleSheet,
    /// Original raw XML numeric text (e.g. `"1.20"`), when preserved from source XML.
    pub raw_number_text: Option<&'a str>,
    /// Original raw ISO date text (`t="d"`), when stored as ISO.
    pub raw_iso_text: Option<&'a str>,
    /// Whether the target binding is JavaScript/Node (`true`) or Python (`false`).
    pub for_js: bool,
    /// Optional sheet name for error context.
    pub sheet: Option<&'a str>,
    /// Optional cell address for error context.
    pub address: Option<&'a str>,
}

/// Projects a stored cell value according to `proj` and `ctx`.
pub fn project_cell_value(
    value: &XlsxValue,
    proj: &XlsxProjection,
    ctx: &ProjectCellContext<'_>,
) -> XlsxResult<XlsxValue> {
    // 1. Handle displayFormat ('excel' or 'numeric')
    if let Some(df_mode) = proj.display_format {
        return Ok(project_display_format(value, df_mode, proj, ctx));
    }

    // 2. Unwrap formula if formulas == Cached
    let working: XlsxValue = match value {
        XlsxValue::Formula(f) => {
            if proj.formulas == FormulaProjection::Cached {
                match &f.cached {
                    Some(c) => XlsxValue::Scalar((**c).clone()),
                    None => XlsxValue::Scalar(XlsxScalar::Null),
                }
            } else {
                // Keep formula, but still project its cached scalar if present.
                let mut cloned = f.clone();
                if let Some(c) = &f.cached {
                    let projected_c = project_scalar(c, proj, ctx)?;
                    cloned.cached = Some(Box::new(projected_c));
                }
                return Ok(XlsxValue::Formula(cloned));
            }
        }
        other => other.clone(),
    };

    // 3. Handle RichText
    let working = match working {
        XlsxValue::RichText(runs) => {
            if proj.flatten_rich_text {
                let mut joined = String::new();
                for r in &runs {
                    joined.push_str(&r.text);
                }
                XlsxValue::Scalar(XlsxScalar::String(joined))
            } else {
                return Ok(XlsxValue::RichText(runs));
            }
        }
        other => other,
    };

    // 4. Project scalar
    match working {
        XlsxValue::Scalar(s) => Ok(XlsxValue::Scalar(project_scalar(&s, proj, ctx)?)),
        other => Ok(other),
    }
}

fn project_display_format(
    value: &XlsxValue,
    mode: DisplayFormatMode,
    proj: &XlsxProjection,
    ctx: &ProjectCellContext<'_>,
) -> XlsxValue {
    let (num_fmt_id, custom_code) = ctx
        .style_id
        .map(|sid| ctx.styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let fmt_code = custom_code
        .or_else(|| builtin_display_format(num_fmt_id, proj.date_format.as_deref()))
        .unwrap_or("General");

    let scalar_val: XlsxValue = match value {
        XlsxValue::Formula(f) => match &f.cached {
            Some(c) => XlsxValue::Scalar((**c).clone()),
            None => XlsxValue::Scalar(XlsxScalar::Null),
        },
        other => other.clone(),
    };

    match scalar_val {
        XlsxValue::Scalar(XlsxScalar::Null) => match mode {
            DisplayFormatMode::Excel => XlsxValue::Scalar(XlsxScalar::String(String::new())),
            DisplayFormatMode::Numeric => XlsxValue::Scalar(XlsxScalar::Null),
        },
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            let formatted =
                format_excel_number(n, fmt_code, ctx.date_system, proj.date_format.as_deref());
            XlsxValue::Scalar(XlsxScalar::String(formatted))
        }
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            if let Ok(n) = tok.number_text.trim().parse::<f64>() {
                let formatted =
                    format_excel_number(n, fmt_code, ctx.date_system, proj.date_format.as_deref());
                XlsxValue::Scalar(XlsxScalar::String(formatted))
            } else {
                XlsxValue::Scalar(XlsxScalar::String(tok.number_text))
            }
        }
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            let formatted = format_excel_number(
                t.serial,
                fmt_code,
                ctx.date_system,
                proj.date_format.as_deref(),
            );
            XlsxValue::Scalar(XlsxScalar::String(formatted))
        }
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => match mode {
            DisplayFormatMode::Excel => XlsxValue::Scalar(XlsxScalar::String(
                if b { "TRUE" } else { "FALSE" }.to_owned(),
            )),
            DisplayFormatMode::Numeric => XlsxValue::Scalar(XlsxScalar::Bool(b)),
        },
        XlsxValue::Scalar(XlsxScalar::Error(e)) => match mode {
            DisplayFormatMode::Excel => {
                if proj.errors_as_null {
                    XlsxValue::Scalar(XlsxScalar::Null)
                } else {
                    XlsxValue::Scalar(XlsxScalar::String(e.error))
                }
            }
            DisplayFormatMode::Numeric => {
                if proj.errors_as_null {
                    XlsxValue::Scalar(XlsxScalar::Null)
                } else {
                    XlsxValue::Scalar(XlsxScalar::Error(e))
                }
            }
        },
        XlsxValue::Scalar(XlsxScalar::String(mut s)) => {
            if mode == DisplayFormatMode::Excel {
                s = format_excel_text(&s, fmt_code);
            }
            if proj.trim_text {
                s = s.trim().to_owned();
            }
            if proj.blanks_as_null && s.is_empty() {
                XlsxValue::Scalar(XlsxScalar::Null)
            } else {
                XlsxValue::Scalar(XlsxScalar::String(s))
            }
        }
        XlsxValue::RichText(runs) => {
            let mut s: String = runs.iter().map(|r| r.text.as_str()).collect();
            if mode == DisplayFormatMode::Excel {
                s = format_excel_text(&s, fmt_code);
            }
            if proj.trim_text {
                s = s.trim().to_owned();
            }
            if proj.blanks_as_null && s.is_empty() {
                XlsxValue::Scalar(XlsxScalar::Null)
            } else if mode == DisplayFormatMode::Numeric && !proj.flatten_rich_text {
                XlsxValue::RichText(runs)
            } else {
                XlsxValue::Scalar(XlsxScalar::String(s))
            }
        }
        other => other,
    }
}

fn project_scalar(
    scalar: &XlsxScalar,
    proj: &XlsxProjection,
    ctx: &ProjectCellContext<'_>,
) -> XlsxResult<XlsxScalar> {
    let attach_ctx = |mut e: XlsxError| {
        if let Some(sh) = ctx.sheet {
            e = e.with_sheet(sh);
        }
        if let Some(ad) = ctx.address {
            e = e.with_address(ad);
        }
        e
    };

    // Determine if numeric cell should be recognized as temporal via style or extra dateFormat.
    let (num_fmt_id, custom_code) = ctx
        .style_id
        .map(|sid| ctx.styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let detected_temporal =
        classify_temporal_format(Some(num_fmt_id), custom_code, proj.date_format.as_deref());

    match scalar {
        XlsxScalar::Null => Ok(XlsxScalar::Null),
        XlsxScalar::Bool(b) => Ok(XlsxScalar::Bool(*b)),
        XlsxScalar::String(s) => {
            let mut text = s.clone();
            if proj.trim_text {
                text = text.trim().to_owned();
            }
            if proj.blanks_as_null && text.is_empty() {
                Ok(XlsxScalar::Null)
            } else {
                Ok(XlsxScalar::String(text))
            }
        }
        XlsxScalar::Error(err) => {
            if proj.errors_as_null {
                Ok(XlsxScalar::Null)
            } else {
                Ok(XlsxScalar::Error(err.clone()))
            }
        }
        XlsxScalar::Number(n) => {
            // Raw text projection precedes date coercion when both are requested!
            if proj.numbers == NumberProjection::Text {
                let txt = ctx
                    .raw_number_text
                    .map(str::to_owned)
                    .unwrap_or_else(|| format_shortest_f64(*n));
                return Ok(XlsxScalar::String(txt));
            }
            // Check date recognition first (before NumberProjection::Token).
            if let Some(kind) = detected_temporal {
                let t = XlsxTemporal { serial: *n, kind };
                return project_temporal(t, proj, ctx).map_err(attach_ctx);
            }
            if proj.numbers == NumberProjection::Token {
                let txt = ctx
                    .raw_number_text
                    .map(str::to_owned)
                    .unwrap_or_else(|| format_shortest_f64(*n));
                return Ok(XlsxScalar::NumberToken(XlsxNumberToken {
                    number_text: txt,
                }));
            }
            Ok(XlsxScalar::Number(*n))
        }
        XlsxScalar::NumberToken(tok) => {
            if proj.numbers == NumberProjection::Text {
                return Ok(XlsxScalar::String(tok.number_text.clone()));
            }
            let n = tok.number_text.parse::<f64>().unwrap_or(0.0);
            if let Some(kind) = detected_temporal {
                return project_temporal(XlsxTemporal { serial: n, kind }, proj, ctx)
                    .map_err(attach_ctx);
            }
            if proj.numbers == NumberProjection::Token {
                Ok(XlsxScalar::NumberToken(tok.clone()))
            } else {
                Ok(XlsxScalar::Number(n))
            }
        }
        XlsxScalar::Temporal(t) => {
            if proj.numbers == NumberProjection::Text {
                let txt = ctx
                    .raw_number_text
                    .map(str::to_owned)
                    .unwrap_or_else(|| format_shortest_f64(t.serial));
                return Ok(XlsxScalar::String(txt));
            }
            project_temporal(*t, proj, ctx).map_err(attach_ctx)
        }
        other => Ok(other.clone()),
    }
}

fn project_temporal(
    t: XlsxTemporal,
    proj: &XlsxProjection,
    ctx: &ProjectCellContext<'_>,
) -> XlsxResult<XlsxScalar> {
    match proj.dates {
        DateProjection::Serial => Ok(XlsxScalar::Temporal(t)),
        DateProjection::Number => Ok(XlsxScalar::Number(t.serial)),
        DateProjection::Native => {
            // Handle ISO `t="d"` cell directly when raw ISO text is present!
            if let Some(iso_str) = ctx.raw_iso_text {
                let parsed = parse_iso_temporal(iso_str)?;
                return project_parsed_iso_native(parsed, proj, ctx);
            }

            // Check 1900 leap-day exception (`60 <= serial < 61`) BEFORE rounding/conversion.
            if is_1900_leap_day(t.serial, ctx.date_system) {
                match proj.leap_day_1900 {
                    LeapDay1900Mode::Convert => {}
                    LeapDay1900Mode::Number => {
                        if matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime) {
                            return Ok(XlsxScalar::Number(t.serial));
                        }
                    }
                    LeapDay1900Mode::TemporalNumber => {
                        // Applies to every numeric temporal requested as native date
                        // (including clock and elapsed-time when durations == NativeDate or always).
                        if matches!(
                            t.kind,
                            TemporalKind::Date | TemporalKind::DateTime | TemporalKind::Time
                        ) || (t.kind == TemporalKind::Duration
                            && proj.durations == DurationMode::NativeDate)
                        {
                            return Ok(XlsxScalar::Number(t.serial));
                        }
                    }
                }
            }

            // Elapsed durations
            if t.kind == TemporalKind::Duration && proj.durations == DurationMode::Serial {
                if ctx.for_js {
                    return Ok(XlsxScalar::Temporal(t));
                }
                match serial_to_duration(t.serial) {
                    Ok(dur) => {
                        let micros = dur.num_microseconds().ok_or_else(|| {
                            XlsxError::value("duration exceeds microsecond range")
                        })?;
                        return Ok(XlsxScalar::NativeDurationMicros(micros));
                    }
                    Err(e) => return handle_invalid_date(t, proj, e),
                }
            }

            let precision = proj.precision.unwrap_or(if ctx.for_js {
                PrecisionMode::JsMillisecond
            } else {
                PrecisionMode::Microsecond
            });

            match serial_to_native_datetime(
                t.serial,
                ctx.date_system,
                proj.date_epoch,
                precision,
                ctx.for_js,
            ) {
                Ok(NativeDateValue::UnixMillis(ms)) => Ok(XlsxScalar::NativeDateMillis(ms)),
                Ok(NativeDateValue::NaiveDateTime(ndt)) => {
                    // For Python native projection: return kind matching Date/DateTime/Time
                    // unless leapDay1900='temporalNumber' (which forces DateTime for clock/duration).
                    let effective_kind = if (proj.leap_day_1900 == LeapDay1900Mode::TemporalNumber
                        && matches!(t.kind, TemporalKind::Time | TemporalKind::Duration))
                        || (t.kind == TemporalKind::Duration
                            && proj.durations == DurationMode::NativeDate)
                    {
                        TemporalKind::DateTime
                    } else if t.kind == TemporalKind::Date
                        && ndt.time().num_seconds_from_midnight() == 0
                        && ndt.time().nanosecond() == 0
                    {
                        TemporalKind::Date
                    } else if t.kind == TemporalKind::Time && t.serial >= 0.0 && t.serial < 1.0 {
                        TemporalKind::Time
                    } else {
                        TemporalKind::DateTime
                    };
                    Ok(naive_to_scalar(ndt, effective_kind))
                }
                Err(e) => handle_invalid_date(t, proj, e),
            }
        }
    }
}

fn project_parsed_iso_native(
    parsed: ParsedIsoTemporal,
    proj: &XlsxProjection,
    ctx: &ProjectCellContext<'_>,
) -> XlsxResult<XlsxScalar> {
    match parsed {
        ParsedIsoTemporal::DateTime { naive, .. } => {
            if ctx.for_js {
                Ok(XlsxScalar::NativeDateMillis(
                    naive.and_utc().timestamp_millis(),
                ))
            } else {
                Ok(naive_to_scalar(naive, TemporalKind::DateTime))
            }
        }
        ParsedIsoTemporal::Date(d) => {
            let ndt = d.and_hms_opt(0, 0, 0).expect("midnight");
            if ctx.for_js {
                Ok(XlsxScalar::NativeDateMillis(
                    ndt.and_utc().timestamp_millis(),
                ))
            } else {
                Ok(naive_to_scalar(ndt, TemporalKind::Date))
            }
        }
        ParsedIsoTemporal::Time(t) => {
            let anchor = iso_time_anchor_date(ctx.date_system, proj.iso_time_anchor);
            let ndt = NaiveDateTime::new(anchor, t);
            if ctx.for_js {
                Ok(XlsxScalar::NativeDateMillis(
                    ndt.and_utc().timestamp_millis(),
                ))
            } else {
                Ok(naive_to_scalar(ndt, TemporalKind::Time))
            }
        }
    }
}

fn naive_to_scalar(ndt: NaiveDateTime, kind: TemporalKind) -> XlsxScalar {
    XlsxScalar::NativeDateTime {
        year: ndt.date().year(),
        month: ndt.date().month(),
        day: ndt.date().day(),
        hour: ndt.time().hour(),
        minute: ndt.time().minute(),
        second: ndt.time().second(),
        microsecond: ndt.time().nanosecond() / 1000,
        kind,
    }
}

fn handle_invalid_date(
    t: XlsxTemporal,
    proj: &XlsxProjection,
    err: XlsxError,
) -> XlsxResult<XlsxScalar> {
    match proj.invalid_dates {
        InvalidDatesMode::Raise => Err(err),
        InvalidDatesMode::Error => {
            if proj.errors_as_null {
                Ok(XlsxScalar::Null)
            } else {
                Ok(XlsxScalar::Error(XlsxErrorValue {
                    error: "#VALUE!".to_owned(),
                }))
            }
        }
        InvalidDatesMode::Serial => Ok(XlsxScalar::Temporal(t)),
        InvalidDatesMode::InvalidDate => Ok(XlsxScalar::InvalidNativeDate),
    }
}

/// Returns shortest round-trippable decimal representation of a finite `f64`.
pub fn format_shortest_f64(n: f64) -> String {
    if n == 0.0 {
        "0".to_owned()
    } else {
        format!("{n}")
    }
}

/// Converts a raw ISO `t="d"` string into an [`XlsxTemporal`] in `date_system`.
pub fn iso_string_to_temporal(s: &str, date_system: DateSystem) -> XlsxResult<XlsxTemporal> {
    let parsed = parse_iso_temporal(s)?;
    let (serial, kind) = iso_temporal_to_serial(parsed, date_system);
    Ok(XlsxTemporal { serial, kind })
}

// ---------------------------------------------------------------------------
// Input coercion for bulk/streaming writes

/// Result of coercing a single input cell value.
pub struct CoercedCell {
    /// Final coerced value (`None` means skip modifying the cell).
    pub value: Option<XlsxValue>,
    /// Whether an explicit physical blank stub should be created even when `value` is `Null`.
    pub force_stub: bool,
    /// Auto-generated hyperlink (from `stringsToUrls`).
    pub auto_link: Option<XlsxLink>,
    /// Auto-generated style patch (e.g. hyperlink style or date format).
    pub auto_style: Option<XlsxStyle>,
}

/// Rejects a formula whose cached numeric result is NaN or infinite.
///
/// A non-finite number has no valid spelling in a numeric `<v>` element, so the write must fail
/// instead of saving it. Callers add the cell address to the error.
pub(crate) fn validate_formula_cache_finite(val: &XlsxValue) -> XlsxResult<()> {
    if let XlsxValue::Formula(f) = val
        && let Some(XlsxScalar::Number(n)) = f.cached.as_deref()
        && !n.is_finite()
    {
        return Err(XlsxError::value(format!(
            "formula cached number {n} must be finite"
        )));
    }
    Ok(())
}

/// Applies [`XlsxCoercion`] rules to a single incoming value at `coord`.
pub fn coerce_input_value(
    val: XlsxValue,
    coord: CellCoord,
    coercion: &XlsxCoercion,
    default_date_format: Option<&str>,
) -> XlsxResult<CoercedCell> {
    validate_formula_cache_finite(&val).map_err(|e| e.with_address(coord.to_a1()))?;
    match val {
        XlsxValue::Scalar(XlsxScalar::Null) => match coercion.nulls {
            NullWritePolicy::Skip => Ok(CoercedCell {
                value: None,
                force_stub: false,
                auto_link: None,
                auto_style: None,
            }),
            NullWritePolicy::Clear => Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::Null)),
                force_stub: false,
                auto_link: None,
                auto_style: None,
            }),
            NullWritePolicy::Error => Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue {
                    error: "#NULL!".to_owned(),
                }))),
                force_stub: false,
                auto_link: None,
                auto_style: None,
            }),
            NullWritePolicy::Stub => Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::Null)),
                force_stub: true,
                auto_link: None,
                auto_style: None,
            }),
        },
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            if !n.is_finite() {
                match coercion.non_finite {
                    NonFinitePolicy::Reject => {
                        return Err(XlsxError::value(format!(
                            "non-finite number {n} cannot be written without nonFinite coercion"
                        ))
                        .with_address(coord.to_a1()));
                    }
                    NonFinitePolicy::ErrorFormula => {
                        let err_tok = if n.is_nan() { "#NUM!" } else { "#DIV/0!" };
                        // The formula must recalculate to the cached error: `0/0` gives
                        // `#DIV/0!`, so NaN uses a formula that gives `#NUM!`.
                        let formula = if n.is_nan() { "SQRT(-1)" } else { "1/0" };
                        return Ok(CoercedCell {
                            value: Some(XlsxValue::Formula(XlsxFormula {
                                formula: formula.to_owned(),
                                cached: Some(Box::new(XlsxScalar::Error(XlsxErrorValue {
                                    error: err_tok.to_owned(),
                                }))),
                                range: None,
                                kind: XlsxFormulaKind::Normal,
                            })),
                            force_stub: false,
                            auto_link: None,
                            auto_style: None,
                        });
                    }
                    NonFinitePolicy::NativeError => {
                        let err_tok = if n.is_nan() { "#VALUE!" } else { "#DIV/0!" };
                        return Ok(CoercedCell {
                            value: Some(XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue {
                                error: err_tok.to_owned(),
                            }))),
                            force_stub: false,
                            auto_link: None,
                            auto_style: None,
                        });
                    }
                }
            }
            Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::Number(n))),
                force_stub: false,
                auto_link: None,
                auto_style: None,
            })
        }
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            let mask = coercion
                .date_format
                .as_deref()
                .or(default_date_format)
                .unwrap_or_else(|| crate::xlsx::numfmt::default_format_for_temporal(t.kind));
            Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::Temporal(t))),
                force_stub: false,
                auto_link: None,
                auto_style: Some(XlsxStyle {
                    number_format: Some(mask.to_owned()),
                    ..XlsxStyle::default()
                }),
            })
        }
        XlsxValue::Scalar(XlsxScalar::String(raw)) => {
            let cleaned = filter_xml_chars(&raw, coercion.xml_characters);
            if cleaned.is_empty() && coercion.empty_string_blank {
                return Ok(CoercedCell {
                    value: Some(XlsxValue::Scalar(XlsxScalar::Null)),
                    force_stub: false,
                    auto_link: None,
                    auto_style: None,
                });
            }

            // 1. stringsToFormulas (+ legacyArrayFormulas + futureFunctions + dynamicFunctions)
            if coercion.strings_to_formulas {
                if coercion.legacy_array_formulas
                    && let Some(inner) = unwrap_legacy_array_formula(&cleaned)
                {
                    let mut expr = inner.to_owned();
                    if coercion.expand_future_functions {
                        expr = expand_future_functions(&expr);
                    }
                    let kind =
                        if coercion.detect_dynamic_functions && contains_dynamic_function(&expr) {
                            XlsxFormulaKind::Dynamic
                        } else {
                            XlsxFormulaKind::Array
                        };
                    return Ok(CoercedCell {
                        value: Some(XlsxValue::Formula(XlsxFormula {
                            formula: expr,
                            cached: coercion.formula_cache.clone().map(Box::new),
                            range: Some(coord.to_a1()),
                            kind,
                        })),
                        force_stub: false,
                        auto_link: None,
                        auto_style: None,
                    });
                }
                if let Some(after_eq) = cleaned.strip_prefix('=') {
                    let mut expr = after_eq.to_owned();
                    if coercion.expand_future_functions {
                        expr = expand_future_functions(&expr);
                    }
                    let (kind, range) =
                        if coercion.detect_dynamic_functions && contains_dynamic_function(&expr) {
                            (XlsxFormulaKind::Dynamic, Some(coord.to_a1()))
                        } else {
                            (XlsxFormulaKind::Normal, None)
                        };
                    return Ok(CoercedCell {
                        value: Some(XlsxValue::Formula(XlsxFormula {
                            formula: expr,
                            cached: coercion.formula_cache.clone().map(Box::new),
                            range,
                            kind,
                        })),
                        force_stub: false,
                        auto_link: None,
                        auto_style: None,
                    });
                }
            }

            // 2. stringsToNumbers
            if coercion.strings_to_numbers
                && let Some(num) = parse_strict_decimal(&cleaned)
            {
                return Ok(CoercedCell {
                    value: Some(XlsxValue::Scalar(XlsxScalar::Number(num))),
                    force_stub: false,
                    auto_link: None,
                    auto_style: None,
                });
            }

            // 3. stringsToUrls
            let mut auto_link = None;
            let mut auto_style = None;
            if coercion.strings_to_urls && is_recognized_uri(&cleaned) {
                auto_link = Some(XlsxLink {
                    target: Some(cleaned.clone()),
                    location: None,
                    tooltip: None,
                });
                if coercion.hyperlink_style {
                    auto_style = Some(XlsxStyle {
                        font: Some(XlsxFont {
                            color: Some("FF0563C1".to_owned()),
                            underline: Some(true),
                            ..XlsxFont::default()
                        }),
                        ..XlsxStyle::default()
                    });
                }
            }

            let final_text = apply_long_text_policy(&cleaned, coercion.long_text)
                .map_err(|e| e.with_address(coord.to_a1()))?;

            Ok(CoercedCell {
                value: Some(XlsxValue::Scalar(XlsxScalar::String(final_text))),
                force_stub: false,
                auto_link,
                auto_style,
            })
        }
        XlsxValue::RichText(runs) => {
            let mut new_runs = Vec::with_capacity(runs.len());
            let mut total_utf16 = 0usize;
            for r in runs {
                let cleaned = filter_xml_chars(&r.text, coercion.xml_characters);
                total_utf16 += cleaned.encode_utf16().count();
                new_runs.push(XlsxRun {
                    text: cleaned,
                    font: r.font,
                });
            }
            if total_utf16 > crate::xlsx::address::MAX_CELL_TEXT {
                // Apply policy to combined text if needed (handles both char and UTF-16 limits).
                let combined: String = new_runs.iter().map(|r| r.text.as_str()).collect();
                let trunc = apply_long_text_policy(&combined, coercion.long_text)
                    .map_err(|e| e.with_address(coord.to_a1()))?;
                if trunc.len() < combined.len() {
                    // Trim runs to match truncated length
                    let mut rem = trunc.len();
                    let mut trimmed_runs = Vec::new();
                    for r in new_runs {
                        if rem == 0 {
                            break;
                        }
                        if r.text.len() <= rem {
                            rem -= r.text.len();
                            trimmed_runs.push(r);
                        } else {
                            let mut cut = rem;
                            while cut > 0 && !r.text.is_char_boundary(cut) {
                                cut -= 1;
                            }
                            trimmed_runs.push(XlsxRun {
                                text: r.text[..cut].to_owned(),
                                font: r.font,
                            });
                            rem = 0;
                        }
                    }
                    new_runs = trimmed_runs;
                }
            }
            Ok(CoercedCell {
                value: Some(XlsxValue::RichText(new_runs)),
                force_stub: false,
                auto_link: None,
                auto_style: None,
            })
        }
        other => Ok(CoercedCell {
            value: Some(other),
            force_stub: false,
            auto_link: None,
            auto_style: None,
        }),
    }
}

/// Applies `xmlCharacters` policy to an incoming string.
pub fn filter_xml_chars(s: &str, policy: XmlCharactersPolicy) -> String {
    match policy {
        XmlCharactersPolicy::Preserve => s.to_owned(),
        XmlCharactersPolicy::Strip => strip_illegal_xml_chars(s),
        XmlCharactersPolicy::StripDiscouraged => strip_discouraged_xml_chars(s),
    }
}

fn parse_strict_decimal(s: &str) -> Option<f64> {
    if s.is_empty() || s.trim() != s {
        return None;
    }
    let bytes = s.as_bytes();
    if !bytes
        .iter()
        .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
    {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn is_recognized_uri(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    (lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("ftp://")
        || lower.starts_with("ftps://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:"))
        && !s.contains(char::is_whitespace)
}

// ---------------------------------------------------------------------------
// Record projection (`sheet.records(options)` / `scannedSheet.records(options)`)

/// Returns the column letters of the first `width` columns at or after `col_start` that are not
/// in `hidden_cols`.
///
/// Projected rows drop the hidden columns when `visibleOnly` is set, so the value at offset `i`
/// of a row comes from the `i`-th remaining physical column, not from column `col_start + i`.
pub fn letter_headers(col_start: u32, hidden_cols: &BTreeSet<u32>, width: usize) -> Vec<String> {
    (col_start..=MAX_COL)
        .filter(|col| !hidden_cols.contains(col))
        .take(width)
        .map(col_to_letters)
        .collect()
}

/// Builds header keys and converts projected rows into [`XlsxRecord`] entries.
///
/// `hidden_cols` lists the columns that the projection omitted from every row, so that
/// `HeaderMode::Letters` names each value after its physical column.
pub fn build_records_from_rows(
    rows: Vec<(u32, Vec<XlsxValue>, Vec<Option<String>>)>,
    col_start: u32,
    hidden_cols: &BTreeSet<u32>,
    opts: &XlsxRecordOptions,
) -> XlsxResult<Vec<XlsxRecord>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let (raw_headers, data_start_idx): (Vec<String>, usize) =
        if opts.header_mode == HeaderMode::Letters {
            let max_w = rows.iter().map(|(_, v, _)| v.len()).max().unwrap_or(0);
            (letter_headers(col_start, hidden_cols, max_w), 0)
        } else if let Some(explicit) = &opts.headers {
            (explicit.clone(), 0)
        } else {
            // Locate header row: either explicit physical `header_row` or first selected row.
            let hdr_pos = if let Some(target_row) = opts.header_row {
                let Some(pos) = rows.iter().position(|(r, _, _)| *r == target_row) else {
                    return Ok(Vec::new());
                };
                pos
            } else {
                0
            };
            let (_, ref hdr_vals, ref hdr_formatted) = rows[hdr_pos];
            let keys = derive_headers(hdr_vals, hdr_formatted, opts)?;
            (keys, hdr_pos + 1)
        };

    // Apply aliases
    let final_headers: Vec<String> = raw_headers
        .into_iter()
        .map(|h| opts.aliases.get(&h).cloned().unwrap_or(h))
        .collect();

    let mut out = Vec::new();
    for (row_idx, vals, _) in rows.into_iter().skip(data_start_idx) {
        let mut map: BTreeMap<String, XlsxValue> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();

        for (col_off, key) in final_headers.iter().enumerate() {
            let val_opt = vals.get(col_off);
            let emitted: Option<XlsxValue> = match opts.value_policy {
                RecordValuePolicy::Native => match val_opt {
                    None => {
                        if opts.missing_as_null {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else {
                            None
                        }
                    }
                    Some(XlsxValue::Scalar(XlsxScalar::Null)) => {
                        if opts.blanks_as_null {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else {
                            None
                        }
                    }
                    Some(v) => Some(v.clone()),
                },
                RecordValuePolicy::SheetJs => match val_opt {
                    None => {
                        if let Some(fb) = &opts.fallback {
                            Some(XlsxValue::Scalar(fb.clone()))
                        } else if opts.missing_as_null {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else {
                            None
                        }
                    }
                    Some(XlsxValue::Scalar(XlsxScalar::Null)) => {
                        if let Some(fb) = &opts.fallback {
                            Some(XlsxValue::Scalar(fb.clone()))
                        } else if opts.blanks_as_null {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else {
                            None
                        }
                    }
                    Some(XlsxValue::Scalar(XlsxScalar::Error(e))) => {
                        if e.error == "#NULL!" {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else if let Some(fb) = &opts.fallback {
                            Some(XlsxValue::Scalar(fb.clone()))
                        } else if opts.blanks_as_null {
                            Some(XlsxValue::Scalar(XlsxScalar::Null))
                        } else {
                            None
                        }
                    }
                    Some(v) => Some(v.clone()),
                },
            };

            if let Some(v) = emitted {
                if !map.contains_key(key) {
                    order.push(key.clone());
                }
                // For repeated explicit headers (e.g. sheetjs), last emitted value wins;
                // skipped/missing leaves earlier value in place.
                map.insert(key.clone(), v);
            }
        }

        let pairs = order
            .into_iter()
            .filter_map(|k| map.remove(&k).map(|v| (k, v)))
            .collect();
        out.push(XlsxRecord {
            index: row_idx,
            values: pairs,
        });
    }

    Ok(out)
}

pub(crate) fn derive_headers(
    vals: &[XlsxValue],
    formatted: &[Option<String>],
    opts: &XlsxRecordOptions,
) -> XlsxResult<Vec<String>> {
    let dup_mode = opts.duplicate_headers.as_deref().unwrap_or("disambiguate");
    let mut used: HashSet<String> = HashSet::new();
    let mut keys = Vec::with_capacity(vals.len());

    // Pre-collect base names so generated keys never collide with later literal keys.
    let bases: Vec<Option<String>> = vals
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if opts.header_mode == HeaderMode::SheetJs {
                match v {
                    XlsxValue::Scalar(XlsxScalar::Null) => None,
                    XlsxValue::Scalar(XlsxScalar::String(s)) => Some(s.clone()),
                    _ => formatted
                        .get(i)
                        .and_then(|o| o.clone())
                        .or_else(|| value_to_header_string(v)),
                }
            } else {
                match v {
                    XlsxValue::Scalar(XlsxScalar::Null) => None,
                    XlsxValue::Scalar(XlsxScalar::String(s)) if s.is_empty() => None,
                    _ => value_to_header_string(v),
                }
            }
        })
        .collect();

    let all_literals: HashSet<String> = bases.iter().flatten().cloned().collect();

    for base_opt in bases {
        let base = match base_opt {
            Some(s) => s,
            None => "__EMPTY".to_owned(),
        };

        if !used.contains(&base) {
            used.insert(base.clone());
            keys.push(base);
        } else {
            match dup_mode {
                "error" => {
                    return Err(XlsxError::value(format!(
                        "duplicate header column {base:?}"
                    )));
                }
                "last" => {
                    keys.push(base);
                }
                _ => {
                    let mut n = 1u32;
                    loop {
                        let cand = format!("{base}_{n}");
                        if !used.contains(&cand) && !all_literals.contains(&cand) {
                            used.insert(cand.clone());
                            keys.push(cand);
                            break;
                        }
                        n += 1;
                    }
                }
            }
        }
    }

    Ok(keys)
}

fn value_to_header_string(v: &XlsxValue) -> Option<String> {
    match v {
        XlsxValue::Scalar(XlsxScalar::Null) => None,
        XlsxValue::Scalar(XlsxScalar::String(s)) => Some(s.clone()),
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
            Some(if *b { "TRUE" } else { "FALSE" }.to_owned())
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) => Some(format_shortest_f64(*n)),
        XlsxValue::Scalar(XlsxScalar::NumberToken(t)) => Some(t.number_text.clone()),
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => Some(format_shortest_f64(t.serial)),
        XlsxValue::Scalar(XlsxScalar::Error(e)) => Some(e.error.clone()),
        XlsxValue::RichText(runs) => Some(runs.iter().map(|r| r.text.as_str()).collect()),
        XlsxValue::Formula(f) => f
            .cached
            .as_deref()
            .and_then(|c| value_to_header_string(&XlsxValue::Scalar(c.clone())))
            .or_else(|| Some(format!("={}", f.formula))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xlsx::address::LongTextPolicy;

    #[test]
    fn rich_text_applies_utf16_truncation_policy() {
        // 20,000 emoji = 20,000 scalar values (< 32,767), 40,000 UTF-16 code units (> 32,767).
        let emoji_run = "😀".repeat(20_000);
        let coercion = XlsxCoercion {
            long_text: LongTextPolicy::TruncateUtf16,
            ..XlsxCoercion::default()
        };
        let coerced = coerce_input_value(
            XlsxValue::RichText(vec![XlsxRun {
                text: emoji_run,
                font: None,
            }]),
            CellCoord { row: 1, col: 1 },
            &coercion,
            None,
        )
        .unwrap();
        let Some(XlsxValue::RichText(runs)) = coerced.value else {
            panic!("expected rich text");
        };
        let combined: String = runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(combined.encode_utf16().count(), 32_766);
        assert_eq!(combined.chars().count(), 16_383);
    }

    #[test]
    fn display_format_applies_to_number_tokens() {
        let mut styles = StyleSheet::new_default();
        let xf_id = styles
            .patch_xf(
                None,
                &XlsxStyle {
                    number_format: Some("0.00".to_owned()),
                    ..XlsxStyle::default()
                },
            )
            .unwrap();
        let ctx = ProjectCellContext {
            date_system: DateSystem::Epoch1900,
            styles: &styles,
            style_id: Some(xf_id),
            sheet: None,
            address: None,
            for_js: false,
            raw_iso_text: None,
            raw_number_text: None,
        };
        let token_val = XlsxValue::Scalar(XlsxScalar::NumberToken(XlsxNumberToken {
            number_text: "1.2".to_owned(),
        }));
        for mode in [DisplayFormatMode::Excel, DisplayFormatMode::Numeric] {
            let proj = XlsxProjection {
                display_format: Some(mode),
                ..XlsxProjection::default()
            };
            let out = project_cell_value(&token_val, &proj, &ctx).unwrap();
            assert_eq!(
                out,
                XlsxValue::Scalar(XlsxScalar::String("1.20".to_owned()))
            );
        }
    }
}
