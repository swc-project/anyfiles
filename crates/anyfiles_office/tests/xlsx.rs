//! Comprehensive integration tests for the clean-room XLSX engine (`anyfiles_office::xlsx`).

use std::collections::BTreeMap;

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::dates::{
    DateEpochMode, DateSystem, NativeDateValue, PrecisionMode, rebase_calendar_serial,
    serial_to_native_datetime,
};
use anyfiles_office::xlsx::error::{XlsxErrorCode, XlsxErrorReason, XlsxLimits};
use anyfiles_office::xlsx::formula::formula_references;
use anyfiles_office::xlsx::scan::{PackageSharedStringScanner, XlsxRowScanner, XlsxSheetScanner};
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    DisplayFormatMode, ExternalLinksMode, HeaderMode, NonFinitePolicy, SheetSelector,
    SheetVisibility, WriteFormulasMode, XlsxAnchor, XlsxAnchorSpec, XlsxAxisLayout, XlsxBorder,
    XlsxBorders, XlsxCellWrite, XlsxChart, XlsxChartAxis, XlsxChartDataTable, XlsxCoercion,
    XlsxCondition, XlsxCustomPropValue, XlsxDefinedName, XlsxErrorValue, XlsxFont, XlsxFormula,
    XlsxFormulaKind, XlsxImage, XlsxInputCell, XlsxLayout, XlsxLink, XlsxMarker, XlsxNote,
    XlsxNoteEntry, XlsxObject, XlsxProjection, XlsxReadOptions, XlsxRecordOptions, XlsxRowWrite,
    XlsxRule, XlsxRun, XlsxScalar, XlsxScanOptions, XlsxSeries, XlsxSheetEnd, XlsxSparkline,
    XlsxStreamChartSheet, XlsxStreamSheet, XlsxStyle, XlsxTable, XlsxTableColumn, XlsxTextBox,
    XlsxThreshold, XlsxValue, XlsxWriteOptions, XmlCharactersPolicy,
};
use anyfiles_office::xlsx::workbook::{XlsxWorkbook, XlsxXmlTarget};
use chrono::DateTime;

fn num(v: f64) -> XlsxValue {
    XlsxValue::Scalar(XlsxScalar::Number(v))
}

fn str_val(s: &str) -> XlsxValue {
    XlsxValue::Scalar(XlsxScalar::String(s.to_owned()))
}

fn row_cells(cells: Vec<XlsxInputCell>) -> XlsxRowWrite {
    XlsxRowWrite {
        index: None,
        layout: None,
        values: cells,
    }
}

fn make_series(name: &str, values: &str, categories: Option<&str>) -> XlsxSeries {
    XlsxSeries {
        name: Some(name.to_owned()),
        name_ref: None,
        values: values.to_owned(),
        categories: categories.map(str::to_owned),
        x_values: None,
        bubble_sizes: None,
        axis: None,
        series_type: None,
        color: None,
        labels: None,
        trendline: None,
        marker: None,
        error_bars: None,
        points: None,
        category_cache: None,
        value_cache: None,
    }
}

fn make_chart(
    name: &str,
    chart_type: &str,
    anchor: XlsxAnchorSpec,
    series: Vec<XlsxSeries>,
) -> XlsxChart {
    XlsxChart {
        name: name.to_owned(),
        chart_type: chart_type.to_owned(),
        anchor,
        series,
        title: None,
        title_ref: None,
        legend: None,
        grouping: None,
        x_title: None,
        x_title_ref: None,
        y_title: None,
        y_title_ref: None,
        x_axis: None,
        y_axis: None,
        secondary_x_axis: None,
        secondary_y_axis: None,
        display_blanks: None,
        show_hidden_data: None,
        hole_size: None,
        wireframe: None,
        style_index: None,
        data_table: None,
    }
}

