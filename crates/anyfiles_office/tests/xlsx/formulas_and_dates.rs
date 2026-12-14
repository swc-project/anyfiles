use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::dates::{
    DateEpochMode, DateSystem, NativeDateValue, PrecisionMode, rebase_calendar_serial,
    serial_to_native_datetime,
};
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::formula::formula_references;
use anyfiles_office::xlsx::types::{
    NonFinitePolicy, XlsxCoercion, XlsxErrorValue, XlsxFormulaKind, XlsxInputCell, XlsxProjection,
    XlsxReadOptions, XlsxScalar, XlsxValue, XlsxWriteOptions, XmlCharactersPolicy,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;
use chrono::DateTime;

use crate::{num, row_cells, str_val};

#[test]
fn formula_references_spec_example() {
    let refs =
        formula_references("IF(LOG10(1E+10)>1,B1_Data+$B3,'O''Brien, West'!$A$1:B2)").unwrap();
    assert_eq!(refs, vec!["B1_Data", "$B3", "'O''Brien, West'!$A$1:B2"]);
}

#[test]
fn date_precision_modes_and_calendar_rebasing() {
    // 1. jsMillisecond rounding
    let NativeDateValue::UnixMillis(ms) = serial_to_native_datetime(
        45000.0000004456,
        DateSystem::Epoch1900,
        DateEpochMode::Excel,
        PrecisionMode::JsMillisecond,
        true,
    )
    .unwrap() else {
        panic!("expected UnixMillis");
    };
    let dt = DateTime::from_timestamp_millis(ms).unwrap();
    assert_eq!(
        dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        "2023-03-15T00:00:00.039Z"
    );

    // 2. sheetjsMillisecond (three boundary serials -> .000, .001, .002)
    for (serial, expected_ms) in [
        (45292.43471065972, "000"),
        (45292.434710662616, "001"),
        (45292.434710671296, "002"),
    ] {
        let NativeDateValue::UnixMillis(ms) = serial_to_native_datetime(
            serial,
            DateSystem::Epoch1900,
            DateEpochMode::Excel,
            PrecisionMode::SheetJsMillisecond,
            true,
        )
        .unwrap() else {
            panic!("expected UnixMillis");
        };
        let d = DateTime::from_timestamp_millis(ms).unwrap();
        let formatted = d.format("%S%.3f").to_string();
        assert!(
            formatted.ends_with(expected_ms),
            "serial {serial} produced {formatted}, expected suffix {expected_ms}"
        );
    }

    // 3. Rebase 1900 -> 1904 (45292.5 -> 43830.5)
    assert_eq!(
        rebase_calendar_serial(45292.5, DateSystem::Epoch1900, DateSystem::Epoch1904).unwrap(),
        43830.5
    );
    // Serial 60 (1900-02-29) cannot be represented in 1904
    let leap_err =
        rebase_calendar_serial(60.0, DateSystem::Epoch1900, DateSystem::Epoch1904).unwrap_err();
    assert_eq!(leap_err.code, XlsxErrorCode::Value);
}

#[test]
fn coercions_legacy_arrays_future_functions_and_non_finite() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();

    let coercion = XlsxCoercion {
        strings_to_numbers: true,
        strings_to_formulas: true,
        legacy_array_formulas: true,
        expand_future_functions: true,
        detect_dynamic_functions: true,
        strings_to_urls: true,
        non_finite: NonFinitePolicy::NativeError,
        xml_characters: XmlCharactersPolicy::Strip,
        ..Default::default()
    };

    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[row_cells(vec![
                XlsxInputCell::Value(str_val("42.5")),
                XlsxInputCell::Value(str_val("=XLOOKUP(A1,B1:B5,C1:C5)")),
                XlsxInputCell::Value(str_val("{=SUM(A1:A5*B1:B5)}")),
                XlsxInputCell::Value(str_val("=UNIQUE(A1:A5)")),
                XlsxInputCell::Value(str_val("https://swc.rs")),
                XlsxInputCell::Value(num(f64::NAN)),
                XlsxInputCell::Value(str_val("ok\u{0000}text")),
            ])],
            &coercion,
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;

    let ws = wb.worksheet_at(idx).unwrap();
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap(),
        num(42.5)
    );
    match ws
        .get(
            CellCoord::parse_a1("B1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert!(f.formula.contains("_xlfn.XLOOKUP")),
        other => panic!("expected formula, got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("C1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => {
            assert_eq!(f.kind, XlsxFormulaKind::Array);
            assert_eq!(f.formula, "SUM(A1:A5*B1:B5)");
        }
        other => panic!("expected legacy array formula, got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("D1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => {
            assert_eq!(f.kind, XlsxFormulaKind::Dynamic);
            assert!(f.formula.contains("_xlfn.UNIQUE"));
        }
        other => panic!("expected dynamic array formula, got {other:?}"),
    }
    assert_eq!(
        ws.links
            .get(&CellCoord::parse_a1("E1").unwrap())
            .and_then(|l| l.target.as_deref()),
        Some("https://swc.rs")
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("F1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue {
            error: "#VALUE!".to_owned(),
        }))
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("G1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap(),
        str_val("oktext")
    );
}

#[test]
fn replacing_shared_formula_master_materializes_followers() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            master: "B1".to_owned(),
            range: "B1:B3".to_owned(),
            kind: "shared".to_owned(),
            formula: Some("A1*2".to_owned()),
            input1: None,
            input2: None,
            row_input: None,
            two_dimensional: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
        // Replace master via `set`
        ws.set(CellCoord::parse_a1("B1").unwrap(), num(99.0), &mut styles)
            .unwrap();

        // Second shared group replaced via `write_rows`
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            master: "C1".to_owned(),
            range: "C1:C2".to_owned(),
            kind: "shared".to_owned(),
            formula: Some("A1+1".to_owned()),
            input1: None,
            input2: None,
            row_input: None,
            two_dimensional: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
        ws.write_rows(
            CellCoord::parse_a1("C1").unwrap(),
            &[row_cells(vec![XlsxInputCell::Value(num(7.0))])],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws2 = wb2.worksheet_at(0).unwrap();

    let proj = XlsxProjection {
        formulas: anyfiles_office::xlsx::FormulaProjection::Formula,
        ..XlsxProjection::default()
    };
    assert_eq!(
        ws2.get(
            CellCoord::parse_a1("B1").unwrap(),
            &proj,
            wb2.date_system,
            &wb2.styles,
            false
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::Number(99.0))
    );
    match ws2
        .get(
            CellCoord::parse_a1("B2").unwrap(),
            &proj,
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2*2"),
        other => panic!("expected formula in B2, got {other:?}"),
    }
    match ws2
        .get(
            CellCoord::parse_a1("B3").unwrap(),
            &proj,
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A3*2"),
        other => panic!("expected formula in B3, got {other:?}"),
    }
    match ws2
        .get(
            CellCoord::parse_a1("C2").unwrap(),
            &proj,
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2+1"),
        other => panic!("expected formula in C2, got {other:?}"),
    }
}

#[test]
fn what_if_formula_group_materializes_master_and_roundtrips() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("WhatIf", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        // Seed scalar value on master cell before creating whatIf group
        ws.set(CellCoord::parse_a1("B2").unwrap(), num(42.0), &mut styles)
            .unwrap();
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            master: "B2".to_owned(),
            range: "B2:C3".to_owned(),
            kind: "whatIf".to_owned(),
            formula: None,
            input1: Some("A1".to_owned()),
            input2: Some("A2".to_owned()),
            row_input: Some(false),
            two_dimensional: Some(true),
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
    }
    wb.styles = styles;

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws2 = wb2.worksheet_at(0).unwrap();
    let grp = ws2
        .formula_groups
        .get(&CellCoord::parse_a1("B2").unwrap())
        .expect("whatIf formula group must survive save/reopen");
    assert_eq!(grp.kind, "whatIf");
    assert_eq!(grp.range, "B2:C3");
    assert_eq!(grp.input1.as_deref(), Some("A1"));
    assert_eq!(grp.input2.as_deref(), Some("A2"));
    assert_eq!(grp.two_dimensional, Some(true));
    let sc = ws2
        .stored_cell(CellCoord::parse_a1("B2").unwrap(), &wb2.styles)
        .unwrap();
    match sc.value {
        XlsxValue::Formula(f) => {
            assert_eq!(f.cached.as_deref(), Some(&XlsxScalar::Number(42.0)));
        }
        other => panic!("expected Formula master for whatIf group, got {other:?}"),
    }
}

