use std::collections::BTreeMap;

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    ExternalLinksMode, HeaderMode, SheetSelector, XlsxAnchor, XlsxAnchorSpec, XlsxChartAxis,
    XlsxChartDataTable, XlsxCoercion, XlsxCondition, XlsxCustomPropValue, XlsxDefinedName,
    XlsxImage, XlsxInputCell, XlsxLink, XlsxMarker, XlsxNote, XlsxObject, XlsxProjection,
    XlsxReadOptions, XlsxRecordOptions, XlsxRowWrite, XlsxRule, XlsxScalar, XlsxSparkline,
    XlsxTable, XlsxTableColumn, XlsxTextBox, XlsxThreshold, XlsxValue, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::{XlsxWorkbook, XlsxXmlTarget};

use crate::{make_chart, make_series, num, row_cells, str_val};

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

fn table_column(name: &str) -> XlsxTableColumn {
    XlsxTableColumn {
        name: name.to_owned(),
        formula: None,
        total_label: None,
        total_function: None,
        total_formula: None,
        total_cached: None,
        filter_button: None,
        body_style: None,
    }
}

/// Builds a sheet `Data` with a table `T` at `A1` that has one header row and `body_rows`
/// body rows. The cell at body row `r` and column `c` holds the text `r{r}c{c}`.
fn workbook_with_text_table(columns: u32, body_rows: u32) -> (XlsxWorkbook, usize) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        let mut rows = vec![row_cells(
            (1..=columns)
                .map(|c| XlsxInputCell::Value(str_val(&format!("h{c}"))))
                .collect(),
        )];
        for r in 1..=body_rows {
            rows.push(row_cells(
                (1..=columns)
                    .map(|c| XlsxInputCell::Value(str_val(&format!("r{r}c{c}"))))
                    .collect(),
            ));
        }
        ws.write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &rows,
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
        let end = CellCoord {
            row: body_rows + 1,
            col: columns,
        };
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "T".to_owned(),
                range: format!("A1:{}", end.to_a1()),
                columns: (1..=columns)
                    .map(|c| table_column(&format!("h{c}")))
                    .collect(),
                header: None,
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
    }
    wb.styles = styles;
    (wb, idx)
}

fn tag_cell(wb: &mut XlsxWorkbook, idx: usize, a1: &str) {
    let coord = CellCoord::parse_a1(a1).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.links.insert(
        coord,
        XlsxLink {
            target: Some(format!("https://example.com/{a1}")),
            location: None,
            tooltip: None,
        },
    );
    ws.notes.insert(
        coord,
        XlsxNote {
            author: "A".to_owned(),
            text: format!("note {a1}"),
            runs: None,
            visible: None,
            box_geom: None,
            entries: None,
        },
    );
}

/// Saves and reopens `wb` and returns the text, hyperlink target, and note text of every cell
/// of the sheet `Data` that has a value, a hyperlink, or a note, keyed by A1 address.
fn saved_cell_metadata(
    wb: &XlsxWorkbook,
) -> BTreeMap<String, (String, Option<String>, Option<String>)> {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws = wb2.worksheet_at(idx).unwrap();
    let proj = XlsxProjection::default();
    let mut coords: Vec<CellCoord> = ws.cells.keys().copied().collect();
    coords.extend(ws.links.keys().copied());
    coords.extend(ws.notes.keys().copied());
    coords.sort();
    coords.dedup();
    coords
        .into_iter()
        .map(|c| {
            let text = match ws
                .get(c, &proj, wb2.date_system, &wb2.styles, false)
                .unwrap()
            {
                XlsxValue::Scalar(XlsxScalar::String(t)) => t,
                _ => String::new(),
            };
            (
                c.to_a1(),
                (
                    text,
                    ws.links.get(&c).and_then(|l| l.target.clone()),
                    ws.notes.get(&c).map(|n| n.text.clone()),
                ),
            )
        })
        .collect()
}

fn cell_meta(
    metadata: &BTreeMap<String, (String, Option<String>, Option<String>)>,
    a1: &str,
) -> (String, Option<String>, Option<String>) {
    metadata.get(a1).cloned().unwrap_or_default()
}

fn tagged(text: &str, a1: &str) -> (String, Option<String>, Option<String>) {
    (
        text.to_owned(),
        Some(format!("https://example.com/{a1}")),
        Some(format!("note {a1}")),
    )
}

