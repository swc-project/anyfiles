use std::collections::BTreeMap;

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::CellCoord;
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetSelector, SheetVisibility, XlsxBorder, XlsxBorders, XlsxCellWrite, XlsxInputCell,
    XlsxLayout, XlsxObject, XlsxPageBreak, XlsxProjection, XlsxReadOptions, XlsxScalar,
    XlsxSheetEnd, XlsxStreamSheet, XlsxStyle, XlsxTable, XlsxTableColumn, XlsxValue,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::{XlsxWorkbook, XlsxXmlTarget};

use crate::{num, row_cells, str_val};

#[test]
fn stream_writer_preserves_formula_groups_with_streamed_rows() {
    let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    writer
        .declare_sheet(XlsxStreamSheet {
            name: "Report".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    writer
        .push_row("Report", row_cells(vec![XlsxInputCell::Value(num(10.0))]))
        .unwrap();
    writer
        .push_row("Report", row_cells(vec![XlsxInputCell::Value(num(20.0))]))
        .unwrap();
    writer
        .finish_sheet(
            "Report",
            XlsxSheetEnd {
                formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                    kind: "shared".to_owned(),
                    range: "B1:B2".to_owned(),
                    master: "B1".to_owned(),
                    formula: Some("A1*2".to_owned()),
                    two_dimensional: None,
                    row_input: None,
                    input1: None,
                    input2: None,
                    deleted1: None,
                    deleted2: None,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
    let bytes = writer.finish_into_writer(Vec::new()).unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Report".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at(idx).unwrap();
    let proj = XlsxProjection::default();
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A1").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(10.0)
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A2").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(20.0)
    );
    match ws
        .get(
            CellCoord::parse_a1("B1").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A1*2"),
        other => panic!("expected formula at B1, got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("B2").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A2*2"),
        other => panic!("expected formula at B2, got {other:?}"),
    }
}

#[test]
fn stream_writer_emits_metadata_for_dynamic_formula_groups() {
    let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    writer
        .declare_sheet(XlsxStreamSheet {
            name: "Dyn".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    writer
        .finish_sheet(
            "Dyn",
            XlsxSheetEnd {
                formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                    kind: "dynamic".to_owned(),
                    range: "A1:A2".to_owned(),
                    master: "A1".to_owned(),
                    formula: Some("SEQUENCE(2)".to_owned()),
                    two_dimensional: None,
                    row_input: None,
                    input1: None,
                    input2: None,
                    deleted1: None,
                    deleted2: None,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
    let bytes = writer.finish_into_writer(Vec::new()).unwrap();
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert!(
        wb.package
            .has_part(&anyfiles_office::ooxml::PartName::parse("/xl/metadata.xml").unwrap())
    );
}

#[test]
fn stream_writer_validates_table_extents_against_sheet_ranges() {
    let make_tbl = |name: &str, range: &str| {
        XlsxObject::Table(XlsxTable {
            name: name.to_owned(),
            range: range.to_owned(),
            columns: vec![
                XlsxTableColumn {
                    name: "A".to_owned(),
                    formula: None,
                    total_label: None,
                    total_function: None,
                    total_formula: None,
                    total_cached: None,
                    filter_button: None,
                    body_style: None,
                },
                XlsxTableColumn {
                    name: "B".to_owned(),
                    formula: None,
                    total_label: None,
                    total_function: None,
                    total_formula: None,
                    total_cached: None,
                    filter_button: None,
                    body_style: None,
                },
            ],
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
        })
    };

    // Partial intersection must fail
    let mut ranges = BTreeMap::new();
    ranges.insert("S".to_owned(), "A1:A3".to_owned());
    let mut w1 = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges),
        ..Default::default()
    })
    .unwrap();
    w1.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        objects: vec![make_tbl("T1", "A1:B3")],
        ..Default::default()
    })
    .unwrap();
    let err = w1.finish_into_writer(Vec::new()).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Value);

    // Disjoint table is skipped cleanly
    let mut ranges2 = BTreeMap::new();
    ranges2.insert("S".to_owned(), "D1:E3".to_owned());
    let mut w2 = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges2),
        ..Default::default()
    })
    .unwrap();
    w2.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        objects: vec![make_tbl("T1", "A1:B3")],
        ..Default::default()
    })
    .unwrap();
    let bytes = w2.finish_into_writer(Vec::new()).unwrap();
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert!(
        !wb.worksheet_at(0)
            .unwrap()
            .objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Table(_)))
    );
}