#[test]
fn roundtrip_workbook_cells_formulas_styles_and_inspect() {
    let mut wb = XlsxWorkbook::new();
    wb.properties.title = Some("Q4 Report".to_owned());
    wb.properties.creator = Some("Jane".to_owned());
    wb.custom_properties
        .insert("Revision".to_owned(), XlsxCustomPropValue::I4(3));
    wb.add_sheet("Summary", SheetCollision::Error).unwrap();
    let data_id = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    wb.set_active_tab("Data").unwrap();
    wb.set_selected_tabs(&["Summary".to_owned(), "Data".to_owned()])
        .unwrap();

    let data_idx = wb.resolve_worksheet_by_id(data_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(data_idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Item")),
                    XlsxInputCell::Value(str_val("Price")),
                    XlsxInputCell::Value(str_val("Qty")),
                    XlsxInputCell::Value(str_val("Total")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(XlsxValue::RichText(vec![
                        XlsxRun {
                            text: "Widget ".to_owned(),
                            font: Some(XlsxFont {
                                bold: Some(true),
                                ..Default::default()
                            }),
                        },
                        XlsxRun {
                            text: "Pro".to_owned(),
                            font: Some(XlsxFont {
                                italic: Some(true),
                                color: Some("#FF0000".to_owned()),
                                ..Default::default()
                            }),
                        },
                    ])),
                    XlsxInputCell::Write(Box::new(XlsxCellWrite {
                        value: Some(num(19.5)),
                        style: Some(XlsxStyle {
                            number_format: Some("$#,##0.00".to_owned()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    })),
                    XlsxInputCell::Value(num(4.0)),
                    XlsxInputCell::Value(XlsxValue::Formula(XlsxFormula {
                        formula: "B2*C2".to_owned(),
                        kind: XlsxFormulaKind::Normal,
                        cached: Some(Box::new(XlsxScalar::Number(78.0))),
                        range: None,
                    })),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();

        ws.links.insert(
            CellCoord::parse_a1("A2").unwrap(),
            XlsxLink {
                target: Some("https://example.com".to_owned()),
                location: None,
                tooltip: Some("Product page".to_owned()),
            },
        );
        ws.notes.insert(
            CellCoord::parse_a1("D2").unwrap(),
            XlsxNote {
                author: "Jane".to_owned(),
                text: "Verified".to_owned(),
                visible: Some(false),
                box_geom: None,
                runs: None,
                entries: Some(vec![
                    XlsxNoteEntry {
                        author: "Jane".to_owned(),
                        text: "First".to_owned(),
                        runs: None,
                    },
                    XlsxNoteEntry {
                        author: "Bob".to_owned(),
                        text: "Second".to_owned(),
                        runs: None,
                    },
                ]),
            },
        );
    }
    wb.styles = styles;

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Inspect without inflating worksheet cells
    let info =
        XlsxWorkbook::inspect(ZipSource::from_bytes(bytes.clone()), XlsxLimits::default()).unwrap();
    assert_eq!(info.tabs.len(), 2);
    assert_eq!(info.tabs[0].name, "Summary");
    assert_eq!(info.tabs[1].name, "Data");
    assert_eq!(info.active_tab, "Data");
    assert_eq!(info.date_system, DateSystem::Epoch1900);
    assert_eq!(info.properties.title.as_deref(), Some("Q4 Report"));

    // Reopen and verify all values
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(wb2.active_tab, "Data");
    assert_eq!(
        wb2.selected_tabs,
        vec!["Summary".to_owned(), "Data".to_owned()]
    );

    let data_idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let data = wb2.worksheet_at(data_idx2).unwrap();
    let v_a2 = data
        .get(
            CellCoord::parse_a1("A2").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            true,
        )
        .unwrap();
    assert_eq!(v_a2.as_plain_text().as_deref(), Some("Widget Pro"));

    let v_b2_disp = data
        .get(
            CellCoord::parse_a1("B2").unwrap(),
            &XlsxProjection {
                display_format: Some(DisplayFormatMode::Excel),
                ..Default::default()
            },
            wb2.date_system,
            &wb2.styles,
            true,
        )
        .unwrap();
    assert_eq!(v_b2_disp, str_val("$19.50"));

    let v_d2 = data
        .get(
            CellCoord::parse_a1("D2").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            true,
        )
        .unwrap();
    match v_d2 {
        XlsxValue::Formula(f) => {
            assert_eq!(f.formula, "B2*C2");
            assert_eq!(f.cached.as_deref(), Some(&XlsxScalar::Number(78.0)));
        }
        other => panic!("expected formula, got {other:?}"),
    }

    assert_eq!(
        data.links
            .get(&CellCoord::parse_a1("A2").unwrap())
            .and_then(|l| l.target.as_deref()),
        Some("https://example.com")
    );
    let note = data.notes.get(&CellCoord::parse_a1("D2").unwrap()).unwrap();
    assert_eq!(note.entries.as_ref().map(Vec::len), Some(2));
}

#[test]
fn error_classification_empty_legacy_invalid_zip() {
    let err = match XlsxWorkbook::open(
        ZipSource::from_bytes(Vec::new()),
        &XlsxReadOptions::default(),
    ) {
        Ok(_) => panic!("expected error for empty input"),
        Err(e) => e,
    };
    assert_eq!(err.code, XlsxErrorCode::Invalid);
    assert_eq!(err.reason, Some(XlsxErrorReason::EmptyInput));

    // Minimal OLE2 CFB with a UTF-16LE "Workbook" directory entry -> LegacyXls
    let mut ole = vec![0u8; 1024];
    ole[0..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    ole[30..32].copy_from_slice(&9u16.to_le_bytes()); // sector shift = 9 (512 bytes)
    ole[48..52].copy_from_slice(&0u32.to_le_bytes()); // first directory sector = 0 (at offset 512)
    let wb_utf16: Vec<u8> = "Workbook\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    ole[512..512 + wb_utf16.len()].copy_from_slice(&wb_utf16);
    ole[512 + 64..512 + 66].copy_from_slice(&(wb_utf16.len() as u16).to_le_bytes());
    let err2 = match XlsxWorkbook::open(ZipSource::from_bytes(ole), &XlsxReadOptions::default()) {
        Ok(_) => panic!("expected error for OLE2 .xls"),
        Err(e) => e,
    };
    assert_eq!(err2.code, XlsxErrorCode::Unsupported);
    assert_eq!(err2.reason, Some(XlsxErrorReason::LegacyXls));

    // Plain non-ZIP bytes -> UnsupportedFormat
    let err3 = match XlsxWorkbook::open(
        ZipSource::from_bytes(b"not a zip file at all".to_vec()),
        &XlsxReadOptions::default(),
    ) {
        Ok(_) => panic!("expected error for non-zip"),
        Err(e) => e,
    };
    assert_eq!(err3.code, XlsxErrorCode::Unsupported);
    assert_eq!(err3.reason, Some(XlsxErrorReason::UnsupportedFormat));

    // Truncated PK\x03\x04 ZIP header -> InvalidZip
    let err4 = match XlsxWorkbook::open(
        ZipSource::from_bytes(b"PK\x03\x04broken".to_vec()),
        &XlsxReadOptions::default(),
    ) {
        Ok(_) => panic!("expected error for invalid zip"),
        Err(e) => e,
    };
    assert_eq!(err4.code, XlsxErrorCode::Invalid);
    assert_eq!(err4.reason, Some(XlsxErrorReason::InvalidZip));
}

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
fn objects_tables_charts_images_rules_and_xml_escape_hatch() {
    let mut wb = XlsxWorkbook::new();
    wb.apply_theme("office2023").unwrap();
    let rep_id = wb.add_sheet("Report", SheetCollision::Error).unwrap();
    let rep_idx = wb.resolve_worksheet_by_id(rep_id).unwrap();

    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(rep_idx).unwrap();
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "Sales".to_owned(),
                range: "A1:B3".to_owned(),
                columns: vec![
                    XlsxTableColumn {
                        name: "Region".to_owned(),
                        formula: None,
                        total_label: Some("Total".to_owned()),
                        total_function: None,
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                    XlsxTableColumn {
                        name: "Amount".to_owned(),
                        formula: None,
                        total_label: None,
                        total_function: Some("sum".to_owned()),
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                ],
                header: Some(true),
                totals: Some(true),
                style: Some("TableStyleMedium2".to_owned()),
                filter: Some(true),
                filter_settings: None,
                stripes: Some(true),
                row_bands: Some(true),
                column_bands: None,
                first_column: None,
                last_column: None,
            }),
            &mut styles,
        )
        .unwrap();

        let mut ch = make_chart(
            "SurfaceMap",
            "contour",
            XlsxAnchorSpec::Range("D1:J14".to_owned()),
            vec![make_series(
                "Z",
                "Report!$B$2:$B$3",
                Some("Report!$A$2:$A$3"),
            )],
        );
        ch.wireframe = Some(true);
        ch.style_index = Some(12);
        ch.data_table = Some(XlsxChartDataTable {
            horizontal: Some(true),
            vertical: None,
            outline: None,
            legend_keys: None,
        });
        ch.x_axis = Some(XlsxChartAxis {
            title: Some("X".to_owned()),
            ..Default::default()
        });
        ws.put_object(XlsxObject::Chart(ch), &mut styles).unwrap();

        ws.put_object(
            XlsxObject::Image(XlsxImage {
                name: "Logo".to_owned(),
                anchor: XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                    from: Some(XlsxMarker {
                        cell: Some("D15".to_owned()),
                        ..Default::default()
                    }),
                    width: Some(120.0),
                    height: Some(60.0),
                    ..Default::default()
                })),
                data: b"<svg xmlns='http://www.w3.org/2000/svg' width='120' height='60'/>".to_vec(),
                media_type: "image/svg+xml".to_owned(),
                fallback_png: None,
                alt: Some("Company Logo".to_owned()),
                title: None,
                link: None,
                placement: Some("floating".to_owned()),
                decorative: None,
            }),
            &mut styles,
        )
        .unwrap();

        ws.put_object(
            XlsxObject::TextBox(XlsxTextBox {
                name: "Callout".to_owned(),
                anchor: XlsxAnchorSpec::Range("H1:K5".to_owned()),
                text: "Summary note".to_owned(),
                text_ref: Some("Report!$A$1".to_owned()),
                link: None,
                runs: None,
                style: None,
            }),
            &mut styles,
        )
        .unwrap();

        ws.put_object(
            XlsxObject::Rule(XlsxRule {
                kind: "conditionalFormat".to_owned(),
                name: "DataBars".to_owned(),
                range: "B2:B3".to_owned(),
                rule_type: "dataBar".to_owned(),
                operator: None,
                formulas: Vec::new(),
                style: None,
                priority: Some(1),
                stop_if_true: None,
                allow_blank: None,
                show_dropdown: None,
                prompt_title: None,
                prompt: None,
                message: None,
                error_title: None,
                error_text: None,
                error_style: None,
                show_prompt: None,
                show_error: None,
                condition: Some(XlsxCondition {
                    bar_color: Some("#638EC6".to_owned()),
                    negative_color: Some("#FF0000".to_owned()),
                    gradient: Some(false),
                    thresholds: Some(vec![
                        XlsxThreshold {
                            threshold_type: "min".to_owned(),
                            value: None,
                            color: None,
                        },
                        XlsxThreshold {
                            threshold_type: "max".to_owned(),
                            value: None,
                            color: None,
                        },
                    ]),
                    ..Default::default()
                }),
            }),
            &mut styles,
        )
        .unwrap();

        ws.put_object(
            XlsxObject::Sparkline(XlsxSparkline {
                name: "Trend".to_owned(),
                range: None,
                targets: vec!["C2".to_owned()],
                sources: vec!["Report!B2:B3".to_owned()],
                sparkline_type: Some("line".to_owned()),
                color: Some("#0070C0".to_owned()),
                negative_color: Some("#FF0000".to_owned()),
                highlight_negative: Some(true),
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;

    // Test XlsxXml escape hatch on chart
    let (chart_part, chart_base) = wb
        .resolve_sheet_xml_target(rep_id, Some("chart"), Some("SurfaceMap"))
        .unwrap();
    let chart_target = XlsxXmlTarget {
        part: chart_part,
        base_path: chart_base,
    };
    assert_eq!(
        wb.xml_read(&chart_target, "c:style/@val")
            .unwrap()
            .as_deref(),
        Some("12")
    );
    wb.xml_set(&chart_target, "c:style/@val", Some("24"))
        .unwrap();
    assert_eq!(
        wb.xml_read(&chart_target, "c:style/@val")
            .unwrap()
            .as_deref(),
        Some("24")
    );

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let rep_idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Report".to_owned()), false)
        .unwrap();
    let rep2 = wb2.worksheet_at(rep_idx2).unwrap();
    assert!(
        rep2.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Table(t) if t.name == "Sales"))
    );
    assert!(rep2.objects.iter().any(
        |o| matches!(o, XlsxObject::Chart(c) if c.name == "SurfaceMap" && c.style_index == Some(24))
    ));
    assert!(rep2.objects.iter().any(
        |o| matches!(o, XlsxObject::Image(i) if i.name == "Logo" && i.media_type == "image/svg+xml")
    ));
    assert!(
        rep2.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::TextBox(t) if t.name == "Callout"))
    );
    assert!(
        rep2.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Rule(r) if r.kind == "conditionalFormat"))
    );
    assert!(rep2.objects.iter().any(|o| matches!(
        o,
        XlsxObject::Sparkline(s)
            if s.targets == vec!["C2".to_owned()] && s.highlight_negative == Some(true)
    )));
}