#[test]
fn unstyled_iso_date_converted_to_serial_gets_temporal_format() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Iso", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Inject an unstyled ISO date cell (<c r="A1" t="d"><v>2024-01-01</v></c>)
    let mut pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let ws_part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::from_utf8(pkg.read_part_bytes(&ws_part).unwrap()).unwrap();
    xml = xml.replace(
        "<sheetData/>",
        "<sheetData><row r=\"1\"><c r=\"A1\" t=\"d\"><v>2024-01-01</v></c></row></sheetData>",
    );
    xml = xml.replace(
        "<sheetData></sheetData>",
        "<sheetData><row r=\"1\"><c r=\"A1\" t=\"d\"><v>2024-01-01</v></c></row></sheetData>",
    );
    pkg.set_part_bytes(
        ws_part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        xml.into_bytes(),
    )
    .unwrap();
    let crafted = pkg
        .save_to_bytes(&anyfiles_office::ooxml::ZipWriteOptions::default())
        .unwrap();

    // Open and re-save with default DateStorage::Serial
    let wb_in =
        XlsxWorkbook::open(ZipSource::from_bytes(crafted), &XlsxReadOptions::default()).unwrap();
    let saved = wb_in.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Reopen: A1 must still project as Temporal(Date), not a plain number!
    let wb_out =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let ws_out = wb_out.worksheet_at(0).unwrap();
    let val = ws_out
        .get(
            CellCoord::parse_a1("A1").unwrap(),
            &XlsxProjection::default(),
            wb_out.date_system,
            &wb_out.styles,
            false,
        )
        .unwrap();
    match val {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Date);
            assert!((t.serial - 45292.0).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Date) after serial save/reopen, got {other:?}"),
    }
    let st = ws_out.get_style(CellCoord::parse_a1("A1").unwrap(), &wb_out.styles);
    assert!(st.number_format.is_some());
}