#[test]
fn edit_table_row_insert_keeps_links_and_notes_with_their_cells() {
    let (mut wb, idx) = workbook_with_text_table(2, 3);
    tag_cell(&mut wb, idx, "B4");
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .edit_table(
            "T",
            true,
            &anyfiles_office::xlsx::XlsxTableEdit {
                index: Some(1),
                rows: Some(vec![row_cells(vec![
                    XlsxInputCell::Value(str_val("new-a")),
                    XlsxInputCell::Value(str_val("new-b")),
                ])]),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let meta = saved_cell_metadata(&wb);
    assert_eq!(cell_meta(&meta, "B5"), tagged("r3c2", "B4"));
    assert_eq!(cell_meta(&meta, "B3"), ("new-b".to_owned(), None, None));
    assert_eq!(cell_meta(&meta, "B4"), ("r2c2".to_owned(), None, None));
    assert_eq!(meta.values().filter(|m| m.1.is_some()).count(), 1);
    assert_eq!(meta.values().filter(|m| m.2.is_some()).count(), 1);
}

#[test]
fn edit_table_row_delete_drops_metadata_of_deleted_cells() {
    let (mut wb, idx) = workbook_with_text_table(2, 3);
    tag_cell(&mut wb, idx, "B2");
    tag_cell(&mut wb, idx, "B4");
    tag_cell(&mut wb, idx, "D1");
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .edit_table(
            "T",
            true,
            &anyfiles_office::xlsx::XlsxTableEdit {
                index: Some(0),
                delete_count: Some(1),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let meta = saved_cell_metadata(&wb);
    assert_eq!(cell_meta(&meta, "B3"), tagged("r3c2", "B4"));
    assert_eq!(cell_meta(&meta, "B2"), ("r2c2".to_owned(), None, None));
    // Metadata outside the table does not move.
    assert_eq!(
        cell_meta(&meta, "D1"),
        (String::new(), tagged("", "D1").1, tagged("", "D1").2)
    );
    assert_eq!(meta.values().filter(|m| m.1.is_some()).count(), 2);
    assert_eq!(meta.values().filter(|m| m.2.is_some()).count(), 2);
}

#[test]
fn edit_table_column_edits_keep_links_and_notes_with_their_cells() {
    let (mut wb, idx) = workbook_with_text_table(3, 2);
    tag_cell(&mut wb, idx, "B2");
    tag_cell(&mut wb, idx, "C3");
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    // Insert a column before the rightmost one.
    ws.edit_table(
        "T",
        false,
        &anyfiles_office::xlsx::XlsxTableEdit {
            index: Some(2),
            columns: Some(vec![table_column("new")]),
            ..Default::default()
        },
        &mut styles,
    )
    .unwrap();
    {
        wb.styles = styles.clone();
        let meta = saved_cell_metadata(&wb);
        assert_eq!(cell_meta(&meta, "D3"), tagged("r2c3", "C3"));
        assert_eq!(cell_meta(&meta, "B2"), tagged("r1c2", "B2"));
        assert_eq!(cell_meta(&meta, "C3").1, None);
        assert_eq!(cell_meta(&meta, "C3").2, None);
    }
    // Delete the second column: metadata of later columns follows the shifted values and
    // metadata of the deleted column goes away.
    wb.worksheet_at_mut(idx)
        .unwrap()
        .edit_table(
            "T",
            false,
            &anyfiles_office::xlsx::XlsxTableEdit {
                index: Some(1),
                delete_count: Some(1),
                ..Default::default()
            },
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let meta = saved_cell_metadata(&wb);
    assert_eq!(cell_meta(&meta, "C3"), tagged("r2c3", "C3"));
    assert_eq!(meta.values().filter(|m| m.1.is_some()).count(), 1);
    assert_eq!(meta.values().filter(|m| m.2.is_some()).count(), 1);
}

fn case_column(name: &str) -> XlsxTableColumn {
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

fn case_table(name: &str, range: &str, columns: Vec<XlsxTableColumn>) -> XlsxTable {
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

fn table_names_of(wb: &XlsxWorkbook, sheet: &str) -> Vec<String> {
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name(sheet.to_owned()), false)
        .unwrap();
    wb.worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Table(t) => Some(t.name.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn same_sheet_case_equivalent_table_names_are_rejected() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.put_object(
            XlsxObject::Table(case_table(
                "TableA",
                "A1:B2",
                vec![case_column("A"), case_column("B")],
            )),
            &mut styles,
        )
        .unwrap();
        let err = ws
            .put_object(
                XlsxObject::Table(case_table(
                    "tablea",
                    "D1:E2",
                    vec![case_column("D"), case_column("E")],
                )),
                &mut styles,
            )
            .unwrap_err();
        assert!(err.to_string().contains("tablea"), "{err}");

        // The exact name still upserts the existing table.
        ws.put_object(
            XlsxObject::Table(case_table(
                "TableA",
                "A1:B3",
                vec![case_column("A"), case_column("B")],
            )),
            &mut styles,
        )
        .unwrap();
        // A table with a unique name and a disjoint range is accepted.
        ws.put_object(
            XlsxObject::Table(case_table(
                "TableB",
                "D1:E2",
                vec![case_column("D"), case_column("E")],
            )),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    assert_eq!(table_names_of(&wb, "Data"), vec!["TableA", "TableB"]);
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let kept = wb
        .worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::Table(t) if t.name == "TableA" => Some(t.range.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(kept, "A1:B3");

    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(table_names_of(&reopened, "Data"), vec!["TableA", "TableB"]);
}

#[test]
fn bridge_put_object_rejects_case_equivalent_table_names_on_every_sheet() {
    use anyfiles_office::xlsx::bridge::BridgeWorkbook;

    let table = |name: &str, range: &str, a: &str, b: &str| {
        serde_json::json!({
            "kind": "table",
            "name": name,
            "range": range,
            "columns": [{ "name": a }, { "name": b }],
        })
        .to_string()
    };
    let mut wb = BridgeWorkbook::new();
    let one = wb.add_sheet("One", None).unwrap();
    let two = wb.add_sheet("Two", None).unwrap();
    wb.sheet_put_object(one, &table("TableA", "A1:B2", "A", "B"), None)
        .unwrap();
    assert!(
        wb.sheet_put_object(one, &table("tablea", "D1:E2", "D", "E"), None)
            .is_err()
    );
    assert!(
        wb.sheet_put_object(two, &table("TABLEA", "A1:B2", "A", "B"), None)
            .is_err()
    );
    wb.sheet_put_object(one, &table("TableA", "A1:B2", "A", "B"), None)
        .unwrap();
    assert_eq!(table_names_of(&wb.inner, "One"), vec!["TableA"]);
    assert!(table_names_of(&wb.inner, "Two").is_empty());
}

#[test]
fn stream_writer_rejects_case_equivalent_table_names_on_separate_sheets() {
    use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
    use anyfiles_office::xlsx::types::{SheetVisibility, XlsxStreamSheet};

    let mut builder = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    for (sheet, name) in [("One", "TableA"), ("Two", "tablea")] {
        builder
            .declare_sheet(XlsxStreamSheet {
                name: sheet.to_owned(),
                visibility: SheetVisibility::Visible,
                objects: vec![XlsxObject::Table(case_table(
                    name,
                    "A1:B2",
                    vec![case_column("A"), case_column("B")],
                ))],
                ..Default::default()
            })
            .unwrap();
    }
    assert!(builder.finish_into_writer(Vec::new()).is_err());
}

fn letters_visible_records(
    hidden: &[u32],
    range: Option<&str>,
    visible_only: bool,
) -> Vec<Vec<(String, anyfiles_office::xlsx::XlsxValue)>> {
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

    let ws = wb.worksheet_at(0).unwrap();
    ws.records(
        &anyfiles_office::xlsx::XlsxRecordOptions {
            header_mode: anyfiles_office::xlsx::HeaderMode::Letters,
            visible_only,
            range: range.map(str::to_owned),
            ..Default::default()
        },
        wb.date_system,
        &wb.styles,
        false,
    )
    .unwrap()
    .into_iter()
    .map(|r| r.values)
    .collect()
}

#[test]
fn records_letters_visible_only_keys_use_physical_columns() {
    let recs = letters_visible_records(&[1], None, true);
    assert_eq!(
        recs[0],
        vec![
            ("B".to_owned(), num(12.0)),
            ("C".to_owned(), num(13.0)),
            ("D".to_owned(), num(14.0)),
        ]
    );

    let recs = letters_visible_records(&[2], None, true);
    assert_eq!(
        recs[1],
        vec![
            ("A".to_owned(), num(21.0)),
            ("C".to_owned(), num(23.0)),
            ("D".to_owned(), num(24.0)),
        ]
    );

    let recs = letters_visible_records(&[3], Some("B1:D2"), true);
    assert_eq!(
        recs[0],
        vec![("B".to_owned(), num(12.0)), ("D".to_owned(), num(14.0))]
    );
}

#[test]
fn records_letters_without_visible_only_keep_hidden_columns() {
    let recs = letters_visible_records(&[1], None, false);
    assert_eq!(recs[0].len(), 4);
    assert_eq!(recs[0][0], ("A".to_owned(), num(11.0)));
    let recs = letters_visible_records(&[1], Some("B1:D2"), false);
    assert_eq!(recs[0][0], ("B".to_owned(), num(12.0)));
}