#[test]
fn structural_edits_splice_and_cached_values_save() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sheet1", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(num(10.0)),
                    XlsxInputCell::Value(num(20.0)),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(num(30.0)),
                    XlsxInputCell::Value(XlsxValue::Formula(XlsxFormula {
                        formula: "A1+A2".to_owned(),
                        kind: XlsxFormulaKind::Normal,
                        cached: Some(Box::new(XlsxScalar::Number(40.0))),
                        range: None,
                    })),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();

        // Insert 1 row at row 1 -> old A1:B2 shifts to A2:B3, formula updates to A2+A3
        ws.splice_axis(true, 1, 0, 1, "none", true).unwrap();
    }
    wb.styles = styles;

    let f = wb
        .worksheet_at(idx)
        .unwrap()
        .get(
            CellCoord::parse_a1("B3").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap();
    match f {
        XlsxValue::Formula(fm) => assert_eq!(fm.formula, "A2+A3"),
        other => panic!("expected rewritten formula, got {other:?}"),
    }

    // Save with formulas: cachedValues -> B3 becomes number 40.0
    let cached_bytes = wb
        .save_to_bytes(&XlsxWriteOptions {
            formulas: WriteFormulasMode::CachedValues,
            ..Default::default()
        })
        .unwrap();
    let wb_cached = XlsxWorkbook::open(
        ZipSource::from_bytes(cached_bytes),
        &XlsxReadOptions::default(),
    )
    .unwrap();
    let idx_c = wb_cached
        .resolve_worksheet_tab_index(&SheetSelector::Name("Sheet1".to_owned()), false)
        .unwrap();
    assert_eq!(
        wb_cached
            .worksheet_at(idx_c)
            .unwrap()
            .get(
                CellCoord::parse_a1("B3").unwrap(),
                &XlsxProjection::default(),
                wb_cached.date_system,
                &wb_cached.styles,
                true,
            )
            .unwrap(),
        num(40.0)
    );
}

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
fn records_projection_headers_and_aliases() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("People", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Name")),
                    XlsxInputCell::Value(str_val("Name")),
                    XlsxInputCell::Value(str_val("Age")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Alice")),
                    XlsxInputCell::Value(str_val("A.")),
                    XlsxInputCell::Value(num(30.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;

    let mut aliases = BTreeMap::new();
    aliases.insert("Age".to_owned(), "years".to_owned());

    let recs = wb
        .worksheet_at(idx)
        .unwrap()
        .records(
            &XlsxRecordOptions {
                header_mode: HeaderMode::Disambiguate,
                aliases,
                ..Default::default()
            },
            wb.date_system,
            &wb.styles,
            true,
        )
        .unwrap();
    assert_eq!(recs.len(), 1);
    let map: BTreeMap<&str, &XlsxValue> = recs[0]
        .values
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    assert_eq!(map.get("Name"), Some(&&str_val("Alice")));
    assert_eq!(map.get("Name_1"), Some(&&str_val("A.")));
    assert_eq!(map.get("years"), Some(&&num(30.0)));
}

#[test]
fn sheet_ranges_export_and_linked_custom_properties() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Main", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(num(1.0)),
                    XlsxInputCell::Value(num(2.0)),
                    XlsxInputCell::Value(num(3.0)),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(num(4.0)),
                    XlsxInputCell::Value(num(5.0)),
                    XlsxInputCell::Value(num(6.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;

    wb.put_name(XlsxDefinedName {
        name: "DocCode".to_owned(),
        formula: "Main!$A$1".to_owned(),
        sheet: None,
        hidden: None,
        comment: None,
    })
    .unwrap();
    wb.custom_properties.insert(
        "Code".to_owned(),
        XlsxCustomPropValue::Linked {
            link_target: "DocCode".to_owned(),
            cached: Some(Box::new(XlsxCustomPropValue::String("1".to_owned()))),
        },
    );

    let mut sheet_ranges = BTreeMap::new();
    sheet_ranges.insert("Main".to_owned(), "A1:B2".to_owned());
    let bytes = wb
        .save_to_bytes(&XlsxWriteOptions {
            sheet_ranges: Some(sheet_ranges),
            external_links: ExternalLinksMode::Remove,
            ..Default::default()
        })
        .unwrap();

    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let main_idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Main".to_owned()), false)
        .unwrap();
    let main = wb2.worksheet_at(main_idx).unwrap();
    assert_eq!(
        main.used_range().map(|r| r.to_a1()),
        Some("A1:B2".to_owned())
    );
    assert_eq!(
        main.get(
            CellCoord::parse_a1("C1").unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            true,
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
    assert!(matches!(
        wb2.custom_properties.get("Code"),
        Some(XlsxCustomPropValue::Linked { link_target, .. }) if link_target == "DocCode"
    ));
}

#[test]
fn splice_updates_shared_formula_group_metadata_across_save() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(10.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(20.0), &mut styles)
            .unwrap();
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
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
        })
        .unwrap();
        // Insert 1 row before the shared group: B1:B2 shifts to B2:B3 and must serialize cleanly.
        ws.splice_axis(true, 1, 0, 1, "none", true).unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws2 = wb2.worksheet_at(idx2).unwrap();
    let proj = XlsxProjection::default();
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
        other => panic!("expected formula at B2, got {other:?}"),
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
        other => panic!("expected formula at B3, got {other:?}"),
    }
    assert!(
        ws2.formula_groups
            .contains_key(&CellCoord::parse_a1("B2").unwrap())
    );
}

#[test]
fn splice_cells_preserves_existing_data_on_out_of_bounds_error() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("XFD1").unwrap(), num(99.0), &mut styles)
            .unwrap();
        let err = ws.splice_cells(
            CellCoord::parse_a1("A1").unwrap(),
            0,
            &[XlsxInputCell::Value(num(2.0))],
            true,
            &mut styles,
        );
        assert!(err.is_err());
    }
    wb.styles = styles;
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
        num(1.0)
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("XFD1").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(99.0)
    );
}