#[test]
fn stream_writer_filters_notes_and_hyperlinks_by_sheet_ranges() {
    let mut ranges = BTreeMap::new();
    ranges.insert("Notes".to_owned(), "A1:A1".to_owned());
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges),
        ..Default::default()
    })
    .unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "Notes".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w.push_row(
        "Notes",
        row_cells(vec![
            XlsxInputCell::Write(Box::new(XlsxCellWrite {
                value: Some(str_val("kept")),
                note: Some(anyfiles_office::xlsx::XlsxNote {
                    text: "keep note".to_owned(),
                    author: "A".to_owned(),
                    visible: None,
                    box_geom: None,
                    runs: None,
                    entries: None,
                }),
                link: Some(anyfiles_office::xlsx::XlsxLink {
                    target: Some("https://example.com/keep".to_owned()),
                    location: None,
                    tooltip: None,
                }),
                ..Default::default()
            })),
            XlsxInputCell::Write(Box::new(XlsxCellWrite {
                value: Some(str_val("dropped")),
                note: Some(anyfiles_office::xlsx::XlsxNote {
                    text: "secret note".to_owned(),
                    author: "B".to_owned(),
                    visible: None,
                    box_geom: None,
                    runs: None,
                    entries: None,
                }),
                link: Some(anyfiles_office::xlsx::XlsxLink {
                    target: Some("https://example.com/secret".to_owned()),
                    location: None,
                    tooltip: None,
                }),
                ..Default::default()
            })),
        ]),
    )
    .unwrap();
    let bytes = w.finish_into_writer(Vec::new()).unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws = wb.worksheet_at(0).unwrap();
    assert_eq!(ws.notes.len(), 1);
    assert!(ws.notes.contains_key(&CellCoord::parse_a1("A1").unwrap()));
    assert!(!ws.notes.contains_key(&CellCoord::parse_a1("B1").unwrap()));
    assert_eq!(ws.links.len(), 1);
    assert!(ws.links.contains_key(&CellCoord::parse_a1("A1").unwrap()));
    assert!(!ws.links.contains_key(&CellCoord::parse_a1("B1").unwrap()));
}

#[test]
fn stream_writer_serializes_editable_ranges_with_sheet_protection() {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "Prot".to_owned(),
        visibility: SheetVisibility::Visible,
        layout: Some(anyfiles_office::xlsx::XlsxLayout {
            protection: Some(Some(anyfiles_office::xlsx::XlsxProtection {
                editable_ranges: Some(vec![anyfiles_office::xlsx::XlsxEditableRange {
                    name: "InputCells".to_owned(),
                    range: "B2:C5".to_owned(),
                    password: None,
                }]),
                ..Default::default()
            })),
            ..Default::default()
        }),
        ..Default::default()
    })
    .unwrap();
    let bytes = w.finish_into_writer(Vec::new()).unwrap();

    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let sid = wb.worksheet_at(0).unwrap().id;
    let (part, base_path) = wb.resolve_sheet_xml_target(sid, None, None).unwrap();
    let target = anyfiles_office::xlsx::XlsxXmlTarget { part, base_path };
    let nodes = wb
        .xml_nodes(&target, "protectedRanges/protectedRange")
        .unwrap();
    assert_eq!(nodes.len(), 1);
    assert!(nodes[0].contains("InputCells"));
    assert!(nodes[0].contains("B2:C5"));
}

