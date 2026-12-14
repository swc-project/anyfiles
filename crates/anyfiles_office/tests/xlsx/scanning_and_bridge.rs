use std::collections::BTreeMap;

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::dates::DateSystem;
use anyfiles_office::xlsx::error::XlsxLimits;
use anyfiles_office::xlsx::scan::{PackageSharedStringScanner, XlsxRowScanner, XlsxSheetScanner};
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetSelector, SheetVisibility, XlsxAnchorSpec, XlsxAxisLayout, XlsxBorder, XlsxBorders,
    XlsxCellWrite, XlsxCoercion, XlsxFormula, XlsxFormulaKind, XlsxInputCell, XlsxLayout, XlsxLink,
    XlsxProjection, XlsxReadOptions, XlsxRowWrite, XlsxScalar, XlsxScanOptions, XlsxSheetEnd,
    XlsxStreamChartSheet, XlsxStreamSheet, XlsxStyle, XlsxTable, XlsxTableColumn, XlsxValue,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::{make_chart, make_series, num, row_cells, str_val};

#[test]
fn streaming_writer_and_streaming_scanners_roundtrip() {
    let mut builder = StreamWorkbookBuilder::new(XlsxWriteOptions {
        date_system: Some(DateSystem::Epoch1900),
        ..Default::default()
    })
    .unwrap();

    builder
        .declare_sheet(XlsxStreamSheet {
            name: "Streamed".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();

    let thin = Some(XlsxBorder {
        style: "thin".to_owned(),
        color: Some("#000000".to_owned()),
    });
    let border_style = XlsxStyle {
        borders: Some(XlsxBorders {
            top: thin.clone(),
            bottom: thin.clone(),
            left: thin.clone(),
            right: thin,
            ..Default::default()
        }),
        ..Default::default()
    };

    builder
        .push_row(
            "Streamed",
            XlsxRowWrite {
                index: None,
                layout: Some(XlsxAxisLayout {
                    size: Some(24.0),
                    hidden: Some(false),
                    ..Default::default()
                }),
                values: vec![XlsxInputCell::Write(Box::new(XlsxCellWrite {
                    value: Some(str_val("Header")),
                    style: Some(border_style),
                    column_span: Some(2),
                    span_borders: Some("copy".to_owned()),
                    ..Default::default()
                }))],
            },
        )
        .unwrap();

    builder
        .push_row(
            "Streamed",
            row_cells(vec![
                XlsxInputCell::Value(str_val("Alpha")),
                XlsxInputCell::Value(num(100.0)),
            ]),
        )
        .unwrap();

    builder
        .finish_sheet(
            "Streamed",
            XlsxSheetEnd {
                auto_filter: Some("A1:B2".to_owned()),
                layout: Some(XlsxLayout {
                    freeze_rows: Some(1),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();

    // Also add a chart sheet
    builder
        .declare_chart_sheet(XlsxStreamChartSheet {
            name: "ChartTab".to_owned(),
            chart: make_chart(
                "Overview",
                "column",
                XlsxAnchorSpec::Range("A1:H15".to_owned()),
                vec![make_series(
                    "Val",
                    "Streamed!$B$2:$B$2",
                    Some("Streamed!$A$2:$A$2"),
                )],
            ),
            visibility: SheetVisibility::Visible,
        })
        .unwrap();

    let bytes = builder.finish_into_writer(Vec::new()).unwrap();

    // 1. Scan shared strings
    let mut sst = PackageSharedStringScanner::open(
        ZipSource::from_bytes(bytes.clone()),
        XlsxLimits::default(),
    )
    .unwrap();
    while let Some(_e) = sst.next_entry().unwrap() {}

    // 2. Scan rows with metadata: true
    let mut row_scanner = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes.clone()),
        XlsxScanOptions {
            metadata: true,
            ..Default::default()
        },
        true,
    )
    .unwrap();
    let mut scanned_rows = Vec::new();
    while let Some(r) = row_scanner.next_row().unwrap() {
        scanned_rows.push(r);
    }
    assert_eq!(scanned_rows.len(), 2);
    assert_eq!(
        scanned_rows[0].layout.as_ref().and_then(|l| l.size),
        Some(24.0)
    );
    assert_eq!(scanned_rows[1].values[1], num(100.0));

    // 3. Scan sheets + mergeRanges()
    let mut sheet_scanner = XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes.clone()),
        XlsxScanOptions::default(),
        true,
    )
    .unwrap();
    let mut ws_count = 0;
    while let Some((tab, _ds, _declared)) = sheet_scanner.next_sheet().unwrap() {
        ws_count += 1;
        assert_eq!(tab.name, "Streamed");
        let merges = sheet_scanner.take_merge_ranges().unwrap();
        assert_eq!(merges, vec!["A1:B1".to_owned()]);
    }
    assert_eq!(ws_count, 1);

    // 4. Verify chartsheet via open
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(wb.tabs.len(), 2);
    assert_eq!(
        wb.chart_sheet("ChartTab").unwrap().chart.chart_type,
        "column"
    );
    let s_idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Streamed".to_owned()), false)
        .unwrap();
    assert_eq!(wb.worksheet_at(s_idx).unwrap().merges.len(), 1);
}

#[test]
fn bridge_enforces_large_integer_policy_before_f64_conversion() {
    let mut bw = anyfiles_office::xlsx::bridge::BridgeWorkbook::new();
    let sid = bw.add_sheet("Nums", None).unwrap();

    // Default largeIntegers: "reject" must fail on 9007199254740993 (2^53 + 1)
    let err = bw
        .sheet_write_rows(sid, r#""A1""#, "[[9007199254740993]]", None)
        .unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Value);

    // Exact integers like 9007199254740992 (2^53) succeed under default reject
    bw.sheet_write_rows(sid, r#""A1""#, "[[9007199254740992]]", None)
        .unwrap();

    // Explicit largeIntegers: "round" allows lossy conversion
    bw.sheet_write_rows(
        sid,
        r#""A2""#,
        "[[9007199254740993]]",
        Some(r#"{"largeIntegers":"round"}"#),
    )
    .unwrap();
    let got: f64 =
        serde_json::from_str(&bw.sheet_get(sid, r#""A2""#, None, false).unwrap()).unwrap();
    assert_eq!(got, 9_007_199_254_740_992.0);
}

#[test]
fn scanner_honors_full_hidden_column_interval_beyond_4096() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("WideHide", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::new(1, 1).unwrap(), num(1.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::new(1, 5000).unwrap(), num(2.0), &mut styles)
            .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let ws_part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::from_utf8(pkg.read_part_bytes(&ws_part).unwrap()).unwrap();
    xml = xml.replace(
        "<sheetData>",
        "<cols><col min=\"2\" max=\"16384\" hidden=\"1\"/></cols><sheetData>",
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

    let mut scanner = anyfiles_office::xlsx::XlsxSheetScanner::open(
        ZipSource::from_bytes(crafted),
        anyfiles_office::xlsx::XlsxScanOptions {
            projection: XlsxProjection {
                visible_only: true,
                ..XlsxProjection::default()
            },
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    let row = scanner.next_row().unwrap().expect("expected row 1");
    assert_eq!(row.values, vec![num(1.0)]);
}

#[test]
fn scanner_resolves_inherited_row_and_column_styles_for_projection() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Inherit", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_axis_col(
            1,
            1,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                style: Some(XlsxStyle {
                    number_format: Some("yyyy-mm-dd".to_owned()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set_axis_row(
            2,
            2,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                style: Some(XlsxStyle {
                    number_format: Some("0%".to_owned()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            num(45292.0),
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("B2").unwrap(), num(0.25), &mut styles)
            .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Scan default projection: A1 inherits column date style -> Temporal(Date)
    let mut scanner = anyfiles_office::xlsx::XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes.clone()),
        anyfiles_office::xlsx::XlsxScanOptions::default(),
        false,
    )
    .unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    let r1 = scanner.next_row().unwrap().unwrap();
    match &r1.values[0] {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Date);
            assert!((t.serial - 45292.0).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Date) via inherited col style, got {other:?}"),
    }

    // Scan display_format: Excel -> B2 inherits row percentage style -> "25%"
    let mut scanner2 = anyfiles_office::xlsx::XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::xlsx::XlsxScanOptions {
            projection: XlsxProjection {
                display_format: Some(anyfiles_office::xlsx::types::DisplayFormatMode::Excel),
                ..Default::default()
            },
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert!(scanner2.next_sheet().unwrap().is_some());
    let r1_fmt = scanner2.next_row().unwrap().unwrap();
    assert_eq!(r1_fmt.values[0], str_val("2024-01-01"));
    let r2_fmt = scanner2.next_row().unwrap().unwrap();
    assert_eq!(r2_fmt.values[1], str_val("25%"));
}

#[test]
fn scanner_preserves_what_if_data_table_formula_group_metadata() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("DT", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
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

    let mut scanner = anyfiles_office::xlsx::XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::xlsx::XlsxScanOptions {
            metadata: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    let row = scanner.next_row().unwrap().expect("expected row 2");
    assert_eq!(row.index, 2);
    let cells = row.cells.expect("metadata cells requested");
    let b2 = cells.iter().find(|c| c.address == "B2").expect("B2 cell");
    let fg = b2
        .formula_group
        .as_ref()
        .expect("whatIf formula group must be preserved in scanner");
    assert_eq!(fg.kind, "whatIf");
    assert_eq!(fg.range, "B2:C3");
    assert_eq!(fg.input1.as_deref(), Some("A1"));
    assert_eq!(fg.input2.as_deref(), Some("A2"));
    assert_eq!(fg.two_dimensional, Some(true));
}

#[test]
fn scanner_collect_records_retains_formatted_sheetjs_headers() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Pct", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(0.25), &mut styles)
            .unwrap();
        ws.set_style(
            "A1",
            &XlsxStyle {
                number_format: Some("0%".to_owned()),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(42.0), &mut styles)
            .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut scanner = anyfiles_office::xlsx::XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::xlsx::XlsxScanOptions::default(),
        false,
    )
    .unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    let mut aliases = BTreeMap::new();
    aliases.insert("25%".to_owned(), "rate".to_owned());
    let recs = scanner
        .collect_records(
            &anyfiles_office::xlsx::XlsxRecordOptions {
                header_mode: anyfiles_office::xlsx::HeaderMode::SheetJs,
                aliases,
                ..Default::default()
            },
            false,
        )
        .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].values, vec![("rate".to_owned(), num(42.0))]);
}

#[test]
fn scanner_decodes_shared_formula_masters_from_excluded_rows() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(2.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A3").unwrap(), num(3.0), &mut styles)
            .unwrap();
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            kind: "shared".to_owned(),
            range: "B1:B3".to_owned(),
            master: "B1".to_owned(),
            formula: Some("A1*10".to_owned()),
            two_dimensional: None,
            row_input: None,
            input1: None,
            input2: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
        // Also hide row 1 to test visible_only skipping a hidden master row.
        ws.set_axis_row(
            1,
            1,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                hidden: Some(true),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Case 1: range starts below master row 1
    let mut scanner1 = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes.clone()),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("S1".to_owned())),
            projection: XlsxProjection {
                range: Some("A2:B3".to_owned()),
                ..Default::default()
            },
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let rows1 = scanner1.next_batch(10).unwrap();
    assert_eq!(rows1.len(), 2);
    match &rows1[0].values[1] {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2*10"),
        other => panic!("expected A2*10, got {other:?}"),
    }
    match &rows1[1].values[1] {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A3*10"),
        other => panic!("expected A3*10, got {other:?}"),
    }

    // Case 2: visible_only skips hidden master row 1
    let mut scanner2 = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("S1".to_owned())),
            projection: XlsxProjection {
                visible_only: true,
                ..Default::default()
            },
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let rows2 = scanner2.next_batch(10).unwrap();
    assert_eq!(rows2.len(), 2);
    match &rows2[0].values[1] {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2*10"),
        other => panic!("expected A2*10, got {other:?}"),
    }
}

fn shared_formula_workbook_bytes(hide_first_row: bool) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        for (a1, v) in [("A1", 1.0), ("A2", 2.0), ("A3", 3.0)] {
            ws.set(CellCoord::parse_a1(a1).unwrap(), num(v), &mut styles)
                .unwrap();
        }
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            kind: "shared".to_owned(),
            range: "B1:B3".to_owned(),
            master: "B1".to_owned(),
            formula: Some("A1*10".to_owned()),
            two_dimensional: None,
            row_input: None,
            input1: None,
            input2: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
        if hide_first_row {
            ws.set_axis_row(
                1,
                1,
                &anyfiles_office::xlsx::XlsxAxisLayout {
                    hidden: Some(true),
                    ..Default::default()
                },
                &mut styles,
            )
            .unwrap();
        }
    }
    wb.styles = styles;
    wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap()
}

fn scan_shared_formula_rows(
    bytes: Vec<u8>,
    projection: XlsxProjection,
    max_cells: u64,
) -> anyfiles_office::xlsx::error::XlsxResult<Vec<anyfiles_office::xlsx::types::XlsxRow>> {
    let mut scanner = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("S1".to_owned())),
            projection,
            limits: XlsxLimits {
                max_cells,
                ..XlsxLimits::default()
            },
            ..Default::default()
        },
        false,
    )?;
    scanner.next_batch(10)
}

#[test]
fn scanner_counts_cells_of_excluded_rows_read_for_shared_formulas() {
    let range_projection = || XlsxProjection {
        range: Some("A3:B3".to_owned()),
        ..Default::default()
    };
    // Rows 1 and 2 hold four cells and row 3 holds two, so the scan visits six cells.
    let bytes = shared_formula_workbook_bytes(false);
    let err = scan_shared_formula_rows(bytes.clone(), range_projection(), 4)
        .expect_err("the cells of the rows before the range count toward the limit");
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);

    let rows = scan_shared_formula_rows(bytes, range_projection(), 6).unwrap();
    assert_eq!(rows.len(), 1);
    match &rows[0].values[1] {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A3*10"),
        other => panic!("expected A3*10, got {other:?}"),
    }
}

#[test]
fn scanner_counts_cells_of_hidden_rows_read_for_shared_formulas() {
    let visible_projection = || XlsxProjection {
        visible_only: true,
        ..Default::default()
    };
    let bytes = shared_formula_workbook_bytes(true);
    let err = scan_shared_formula_rows(bytes.clone(), visible_projection(), 5)
        .expect_err("the cells of the hidden row count toward the limit");
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);

    let rows = scan_shared_formula_rows(bytes, visible_projection(), 6).unwrap();
    assert_eq!(rows.len(), 2);
    match &rows[0].values[1] {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2*10"),
        other => panic!("expected A2*10, got {other:?}"),
    }
}

#[test]
fn scanner_does_not_synthesize_explicitly_hidden_rows_as_gaps() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Vis", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(2.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A4").unwrap(), num(4.0), &mut styles)
            .unwrap();
        ws.set_axis_row(
            1,
            1,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                hidden: Some(true),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set_axis_row(
            4,
            4,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                hidden: Some(true),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut scanner = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("Vis".to_owned())),
            projection: XlsxProjection {
                range: Some("A1:A4".to_owned()),
                visible_only: true,
                empty_rows: true,
                ..Default::default()
            },
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let rows = scanner.next_batch(10).unwrap();
    // Row 1 and Row 4 are hidden; Row 2 has value 2; Row 3 is a visible empty gap row.
    let indices: Vec<u32> = rows.iter().map(|r| r.index).collect();
    assert_eq!(indices, vec![2, 3]);
}

