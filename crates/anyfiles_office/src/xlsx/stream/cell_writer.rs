use std::collections::BTreeMap;
use std::io::Write;

use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::XmlWriter;
use crate::ooxml::xml::chars::{escape_excel_xstring, needs_xml_space_preserve};
use crate::xlsx::address::{CellCoord, MAX_COL};
use crate::xlsx::dates::{DateSystem, format_serial_as_iso};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::numfmt::classify_temporal_format;
use crate::xlsx::projection::format_shortest_f64;
use crate::xlsx::shared_strings::{SharedStringTable, write_rich_runs_xml, write_t_element};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    DateStorage, StringStorage, XlsxColumnSpan, XlsxFormulaKind, XlsxLayout, XlsxScalar, XlsxValue,
};
use crate::xlsx::worksheet::ColAxisData;

pub(super) fn unwrap_number_token(val: XlsxValue) -> (XlsxValue, Option<String>) {
    match val {
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            let n = tok.number_text.parse::<f64>().unwrap_or(0.0);
            (
                XlsxValue::Scalar(XlsxScalar::Number(n)),
                Some(tok.number_text),
            )
        }
        other => (other, None),
    }
}

pub(super) fn resolve_stream_cell_style(
    style_name: Option<&str>,
    inline_style: Option<&crate::xlsx::types::XlsxStyle>,
    auto_style: Option<&crate::xlsx::types::XlsxStyle>,
    local_styles: &BTreeMap<String, u32>,
    styles: &mut StyleSheet,
) -> XlsxResult<Option<u32>> {
    let mut sid = if let Some(name) = style_name {
        if let Some(&local_id) = local_styles.get(name) {
            Some(local_id)
        } else {
            Some(styles.xf_for_named_style(name)?)
        }
    } else {
        None
    };
    if let Some(ast) = auto_style {
        sid = Some(styles.patch_xf(sid, ast)?);
    }
    if let Some(ist) = inline_style {
        sid = Some(styles.patch_xf(sid, ist)?);
    }
    Ok(sid)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write_stream_cell<W: Write>(
    w: &mut XmlWriter<W>,
    coord: CellCoord,
    sheet_name: &str,
    val: &XlsxValue,
    style_id: Option<u32>,
    default_date_format: Option<&str>,
    raw_num: Option<&str>,
    is_stub: bool,
    date_system: DateSystem,
    string_storage: StringStorage,
    date_storage: DateStorage,
    sst: &mut SharedStringTable,
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<()> {
    // Normalize native temporal variants up front before emitting `<c>` attributes so
    // an unstyled cell can receive a temporal number format XF before `s="..."` is written.
    let normalized_val: std::borrow::Cow<'_, XlsxValue> = match val {
        XlsxValue::Scalar(XlsxScalar::InvalidNativeDate) => {
            return Err(
                XlsxError::value("cannot serialize invalid native Date(NaN)")
                    .with_cell(sheet_name, coord.to_a1()),
            );
        }
        XlsxValue::Scalar(
            sc @ (XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)),
        ) => {
            let t = crate::xlsx::worksheet::native_temporal_to_xlsx_temporal(sc, date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                .expect("matched native temporal variant");
            std::borrow::Cow::Owned(XlsxValue::Scalar(XlsxScalar::Temporal(t)))
        }
        other => std::borrow::Cow::Borrowed(other),
    };

    let (nf_id, custom) = style_id
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let style_temporal = classify_temporal_format(Some(nf_id), custom, None);

    let mut effective_style_id = style_id;
    if let XlsxValue::Scalar(XlsxScalar::Temporal(t)) = normalized_val.as_ref() {
        let will_emit_iso = date_storage == DateStorage::Iso
            && format_serial_as_iso(t.serial, t.kind, date_system).is_some();
        if !will_emit_iso && style_temporal.is_none() {
            let mask = default_date_format
                .filter(|m| classify_temporal_format(None, Some(m), None) == Some(t.kind))
                .unwrap_or_else(|| crate::xlsx::numfmt::default_format_for_temporal(t.kind));
            effective_style_id = Some(styles.patch_xf(
                effective_style_id,
                &crate::xlsx::types::XlsxStyle {
                    number_format: Some(mask.to_owned()),
                    ..crate::xlsx::types::XlsxStyle::default()
                },
            )?);
        }
    }

    let mut c = w.start_element("c")?;
    c.attr("r", &coord.to_a1())?;
    if let Some(sid) = effective_style_id {
        c.attr("s", &sid.to_string())?;
    }

    match normalized_val.as_ref() {
        XlsxValue::Scalar(XlsxScalar::Null) => {
            let _ = is_stub;
            c.finish_empty()?;
        }
        XlsxValue::Scalar(XlsxScalar::String(s)) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_plain(s);
                c.attr("t", "s")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&idx.to_string())?;
                w.end_element("v")?;
                w.end_element("c")?;
            }
            StringStorage::Inline => {
                c.attr("t", "inlineStr")?;
                c.finish()?;
                w.start_element("is")?.finish()?;
                write_t_element(w, s)?;
                w.end_element("is")?;
                w.end_element("c")?;
            }
        },
        XlsxValue::RichText(runs) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_rich(runs);
                c.attr("t", "s")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&idx.to_string())?;
                w.end_element("v")?;
                w.end_element("c")?;
            }
            StringStorage::Inline => {
                c.attr("t", "inlineStr")?;
                c.finish()?;
                w.start_element("is")?.finish()?;
                write_rich_runs_xml(w, runs, s_ns)?;
                w.end_element("is")?;
                w.end_element("c")?;
            }
        },
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
            c.attr("t", "b")?;
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(if *b { "1" } else { "0" })?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Error(e)) => {
            c.attr("t", "e")?;
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&e.error)?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            if let Some(tk) = style_temporal
                && date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(*n, tk, date_system)
            {
                c.attr("t", "d")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&iso)?;
                w.end_element("v")?;
                w.end_element("c")?;
                return Ok(());
            }
            c.finish()?;
            w.start_element("v")?.finish()?;
            if let Some(rn) = raw_num {
                w.write_text(rn)?;
            } else {
                w.write_text(&format_shortest_f64(*n))?;
            }
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            if date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(t.serial, t.kind, date_system)
            {
                c.attr("t", "d")?;
                c.finish()?;
                w.start_element("v")?.finish()?;
                w.write_text(&iso)?;
                w.end_element("v")?;
                w.end_element("c")?;
                return Ok(());
            }
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&format_shortest_f64(t.serial))?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Formula(f) => {
            if f.kind == XlsxFormulaKind::Dynamic {
                c.attr("cm", "1")?;
            }
            let cached_type = f.cached.as_deref().and_then(|sc| match sc {
                XlsxScalar::String(_) => Some("str"),
                XlsxScalar::Bool(_) => Some("b"),
                XlsxScalar::Error(_) => Some("e"),
                _ => None,
            });
            if let Some(ct) = cached_type {
                c.attr("t", ct)?;
            }
            c.finish()?;
            let mut f_el = w.start_element("f")?;
            if f.kind == XlsxFormulaKind::Array || f.kind == XlsxFormulaKind::Dynamic {
                f_el.attr("t", "array")?;
                f_el.attr("ref", f.range.as_deref().unwrap_or(&coord.to_a1()))?;
            }
            f_el.finish()?;
            w.write_text(&f.formula)?;
            w.end_element("f")?;
            if let Some(sc) = f.cached.as_deref() {
                match sc {
                    XlsxScalar::Null => {}
                    XlsxScalar::String(s) => {
                        let esc = escape_excel_xstring(s);
                        let mut v = w.start_element("v")?;
                        if needs_xml_space_preserve(&esc) {
                            v.attr("xml:space", "preserve")?;
                        }
                        v.finish()?;
                        w.write_text(&esc)?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Bool(b) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(if *b { "1" } else { "0" })?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Error(e) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&e.error)?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Number(n) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(*n))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::Temporal(t) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(t.serial))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::NativeDateMillis(_)
                    | XlsxScalar::NativeDateTime { .. }
                    | XlsxScalar::NativeDurationMicros(_) => {
                        let t = crate::xlsx::worksheet::native_temporal_to_xlsx_temporal(
                            sc,
                            date_system,
                        )
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        .expect("matched native temporal variant");
                        w.start_element("v")?.finish()?;
                        w.write_text(&format_shortest_f64(t.serial))?;
                        w.end_element("v")?;
                    }
                    XlsxScalar::InvalidNativeDate => {
                        return Err(XlsxError::value(
                            "cannot serialize invalid native Date(NaN) in formula cache",
                        )
                        .with_cell(sheet_name, coord.to_a1()));
                    }
                    XlsxScalar::NumberToken(tok) => {
                        w.start_element("v")?.finish()?;
                        w.write_text(&tok.number_text)?;
                        w.end_element("v")?;
                    }
                }
            }
            w.end_element("c")?;
        }
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            c.finish()?;
            w.start_element("v")?.finish()?;
            w.write_text(&tok.number_text)?;
            w.end_element("v")?;
            w.end_element("c")?;
        }
        XlsxValue::Scalar(
            XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)
            | XlsxScalar::InvalidNativeDate,
        ) => unreachable!("native temporal variants normalized above"),
    }
    Ok(())
}

