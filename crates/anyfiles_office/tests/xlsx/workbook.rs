use anyfiles_office::ooxml::{Limits, ZipContainer, ZipSource};
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::dates::DateSystem;
use anyfiles_office::xlsx::error::{XlsxErrorCode, XlsxErrorReason, XlsxLimits};
use anyfiles_office::xlsx::types::{
    DisplayFormatMode, SheetSelector, XlsxAnchorSpec, XlsxCellWrite, XlsxChart, XlsxCoercion,
    XlsxCondition, XlsxCustomPropValue, XlsxErrorBars, XlsxFont, XlsxFormula, XlsxFormulaKind,
    XlsxImage, XlsxInputCell, XlsxLink, XlsxNote, XlsxNoteEntry, XlsxObject, XlsxPointLabel,
    XlsxProjection, XlsxReadOptions, XlsxRule, XlsxRun, XlsxScalar, XlsxSeriesPoint, XlsxStyle,
    XlsxTable, XlsxTableColumn, XlsxThreshold, XlsxValue, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::{XlsxWorkbook, XlsxXmlTarget};

use crate::{make_chart, make_series, num, row_cells, str_val};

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

fn expression_rule(name: &str, kind: &str, formula: &str) -> XlsxRule {
    XlsxRule {
        kind: kind.to_owned(),
        name: name.to_owned(),
        range: "A1".to_owned(),
        rule_type: "expression".to_owned(),
        operator: None,
        formulas: vec![formula.to_owned()],
        style: None,
        allow_blank: None,
        message: None,
        prompt_title: None,
        prompt: None,
        error_title: None,
        error_text: None,
        show_prompt: None,
        show_error: None,
        show_dropdown: None,
        error_style: None,
        priority: None,
        stop_if_true: None,
        condition: None,
    }
}

fn workbook_with_rule_on_summary(rule: XlsxRule) -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    wb.add_sheet("Other", SheetCollision::Error).unwrap();
    let summary_id = wb.add_sheet("Summary", SheetCollision::Error).unwrap();
    let summary_idx = wb.resolve_worksheet_by_id(summary_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(summary_idx)
        .unwrap()
        .put_object(XlsxObject::Rule(rule), &mut styles)
        .unwrap();
    wb.styles = styles;
    wb
}

#[test]
fn remove_sheet_rejects_retained_conditional_format_references() {
    let mut threshold_rule = expression_rule("Bars", "conditionalFormat", "");
    threshold_rule.rule_type = "dataBar".to_owned();
    threshold_rule.formulas.clear();
    threshold_rule.condition = Some(XlsxCondition {
        thresholds: Some(vec![
            XlsxThreshold {
                threshold_type: "min".to_owned(),
                value: None,
                color: None,
            },
            XlsxThreshold {
                threshold_type: "formula".to_owned(),
                value: Some("Data!$A$1".to_owned()),
                color: None,
            },
        ]),
        ..Default::default()
    });
    for rule in [
        expression_rule("Cf", "conditionalFormat", "Data!$A$1>0"),
        expression_rule("Cf", "conditionalFormat", "'Data'!$A$1:$A$3>0"),
        threshold_rule,
    ] {
        let mut wb = workbook_with_rule_on_summary(rule);
        let err = wb.remove_sheet("Data").unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Unsupported);
        // The rejected removal leaves the workbook unchanged.
        let names: Vec<_> = wb.tabs.iter().map(|t| t.name().to_owned()).collect();
        assert_eq!(names, ["Data", "Other", "Summary"]);
    }
}