#[test]
fn scanner_loads_hyperlink_metadata_when_requested() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Links", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[row_cells(vec![
                XlsxInputCell::Write(Box::new(XlsxCellWrite {
                    value: Some(str_val("SWC")),
                    link: Some(XlsxLink {
                        target: Some("https://swc.rs".to_owned()),
                        location: None,
                        tooltip: Some("SWC site".to_owned()),
                    }),
                    ..Default::default()
                })),
                XlsxInputCell::Write(Box::new(XlsxCellWrite {
                    value: Some(str_val("Jump")),
                    link: Some(XlsxLink {
                        target: None,
                        location: Some("Links!A1".to_owned()),
                        tooltip: None,
                    }),
                    ..Default::default()
                })),
            ])],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut scanner = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("Links".to_owned())),
            metadata: true,
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let rows = scanner.next_batch(10).unwrap();
    assert_eq!(rows.len(), 1);
    let cells = rows[0].cells.as_ref().expect("metadata cells");
    let link_a1 = cells[0].link.as_ref().expect("A1 link");
    assert_eq!(link_a1.target.as_deref(), Some("https://swc.rs"));
    assert_eq!(link_a1.tooltip.as_deref(), Some("SWC site"));
    let link_b1 = cells[1].link.as_ref().expect("B1 link");
    assert_eq!(link_b1.location.as_deref(), Some("Links!A1"));
}