#[test]
fn native_temporal_scalars_serialize_and_roundtrip_without_blanking() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Native", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ds = wb.date_system;
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        // Seed a standard date, read it back with dates: Native, and write to B1
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            XlsxValue::Scalar(XlsxScalar::Temporal(anyfiles_office::xlsx::XlsxTemporal {
                serial: 45292.0, // 2024-01-01
                kind: anyfiles_office::xlsx::dates::TemporalKind::Date,
            })),
            &mut styles,
        )
        .unwrap();
        let native_js = ws
            .get(
                CellCoord::parse_a1("A1").unwrap(),
                &XlsxProjection {
                    dates: anyfiles_office::xlsx::DateProjection::Native,
                    ..XlsxProjection::default()
                },
                ds,
                &styles,
                true,
            )
            .unwrap();
        assert!(matches!(
            native_js,
            XlsxValue::Scalar(XlsxScalar::NativeDateMillis(_))
        ));
        ws.set(CellCoord::parse_a1("B1").unwrap(), native_js, &mut styles)
            .unwrap();

        // NativeDateTime (date-time)
        ws.set(
            CellCoord::parse_a1("B2").unwrap(),
            XlsxValue::Scalar(XlsxScalar::NativeDateTime {
                year: 2024,
                month: 6,
                day: 15,
                hour: 12,
                minute: 0,
                second: 0,
                microsecond: 0,
                kind: anyfiles_office::xlsx::dates::TemporalKind::DateTime,
            }),
            &mut styles,
        )
        .unwrap();

        // NativeDurationMicros (36 hours = 1.5 days) via write_rows
        ws.write_rows(
            CellCoord::parse_a1("B3").unwrap(),
            &[row_cells(vec![XlsxInputCell::Value(XlsxValue::Scalar(
                XlsxScalar::NativeDurationMicros(36 * 3600 * 1_000_000),
            ))])],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();

        // InvalidNativeDate must be rejected rather than silently saved blank
        assert!(
            ws.set(
                CellCoord::parse_a1("B4").unwrap(),
                XlsxValue::Scalar(XlsxScalar::InvalidNativeDate),
                &mut styles,
            )
            .is_err()
        );
    }
    wb.styles = styles;

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws2 = wb2.worksheet_at(0).unwrap();

    match ws2
        .get(
            CellCoord::parse_a1("B1").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Date);
            assert!((t.serial - 45292.0).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Date) in B1, got {other:?}"),
    }
    match ws2
        .get(
            CellCoord::parse_a1("B2").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::DateTime);
            assert!((t.serial - 45458.5).abs() < 1e-9);
        }
        other => panic!("expected Temporal(DateTime) in B2, got {other:?}"),
    }
    match ws2
        .get(
            CellCoord::parse_a1("B3").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Duration);
            assert!((t.serial - 1.5).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Duration) in B3, got {other:?}"),
    }
}