pub(super) fn apply_column_spans(
    col_axes: &mut BTreeMap<u32, ColAxisData>,
    spans: &[XlsxColumnSpan],
    styles: &mut StyleSheet,
) -> XlsxResult<()> {
    for span in spans {
        if span.first == 0 || span.last < span.first || span.last > MAX_COL {
            return Err(XlsxError::value(format!(
                "invalid column span {}..={}",
                span.first, span.last
            )));
        }
        let sid = match &span.layout.style {
            Some(st) => Some(styles.patch_xf(None, st)?),
            None => None,
        };
        let width_chars = span
            .layout
            .size
            .or_else(|| span.layout.pixels.map(|px| ((px - 5.0) / 7.0).max(0.0)));
        for c in span.first..=span.last {
            let entry = col_axes.entry(c).or_default();
            if let Some(w) = width_chars {
                entry.width = Some(w);
            }
            if let Some(h) = span.layout.hidden {
                entry.hidden = Some(h);
            }
            if let Some(ol) = span.layout.outline_level {
                entry.outline_level = Some(ol);
            }
            if let Some(col) = span.layout.collapsed {
                entry.collapsed = Some(col);
            }
            if let Some(s) = sid {
                entry.style_id = Some(s);
            }
        }
    }
    Ok(())
}

pub(super) fn patch_stream_layout(base: &mut XlsxLayout, patch: &XlsxLayout) -> XlsxResult<()> {
    // Reuse Worksheet::set_layout validation logic by creating a lightweight temporary worksheet!
    let mut tmp = crate::xlsx::worksheet::Worksheet::new(
        0,
        "tmp".to_owned(),
        PartName::parse("/xl/worksheets/sheet1.xml").expect("valid"),
    );
    tmp.layout = base.clone();
    tmp.set_layout(patch)?;
    *base = tmp.layout;
    Ok(())
}