#[test]
fn remove_sheet_ignores_conditional_formats_without_references_to_it() {
    let mut wb =
        workbook_with_rule_on_summary(expression_rule("Cf", "conditionalFormat", "Other!$A$1>0"));
    wb.remove_sheet("Data").unwrap();
    let names: Vec<_> = wb.tabs.iter().map(|t| t.name().to_owned()).collect();
    assert_eq!(names, ["Other", "Summary"]);
    let rule_formulas: Vec<_> = wb
        .worksheet_at(1)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) => Some(r.formulas.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(rule_formulas, [vec!["Other!$A$1>0".to_owned()]]);

    // A data-validation formula is outside the conditional-format guard.
    let mut wb = workbook_with_rule_on_summary(expression_rule("Dv", "validation", "Data!$A$1>0"));
    wb.remove_sheet("Data").unwrap();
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

/// Saves a workbook whose chart sheet and worksheet chart each cache three categories, then
/// declares `declared_count` points in every cache of the saved chart parts. `kinds` selects the
/// charts that the workbook has: `"worksheet"`, `"chartsheet"`, or both.
fn workbook_with_declared_chart_cache(declared_count: &str, kinds: &[&str]) -> Vec<u8> {
    use anyfiles_office::ooxml::{Package, ZipWriteOptions};
    use anyfiles_office::xlsx::types::XlsxCategoryCache;

    let cached_chart = |name: &str, anchor: XlsxAnchorSpec| {
        let mut series = make_series("S", "Data!$B$2:$B$4", Some("Data!$A$2:$A$4"));
        series.category_cache = Some(XlsxCategoryCache::Strings(vec![
            Some("a".to_owned()),
            None,
            Some("c".to_owned()),
        ]));
        series.value_cache = Some(vec![Some(1.0), None, Some(3.0)]);
        make_chart(name, "column", anchor, vec![series])
    };
    let mut wb = XlsxWorkbook::new();
    let data_id = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(data_id).unwrap();
    if kinds.contains(&"worksheet") {
        let mut styles = std::mem::take(&mut wb.styles);
        wb.worksheet_at_mut(idx)
            .unwrap()
            .put_object(
                XlsxObject::Chart(cached_chart(
                    "Embedded",
                    XlsxAnchorSpec::Range("D1:H10".to_owned()),
                )),
                &mut styles,
            )
            .unwrap();
        wb.styles = styles;
    }
    if kinds.contains(&"chartsheet") {
        wb.add_chart_sheet(
            "ChartTab",
            cached_chart("OnSheet", XlsxAnchorSpec::Range("A1".to_owned())),
        )
        .unwrap();
    }
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    if declared_count == "3" {
        return bytes;
    }
    let mut pkg = Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let mut patched = 0;
    for part in pkg.part_names() {
        if !part.as_str().starts_with("/xl/charts/chart") {
            continue;
        }
        let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
        assert!(xml.contains(r#"<c:ptCount val="3"/>"#));
        let xml = xml.replace(
            r#"<c:ptCount val="3"/>"#,
            &format!(r#"<c:ptCount val="{declared_count}"/>"#),
        );
        let ct = pkg
            .content_types()
            .content_type_of(&part)
            .unwrap()
            .to_owned();
        pkg.set_part_bytes(part, &ct, xml.into_bytes()).unwrap();
        patched += 1;
    }
    assert_eq!(patched, kinds.len());
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

#[test]
fn open_loads_sparse_chart_caches_of_worksheet_charts_and_chart_sheets() {
    let bytes = workbook_with_declared_chart_cache("3", &["worksheet", "chartsheet"]);
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let cs = wb.chart_sheet("ChartTab").unwrap();
    assert_eq!(
        cs.cache[0].categories,
        Some(vec![
            XlsxScalar::String("a".to_owned()),
            XlsxScalar::Null,
            XlsxScalar::String("c".to_owned()),
        ])
    );
    assert_eq!(
        cs.cache[0].values,
        Some(vec![
            XlsxScalar::Number(1.0),
            XlsxScalar::Null,
            XlsxScalar::Number(3.0),
        ])
    );
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let chart = wb
        .worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::Chart(c) => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        chart.series[0].value_cache,
        Some(vec![Some(1.0), None, Some(3.0)])
    );
}

#[test]
fn open_rejects_chart_caches_with_oversized_declared_extent() {
    for kind in ["worksheet", "chartsheet"] {
        let bytes = workbook_with_declared_chart_cache("4294967295", &[kind]);
        let err = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default())
            .err()
            .unwrap_or_else(|| panic!("oversized {kind} chart cache must be rejected"));
        assert_eq!(err.code, XlsxErrorCode::Limit, "{kind}");
    }
}

#[test]
fn secondary_first_combination_chart_keeps_axes_through_workbook_save() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut sec = make_series("Sec", "Data!$B$2:$B$4", None);
    sec.axis = Some("secondary".to_owned());
    let pri = make_series("Pri", "Data!$C$2:$C$4", None);
    wb.add_chart_sheet(
        "Combo",
        make_chart(
            "Combo",
            "column",
            XlsxAnchorSpec::Range("A1:H10".to_owned()),
            vec![sec, pri],
        ),
    )
    .unwrap();

    let mut current = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    for _ in 0..2 {
        let reopened =
            XlsxWorkbook::open(ZipSource::from_bytes(current), &XlsxReadOptions::default())
                .unwrap();
        let chart = &reopened.chart_sheet("Combo").unwrap().chart;
        assert_eq!(chart.series[0].axis.as_deref(), Some("secondary"));
        assert_eq!(chart.series[1].axis, None);
        current = reopened
            .save_to_bytes(&XlsxWriteOptions::default())
            .unwrap();
    }
}

#[test]
fn chart_axis_numbers_must_be_finite() {
    use anyfiles_office::xlsx::types::XlsxChartAxis;

    type Setter = fn(&mut XlsxChartAxis, f64);
    let setters: [(&str, Setter); 5] = [
        ("min", |a, v| a.min = Some(v)),
        ("max", |a, v| a.max = Some(v)),
        ("majorUnit", |a, v| a.major_unit = Some(v)),
        ("minorUnit", |a, v| a.minor_unit = Some(v)),
        ("logBase", |a, v| a.log_base = Some(v)),
    ];
    let build = |axis_slot: usize, set: Setter, value: f64| {
        let mut chart = make_chart(
            "Trend",
            "line",
            XlsxAnchorSpec::Range("A1:H10".to_owned()),
            vec![make_series("V", "Data!$A$1:$A$3", None)],
        );
        let mut axis = XlsxChartAxis::default();
        set(&mut axis, value);
        match axis_slot {
            0 => chart.x_axis = Some(axis),
            1 => chart.y_axis = Some(axis),
            2 => chart.secondary_x_axis = Some(axis),
            _ => chart.secondary_y_axis = Some(axis),
        }
        chart
    };

    for slot in 0..4 {
        for (field, set) in setters {
            for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
                let mut wb = XlsxWorkbook::new();
                wb.add_sheet("Data", SheetCollision::Error).unwrap();
                let err = wb
                    .add_chart_sheet("Tab", build(slot, set, bad))
                    .expect_err(&format!("{field} {bad} slot {slot}"));
                assert_eq!(err.code, XlsxErrorCode::Value);
            }
            // Finite values keep working and the workbook still saves.
            let mut wb = XlsxWorkbook::new();
            wb.add_sheet("Data", SheetCollision::Error).unwrap();
            wb.add_chart_sheet("Tab", build(slot, set, 10.0)).unwrap();
            wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
        }
    }
}

fn formula_table(columns: Vec<XlsxTableColumn>, range: &str, totals: bool) -> XlsxTable {
    XlsxTable {
        name: "Calc".to_owned(),
        range: range.to_owned(),
        columns,
        header: Some(true),
        totals: Some(totals),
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

fn formula_column(name: &str, formula: Option<&str>, total: Option<&str>) -> XlsxTableColumn {
    XlsxTableColumn {
        name: name.to_owned(),
        formula: formula.map(str::to_owned),
        total_function: None,
        total_label: None,
        total_formula: total.map(str::to_owned),
        total_cached: None,
        filter_button: None,
        body_style: None,
    }
}

fn workbook_with_table_formulas() -> (XlsxWorkbook, u32) {
    let mut wb = XlsxWorkbook::new();
    let data_id = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let report_id = wb.add_sheet("Report", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(report_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::Table(formula_table(
                vec![
                    formula_column("Rate", Some("Data!$A$1*2"), Some("SUM(Data!$A$1:$A$3)")),
                    formula_column("Plain", Some("1+1"), None),
                ],
                "A1:B4",
                true,
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    (wb, data_id)
}

fn saved_table_formulas(wb: &XlsxWorkbook, sheet: &str) -> Vec<Option<String>> {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = reopened
        .resolve_worksheet_tab_index(&SheetSelector::Name(sheet.to_owned()), false)
        .unwrap();
    let XlsxObject::Table(t) = &reopened.worksheet_at(idx).unwrap().objects[0] else {
        panic!("expected a table");
    };
    t.columns
        .iter()
        .flat_map(|c| [c.formula.clone(), c.total_formula.clone()])
        .collect()
}

#[test]
fn rename_sheet_rewrites_table_column_formulas() {
    let (wb, _) = workbook_with_table_formulas();
    // Reopen the workbook so that the sheet with the table is not marked as edited.
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    // Leave the table metadata as the only place that names the sheet.
    let report = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Report".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at_mut(report).unwrap();
    ws.cells
        .retain(|_, c| !matches!(c.value, XlsxValue::Formula(_)));
    ws.dirty = false;
    let data_id = wb
        .tabs
        .iter()
        .find(|t| t.name() == "Data")
        .map(|t| t.id())
        .unwrap();
    wb.rename_sheet(data_id, "Input Data").unwrap();
    let formulas = saved_table_formulas(&wb, "Report");
    let formulas: Vec<String> = formulas.into_iter().flatten().collect();
    assert_eq!(
        formulas,
        vec![
            "'Input Data'!$A$1*2".to_owned(),
            "SUM('Input Data'!$A$1:$A$3)".to_owned(),
            "1+1".to_owned(),
        ]
    );
}

#[test]
fn remove_sheet_rejects_a_reference_kept_only_in_table_formulas() {
    let (mut wb, _) = workbook_with_table_formulas();
    // Leave the table metadata as the only place that names the sheet.
    let report = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Report".to_owned()), false)
        .unwrap();
    wb.worksheet_at_mut(report)
        .unwrap()
        .cells
        .retain(|_, c| !matches!(c.value, XlsxValue::Formula(_)));
    let err = wb.remove_sheet("Data").unwrap_err();
    assert!(err.to_string().contains("Report"), "{err}");
    assert!(wb.tabs.iter().any(|t| t.name() == "Data"));

    // A table without a reference to the sheet does not block its removal.
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let report_id = wb.add_sheet("Report", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(report_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::Table(formula_table(
                vec![formula_column("Plain", Some("1+1"), None)],
                "A1:A3",
                false,
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    wb.remove_sheet("Data").unwrap();
    assert!(!wb.tabs.iter().any(|t| t.name() == "Data"));
}

fn custom_error_bar_and_label_chart(name: &str, sheet: &str) -> XlsxChart {
    let mut ser = make_series("S", &format!("{sheet}!$B$2:$B$4"), None);
    ser.error_bars = Some(vec![XlsxErrorBars {
        axis: "y".to_owned(),
        err_type: "custom".to_owned(),
        direction: Some("both".to_owned()),
        value: None,
        plus: Some(format!("{sheet}!$C$2:$C$4")),
        minus: Some(format!("={sheet}!$D$2:$D$4")),
    }]);
    ser.points = Some(vec![XlsxSeriesPoint {
        index: 1,
        label: Some(XlsxPointLabel {
            cell: format!("{sheet}!$E$3"),
            cached: Some("label".to_owned()),
            position: None,
        }),
        fill: None,
        border: None,
    }]);
    make_chart(
        name,
        "column",
        XlsxAnchorSpec::Range("G1:L10".to_owned()),
        vec![ser],
    )
}

#[test]
fn rename_sheet_rewrites_chart_error_bar_and_point_label_references() {
    let mut wb = XlsxWorkbook::new();
    let data_id = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let rep_id = wb.add_sheet("Report", SheetCollision::Error).unwrap();
    let rep_idx = wb.resolve_worksheet_by_id(rep_id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(rep_idx)
        .unwrap()
        .put_object(
            XlsxObject::Chart(custom_error_bar_and_label_chart("Embedded", "Data")),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    wb.add_chart_sheet(
        "ChartTab",
        custom_error_bar_and_label_chart("OnSheet", "Data"),
    )
    .unwrap();

    wb.rename_sheet(data_id, "Renamed Data").unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let idx = reopened
        .resolve_worksheet_tab_index(&SheetSelector::Name("Report".to_owned()), false)
        .unwrap();
    let embedded = reopened
        .worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::Chart(c) => Some(c),
            _ => None,
        })
        .unwrap();
    let on_sheet = &reopened.chart_sheet("ChartTab").unwrap().chart;
    for chart in [embedded, on_sheet] {
        let ser = &chart.series[0];
        assert_eq!(ser.values, "'Renamed Data'!$B$2:$B$4");
        let eb = &ser.error_bars.as_ref().unwrap()[0];
        assert_eq!(eb.plus.as_deref(), Some("'Renamed Data'!$C$2:$C$4"));
        assert_eq!(eb.minus.as_deref(), Some("'Renamed Data'!$D$2:$D$4"));
        let label = ser.points.as_ref().unwrap()[0].label.as_ref().unwrap();
        assert_eq!(label.cell, "'Renamed Data'!$E$3");
    }
}

/// Opening reads the whole package once, so a budget that just fits the open leaves nothing for
/// the second read that a save makes. Removing a sheet must still prune the parts that only this
/// sheet owns, even though neither the sheet nor its drawing can be copied.
#[test]
fn remove_sheet_prunes_its_drawing_when_the_read_budget_is_spent() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Plain", SheetCollision::Error).unwrap();
    let id = wb.add_sheet("Charted", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(id).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::Chart(make_chart(
                "Embedded",
                "column",
                XlsxAnchorSpec::Range("D1:H10".to_owned()),
                vec![make_series("Embedded", "Charted!$C$2:$C$4", None)],
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let open_with_budget = |max_expanded_bytes: u64| {
        XlsxWorkbook::open(
            ZipSource::from_bytes(bytes.clone()),
            &XlsxReadOptions {
                limits: XlsxLimits {
                    max_expanded_bytes,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    };
    // The smallest budget with which the open reads the drawing and its chart.
    let has_chart = |wb: &XlsxWorkbook| {
        let idx = wb
            .resolve_worksheet_tab_index(&SheetSelector::Name("Charted".to_owned()), false)
            .unwrap();
        wb.worksheet_at(idx)
            .unwrap()
            .objects
            .iter()
            .any(|o| matches!(o, XlsxObject::Chart(_)))
    };
    let budget = (1..)
        .find(|n| open_with_budget(*n).is_ok_and(|wb| has_chart(&wb)))
        .expect("some budget opens the workbook");
    let mut opened = open_with_budget(budget).unwrap();
    opened.remove_sheet("Charted").unwrap();

    let saved = opened.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let container = ZipContainer::open(ZipSource::from_bytes(saved), Limits::default()).unwrap();
    assert!(
        !container
            .entries()
            .iter()
            .any(|e| e.part_name.as_str().starts_with("/xl/drawings/")
                || e.part_name.as_str().starts_with("/xl/charts/")),
        "the removed sheet's drawing and chart are gone"
    );
}