#[test]
fn wide_col_span_preserves_all_covered_columns_across_roundtrip() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Wide", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
            .unwrap();
        for c in 1..=16_384u32 {
            ws.col_axes.insert(
                c,
                anyfiles_office::xlsx::worksheet::ColAxisData {
                    width: Some(18.0),
                    hidden: Some(true),
                    outline_level: None,
                    collapsed: None,
                    style_id: None,
                },
            );
        }
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Verify coalescing emitted a single <col min="1" max="16384" .../> element.
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Wide".to_owned()), false)
        .unwrap();
    let (sheet_part, sheet_base) = wb2
        .resolve_sheet_xml_target(wb2.worksheet_at(idx2).unwrap().id, None, None)
        .unwrap();
    let sheet_target = XlsxXmlTarget {
        part: sheet_part,
        base_path: sheet_base,
    };
    let col_nodes = wb2.xml_nodes(&sheet_target, "cols/col").unwrap();
    assert_eq!(col_nodes.len(), 1);
    assert!(col_nodes[0].contains(r#"min="1""#));
    assert!(col_nodes[0].contains(r#"max="16384""#));

    {
        let ws2 = wb2.worksheet_at(idx2).unwrap();
        assert_eq!(ws2.col_axes.get(&1).and_then(|c| c.hidden), Some(true));
        assert_eq!(ws2.col_axes.get(&2000).and_then(|c| c.hidden), Some(true));
        assert_eq!(ws2.col_axes.get(&16384).and_then(|c| c.hidden), Some(true));
    }
    // Modify a cell so worksheet re-serializes, and verify all 16384 columns stay hidden.
    let mut styles2 = std::mem::take(&mut wb2.styles);
    wb2.worksheet_at_mut(idx2)
        .unwrap()
        .set(CellCoord::parse_a1("A1").unwrap(), num(2.0), &mut styles2)
        .unwrap();
    wb2.styles = styles2;
    let bytes2 = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes2), &XlsxReadOptions::default()).unwrap();
    let idx3 = wb3
        .resolve_worksheet_tab_index(&SheetSelector::Name("Wide".to_owned()), false)
        .unwrap();
    let ws3 = wb3.worksheet_at(idx3).unwrap();
    assert_eq!(ws3.col_axes.get(&2000).and_then(|c| c.hidden), Some(true));
    assert_eq!(ws3.col_axes.get(&16384).and_then(|c| c.hidden), Some(true));
}

#[test]
fn get_resolves_inherited_row_and_column_axis_styles_for_projection() {
    use anyfiles_office::xlsx::{DisplayFormatMode, XlsxAxisLayout};

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Fmt", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_axis_col(
            1,
            1,
            &XlsxAxisLayout {
                style: Some(XlsxStyle {
                    number_format: Some("0.00".to_owned()),
                    ..XlsxStyle::default()
                }),
                ..XlsxAxisLayout::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set_axis_row(
            2,
            2,
            &XlsxAxisLayout {
                style: Some(XlsxStyle {
                    number_format: Some("yyyy-mm-dd".to_owned()),
                    ..XlsxStyle::default()
                }),
                ..XlsxAxisLayout::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
            .unwrap();
        ws.set(
            CellCoord::parse_a1("A2").unwrap(),
            num(45306.0),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let ws = wb.worksheet_at(idx).unwrap();
    let fmt_proj = XlsxProjection {
        display_format: Some(DisplayFormatMode::Excel),
        ..XlsxProjection::default()
    };
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A1").unwrap(),
            &fmt_proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::String("1.00".to_owned()))
    );
    // Row 2 style overrides Column A style
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A2").unwrap(),
            &fmt_proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::String("2024-01-15".to_owned()))
    );
}

#[test]
fn edit_table_rejects_rows_exceeding_table_width_or_explicit_index() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Tbl", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(XlsxValue::Scalar(XlsxScalar::String("Col1".to_owned()))),
                    XlsxInputCell::Value(XlsxValue::Scalar(XlsxScalar::String("Col2".to_owned()))),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(num(1.0)),
                    XlsxInputCell::Value(num(2.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("C3").unwrap(), num(999.0), &mut styles)
            .unwrap();
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "T1".to_owned(),
                range: "A1:B2".to_owned(),
                columns: vec![
                    XlsxTableColumn {
                        name: "Col1".to_owned(),
                        formula: None,
                        total_label: None,
                        total_function: None,
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                    XlsxTableColumn {
                        name: "Col2".to_owned(),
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
                filter: None,
                filter_settings: None,
                style: None,
                stripes: None,
                row_bands: None,
                column_bands: None,
                first_column: None,
                last_column: None,
            }),
            &mut styles,
        )
        .unwrap();

        // 3 values on a 2-column table must fail and leave C3 untouched.
        let wide_err = ws.edit_table(
            "T1",
            true,
            &anyfiles_office::xlsx::XlsxTableEdit {
                append: Some(true),
                index: None,
                delete_count: None,
                rows: Some(vec![row_cells(vec![
                    XlsxInputCell::Value(num(3.0)),
                    XlsxInputCell::Value(num(4.0)),
                    XlsxInputCell::Value(num(5.0)),
                ])]),
                columns: None,
            },
            &mut styles,
        );
        assert!(wide_err.is_err());

        // Explicit out-of-bounds row index must fail.
        let idx_err = ws.edit_table(
            "T1",
            true,
            &anyfiles_office::xlsx::XlsxTableEdit {
                append: Some(true),
                index: None,
                delete_count: None,
                rows: Some(vec![XlsxRowWrite {
                    index: Some(10),
                    layout: None,
                    values: vec![
                        XlsxInputCell::Value(num(3.0)),
                        XlsxInputCell::Value(num(4.0)),
                    ],
                }]),
                columns: None,
            },
            &mut styles,
        );
        assert!(idx_err.is_err());
    }
    wb.styles = styles;
    let ws = wb.worksheet_at(idx).unwrap();
    let proj = XlsxProjection::default();
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("C3").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        num(999.0)
    );
    assert_eq!(
        ws.get(
            CellCoord::parse_a1("A10").unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false
        )
        .unwrap(),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
}