fn workbook_with_hyperlink_range(range: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("HL", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let ws_part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::from_utf8(pkg.read_part_bytes(&ws_part).unwrap()).unwrap();
    xml = xml.replace(
        "</worksheet>",
        &format!("<hyperlinks><hyperlink ref=\"{range}\" location=\"HL!A1\" tooltip=\"Go\"/></hyperlinks></worksheet>"),
    );
    pkg.set_part_bytes(
        ws_part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        xml.into_bytes(),
    )
    .unwrap();
    pkg.save_to_bytes(&anyfiles_office::ooxml::ZipWriteOptions::default())
        .unwrap()
}

fn open_hyperlink_scanner(
    bytes: Vec<u8>,
    metadata: bool,
    max_cells: u64,
) -> anyfiles_office::xlsx::error::XlsxResult<XlsxRowScanner> {
    XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("HL".to_owned())),
            metadata,
            limits: XlsxLimits {
                max_cells,
                ..XlsxLimits::default()
            },
            ..Default::default()
        },
        false,
    )
}

#[test]
fn scanner_bounds_hyperlink_range_expansion_by_max_cells() {
    // A1:Z1000 covers 26,000 cells but the sheet stores one.
    let bytes = workbook_with_hyperlink_range("A1:Z1000");

    match open_hyperlink_scanner(bytes.clone(), true, 100) {
        Err(err) => assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit),
        Ok(_) => panic!("expected a limit error for the oversized hyperlink range"),
    }

    // Without metadata the hyperlinks are not read.
    let mut scanner = open_hyperlink_scanner(bytes.clone(), false, 100).unwrap();
    assert_eq!(scanner.next_batch(10).unwrap().len(), 1);

    // The default limit keeps the metadata of a range within the budget.
    let mut scanner = open_hyperlink_scanner(bytes, true, XlsxLimits::default().max_cells).unwrap();
    let rows = scanner.next_batch(10).unwrap();
    let cells = rows[0].cells.as_ref().expect("metadata cells");
    let link = cells[0].link.as_ref().expect("A1 link");
    assert_eq!(link.location.as_deref(), Some("HL!A1"));
    assert_eq!(link.tooltip.as_deref(), Some("Go"));
}