fn formula_with_number_cache(cached: f64) -> XlsxValue {
    XlsxValue::Formula(anyfiles_office::xlsx::types::XlsxFormula {
        formula: "1+1".to_owned(),
        kind: XlsxFormulaKind::Normal,
        cached: Some(Box::new(XlsxScalar::Number(cached))),
        range: None,
    })
}

#[test]
fn non_finite_formula_cache_is_rejected_on_every_write_path() {
    use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
    use anyfiles_office::xlsx::types::{SheetVisibility, XlsxStreamSheet};

    let a1 = CellCoord::parse_a1("A1").unwrap();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut wb = XlsxWorkbook::new();
        let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
        let idx = wb.resolve_worksheet_by_id(sid).unwrap();
        let mut styles = std::mem::take(&mut wb.styles);

        let err = wb
            .worksheet_at_mut(idx)
            .unwrap()
            .set(a1, formula_with_number_cache(bad), &mut styles)
            .unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Value, "set {bad}");

        let err = wb
            .worksheet_at_mut(idx)
            .unwrap()
            .write_rows(
                a1,
                &[row_cells(vec![XlsxInputCell::Value(
                    formula_with_number_cache(bad),
                )])],
                &XlsxCoercion::default(),
                &mut styles,
            )
            .unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Value, "write_rows {bad}");

        let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
        writer
            .declare_sheet(XlsxStreamSheet {
                name: "S1".to_owned(),
                visibility: SheetVisibility::Visible,
                ..Default::default()
            })
            .unwrap();
        let err = writer
            .push_row(
                "S1",
                row_cells(vec![XlsxInputCell::Value(formula_with_number_cache(bad))]),
            )
            .unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Value, "push_row {bad}");
    }
}

#[test]
fn finite_formula_cache_and_direct_non_finite_values_keep_their_behavior() {
    let a1 = CellCoord::parse_a1("A1").unwrap();
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();

    ws.set(a1, formula_with_number_cache(2.0), &mut styles)
        .unwrap();
    let err = ws.set(a1, num(f64::NAN), &mut styles).unwrap_err();
    assert_eq!(err.code, XlsxErrorCode::Value);
    wb.styles = styles;

    match wb
        .worksheet_at(idx)
        .unwrap()
        .get(
            a1,
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.cached.as_deref(), Some(&XlsxScalar::Number(2.0))),
        other => panic!("expected formula, got {other:?}"),
    }
}