#[test]
fn stream_writer_serializes_requested_selected_tabs() {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions {
        selected_tabs: Some(vec!["S1".to_owned(), "S3".to_owned()]),
        ..Default::default()
    })
    .unwrap();
    for name in ["S1", "S2", "S3"] {
        w.declare_sheet(XlsxStreamSheet {
            name: name.to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    }
    let bytes = w.finish_into_writer(Vec::new()).unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(wb.selected_tabs, vec!["S1".to_owned(), "S3".to_owned()]);
}

fn stream_active_tab_workbook(
    active_tab: &str,
    sheets: &[(&str, SheetVisibility)],
) -> anyfiles_office::xlsx::error::XlsxResult<Vec<u8>> {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions {
        active_tab: Some(active_tab.to_owned()),
        ..Default::default()
    })
    .unwrap();
    for (name, visibility) in sheets {
        w.declare_sheet(XlsxStreamSheet {
            name: (*name).to_owned(),
            visibility: *visibility,
            ..Default::default()
        })
        .unwrap();
    }
    w.finish_into_writer(Vec::new())
}

#[test]
fn stream_writer_matches_active_tab_names_case_insensitively() {
    let sheets = [
        ("First", SheetVisibility::Visible),
        ("Data", SheetVisibility::Visible),
    ];
    for requested in ["data", "Data", "DATA"] {
        let bytes = stream_active_tab_workbook(requested, &sheets).unwrap();
        let wb =
            XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
        assert_eq!(wb.active_tab, "Data", "{requested}");
        assert_eq!(wb.selected_tabs, vec!["Data".to_owned()], "{requested}");
    }
}

#[test]
fn stream_writer_rejects_missing_or_hidden_active_tab_names() {
    let sheets = [
        ("Data", SheetVisibility::Visible),
        ("Hidden", SheetVisibility::Hidden),
    ];
    assert!(stream_active_tab_workbook("Missing", &sheets).is_err());
    assert!(stream_active_tab_workbook("hidden", &sheets).is_err());
}

#[test]
fn stream_writer_converts_native_temporal_inputs_without_blanking() {
    let mut sw = anyfiles_office::xlsx::bridge::BridgeStreamWriter::new(None).unwrap();
    sw.declare_sheet(r#"{"name":"Dates"}"#).unwrap();
    sw.push_rows(
        "Dates",
        r#"[[{"$t":"date","ms":0},{"$t":"dt","y":2024,"m":6,"d":15,"H":12,"M":0,"S":0,"us":0,"kind":"datetime"},{"$t":"dur","us":129600000000}]]"#,
    )
    .unwrap();
    let bytes = sw.finish_to_bytes().unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws = wb.worksheet_at(0).unwrap();
    match ws
        .get(
            CellCoord::parse_a1("A1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Date);
            assert!((t.serial - 25569.0).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Date) for Unix epoch 0, got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("B1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::DateTime);
            assert!((t.serial - 45458.5).abs() < 1e-9);
        }
        other => panic!("expected Temporal(DateTime), got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("C1").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(t)) => {
            assert_eq!(t.kind, anyfiles_office::xlsx::dates::TemporalKind::Duration);
            assert!((t.serial - 1.5).abs() < 1e-9);
        }
        other => panic!("expected Temporal(Duration), got {other:?}"),
    }
}

#[test]
fn stream_writer_applies_sheet_ranges_to_formula_groups() {
    // Disjoint shared group must not emit outside A1:A1
    let mut ranges1 = BTreeMap::new();
    ranges1.insert("S".to_owned(), "A1:A1".to_owned());
    let mut w1 = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges1),
        ..Default::default()
    })
    .unwrap();
    w1.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w1.push_row("S", row_cells(vec![XlsxInputCell::Value(num(5.0))]))
        .unwrap();
    w1.finish_sheet(
        "S",
        XlsxSheetEnd {
            formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                kind: "shared".to_owned(),
                range: "B1:B3".to_owned(),
                master: "B1".to_owned(),
                formula: Some("A1*2".to_owned()),
                two_dimensional: None,
                row_input: None,
                input1: None,
                input2: None,
                deleted1: None,
                deleted2: None,
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let bytes1 = w1.finish_into_writer(Vec::new()).unwrap();
    let wb1 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes1), &XlsxReadOptions::default()).unwrap();
    let ws1 = wb1.worksheet_at(0).unwrap();
    assert_eq!(ws1.cells.len(), 1);
    assert!(ws1.cells.contains_key(&CellCoord::parse_a1("A1").unwrap()));

    // Partial shared group B1:B3 clipped to B2:B3 translates master to B2
    let mut ranges2 = BTreeMap::new();
    ranges2.insert("S".to_owned(), "B2:B3".to_owned());
    let mut w2 = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges2),
        ..Default::default()
    })
    .unwrap();
    w2.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w2.finish_sheet(
        "S",
        XlsxSheetEnd {
            formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                kind: "shared".to_owned(),
                range: "B1:B3".to_owned(),
                master: "B1".to_owned(),
                formula: Some("A1*2".to_owned()),
                two_dimensional: None,
                row_input: None,
                input1: None,
                input2: None,
                deleted1: None,
                deleted2: None,
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let bytes2 = w2.finish_into_writer(Vec::new()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes2), &XlsxReadOptions::default()).unwrap();
    let ws2 = wb2.worksheet_at(0).unwrap();
    assert!(!ws2.cells.contains_key(&CellCoord::parse_a1("B1").unwrap()));
    let proj = XlsxProjection {
        formulas: anyfiles_office::xlsx::FormulaProjection::Formula,
        ..Default::default()
    };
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
        other => panic!("expected translated formula at B2, got {other:?}"),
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
        other => panic!("expected translated formula at B3, got {other:?}"),
    }
}