#[test]
fn bridge_sheet_scanner_collect_records_applies_range_and_projection() {
    use anyfiles_office::xlsx::bridge::BridgeSheetScanner;

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Recs", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("IgnoreA")),
                    XlsxInputCell::Value(str_val("KeepB")),
                    XlsxInputCell::Value(str_val("IgnoreC")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(num(1.0)),
                    XlsxInputCell::Value(XlsxValue::Formula(XlsxFormula {
                        formula: "A2*10".to_owned(),
                        kind: XlsxFormulaKind::Normal,
                        cached: Some(Box::new(XlsxScalar::Number(10.0))),
                        range: None,
                    })),
                    XlsxInputCell::Value(num(99.0)),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(num(2.0)),
                    XlsxInputCell::Value(num(20.0)),
                    XlsxInputCell::Value(num(88.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut scanner = BridgeSheetScanner::open_bytes(bytes, None, false).unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    let recs_json = scanner
        .collect_records(Some(
            r#"{"range":"B1:B3","headerMode":"letters","projection":{"formulas":"cached"}}"#,
        ))
        .unwrap();
    assert!(recs_json.contains(r#""B""#));
    assert!(recs_json.contains("KeepB"));
    assert!(recs_json.contains("10"));
    assert!(recs_json.contains("20"));
    assert!(!recs_json.contains("IgnoreA"));
    assert!(!recs_json.contains("IgnoreC"));
    assert!(!recs_json.contains("A2*10"));
}

#[test]
fn bridge_shared_string_scanner_close_releases_and_stops_iteration() {
    use anyfiles_office::xlsx::StringStorage;
    use anyfiles_office::xlsx::bridge::BridgeSharedStringScanner;

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sst", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![XlsxInputCell::Value(str_val("alpha"))]),
                row_cells(vec![XlsxInputCell::Value(str_val("beta"))]),
                row_cells(vec![XlsxInputCell::Value(str_val("gamma"))]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb
        .save_to_bytes(&XlsxWriteOptions {
            strings: Some(StringStorage::Shared),
            ..Default::default()
        })
        .unwrap();

    let mut scanner = BridgeSharedStringScanner::open_bytes(bytes, None).unwrap();
    let first = scanner.next_batch(1).unwrap();
    assert!(first.contains("alpha"));
    scanner.close();
    assert_eq!(scanner.next_batch(10).unwrap(), "[]");
}

fn name_column(name: &str) -> XlsxTableColumn {
    XlsxTableColumn {
        name: name.to_owned(),
        formula: None,
        total_function: None,
        total_label: None,
        total_formula: None,
        total_cached: None,
        filter_button: None,
        body_style: None,
    }
}

fn name_table(name: &str, range: &str, columns: Vec<XlsxTableColumn>) -> XlsxTable {
    XlsxTable {
        name: name.to_owned(),
        range: range.to_owned(),
        columns,
        header: Some(true),
        totals: None,
        style: None,
        filter: None,
        filter_settings: None,
        stripes: None,
        row_bands: None,
        column_bands: None,
        first_column: None,
        last_column: None,
    }
}

#[test]
fn bridge_put_object_rejects_table_names_with_spaces() {
    use anyfiles_office::xlsx::bridge::BridgeWorkbook;
    use anyfiles_office::xlsx::types::XlsxObject;

    let table = |name: &str| {
        serde_json::json!({
            "kind": "table",
            "name": name,
            "range": "A1:A2",
            "columns": [{ "name": "Amount" }],
        })
        .to_string()
    };
    let mut wb = BridgeWorkbook::new();
    let sid = wb.add_sheet("Data", None).unwrap();
    for bad in ["Sales Data", " Sales", "Sales ", "Sales\tData"] {
        let err = wb.sheet_put_object(sid, &table(bad), None).unwrap_err();
        assert!(err.to_string().contains("spaces"), "{bad:?}: {err}");
    }
    let idx = wb.inner.resolve_worksheet_by_id(sid).unwrap();
    assert!(wb.inner.worksheet_at(idx).unwrap().objects.is_empty());
    let bytes = wb.save_to_bytes(None).unwrap();
    let reopened = XlsxWorkbook::open(
        ZipSource::from_bytes(bytes.clone()),
        &XlsxReadOptions::default(),
    )
    .unwrap();
    let idx = reopened.resolve_worksheet_by_id(sid).unwrap();
    assert!(reopened.worksheet_at(idx).unwrap().objects.is_empty());

    wb.sheet_put_object(sid, &table("Sales_Tax"), None).unwrap();
    let bytes = wb.save_to_bytes(None).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = reopened.resolve_worksheet_by_id(sid).unwrap();
    let names: Vec<String> = reopened
        .worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Table(t) => Some(t.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec!["Sales_Tax"]);
}

#[test]
fn put_object_keeps_range_and_width_validation_for_valid_table_names() {
    use anyfiles_office::xlsx::types::XlsxObject;

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    assert!(
        ws.put_object(
            XlsxObject::Table(name_table("Wide", "A1:B2", vec![name_column("A")])),
            &mut styles,
        )
        .is_err()
    );
    ws.put_object(
        XlsxObject::Table(name_table("First", "A1:A2", vec![name_column("A")])),
        &mut styles,
    )
    .unwrap();
    assert!(
        ws.put_object(
            XlsxObject::Table(name_table("Second", "A2:A3", vec![name_column("A")])),
            &mut styles,
        )
        .is_err()
    );
}

fn scanned_letters_records(
    hidden: &[u32],
    range: Option<&str>,
    visible_only: bool,
    missing_as_null: bool,
) -> Vec<Vec<(String, XlsxValue)>> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Let", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        for row in 1..=2u32 {
            for col in 1..=4u32 {
                ws.set(
                    CellCoord::new(row, col).unwrap(),
                    num(f64::from(row * 10 + col)),
                    &mut styles,
                )
                .unwrap();
            }
        }
        for &col in hidden {
            ws.col_axes.entry(col).or_default().hidden = Some(true);
        }
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut scanner = XlsxSheetScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions::default(),
        false,
    )
    .unwrap();
    assert!(scanner.next_sheet().unwrap().is_some());
    scanner
        .collect_records(
            &anyfiles_office::xlsx::XlsxRecordOptions {
                header_mode: anyfiles_office::xlsx::HeaderMode::Letters,
                visible_only,
                range: range.map(str::to_owned),
                missing_as_null,
                ..Default::default()
            },
            false,
        )
        .unwrap()
        .into_iter()
        .map(|r| r.values)
        .collect()
}

#[test]
fn scanned_records_letters_visible_only_keys_use_physical_columns() {
    let recs = scanned_letters_records(&[1], None, true, false);
    assert_eq!(
        recs[0],
        vec![
            ("B".to_owned(), num(12.0)),
            ("C".to_owned(), num(13.0)),
            ("D".to_owned(), num(14.0)),
        ]
    );

    let recs = scanned_letters_records(&[2], None, true, false);
    assert_eq!(
        recs[1],
        vec![
            ("A".to_owned(), num(21.0)),
            ("C".to_owned(), num(23.0)),
            ("D".to_owned(), num(24.0)),
        ]
    );

    let recs = scanned_letters_records(&[3], Some("B1:D2"), true, false);
    assert_eq!(
        recs[0],
        vec![("B".to_owned(), num(12.0)), ("D".to_owned(), num(14.0))]
    );

    // The padded-header path measures the width first and must also skip hidden columns.
    let recs = scanned_letters_records(&[1], None, true, true);
    assert_eq!(recs[0][0], ("B".to_owned(), num(12.0)));
}

#[test]
fn scanned_records_letters_without_visible_only_keep_hidden_columns() {
    let recs = scanned_letters_records(&[1], None, false, false);
    assert_eq!(recs[0].len(), 4);
    assert_eq!(recs[0][0], ("A".to_owned(), num(11.0)));
}