#[test]
fn workbook_protection_preserves_password_verification_attrs_on_roundtrip() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S1", SheetCollision::Error).unwrap();
    wb.protection = Some(anyfiles_office::xlsx::XlsxWorkbookProtection {
        lock_structure: Some(true),
        lock_windows: Some(false),
        password: Some("s3cr3t".to_owned()),
    });
    let bytes1 = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Open and save again without touching protection: hash attributes must survive.
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes1), &XlsxReadOptions::default()).unwrap();
    let wb_target = XlsxXmlTarget {
        part: wb2.workbook_part.clone(),
        base_path: None,
    };
    let hash1 = wb2
        .xml_read(&wb_target, "workbookProtection/@workbookHashValue")
        .unwrap();
    assert!(hash1.is_some());
    let bytes2 = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes2), &XlsxReadOptions::default()).unwrap();
    let wb_target3 = XlsxXmlTarget {
        part: wb3.workbook_part.clone(),
        base_path: None,
    };
    let hash2 = wb3
        .xml_read(&wb_target3, "workbookProtection/@workbookHashValue")
        .unwrap();
    assert_eq!(hash2, hash1);
    assert_eq!(
        wb3.xml_read(&wb_target3, "workbookProtection/@workbookAlgorithmName")
            .unwrap()
            .as_deref(),
        Some("SHA-512")
    );
}

#[test]
fn workbook_preserves_unmodeled_xml_elements_across_xml_edits_and_save() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let wb_target = XlsxXmlTarget {
        part: wb.workbook_part.clone(),
        base_path: None,
    };
    wb.xml_append(
        &wb_target,
        ".",
        r#"<extLst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><ext uri="{12345678-1234-1234-1234-1234567890AB}"/></extLst>"#,
    )
    .unwrap();
    // Subsequent xml_read and save/open must keep the appended <extLst>.
    assert_eq!(
        wb.xml_read(&wb_target, "extLst/ext/@uri")
            .unwrap()
            .as_deref(),
        Some("{12345678-1234-1234-1234-1234567890AB}")
    );
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let wb_target2 = XlsxXmlTarget {
        part: wb2.workbook_part.clone(),
        base_path: None,
    };
    assert_eq!(
        wb2.xml_read(&wb_target2, "extLst/ext/@uri")
            .unwrap()
            .as_deref(),
        Some("{12345678-1234-1234-1234-1234567890AB}")
    );
}

#[test]
fn worksheet_edit_invalidates_calc_chain_and_requests_full_calc() {
    use anyfiles_office::ooxml::{PartName, TargetMode};

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Calc", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set(CellCoord::parse_a1("A1").unwrap(), num(1.0), &mut styles)
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Open and inject a synthetic calcChain part + relationship to simulate an Excel-saved book.
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let calc_part = PartName::parse("/xl/calcChain.xml").unwrap();
    wb2.package
        .set_part_bytes(
            calc_part.clone(),
            "application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml",
            br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><calcChain xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><c r="A1" i="1"/></calcChain>"#.to_vec(),
        )
        .unwrap();
    wb2.package.part_rels_mut(&wb2.workbook_part).unwrap().add(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/calcChain",
        "calcChain.xml",
        TargetMode::Internal,
    );
    assert!(!wb2.content_dirty);

    // Mutate only the worksheet (not wb2.content_dirty directly).
    let idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Calc".to_owned()), false)
        .unwrap();
    let mut styles2 = std::mem::take(&mut wb2.styles);
    wb2.worksheet_at_mut(idx2)
        .unwrap()
        .set(CellCoord::parse_a1("A1").unwrap(), num(42.0), &mut styles2)
        .unwrap();
    wb2.styles = styles2;

    let saved = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    assert!(!wb3.package.has_part(&calc_part));
    let wb_target = XlsxXmlTarget {
        part: wb3.workbook_part.clone(),
        base_path: None,
    };
    assert_eq!(
        wb3.xml_read(&wb_target, "calcPr/@fullCalcOnLoad")
            .unwrap()
            .as_deref(),
        Some("1")
    );
}

#[test]
fn clearing_last_custom_property_persists_across_save() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();
    wb.custom_properties.insert(
        "Env".to_owned(),
        XlsxCustomPropValue::String("prod".to_owned()),
    );
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(wb2.custom_properties.len(), 1);
    wb2.custom_properties.clear();
    let bytes2 = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes2), &XlsxReadOptions::default()).unwrap();
    assert!(wb3.custom_properties.is_empty());
}