/// Builds sheet `S` with the shared formula group `B1:C1` (master `B1`, formula `B2*2`).
fn shared_group_workbook() -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
        master: "B1".to_owned(),
        range: "B1:C1".to_owned(),
        kind: "shared".to_owned(),
        formula: Some("B2*2".to_owned()),
        input1: None,
        input2: None,
        row_input: None,
        two_dimensional: None,
        deleted1: None,
        deleted2: None,
    })
    .unwrap();
    wb
}

/// Saves and reopens `wb` and returns the value of `a1` with formulas projected as formulas.
fn reopened_formula_value(wb: &XlsxWorkbook, a1: &str) -> XlsxValue {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let proj = XlsxProjection {
        formulas: anyfiles_office::xlsx::FormulaProjection::Formula,
        ..XlsxProjection::default()
    };
    wb2.worksheet_at(0)
        .unwrap()
        .get(
            CellCoord::parse_a1(a1).unwrap(),
            &proj,
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
}

fn formula_text(value: &XlsxValue) -> &str {
    match value {
        XlsxValue::Formula(f) => &f.formula,
        other => panic!("expected a formula, got {other:?}"),
    }
}

#[test]
fn merge_discard_of_shared_formula_master_keeps_surviving_followers() {
    let mut wb = shared_group_workbook();
    wb.worksheet_at_mut(0)
        .unwrap()
        .merge("A1:B1", "discard")
        .unwrap();
    assert_eq!(
        reopened_formula_value(&wb, "B1"),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
    assert_eq!(formula_text(&reopened_formula_value(&wb, "C1")), "C2*2");
}

#[test]
fn shared_formula_group_without_merge_and_rejected_merge_keep_formulas() {
    let mut wb = shared_group_workbook();
    assert_eq!(formula_text(&reopened_formula_value(&wb, "B1")), "B2*2");
    assert_eq!(formula_text(&reopened_formula_value(&wb, "C1")), "C2*2");

    // `reject` still refuses to merge over the nonblank covered cell and changes nothing.
    assert!(
        wb.worksheet_at_mut(0)
            .unwrap()
            .merge("A1:B1", "reject")
            .is_err()
    );
    assert_eq!(formula_text(&reopened_formula_value(&wb, "B1")), "B2*2");
    assert_eq!(formula_text(&reopened_formula_value(&wb, "C1")), "C2*2");
}

#[test]
fn non_finite_error_formula_recalculates_to_the_cached_error() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let coercion = XlsxCoercion {
        non_finite: NonFinitePolicy::ErrorFormula,
        ..Default::default()
    };
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[row_cells(vec![
                XlsxInputCell::Value(num(f64::NAN)),
                XlsxInputCell::Value(num(f64::INFINITY)),
                XlsxInputCell::Value(num(f64::NEG_INFINITY)),
            ])],
            &coercion,
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;

    let ws = wb.worksheet_at(idx).unwrap();
    // The formula must recalculate to the same error as its cached value: `0/0` would
    // recalculate to `#DIV/0!` instead of the `#NUM!` that NaN maps to.
    for (addr, formula, error) in [
        ("A1", "SQRT(-1)", "#NUM!"),
        ("B1", "1/0", "#DIV/0!"),
        ("C1", "1/0", "#DIV/0!"),
    ] {
        match ws
            .get(
                CellCoord::parse_a1(addr).unwrap(),
                &XlsxProjection::default(),
                wb.date_system,
                &wb.styles,
                true,
            )
            .unwrap()
        {
            XlsxValue::Formula(f) => {
                assert_eq!(f.formula, formula, "{addr}");
                assert_eq!(
                    f.cached.as_deref(),
                    Some(&XlsxScalar::Error(XlsxErrorValue {
                        error: error.to_owned()
                    })),
                    "{addr}"
                );
            }
            other => panic!("expected formula at {addr}, got {other:?}"),
        }
    }
}
