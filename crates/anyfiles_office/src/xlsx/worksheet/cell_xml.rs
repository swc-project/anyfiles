use std::collections::BTreeMap;

use super::cells::native_temporal_to_xlsx_temporal;
use super::{StoredCellData, parse_bool_attr, s_elem};
use crate::ooxml::ns::SPREADSHEETML;
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange};
use crate::xlsx::dates::{DateSystem, TemporalKind, format_serial_as_iso, rebase_calendar_serial};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::formula::translate_formula;
use crate::xlsx::numfmt::{classify_temporal_format, default_format_for_temporal};
use crate::xlsx::projection::{format_shortest_f64, iso_string_to_temporal};
use crate::xlsx::shared_strings::{SharedStringTable, build_inline_str_element};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    DateStorage, StringStorage, WriteFormulasMode, XlsxErrorValue, XlsxFormula, XlsxFormulaGroup,
    XlsxFormulaKind, XlsxRun, XlsxScalar, XlsxStyle, XlsxTemporal, XlsxValue,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_cell_element(
    c_el: &XmlElement,
    coord: CellCoord,
    sst: &SharedStringTable,
    styles: &StyleSheet,
    date_system: DateSystem,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    formula_groups: &mut BTreeMap<CellCoord, XlsxFormulaGroup>,
    sheet_name: &str,
) -> XlsxResult<StoredCellData> {
    let style_id = c_el.attr("s").and_then(|s| s.parse::<u32>().ok());
    let cell_type = c_el.attr("t").unwrap_or("n");
    let cm_attr = c_el.attr("cm");
    let v_el = c_el.child(Some(SPREADSHEETML), "v");
    let f_el = c_el.child(Some(SPREADSHEETML), "f");
    let is_el = c_el.child(Some(SPREADSHEETML), "is");

    let (num_fmt_id, custom_code) = style_id
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let temporal_kind = classify_temporal_format(Some(num_fmt_id), custom_code, None);

    // Formula cell
    if let Some(f) = f_el {
        let f_type = f.attr("t").unwrap_or("normal");
        let f_ref = f.attr("ref").map(str::to_owned);
        let f_si = f.attr("si").and_then(|s| s.parse::<u32>().ok());
        let raw_expr = f.text_content();

        let (expr, kind, range, group_master) = match f_type {
            "shared" => {
                if let Some(si) = f_si {
                    if !raw_expr.is_empty() {
                        let grp_range = f_ref
                            .as_deref()
                            .and_then(|r| CellRange::parse_a1(r).ok())
                            .unwrap_or_else(|| CellRange::single(coord));
                        shared_templates.insert(si, (coord, grp_range, raw_expr.clone()));
                        formula_groups.insert(
                            coord,
                            XlsxFormulaGroup {
                                master: coord.to_a1(),
                                range: grp_range.to_a1(),
                                kind: "shared".to_owned(),
                                formula: Some(raw_expr.clone()),
                                input1: None,
                                input2: None,
                                row_input: None,
                                two_dimensional: None,
                                deleted1: None,
                                deleted2: None,
                            },
                        );
                        (raw_expr, XlsxFormulaKind::Normal, None, Some(coord))
                    } else if let Some((master, _, master_expr)) = shared_templates.get(&si) {
                        let translated = translate_formula(
                            master_expr,
                            i64::from(coord.row) - i64::from(master.row),
                            i64::from(coord.col) - i64::from(master.col),
                        );
                        (translated, XlsxFormulaKind::Normal, None, Some(*master))
                    } else {
                        (raw_expr, XlsxFormulaKind::Normal, None, None)
                    }
                } else {
                    (raw_expr, XlsxFormulaKind::Normal, None, None)
                }
            }
            "array" => {
                let kind = if cm_attr.is_some() {
                    XlsxFormulaKind::Dynamic
                } else {
                    XlsxFormulaKind::Array
                };
                let grp_range = f_ref.clone().unwrap_or_else(|| coord.to_a1());
                formula_groups.insert(
                    coord,
                    XlsxFormulaGroup {
                        master: coord.to_a1(),
                        range: grp_range.clone(),
                        kind: kind.as_str().to_owned(),
                        formula: Some(raw_expr.clone()),
                        input1: None,
                        input2: None,
                        row_input: None,
                        two_dimensional: None,
                        deleted1: None,
                        deleted2: None,
                    },
                );
                (raw_expr, kind, Some(grp_range), Some(coord))
            }
            "dataTable" => {
                let grp_range = f_ref.clone().unwrap_or_else(|| coord.to_a1());
                formula_groups.insert(
                    coord,
                    XlsxFormulaGroup {
                        master: coord.to_a1(),
                        range: grp_range.clone(),
                        kind: "whatIf".to_owned(),
                        formula: None,
                        input1: f.attr("r1").map(str::to_owned),
                        input2: f.attr("r2").map(str::to_owned),
                        row_input: parse_bool_attr(f.attr("dtr")),
                        two_dimensional: parse_bool_attr(f.attr("dt2D")),
                        deleted1: parse_bool_attr(f.attr("del1")),
                        deleted2: parse_bool_attr(f.attr("del2")),
                    },
                );
                (
                    raw_expr,
                    XlsxFormulaKind::Normal,
                    Some(grp_range),
                    Some(coord),
                )
            }
            _ => (raw_expr, XlsxFormulaKind::Normal, None, None),
        };

        let mut raw_num = None;
        let cached: Option<Box<XlsxScalar>> = if let Some(v) = v_el {
            let txt = v.text_content();
            match cell_type {
                "str" => Some(Box::new(XlsxScalar::String(
                    crate::ooxml::xml::chars::unescape_excel_xstring(&txt),
                ))),
                "b" => Some(Box::new(XlsxScalar::Bool(
                    txt == "1" || txt.eq_ignore_ascii_case("true"),
                ))),
                "e" => Some(Box::new(XlsxScalar::Error(XlsxErrorValue { error: txt }))),
                "d" => {
                    let temp = iso_string_to_temporal(&txt, date_system)?;
                    Some(Box::new(XlsxScalar::Temporal(temp)))
                }
                _ => {
                    if txt.is_empty() {
                        None
                    } else if let Ok(n) = txt.trim().parse::<f64>()
                        && n.is_finite()
                    {
                        raw_num = Some(txt);
                        if let Some(tk) = temporal_kind {
                            Some(Box::new(XlsxScalar::Temporal(XlsxTemporal {
                                serial: n,
                                kind: tk,
                            })))
                        } else {
                            Some(Box::new(XlsxScalar::Number(n)))
                        }
                    } else {
                        None
                    }
                }
            }
        } else {
            None
        };

        return Ok(StoredCellData {
            value: XlsxValue::Formula(XlsxFormula {
                formula: expr,
                cached,
                range,
                kind,
            }),
            style_id,
            shared_string_index: None,
            raw_number_text: raw_num,
            raw_iso_text: None,
            formula_group_master: group_master,
        });
    }

    // Non-formula cells
    match cell_type {
        "s" => {
            // Spec: a nonformula cell of type s with no direct v child or an empty direct v element
            // is a physical blank! Omit sharedStringIndex.
            let Some(v) = v_el else {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            };
            let txt = v.direct_text();
            if txt.is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let idx: u32 = txt.trim().parse().map_err(|_| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!("malformed shared string index {txt:?}"),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let entry = sst.get(idx).ok_or_else(|| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!(
                        "shared string index {idx} out of bounds (table length {})",
                        sst.len()
                    ),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let val = if let Some(runs) = &entry.runs {
                XlsxValue::RichText(runs.clone())
            } else {
                XlsxValue::Scalar(XlsxScalar::String(entry.text.clone()))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: Some(idx),
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "inlineStr" => {
            let val = if let Some(is) = is_el {
                parse_inline_str_element(is)
            } else {
                XlsxValue::Scalar(XlsxScalar::String(String::new()))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "str" => {
            let txt = v_el
                .map(|v| crate::ooxml::xml::chars::unescape_excel_xstring(&v.text_content()))
                .unwrap_or_default();
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::String(txt)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "b" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            let b = txt.trim() == "1" || txt.trim().eq_ignore_ascii_case("true");
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Bool(b)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "e" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue { error: txt })),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
        "d" => {
            let txt = v_el.map(XmlElement::text_content).unwrap_or_default();
            if txt.trim().is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let temp = iso_string_to_temporal(&txt, date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
            Ok(StoredCellData {
                value: XlsxValue::Scalar(XlsxScalar::Temporal(temp)),
                style_id,
                shared_string_index: None,
                raw_number_text: None,
                raw_iso_text: Some(txt),
                formula_group_master: None,
            })
        }
        _ => {
            // Numeric or physical blank
            let Some(v) = v_el else {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            };
            let txt = v.text_content();
            if txt.trim().is_empty() {
                return Ok(StoredCellData {
                    value: XlsxValue::Scalar(XlsxScalar::Null),
                    style_id,
                    shared_string_index: None,
                    raw_number_text: None,
                    raw_iso_text: None,
                    formula_group_master: None,
                });
            }
            let num: f64 = txt
                .trim()
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())
                .ok_or_else(|| {
                    XlsxError::invalid(
                        Some(XlsxErrorReason::InvalidXml),
                        format!("invalid numeric cell value {txt:?}"),
                    )
                    .with_cell(sheet_name, coord.to_a1())
                })?;
            let val = if let Some(tk) = temporal_kind {
                XlsxValue::Scalar(XlsxScalar::Temporal(XlsxTemporal {
                    serial: num,
                    kind: tk,
                }))
            } else {
                XlsxValue::Scalar(XlsxScalar::Number(num))
            };
            Ok(StoredCellData {
                value: val,
                style_id,
                shared_string_index: None,
                raw_number_text: Some(txt),
                raw_iso_text: None,
                formula_group_master: None,
            })
        }
    }
}

fn parse_inline_str_element(is_el: &XmlElement) -> XlsxValue {
    let mut runs = Vec::new();
    let mut is_rich = false;
    let mut text = String::new();
    for ch in is_el.child_elements() {
        if ch.name.matches(Some(SPREADSHEETML), "r") {
            is_rich = true;
            let font = ch
                .child(Some(SPREADSHEETML), "rPr")
                .map(crate::xlsx::styles::parse_font_element);
            let t = ch
                .child(Some(SPREADSHEETML), "t")
                .map(|e| crate::ooxml::xml::chars::unescape_excel_xstring(&e.text_content()))
                .unwrap_or_default();
            runs.push(XlsxRun { text: t, font });
        } else if ch.name.matches(Some(SPREADSHEETML), "t") {
            text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(
                &ch.text_content(),
            ));
        }
    }
    if is_rich {
        XlsxValue::RichText(runs)
    } else {
        XlsxValue::Scalar(XlsxScalar::String(text))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn serialize_cell_element(
    coord: CellCoord,
    cell: &StoredCellData,
    effective_sid: Option<u32>,
    default_date_format: Option<&str>,
    sheet_name: &str,
    formula_groups: &BTreeMap<CellCoord, XlsxFormulaGroup>,
    shared_si: &BTreeMap<CellCoord, u32>,
    src_date_system: DateSystem,
    target_date_system: DateSystem,
    string_storage: StringStorage,
    date_storage: DateStorage,
    formulas_mode: WriteFormulasMode,
    sst: &mut SharedStringTable,
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<XmlElement> {
    let mut c_el = s_elem("c", s_ns);
    c_el.set_attr(QName::local("r"), coord.to_a1());
    if let Some(sid) = cell.style_id {
        c_el.set_attr(QName::local("s"), sid.to_string());
    }

    let (nf_id, custom) = effective_sid
        .map(|sid| styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let style_temporal = classify_temporal_format(Some(nf_id), custom, None);

    // Handle formulas: 'cachedValues' materialization
    let effective_value = match (&cell.value, formulas_mode) {
        (XlsxValue::Formula(f), WriteFormulasMode::CachedValues) => match &f.cached {
            Some(c) => XlsxValue::Scalar((**c).clone()),
            None => XlsxValue::Scalar(XlsxScalar::Null),
        },
        (other, _) => other.clone(),
    };

    match effective_value {
        XlsxValue::Scalar(XlsxScalar::Null) => {
            // Physical blank: just <c r="..." s="..."/>
        }
        XlsxValue::Scalar(XlsxScalar::String(s)) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_plain(&s);
                c_el.set_attr(QName::local("t"), "s");
                let mut v = s_elem("v", s_ns);
                v.set_text(idx.to_string());
                c_el.children.push(XmlNode::Element(v));
            }
            StringStorage::Inline => {
                c_el.set_attr(QName::local("t"), "inlineStr");
                c_el.children
                    .push(XmlNode::Element(build_inline_str_element(
                        Some(&s),
                        None,
                        s_ns,
                    )));
            }
        },
        XlsxValue::RichText(runs) => match string_storage {
            StringStorage::Shared => {
                let idx = sst.intern_rich(&runs);
                c_el.set_attr(QName::local("t"), "s");
                let mut v = s_elem("v", s_ns);
                v.set_text(idx.to_string());
                c_el.children.push(XmlNode::Element(v));
            }
            StringStorage::Inline => {
                c_el.set_attr(QName::local("t"), "inlineStr");
                c_el.children
                    .push(XmlNode::Element(build_inline_str_element(
                        None,
                        Some(&runs),
                        s_ns,
                    )));
            }
        },
        XlsxValue::Scalar(XlsxScalar::Bool(b)) => {
            c_el.set_attr(QName::local("t"), "b");
            let mut v = s_elem("v", s_ns);
            v.set_text(if b { "1" } else { "0" });
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::Error(e)) => {
            c_el.set_attr(QName::local("t"), "e");
            let mut v = s_elem("v", s_ns);
            v.set_text(e.error);
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::Number(n)) => {
            // Rebase calendar serial if formatted as a calendar date/datetime and epoch changed!
            let is_calendar = matches!(
                style_temporal,
                Some(TemporalKind::Date | TemporalKind::DateTime)
            );
            let final_n = if is_calendar && src_date_system != target_date_system {
                rebase_calendar_serial(n, src_date_system, target_date_system)
                    .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
            } else {
                n
            };
            if let Some(tk) = style_temporal
                && date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(final_n, tk, target_date_system)
            {
                c_el.set_attr(QName::local("t"), "d");
                let mut v = s_elem("v", s_ns);
                v.set_text(iso);
                c_el.children.push(XmlNode::Element(v));
                return Ok(c_el);
            }
            let mut v = s_elem("v", s_ns);
            if src_date_system == target_date_system
                && let Some(raw) = &cell.raw_number_text
            {
                v.set_text(raw.as_str());
            } else {
                v.set_text(format_shortest_f64(final_n));
            }
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(
            s @ (XlsxScalar::Temporal(_)
            | XlsxScalar::NativeDateMillis(_)
            | XlsxScalar::NativeDateTime { .. }
            | XlsxScalar::NativeDurationMicros(_)),
        ) => {
            let (t, already_target_epoch) = match s {
                XlsxScalar::Temporal(t) => (t, false),
                ref native => (
                    native_temporal_to_xlsx_temporal(native, target_date_system)
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        .expect("matched native temporal variant"),
                    true,
                ),
            };
            let is_calendar = matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime);
            let final_serial =
                if !already_target_epoch && is_calendar && src_date_system != target_date_system {
                    rebase_calendar_serial(t.serial, src_date_system, target_date_system)
                        .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                } else {
                    t.serial
                };
            if date_storage == DateStorage::Iso
                && let Some(iso) = format_serial_as_iso(final_serial, t.kind, target_date_system)
            {
                c_el.set_attr(QName::local("t"), "d");
                let mut v = s_elem("v", s_ns);
                v.set_text(iso);
                c_el.children.push(XmlNode::Element(v));
                return Ok(c_el);
            }
            if style_temporal.is_none() {
                let mask = default_date_format
                    .filter(|m| classify_temporal_format(None, Some(m), None) == Some(t.kind))
                    .unwrap_or_else(|| default_format_for_temporal(t.kind));
                let patched_sid = styles.patch_xf(
                    effective_sid,
                    &XlsxStyle {
                        number_format: Some(mask.to_owned()),
                        ..XlsxStyle::default()
                    },
                )?;
                c_el.set_attr(QName::local("s"), patched_sid.to_string());
            }
            let mut v = s_elem("v", s_ns);
            v.set_text(format_shortest_f64(final_serial));
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Scalar(XlsxScalar::InvalidNativeDate) => {
            return Err(
                XlsxError::value("cannot serialize invalid native Date(NaN)")
                    .with_cell(sheet_name, coord.to_a1()),
            );
        }
        XlsxValue::Scalar(XlsxScalar::NumberToken(tok)) => {
            let mut v = s_elem("v", s_ns);
            v.set_text(tok.number_text);
            c_el.children.push(XmlNode::Element(v));
        }
        XlsxValue::Formula(f) => {
            let mut f_el = s_elem("f", s_ns);
            let mut emit_expr = true;
            if let Some(master) = cell.formula_group_master
                && let Some(grp) = formula_groups.get(&master)
            {
                match grp.kind.as_str() {
                    "shared" => {
                        if let Some(&si) = shared_si.get(&master) {
                            f_el.set_attr(QName::local("t"), "shared");
                            f_el.set_attr(QName::local("si"), si.to_string());
                            if master == coord {
                                f_el.set_attr(QName::local("ref"), &grp.range);
                            } else {
                                emit_expr = false;
                            }
                        }
                    }
                    "whatIf" if master == coord => {
                        f_el.set_attr(QName::local("t"), "dataTable");
                        f_el.set_attr(QName::local("ref"), &grp.range);
                        if grp.two_dimensional == Some(true) {
                            f_el.set_attr(QName::local("dt2D"), "1");
                        }
                        if grp.row_input == Some(true) {
                            f_el.set_attr(QName::local("dtr"), "1");
                        }
                        if let Some(r1) = &grp.input1 {
                            f_el.set_attr(QName::local("r1"), r1);
                        }
                        if let Some(r2) = &grp.input2 {
                            f_el.set_attr(QName::local("r2"), r2);
                        }
                        if grp.deleted1 == Some(true) {
                            f_el.set_attr(QName::local("del1"), "1");
                        }
                        if grp.deleted2 == Some(true) {
                            f_el.set_attr(QName::local("del2"), "1");
                        }
                        emit_expr = false;
                    }
                    _ => {}
                }
            }
            if f.kind == XlsxFormulaKind::Array || f.kind == XlsxFormulaKind::Dynamic {
                f_el.set_attr(QName::local("t"), "array");
                f_el.set_attr(
                    QName::local("ref"),
                    f.range.as_deref().unwrap_or(&coord.to_a1()),
                );
                if f.kind == XlsxFormulaKind::Dynamic {
                    c_el.set_attr(QName::local("cm"), "1");
                }
            }
            if emit_expr {
                f_el.set_text(&f.formula);
            }
            c_el.children.push(XmlNode::Element(f_el));

            if let Some(cached) = &f.cached {
                match cached.as_ref() {
                    XlsxScalar::Null => {}
                    XlsxScalar::String(s) => {
                        c_el.set_attr(QName::local("t"), "str");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(crate::ooxml::xml::chars::escape_excel_xstring(s));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Bool(b) => {
                        c_el.set_attr(QName::local("t"), "b");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(if *b { "1" } else { "0" });
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Error(e) => {
                        c_el.set_attr(QName::local("t"), "e");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(&e.error);
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Number(n) => {
                        let is_cal = matches!(
                            style_temporal,
                            Some(TemporalKind::Date | TemporalKind::DateTime)
                        );
                        let final_n = if is_cal && src_date_system != target_date_system {
                            rebase_calendar_serial(*n, src_date_system, target_date_system)
                                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        } else {
                            *n
                        };
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(final_n));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::Temporal(t) => {
                        let is_cal = matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime);
                        let final_s = if is_cal && src_date_system != target_date_system {
                            rebase_calendar_serial(t.serial, src_date_system, target_date_system)
                                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                        } else {
                            t.serial
                        };
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(final_s));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::NativeDateMillis(_)
                    | XlsxScalar::NativeDateTime { .. }
                    | XlsxScalar::NativeDurationMicros(_) => {
                        let t = native_temporal_to_xlsx_temporal(cached, target_date_system)
                            .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?
                            .expect("matched native temporal variant");
                        let mut v = s_elem("v", s_ns);
                        v.set_text(format_shortest_f64(t.serial));
                        c_el.children.push(XmlNode::Element(v));
                    }
                    XlsxScalar::InvalidNativeDate => {
                        return Err(XlsxError::value(
                            "cannot serialize invalid native Date(NaN) in formula cache",
                        )
                        .with_cell(sheet_name, coord.to_a1()));
                    }
                    XlsxScalar::NumberToken(tok) => {
                        let mut v = s_elem("v", s_ns);
                        v.set_text(&tok.number_text);
                        c_el.children.push(XmlNode::Element(v));
                    }
                }
            }
        }
    }

    Ok(c_el)
}