#[test]
fn image_xml_target_counts_anchor_occurrences_by_element_name() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Mix", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        let ch = make_chart(
            "TwoCellChart",
            "column",
            XlsxAnchorSpec::Range("A1:D10".to_owned()),
            vec![make_series("S", "Mix!$A$1:$A$2", None)],
        );
        ws.put_object(XlsxObject::Chart(ch), &mut styles).unwrap();
        ws.put_object(
            XlsxObject::Image(XlsxImage {
                name: "OneCellLogo".to_owned(),
                anchor: XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                    from: Some(XlsxMarker {
                        cell: Some("F2".to_owned()),
                        ..Default::default()
                    }),
                    width: Some(80.0),
                    height: Some(40.0),
                    ..Default::default()
                })),
                data: b"\x89PNG\r\n\x1a\nFAKEPNG".to_vec(),
                media_type: "image/png".to_owned(),
                fallback_png: None,
                alt: None,
                title: None,
                link: None,
                placement: None,
                decorative: None,
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Mix".to_owned()), false)
        .unwrap();
    let sid2 = wb2.tabs[idx2].id();
    let (part, base_path) = wb2
        .resolve_sheet_xml_target(sid2, Some("image"), Some("OneCellLogo"))
        .unwrap();
    assert_eq!(base_path.as_deref(), Some("xdr:oneCellAnchor[1]/xdr:pic"));
    let target = XlsxXmlTarget { part, base_path };
    assert_eq!(
        wb2.xml_read(&target, "xdr:nvPicPr/xdr:cNvPr/@name")
            .unwrap()
            .as_deref(),
        Some("OneCellLogo")
    );
}

#[test]
fn remove_sheet_rejects_retained_chart_and_chartsheet_references() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let ch_sheet = make_chart(
        "Trend",
        "line",
        XlsxAnchorSpec::Range("A1:H10".to_owned()),
        vec![make_series("V", "Data!$A$1:$A$3", None)],
    );
    wb.add_chart_sheet("TrendTab", ch_sheet).unwrap();

    // Removing Data while chartsheet TrendTab references it must fail atomically.
    let err = wb.remove_sheet("Data").unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Unsupported);
    assert!(wb.tabs.iter().any(|t| t.name() == "Data"));

    // Also test a chart embedded on another worksheet.
    let mut wb2 = XlsxWorkbook::new();
    wb2.add_sheet("Data", SheetCollision::Error).unwrap();
    let rep_id = wb2.add_sheet("Report", SheetCollision::Error).unwrap();
    let rep_idx = wb2.resolve_worksheet_by_id(rep_id).unwrap();
    let mut styles = std::mem::take(&mut wb2.styles);
    let mut embedded = make_chart(
        "Summary",
        "column",
        XlsxAnchorSpec::Range("B2:F10".to_owned()),
        vec![make_series("S", "Report!$A$1:$A$2", None)],
    );
    embedded.title_ref = Some(anyfiles_office::xlsx::XlsxPointLabel {
        cell: "Data!$A$1".to_owned(),
        cached: None,
        position: None,
    });
    wb2.worksheet_at_mut(rep_idx)
        .unwrap()
        .put_object(XlsxObject::Chart(embedded), &mut styles)
        .unwrap();
    wb2.styles = styles;
    assert!(wb2.remove_sheet("Data").is_err());
    assert!(wb2.tabs.iter().any(|t| t.name() == "Data"));
}

#[test]
fn remove_sheet_prunes_deleted_worksheet_and_owned_parts_from_saved_package() {
    let mut wb = XlsxWorkbook::new();
    let keep_id = wb.add_sheet("Keep", SheetCollision::Error).unwrap();
    let drop_id = wb.add_sheet("Secret", SheetCollision::Error).unwrap();
    let keep_idx = wb.resolve_worksheet_by_id(keep_id).unwrap();
    let drop_idx = wb.resolve_worksheet_by_id(drop_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(keep_idx)
        .unwrap()
        .set(
            CellCoord::parse_a1("A1").unwrap(),
            str_val("public"),
            &mut styles,
        )
        .unwrap();
    {
        let ws = wb.worksheet_at_mut(drop_idx).unwrap();
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            str_val("top-secret-data"),
            &mut styles,
        )
        .unwrap();
        ws.notes.insert(
            CellCoord::parse_a1("A1").unwrap(),
            XlsxNote {
                author: "A".to_owned(),
                text: "secret note".to_owned(),
                runs: None,
                visible: None,
                box_geom: None,
                entries: None,
            },
        );
    }
    wb.styles = styles;

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let secret_idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Secret".to_owned()), false)
        .unwrap();
    let secret_part = wb2.worksheet_at(secret_idx).unwrap().part_name.clone();
    assert!(wb2.package.has_part(&secret_part));

    wb2.remove_sheet("Secret").unwrap();
    let saved = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    assert!(!wb3.package.has_part(&secret_part));
    assert!(
        !wb3.package
            .has_part(&anyfiles_office::ooxml::PartName::parse("/xl/comments1.xml").unwrap())
    );
}