#[test]
fn stream_writer_generates_large_shared_formula_group_incrementally() {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "Big".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w.push_row("Big", row_cells(vec![XlsxInputCell::Value(num(1.0))]))
        .unwrap();
    w.push_row(
        "Big",
        anyfiles_office::xlsx::XlsxRowWrite {
            index: Some(10_000),
            layout: None,
            values: vec![XlsxInputCell::Value(num(2.0))],
        },
    )
    .unwrap();
    w.finish_sheet(
        "Big",
        XlsxSheetEnd {
            formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                kind: "shared".to_owned(),
                range: "B1:B10000".to_owned(),
                master: "B1".to_owned(),
                formula: Some("A1+1".to_owned()),
                two_dimensional: None,
                row_input: None,
                input1: None,
                input2: None,
                deleted1: None,
                deleted2: None,
            }]),
            ..Default::default()
        },
    )
    .unwrap();
    let bytes = w.finish_into_writer(Vec::new()).unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws = wb.worksheet_at(0).unwrap();
    let proj = XlsxProjection {
        formulas: anyfiles_office::xlsx::FormulaProjection::Formula,
        ..Default::default()
    };
    match ws
        .get(
            CellCoord::parse_a1("B1").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A1+1"),
        other => panic!("expected B1 formula, got {other:?}"),
    }
    match ws
        .get(
            CellCoord::parse_a1("B10000").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => assert_eq!(f.formula, "A10000+1"),
        other => panic!("expected B10000 formula, got {other:?}"),
    }
}