#[test]
fn copy_sheet_from_rewrites_structured_references_on_table_rename() {
    let mut wb = XlsxWorkbook::new();
    let s1 = wb.add_sheet("Src", SheetCollision::Error).unwrap();
    let idx1 = wb.resolve_worksheet_by_id(s1).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx1).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Item")),
                    XlsxInputCell::Value(str_val("Amount")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("A")),
                    XlsxInputCell::Value(num(10.0)),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Total")),
                    XlsxInputCell::Value(XlsxValue::Scalar(XlsxScalar::Null)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "Sales".to_owned(),
                range: "A1:B3".to_owned(),
                columns: vec![
                    XlsxTableColumn {
                        name: "Item".to_owned(),
                        formula: None,
                        total_label: Some("Total".to_owned()),
                        total_function: None,
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                    XlsxTableColumn {
                        name: "Amount".to_owned(),
                        formula: None,
                        total_label: None,
                        total_function: Some("sum".to_owned()),
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                ],
                header: Some(true),
                totals: Some(true),
                style: None,
                filter: Some(true),
                filter_settings: None,
                stripes: Some(true),
                row_bands: None,
                column_bands: None,
                first_column: None,
                last_column: None,
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;

    let src_ws = wb.worksheet_at(idx1).unwrap().clone();
    let src_styles = wb.styles.clone();
    let copy_id = wb
        .copy_sheet_from(&src_ws, &src_styles, wb.date_system, "Copy")
        .unwrap();
    let copy_idx = wb.resolve_worksheet_by_id(copy_id).unwrap();
    let copy_ws = wb.worksheet_at(copy_idx).unwrap();
    let total_val = copy_ws
        .get(
            CellCoord::parse_a1("B3").unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap();
    match total_val {
        XlsxValue::Formula(f) => {
            assert!(
                f.formula.contains("Sales_2[Amount]"),
                "expected rewritten structured ref, got {}",
                f.formula
            );
        }
        other => panic!("expected formula in B3, got {other:?}"),
    }
}

#[test]
fn copy_sheet_from_rebases_dates_across_date_systems() {
    use anyfiles_office::xlsx::{DateSystem, DisplayFormatMode, TemporalKind, XlsxTemporal};

    let mut src_wb = XlsxWorkbook::new();
    src_wb.date_system = DateSystem::Epoch1904;
    let sid = src_wb
        .add_sheet("Dates1904", SheetCollision::Error)
        .unwrap();
    let idx = src_wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut src_wb.styles);
    let date_xf = styles
        .patch_xf(
            None,
            &XlsxStyle {
                number_format: Some("yyyy-mm-dd".to_owned()),
                ..XlsxStyle::default()
            },
        )
        .unwrap();
    {
        let ws = src_wb.worksheet_at_mut(idx).unwrap();
        // 1904-01-01 is serial 0 in Epoch1904 -> serial 1462 in Epoch1900.
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            XlsxValue::Scalar(XlsxScalar::Temporal(XlsxTemporal {
                kind: TemporalKind::Date,
                serial: 0.0,
            })),
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(0.0), &mut styles)
            .unwrap();
        ws.cells
            .get_mut(&CellCoord::parse_a1("A2").unwrap())
            .unwrap()
            .style_id = Some(date_xf);
        ws.set(
            CellCoord::parse_a1("A3").unwrap(),
            XlsxValue::Formula(XlsxFormula {
                formula: "A1".to_owned(),
                kind: XlsxFormulaKind::Normal,
                cached: Some(Box::new(XlsxScalar::Number(0.0))),
                range: None,
            }),
            &mut styles,
        )
        .unwrap();
        ws.cells
            .get_mut(&CellCoord::parse_a1("A3").unwrap())
            .unwrap()
            .style_id = Some(date_xf);
    }
    src_wb.styles = styles;

    let mut dst_wb = XlsxWorkbook::new();
    dst_wb.date_system = DateSystem::Epoch1900;
    let copy_id = dst_wb
        .copy_sheet_from(
            src_wb.worksheet_at(idx).unwrap(),
            &src_wb.styles,
            src_wb.date_system,
            "Copied",
        )
        .unwrap();
    let copy_idx = dst_wb.resolve_worksheet_by_id(copy_id).unwrap();
    let copy_ws = dst_wb.worksheet_at(copy_idx).unwrap();
    let fmt_proj = XlsxProjection {
        display_format: Some(DisplayFormatMode::Excel),
        ..XlsxProjection::default()
    };
    assert_eq!(
        copy_ws
            .get(
                CellCoord::parse_a1("A2").unwrap(),
                &fmt_proj,
                dst_wb.date_system,
                &dst_wb.styles,
                false,
            )
            .unwrap(),
        str_val("1904-01-01")
    );
    assert_eq!(
        copy_ws
            .get(
                CellCoord::parse_a1("A3").unwrap(),
                &fmt_proj,
                dst_wb.date_system,
                &dst_wb.styles,
                false,
            )
            .unwrap(),
        str_val("1904-01-01")
    );
    match copy_ws
        .cells
        .get(&CellCoord::parse_a1("A1").unwrap())
        .unwrap()
        .value
    {
        XlsxValue::Scalar(XlsxScalar::Temporal(ref t)) => assert_eq!(t.serial, 1462.0),
        ref other => panic!("expected rebased temporal in A1, got {other:?}"),
    }
}

#[test]
fn opaque_tables_and_charts_survive_open_save_roundtrip() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Rep", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("K")),
                    XlsxInputCell::Value(str_val("V")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("x")),
                    XlsxInputCell::Value(num(5.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "OpaqueTbl".to_owned(),
                range: "A1:B2".to_owned(),
                columns: vec![
                    XlsxTableColumn {
                        name: "K".to_owned(),
                        formula: None,
                        total_label: None,
                        total_function: None,
                        total_formula: None,
                        total_cached: None,
                        filter_button: None,
                        body_style: None,
                    },
                    XlsxTableColumn {
                        name: "V".to_owned(),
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
                totals: Some(false),
                style: None,
                filter: Some(true),
                filter_settings: None,
                stripes: Some(true),
                row_bands: None,
                column_bands: None,
                first_column: None,
                last_column: None,
            }),
            &mut styles,
        )
        .unwrap();
        let ch = make_chart(
            "OpaqueChart",
            "column",
            XlsxAnchorSpec::Range("D1:H10".to_owned()),
            vec![make_series("V", "Rep!$B$2:$B$2", Some("Rep!$A$2:$A$2"))],
        );
        ws.put_object(XlsxObject::Chart(ch), &mut styles).unwrap();
        ws.put_object(
            XlsxObject::Image(XlsxImage {
                name: "TypedImg".to_owned(),
                anchor: XlsxAnchorSpec::Range("D12:F16".to_owned()),
                data: b"\x89PNG\r\n\x1a\nFAKEPNG".to_vec(),
                media_type: "image/png".to_owned(),
                fallback_png: None,
                alt: None,
                title: None,
                link: None,
                placement: None,
                decorative: None,
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Open with table and chart marked opaque; image remains typed.
    let wb_opaque = XlsxWorkbook::open(
        ZipSource::from_bytes(bytes),
        &XlsxReadOptions {
            opaque: vec!["table".to_owned(), "chart".to_owned()],
            ..Default::default()
        },
    )
    .unwrap();
    let idx_o = wb_opaque
        .resolve_worksheet_tab_index(&SheetSelector::Name("Rep".to_owned()), false)
        .unwrap();
    let ws_o = wb_opaque.worksheet_at(idx_o).unwrap();
    assert!(
        !ws_o
            .objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Table(_)))
    );
    assert!(
        !ws_o
            .objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Chart(_)))
    );
    assert!(
        ws_o.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Image(_)))
    );

    // Save and reopen normally: table, chart, AND image must all survive!
    let resaved = wb_opaque
        .save_to_bytes(&XlsxWriteOptions::default())
        .unwrap();
    let wb_reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(resaved), &XlsxReadOptions::default()).unwrap();
    let idx_r = wb_reopened
        .resolve_worksheet_tab_index(&SheetSelector::Name("Rep".to_owned()), false)
        .unwrap();
    let ws_r = wb_reopened.worksheet_at(idx_r).unwrap();
    assert!(
        ws_r.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Table(t) if t.name == "OpaqueTbl"))
    );
    assert!(
        ws_r.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Chart(c) if c.name == "OpaqueChart"))
    );
    assert!(
        ws_r.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Image(i) if i.name == "TypedImg"))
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
fn records_visible_only_maps_sheetjs_formatted_headers_to_visible_columns() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Vis", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            str_val("Hidden"),
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("B1").unwrap(), num(7.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("A2").unwrap(), num(999.0), &mut styles)
            .unwrap();
        ws.set(CellCoord::parse_a1("B2").unwrap(), num(123.0), &mut styles)
            .unwrap();
        ws.col_axes.entry(1).or_default().hidden = Some(true);
    }
    wb.styles = styles;

    let ws = wb.worksheet_at(0).unwrap();
    let recs = ws
        .records(
            &anyfiles_office::xlsx::XlsxRecordOptions {
                header_mode: anyfiles_office::xlsx::HeaderMode::SheetJs,
                visible_only: true,
                ..Default::default()
            },
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].values, vec![("7".to_owned(), num(123.0))]);
}

#[test]
fn style_patches_inherit_effective_column_and_row_style() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Styles", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_axis_col(
            1,
            1,
            &anyfiles_office::xlsx::XlsxAxisLayout {
                style: Some(XlsxStyle {
                    number_format: Some("0.00".to_owned()),
                    ..XlsxStyle::default()
                }),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(5.0), &mut styles)
            .unwrap();
        ws.set_style(
            "A1",
            &XlsxStyle {
                font: Some(XlsxFont {
                    bold: Some(true),
                    ..XlsxFont::default()
                }),
                ..XlsxStyle::default()
            },
            &mut styles,
        )
        .unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A2").unwrap(),
            &[row_cells(vec![XlsxInputCell::Write(Box::new(
                XlsxCellWrite {
                    value: Some(num(7.5)),
                    style: Some(XlsxStyle {
                        font: Some(XlsxFont {
                            italic: Some(true),
                            ..XlsxFont::default()
                        }),
                        ..XlsxStyle::default()
                    }),
                    ..Default::default()
                },
            ))])],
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

    let st1 = ws2.get_style(CellCoord::parse_a1("A1").unwrap(), &wb2.styles);
    assert_eq!(st1.number_format.as_deref(), Some("0.00"));
    assert_eq!(st1.font.as_ref().and_then(|f| f.bold), Some(true));

    let st2 = ws2.get_style(CellCoord::parse_a1("A2").unwrap(), &wb2.styles);
    assert_eq!(st2.number_format.as_deref(), Some("0.00"));
    assert_eq!(st2.font.as_ref().and_then(|f| f.italic), Some(true));
}

#[test]
fn hyperlink_range_expansion_is_bounded_by_max_cells() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("HL", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Inject a compact worksheet hyperlink covering 26,000 empty cells (A1:Z1000)
    let mut pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let ws_part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let mut xml = String::from_utf8(pkg.read_part_bytes(&ws_part).unwrap()).unwrap();
    xml = xml.replace(
        "</worksheet>",
        "<hyperlinks><hyperlink ref=\"A1:Z1000\" location=\"HL!A1\"/></hyperlinks></worksheet>",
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

    let mut opts = XlsxReadOptions::default();
    opts.limits.max_cells = 100;
    let err = XlsxWorkbook::open(ZipSource::from_bytes(crafted), &opts)
        .err()
        .expect("expected limit error for oversized hyperlink range");
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
}

#[test]
fn non_sparkline_worksheet_extensions_survive_roundtrip_and_xml_edits() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Ext", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.put_object(
            XlsxObject::Sparkline(anyfiles_office::xlsx::XlsxSparkline {
                name: "Sp1".to_owned(),
                range: Some("B1".to_owned()),
                targets: vec!["B1".to_owned()],
                sources: vec!["A1:A5".to_owned()],
                sparkline_type: Some("line".to_owned()),
                color: Some("#112233".to_owned()),
                negative_color: None,
                highlight_negative: None,
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;

    // Add a custom <ext> entry via XML escape hatch
    let (part, base_path) = wb.resolve_sheet_xml_target(sid, None, None).unwrap();
    let target = anyfiles_office::xlsx::XlsxXmlTarget { part, base_path };
    wb.xml_append(
        &target,
        "extLst",
        r#"<ext uri="{12345678-1234-1234-1234-1234567890AB}"><customTag>hello</customTag></ext>"#,
    )
    .unwrap();

    // Verify immediate read back + save/reopen preserve both sparkline and custom extension
    let nodes = wb.xml_nodes(&target, "extLst/ext").unwrap();
    assert_eq!(nodes.len(), 2);
    assert!(
        nodes
            .iter()
            .any(|n| n.contains("12345678-1234-1234-1234-1234567890AB"))
    );

    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let ws2 = wb2.worksheet_at(0).unwrap();
    assert!(
        ws2.objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Sparkline(_)))
    );
    assert_eq!(ws2.preserved_extensions.len(), 1);
    let sid2 = ws2.id;
    let (part2, base_path2) = wb2.resolve_sheet_xml_target(sid2, None, None).unwrap();
    let target2 = anyfiles_office::xlsx::XlsxXmlTarget {
        part: part2,
        base_path: base_path2,
    };
    let nodes2 = wb2.xml_nodes(&target2, "extLst/ext").unwrap();
    assert!(
        nodes2
            .iter()
            .any(|n| n.contains("12345678-1234-1234-1234-1234567890AB") && n.contains("hello"))
    );
}

#[test]
fn unfreezing_opened_sheet_clears_stored_pane_state() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Freeze", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_layout(&anyfiles_office::xlsx::XlsxLayout {
            freeze_rows: Some(2),
            freeze_columns: Some(1),
            ..Default::default()
        })
        .unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // Reopen (now layout.view carries frozen pane state) and explicitly unfreeze
    let mut wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(wb2.worksheet_at(0).unwrap().layout.freeze_rows, Some(2));
    assert_eq!(wb2.worksheet_at(0).unwrap().layout.freeze_columns, Some(1));
    wb2.worksheet_at_mut(0)
        .unwrap()
        .set_layout(&anyfiles_office::xlsx::XlsxLayout {
            freeze_rows: Some(0),
            freeze_columns: Some(0),
            ..Default::default()
        })
        .unwrap();

    let saved = wb2.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb3 =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let ws3 = wb3.worksheet_at(0).unwrap();
    assert_eq!(ws3.layout.freeze_rows, None);
    assert_eq!(ws3.layout.freeze_columns, None);
    assert!(
        ws3.layout
            .view
            .as_ref()
            .is_none_or(|v| v.state.is_none() && v.split_x.is_none() && v.split_y.is_none())
    );
}

#[test]
fn sheet_ranges_export_materializes_partial_shared_formula_group() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Part", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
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

    let mut sheet_ranges = BTreeMap::new();
    sheet_ranges.insert("Part".to_owned(), "B2:B3".to_owned());
    let bytes = wb
        .save_to_bytes(&XlsxWriteOptions {
            sheet_ranges: Some(sheet_ranges),
            ..XlsxWriteOptions::default()
        })
        .unwrap();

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
        XlsxValue::Scalar(XlsxScalar::Null)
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
        other => panic!("expected standalone formula in B2, got {other:?}"),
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
        other => panic!("expected standalone formula in B3, got {other:?}"),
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