#[test]
fn stream_writer_preserves_string_caches_when_overlaying_formula_groups() {
    for storage in [
        anyfiles_office::xlsx::StringStorage::Shared,
        anyfiles_office::xlsx::StringStorage::Inline,
    ] {
        let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions {
            strings: Some(storage),
            ..Default::default()
        })
        .unwrap();
        w.declare_sheet(XlsxStreamSheet {
            name: "StrCache".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
        w.push_row(
            "StrCache",
            row_cells(vec![XlsxInputCell::Value(str_val(" alpha "))]),
        )
        .unwrap();
        w.push_row(
            "StrCache",
            row_cells(vec![XlsxInputCell::Value(str_val("beta"))]),
        )
        .unwrap();
        w.finish_sheet(
            "StrCache",
            XlsxSheetEnd {
                formula_groups: Some(vec![anyfiles_office::xlsx::XlsxFormulaGroup {
                    kind: "shared".to_owned(),
                    range: "A1:A2".to_owned(),
                    master: "A1".to_owned(),
                    formula: Some("UPPER(B1)".to_owned()),
                    two_dimensional: None,
                    row_input: None,
                    input1: None,
                    input2: None,
                    deleted1: None,
                    deleted2: None,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        let bytes = w.finish_into_writer(Vec::new()).unwrap();

        let wb =
            XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
        let ws = wb.worksheet_at(0).unwrap();
        let cached_proj = XlsxProjection {
            formulas: anyfiles_office::xlsx::FormulaProjection::Cached,
            ..Default::default()
        };
        assert_eq!(
            ws.get(
                CellCoord::parse_a1("A1").unwrap(),
                &cached_proj,
                wb.date_system,
                &wb.styles,
                false,
            )
            .unwrap(),
            str_val(" alpha ")
        );
        assert_eq!(
            ws.get(
                CellCoord::parse_a1("A2").unwrap(),
                &cached_proj,
                wb.date_system,
                &wb.styles,
                false,
            )
            .unwrap(),
            str_val("beta")
        );
    }
}

#[test]
fn stream_writer_span_borders_copy_does_not_duplicate_written_rows() {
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

    let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    writer
        .declare_sheet(XlsxStreamSheet {
            name: "Spans".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    // Row 1: A1:A3 vertical merge with spanBorders: copy, B1 = 10
    writer
        .push_row(
            "Spans",
            row_cells(vec![
                XlsxInputCell::Write(Box::new(XlsxCellWrite {
                    value: Some(str_val("Group")),
                    style: Some(border_style),
                    row_span: Some(3),
                    span_borders: Some("copy".to_owned()),
                    ..Default::default()
                })),
                XlsxInputCell::Value(num(10.0)),
            ]),
        )
        .unwrap();
    // Row 2: A2 covered by merge, B2 = 20
    writer
        .push_row(
            "Spans",
            row_cells(vec![XlsxInputCell::Skip, XlsxInputCell::Value(num(20.0))]),
        )
        .unwrap();
    // Row 3: A3 covered by merge, B3 = 30
    writer
        .push_row(
            "Spans",
            row_cells(vec![XlsxInputCell::Skip, XlsxInputCell::Value(num(30.0))]),
        )
        .unwrap();
    let bytes = writer.finish_into_writer(Vec::new()).unwrap();

    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Spans".to_owned()), false)
        .unwrap();
    let (sheet_part, sheet_base) = wb
        .resolve_sheet_xml_target(wb.worksheet_at(idx).unwrap().id, None, None)
        .unwrap();
    let target = XlsxXmlTarget {
        part: sheet_part,
        base_path: sheet_base,
    };
    let rows = wb.xml_nodes(&target, "sheetData/row").unwrap();
    assert_eq!(rows.len(), 3, "expected exactly 3 rows without duplicates");
    let ws = wb.worksheet_at(idx).unwrap();
    let proj = XlsxProjection::default();
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("B2").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(20.0)
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("B3").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(30.0)
    );
}

fn stream_span_with_sheet_range(
    range: &str,
    span_borders: Option<&str>,
    span_rows: u32,
    span_cols: u32,
) -> anyfiles_office::xlsx::error::XlsxResult<Vec<u8>> {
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
    let mut ranges = BTreeMap::new();
    ranges.insert("S".to_owned(), range.to_owned());
    let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions {
        sheet_ranges: Some(ranges),
        ..Default::default()
    })
    .unwrap();
    writer
        .declare_sheet(XlsxStreamSheet {
            name: "S".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    writer
        .push_row(
            "S",
            row_cells(vec![XlsxInputCell::Write(Box::new(XlsxCellWrite {
                value: Some(str_val("Group")),
                style: Some(border_style),
                row_span: Some(span_rows),
                column_span: Some(span_cols),
                span_borders: span_borders.map(str::to_owned),
                ..Default::default()
            }))]),
        )
        .unwrap();
    writer
        .push_row(
            "S",
            anyfiles_office::xlsx::types::XlsxRowWrite {
                index: Some(4),
                ..row_cells(vec![XlsxInputCell::Skip, XlsxInputCell::Value(num(4.0))])
            },
        )
        .unwrap();
    writer.finish_into_writer(Vec::new())
}

fn stream_sheet_xml_cells_and_merges(bytes: Vec<u8>) -> (Vec<String>, Vec<String>) {
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("S".to_owned()), false)
        .unwrap();
    let (part, base_path) = wb
        .resolve_sheet_xml_target(wb.worksheet_at(idx).unwrap().id, None, None)
        .unwrap();
    let target = XlsxXmlTarget { part, base_path };
    let cells = wb.xml_nodes(&target, "sheetData/row/c").unwrap();
    let merges = wb.xml_nodes(&target, "mergeCells/mergeCell").unwrap();
    (cells, merges)
}

#[test]
fn stream_writer_rejects_span_merges_that_partially_intersect_sheet_ranges() {
    // A1:B3 is a styled span. B2:B2 selects part of it.
    for span_borders in [Some("copy"), None] {
        let err = stream_span_with_sheet_range("B2:B2", span_borders, 3, 2)
            .expect_err("a partial merge must fail");
        assert_eq!(
            err.code,
            anyfiles_office::xlsx::XlsxErrorCode::Value,
            "{span_borders:?}"
        );
    }
}

#[test]
fn stream_writer_keeps_span_merges_inside_sheet_ranges_and_drops_outside_ones() {
    // The merge A1:B3 lies inside A1:C4: it stays with its copied border cells.
    let bytes = stream_span_with_sheet_range("A1:C4", Some("copy"), 3, 2).unwrap();
    let (cells, merges) = stream_sheet_xml_cells_and_merges(bytes);
    assert_eq!(merges.len(), 1);
    assert!(merges[0].contains("A1:B3"));
    assert!(cells.iter().any(|c| c.contains("r=\"B2\"")));

    // The merge A1:B3 lies outside C1:D4: it is dropped, and so are its copied border cells.
    let bytes = stream_span_with_sheet_range("C1:D4", Some("copy"), 3, 2).unwrap();
    let (cells, merges) = stream_sheet_xml_cells_and_merges(bytes);
    assert!(merges.is_empty());
    for c in &cells {
        assert!(
            !c.contains("r=\"A") && !c.contains("r=\"B"),
            "cell outside the selected range: {c}"
        );
    }
}

#[test]
fn stream_writer_serializes_headers_and_footers() {
    let mut writer = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    writer
        .declare_sheet(XlsxStreamSheet {
            name: "Print".to_owned(),
            visibility: SheetVisibility::Visible,
            ..Default::default()
        })
        .unwrap();
    writer
        .push_row("Print", row_cells(vec![XlsxInputCell::Value(num(1.0))]))
        .unwrap();
    writer
        .finish_sheet(
            "Print",
            XlsxSheetEnd {
                layout: Some(XlsxLayout {
                    headers: Some(anyfiles_office::xlsx::XlsxHeaders {
                        odd_header: Some("&CQuarterly Report".to_owned()),
                        odd_footer: Some("&RPage &P of &N".to_owned()),
                        first_header: Some("&CCover".to_owned()),
                        different_first: Some(true),
                        different_odd_even: Some(true),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let bytes = writer.finish_into_writer(Vec::new()).unwrap();

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Print".to_owned()), false)
        .unwrap();
    let hf = wb
        .worksheet_at(idx)
        .unwrap()
        .layout
        .headers
        .as_ref()
        .expect("headerFooter must survive streaming write");
    assert_eq!(hf.odd_header.as_deref(), Some("&CQuarterly Report"));
    assert_eq!(hf.odd_footer.as_deref(), Some("&RPage &P of &N"));
    assert_eq!(hf.first_header.as_deref(), Some("&CCover"));
    assert_eq!(hf.different_first, Some(true));
    assert_eq!(hf.different_odd_even, Some(true));
}

fn page_break_layout() -> XlsxLayout {
    XlsxLayout {
        column_breaks: Some(vec![2]),
        row_breaks: Some(vec![5]),
        ..Default::default()
    }
}

fn page_break_span_layout() -> XlsxLayout {
    XlsxLayout {
        column_break_spans: Some(vec![
            XlsxPageBreak {
                after: 2,
                first: None,
                last: None,
            },
            XlsxPageBreak {
                after: 3,
                first: Some(4),
                last: Some(9),
            },
        ]),
        row_break_spans: Some(vec![
            XlsxPageBreak {
                after: 5,
                first: None,
                last: None,
            },
            XlsxPageBreak {
                after: 6,
                first: Some(1),
                last: Some(7),
            },
        ]),
        ..Default::default()
    }
}

/// Reopens `bytes` and returns the row and column page breaks of the first sheet.
fn reopened_page_breaks(bytes: Vec<u8>) -> (Vec<XlsxPageBreak>, Vec<XlsxPageBreak>) {
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let layout = &wb.worksheet_at(0).unwrap().layout;
    (
        layout.row_break_spans.clone().unwrap_or_default(),
        layout.column_break_spans.clone().unwrap_or_default(),
    )
}

fn stream_page_breaks(layout: XlsxLayout) -> (Vec<XlsxPageBreak>, Vec<XlsxPageBreak>) {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "Breaks".to_owned(),
        visibility: SheetVisibility::Visible,
        layout: Some(layout),
        ..Default::default()
    })
    .unwrap();
    reopened_page_breaks(w.finish_into_writer(Vec::new()).unwrap())
}

fn standard_page_breaks(layout: XlsxLayout) -> (Vec<XlsxPageBreak>, Vec<XlsxPageBreak>) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb
        .add_sheet(
            "Breaks",
            anyfiles_office::xlsx::address::SheetCollision::Error,
        )
        .unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_layout(&layout)
        .unwrap();
    reopened_page_breaks(wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap())
}

fn assert_default_break_extent(rows_and_cols: (Vec<XlsxPageBreak>, Vec<XlsxPageBreak>)) {
    let (rows, cols) = rows_and_cols;
    // A row break crosses the columns: the last zero-based column index is 16,383.
    assert_eq!(rows[0].last, Some(16_383));
    // A column break crosses the rows: the last zero-based row index is 1,048,575, so it
    // still applies below row 16,384.
    assert_eq!(cols[0].last, Some(1_048_575));
}

#[test]
fn column_breaks_without_a_last_row_cover_every_row_in_both_writers() {
    assert_default_break_extent(standard_page_breaks(page_break_layout()));
    assert_default_break_extent(stream_page_breaks(page_break_layout()));
}

#[test]
fn column_break_spans_without_last_cover_every_row_and_keep_explicit_spans() {
    for (rows, cols) in [
        standard_page_breaks(page_break_span_layout()),
        stream_page_breaks(page_break_span_layout()),
    ] {
        assert_eq!(rows[0].last, Some(16_383));
        assert_eq!(cols[0].last, Some(1_048_575));
        assert_eq!((cols[1].first, cols[1].last), (Some(4), Some(9)));
        assert_eq!((rows[1].first, rows[1].last), (Some(1), Some(7)));
    }
}

fn declare_frozen_stream_sheet(
    freeze_rows: Option<u32>,
    freeze_columns: Option<u32>,
) -> anyfiles_office::xlsx::XlsxResult<StreamWorkbookBuilder> {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        layout: Some(XlsxLayout {
            freeze_rows,
            freeze_columns,
            ..Default::default()
        }),
        ..Default::default()
    })?;
    Ok(w)
}

#[test]
fn stream_writer_rejects_freeze_panes_outside_the_worksheet_grid() {
    for (rows, columns) in [
        (Some(1_048_576), None),
        (None, Some(16_384)),
        (None, Some(1_000_000)),
    ] {
        let err = declare_frozen_stream_sheet(rows, columns)
            .err()
            .expect("freeze pane outside the grid must be rejected");
        assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Value);
    }
}

#[test]
fn stream_writer_keeps_in_grid_freeze_pane_references() {
    for (rows, columns, top_left) in [
        (Some(1_048_575), Some(16_383), "XFD1048576"),
        (Some(1), None, "A2"),
        (None, Some(1), "B1"),
    ] {
        let w = declare_frozen_stream_sheet(rows, columns).unwrap();
        let bytes = w.finish_into_writer(Vec::new()).unwrap();
        let pkg = anyfiles_office::ooxml::Package::open(
            ZipSource::from_bytes(bytes),
            anyfiles_office::ooxml::Limits::default(),
        )
        .unwrap();
        let part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
        let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
        assert!(
            xml.contains(&format!("topLeftCell=\"{top_left}\"")),
            "{xml}"
        );
    }
}
