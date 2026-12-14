use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    SheetSelector, WriteFormulasMode, XlsxCellWrite, XlsxCoercion, XlsxFont, XlsxFormula,
    XlsxFormulaKind, XlsxInputCell, XlsxObject, XlsxProjection, XlsxReadOptions, XlsxScalar,
    XlsxStyle, XlsxTable, XlsxTableColumn, XlsxValue, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::{XlsxWorkbook, XlsxXmlTarget};

use crate::{num, row_cells, str_val};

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
fn splice_inherit_after_does_not_wrap_the_source_index() {
    use anyfiles_office::xlsx::worksheet::{ColAxisData, RowAxisData};

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    let hidden_row = RowAxisData {
        hidden: Some(true),
        ..RowAxisData::default()
    };
    let hidden_col = ColAxisData {
        hidden: Some(true),
        ..ColAxisData::default()
    };
    ws.row_axes.insert(2, hidden_row);
    ws.col_axes.insert(2, hidden_col);

    // `first + delete_count` is 2 modulo 2^32. It must not select row or column 2.
    ws.splice_axis(true, 3, u32::MAX, 1, "after", true).unwrap();
    assert_eq!(ws.row_axes.get(&2).and_then(|a| a.hidden), Some(true));
    assert!(!ws.row_axes.contains_key(&3));
    ws.splice_axis(false, 3, u32::MAX, 1, "after", true)
        .unwrap();
    assert_eq!(ws.col_axes.get(&2).and_then(|a| a.hidden), Some(true));
    assert!(!ws.col_axes.contains_key(&3));
}

#[test]
fn splice_inherit_after_uses_the_in_range_source_axis() {
    use anyfiles_office::xlsx::worksheet::{ColAxisData, RowAxisData};

    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    let hidden_row = RowAxisData {
        hidden: Some(true),
        ..RowAxisData::default()
    };
    let hidden_col = ColAxisData {
        hidden: Some(true),
        ..ColAxisData::default()
    };
    ws.row_axes.insert(4, hidden_row);
    ws.col_axes.insert(4, hidden_col);

    ws.splice_axis(true, 3, 1, 1, "after", true).unwrap();
    assert_eq!(ws.row_axes.get(&3).and_then(|a| a.hidden), Some(true));
    assert_eq!(ws.row_axes.get(&4).and_then(|a| a.hidden), Some(true));
    ws.splice_axis(false, 3, 1, 1, "after", true).unwrap();
    assert_eq!(ws.col_axes.get(&3).and_then(|a| a.hidden), Some(true));
    assert_eq!(ws.col_axes.get(&4).and_then(|a| a.hidden), Some(true));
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
fn splice_axis_keeps_axis_metadata_inside_excel_bounds() {
    use anyfiles_office::xlsx::address::{MAX_COL, MAX_ROW};
    use anyfiles_office::xlsx::worksheet::{ColAxisData, RowAxisData};

    let hidden_row = RowAxisData {
        hidden: Some(true),
        ..RowAxisData::default()
    };
    let hidden_col = ColAxisData {
        hidden: Some(true),
        ..ColAxisData::default()
    };

    // Inserted axes that would end past the last row or column are cut at the bound.
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.row_axes.insert(MAX_ROW - 1, hidden_row.clone());
        ws.col_axes.insert(MAX_COL - 1, hidden_col.clone());
        ws.splice_axis(true, MAX_ROW, 0, 2, "before", true).unwrap();
        ws.splice_axis(false, MAX_COL, 0, 2, "before", true)
            .unwrap();
        assert_eq!(ws.row_axes.keys().next_back(), Some(&MAX_ROW));
        assert_eq!(ws.col_axes.keys().next_back(), Some(&MAX_COL));
        assert_eq!(ws.row_axes.get(&MAX_ROW).and_then(|a| a.hidden), Some(true));
        assert_eq!(ws.col_axes.get(&MAX_COL).and_then(|a| a.hidden), Some(true));
    }
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx2 = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws2 = wb2.worksheet_at(idx2).unwrap();
    assert!(ws2.row_axes.keys().all(|&r| r <= MAX_ROW));
    assert!(ws2.col_axes.keys().all(|&c| c <= MAX_COL));

    // An insertion that ends exactly at the bound stays whole.
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.row_axes.insert(MAX_ROW - 2, hidden_row.clone());
    ws.col_axes.insert(MAX_COL - 2, hidden_col.clone());
    ws.splice_axis(true, MAX_ROW - 1, 0, 2, "before", true)
        .unwrap();
    ws.splice_axis(false, MAX_COL - 1, 0, 2, "before", true)
        .unwrap();
    for i in [MAX_ROW - 1, MAX_ROW] {
        assert_eq!(ws.row_axes.get(&i).and_then(|a| a.hidden), Some(true));
    }
    for i in [MAX_COL - 1, MAX_COL] {
        assert_eq!(ws.col_axes.get(&i).and_then(|a| a.hidden), Some(true));
    }

    // Existing axis metadata that a splice pushes past the bound is dropped, not serialized.
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.row_axes.insert(MAX_ROW, hidden_row);
    ws.col_axes.insert(MAX_COL, hidden_col);
    ws.splice_axis(true, 1, 0, 1, "none", true).unwrap();
    ws.splice_axis(false, 1, 0, 1, "none", true).unwrap();
    assert!(ws.row_axes.keys().all(|&r| r <= MAX_ROW));
    assert!(ws.col_axes.keys().all(|&c| c <= MAX_COL));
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

fn array_group_workbook(kind: &str, formula: &str) -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            kind: kind.to_owned(),
            range: "B2:C3".to_owned(),
            master: "B2".to_owned(),
            formula: Some(formula.to_owned()),
            two_dimensional: None,
            row_input: None,
            input1: None,
            input2: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
    wb
}

fn reopened_formula(wb: &mut XlsxWorkbook, cell: &str) -> Option<XlsxFormula> {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    match wb2
        .worksheet_at(idx)
        .unwrap()
        .get(
            CellCoord::parse_a1(cell).unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => Some(f),
        _ => None,
    }
}

#[test]
fn copy_and_move_range_shift_array_and_dynamic_formula_ranges() {
    for (kind, formula, expected_kind, moved_formula) in [
        ("array", "D1:E2+1", XlsxFormulaKind::Array, "G4:H5+1"),
        (
            "dynamic",
            "SEQUENCE(2,2)",
            XlsxFormulaKind::Dynamic,
            "SEQUENCE(2,2)",
        ),
    ] {
        let target = CellCoord::parse_a1("E5").unwrap();

        // Copy: the destination follows the destination range; the source keeps its own.
        let mut wb = array_group_workbook(kind, formula);
        let idx = wb.resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false);
        wb.worksheet_at_mut(idx.unwrap())
            .unwrap()
            .copy_range("B2:C3", target, true)
            .unwrap();
        let src = reopened_formula(&mut wb, "B2").unwrap();
        assert_eq!(src.range.as_deref(), Some("B2:C3"));
        assert_eq!(src.formula, formula);
        let dst = reopened_formula(&mut wb, "E5").unwrap();
        assert_eq!(dst.kind, expected_kind);
        assert_eq!(dst.range.as_deref(), Some("E5:F6"));
        assert_eq!(dst.formula, moved_formula);

        // Move: no source group is left behind.
        let mut wb = array_group_workbook(kind, formula);
        let idx = wb.resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false);
        wb.worksheet_at_mut(idx.unwrap())
            .unwrap()
            .move_range("B2:C3", target, true, true)
            .unwrap();
        assert!(reopened_formula(&mut wb, "B2").is_none());
        let dst = reopened_formula(&mut wb, "E5").unwrap();
        assert_eq!(dst.kind, expected_kind);
        assert_eq!(dst.range.as_deref(), Some("E5:F6"));
        assert_eq!(dst.formula, moved_formula);
    }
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

fn splice_group_workbook(kind: &str, range: &str) -> (XlsxWorkbook, usize) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let master = range.split(':').next().unwrap().to_owned();
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A4").unwrap(), num(42.0), &mut styles)
            .unwrap();
        ws.set_formula_group(anyfiles_office::xlsx::XlsxFormulaGroup {
            kind: kind.to_owned(),
            range: range.to_owned(),
            master,
            formula: Some("SEQUENCE(3,1)".to_owned()),
            two_dimensional: None,
            row_input: None,
            input1: None,
            input2: None,
            deleted1: None,
            deleted2: None,
        })
        .unwrap();
    }
    wb.styles = styles;
    (wb, idx)
}

fn splice_reopen_cell(wb: &mut XlsxWorkbook, cell: &str) -> XlsxValue {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    wb2.worksheet_at(idx)
        .unwrap()
        .get(
            CellCoord::parse_a1(cell).unwrap(),
            &XlsxProjection::default(),
            wb2.date_system,
            &wb2.styles,
            false,
        )
        .unwrap()
}

#[test]
fn splice_does_not_keep_stale_array_ranges_after_intersecting_deletes() {
    for kind in ["array", "dynamic"] {
        // Deleting the last row of the group, or one inside it, must not leave the old range:
        // the unrelated value from A4 moves into the deleted row's place.
        for first in [3u32, 2] {
            let (mut wb, idx) = splice_group_workbook(kind, "A1:A3");
            wb.worksheet_at_mut(idx)
                .unwrap()
                .splice_axis(true, first, 1, 0, "none", true)
                .unwrap();
            match splice_reopen_cell(&mut wb, "A1") {
                XlsxValue::Formula(f) => {
                    assert_eq!(f.range.as_deref(), Some("A1"), "{kind} delete at {first}");
                }
                other => panic!("expected formula at A1, got {other:?}"),
            }
            assert_eq!(splice_reopen_cell(&mut wb, "A3"), num(42.0));
        }
    }
}

#[test]
fn splice_shifts_unintersected_array_ranges_intact() {
    for kind in ["array", "dynamic"] {
        let (mut wb, idx) = splice_group_workbook(kind, "B2:B3");
        wb.worksheet_at_mut(idx)
            .unwrap()
            .splice_axis(true, 1, 0, 1, "none", true)
            .unwrap();
        match splice_reopen_cell(&mut wb, "B3") {
            XlsxValue::Formula(f) => assert_eq!(f.range.as_deref(), Some("B3:B4")),
            other => panic!("expected formula at B3, got {other:?}"),
        }
    }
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

fn bold() -> XlsxStyle {
    XlsxStyle {
        font: Some(XlsxFont {
            bold: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn reopen_with_max_cells(wb: &XlsxWorkbook, max_cells: u64) -> XlsxWorkbook {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut opts = XlsxReadOptions::default();
    opts.limits.max_cells = max_cells;
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &opts).unwrap()
}

#[test]
fn style_ranges_are_bounded_by_the_cell_budget() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("St", SheetCollision::Error).unwrap();
    let mut wb = reopen_with_max_cells(&wb, 100);
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();

    // 26 x 100 cells would need 2,600 stored entries.
    let err = ws.set_style("A1:Z100", &bold(), &mut styles).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    let err = ws
        .set_style_name("A1:Z100", "Normal", &mut styles)
        .unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    assert!(ws.cells.is_empty(), "a failed style edit stores nothing");

    // A range within the budget works, and styling stored cells again needs no new entries.
    ws.set_style("A1:J10", &bold(), &mut styles).unwrap();
    assert_eq!(ws.cells.len(), 100);
    ws.set_style("A1:J10", &bold(), &mut styles).unwrap();
    ws.set_style_name("A1:J10", "Normal", &mut styles).unwrap();
    // One more row needs ten new entries above the budget.
    let err = ws.set_style("A1:J11", &bold(), &mut styles).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    assert_eq!(ws.cells.len(), 100);
}

#[test]
fn styling_stored_cells_passes_when_other_edits_exceeded_the_budget() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("St", SheetCollision::Error).unwrap();
    let mut wb = reopen_with_max_cells(&wb, 100);
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.set_style("A1:J10", &bold(), &mut styles).unwrap();
    // `set` does not enforce the budget, so the sheet now holds 101 cells.
    ws.set(CellCoord::parse_a1("K1").unwrap(), num(1.0), &mut styles)
        .unwrap();
    assert_eq!(ws.cells.len(), 101);

    // Stored cells need no new entry, so these edits pass.
    ws.set_style("A1", &bold(), &mut styles).unwrap();
    ws.set_style_name("A1:K1", "Normal", &mut styles).unwrap();
    // A range that needs a new entry still fails.
    let err = ws.set_style("A1:K11", &bold(), &mut styles).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    assert_eq!(ws.cells.len(), 101);
}

#[test]
fn style_budget_counts_only_the_stored_cells_inside_the_range() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("St", SheetCollision::Error).unwrap();
    let mut wb = reopen_with_max_cells(&wb, 100);
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    // Fill the budget with cells on rows 1 to 10, columns A to J.
    ws.set_style("A1:J10", &bold(), &mut styles).unwrap();

    // Cells beside the range do not count as stored inside it: the first range holds 3 stored
    // cells in each of 2 rows (6 stored), and the second holds none.
    ws.set_style("C1:E2", &bold(), &mut styles).unwrap();
    let err = ws.set_style("K1:M2", &bold(), &mut styles).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    // A range that mixes stored and new cells counts only the new ones.
    let err = ws.set_style("J10:K10", &bold(), &mut styles).unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    assert_eq!(ws.cells.len(), 100);
    // Single stored cells in a full sheet still pass.
    ws.set_style("J10", &bold(), &mut styles).unwrap();
}

#[test]
fn full_grid_style_edits_return_a_limit_error() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("St", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    let err = ws
        .set_style("A1:XFD1048576", &bold(), &mut styles)
        .unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    let err = ws
        .set_style_name("A1:XFD1048576", "Normal", &mut styles)
        .unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Limit);
    assert!(ws.cells.is_empty());
}

#[test]
fn style_ranges_within_the_budget_keep_values_and_style_blank_cells() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("St", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(CellCoord::parse_a1("A1").unwrap(), num(7.0), &mut styles)
            .unwrap();
        ws.set_style("A1:B2", &bold(), &mut styles).unwrap();
        ws.set_style_name("C1:C2", "Normal", &mut styles).unwrap();
        let a1 = ws.get_style(CellCoord::parse_a1("A1").unwrap(), &styles);
        let b2 = ws.get_style(CellCoord::parse_a1("B2").unwrap(), &styles);
        assert_eq!(a1.font.as_ref().and_then(|f| f.bold), Some(true));
        assert_eq!(b2.font.as_ref().and_then(|f| f.bold), Some(true));
        assert_eq!(ws.cells.len(), 6);
        assert!(
            !ws.cells[&CellCoord::parse_a1("A1").unwrap()]
                .value
                .is_null()
        );
    }
    wb.styles = styles;
}

fn merge_test_sheet() -> (XlsxWorkbook, usize) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("M", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    (wb, idx)
}

fn set_number(wb: &mut XlsxWorkbook, idx: usize, a1: &str, v: f64) {
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set(CellCoord::parse_a1(a1).unwrap(), num(v), &mut styles)
        .unwrap();
    wb.styles = styles;
}

#[test]
fn merge_of_the_whole_grid_on_an_empty_sheet_does_not_visit_empty_cells() {
    // A regression here takes minutes: the range covers 2^34 coordinates.
    for covered in ["reject", "discard", "preserve"] {
        let (mut wb, idx) = merge_test_sheet();
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.merge("A1:XFD1048576", covered).unwrap();
        assert_eq!(ws.merges.len(), 1, "{covered}");
    }
}

#[test]
fn merge_of_the_whole_grid_reports_or_clears_a_distant_nonblank_cell() {
    let (mut wb, idx) = merge_test_sheet();
    set_number(&mut wb, idx, "XFD1048576", 5.0);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    let err = ws.merge("A1:XFD1048576", "reject").unwrap_err();
    assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Value);
    assert!(ws.merges.is_empty());

    ws.merge("A1:XFD1048576", "discard").unwrap();
    assert_eq!(ws.merges.len(), 1);
    let cell = ws.cells.get(&CellCoord::parse_a1("XFD1048576").unwrap());
    assert!(cell.is_none_or(|c| c.value.is_null()));
}

#[test]
fn merge_keeps_the_anchor_and_ignores_cells_outside_the_range() {
    let (mut wb, idx) = merge_test_sheet();
    for (a1, v) in [("A1", 1.0), ("C1", 3.0), ("B2", 4.0), ("A3", 5.0)] {
        set_number(&mut wb, idx, a1, v);
    }
    let ws = wb.worksheet_at_mut(idx).unwrap();
    // A1 is the anchor; C1, B2 and A3 lie outside A1:B1.
    ws.merge("A1:B1", "reject").unwrap();
    assert_eq!(ws.merges.len(), 1);
    assert!(ws.merge("A1:B1", "reject").is_err(), "overlap is rejected");

    let (mut wb, idx) = merge_test_sheet();
    set_number(&mut wb, idx, "A1", 1.0);
    set_number(&mut wb, idx, "B1", 2.0);
    set_number(&mut wb, idx, "C2", 9.0);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    assert!(ws.merge("A1:B1", "reject").is_err());
    assert!(ws.merges.is_empty());
    ws.merge("A1:B1", "preserve").unwrap();
    assert_eq!(ws.merges.len(), 1);

    let (mut wb, idx) = merge_test_sheet();
    set_number(&mut wb, idx, "A1", 1.0);
    set_number(&mut wb, idx, "B1", 2.0);
    set_number(&mut wb, idx, "C2", 9.0);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.merge("A1:B2", "discard").unwrap();
    let a1 = ws.cells.get(&CellCoord::parse_a1("A1").unwrap()).unwrap();
    assert!(!a1.value.is_null());
    let b1 = ws.cells.get(&CellCoord::parse_a1("B1").unwrap()).unwrap();
    assert!(b1.value.is_null());
    let c2 = ws.cells.get(&CellCoord::parse_a1("C2").unwrap()).unwrap();
    assert!(!c2.value.is_null());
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

fn atomic_column(name: &str) -> XlsxTableColumn {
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

fn atomic_table(name: &str, range: &str, columns: Vec<XlsxTableColumn>) -> XlsxTable {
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

fn atomic_cell(wb: &XlsxWorkbook, idx: usize, a1: &str) -> XlsxValue {
    wb.worksheet_at(idx)
        .unwrap()
        .get(
            CellCoord::parse_a1(a1).unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
}

fn value_of(wb: &XlsxWorkbook, idx: usize, a1: &str) -> XlsxValue {
    wb.worksheet_at(idx)
        .unwrap()
        .get(
            CellCoord::parse_a1(a1).unwrap(),
            &XlsxProjection::default(),
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
}

fn atomic_strings(wb: &XlsxWorkbook, idx: usize, cells: &[&str]) -> Vec<Option<String>> {
    cells
        .iter()
        .map(|a1| match atomic_cell(wb, idx, a1) {
            XlsxValue::Scalar(XlsxScalar::String(s)) => Some(s),
            _ => None,
        })
        .collect()
}

#[test]
fn failed_table_upsert_keeps_existing_cells_and_objects() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        for (a1, v) in [("A1", "old A"), ("B1", "old B"), ("A2", "keep 2")] {
            ws.set(
                CellCoord::parse_a1(a1).unwrap(),
                XlsxValue::Scalar(XlsxScalar::String(v.to_owned())),
                &mut styles,
            )
            .unwrap();
        }
        ws.put_object(
            XlsxObject::Table(atomic_table(
                "Existing",
                "E1:F2",
                vec![atomic_column("E"), atomic_column("F")],
            )),
            &mut styles,
        )
        .unwrap();
        // C1 becomes a subordinate cell of the merged range B1:C1.
        ws.merge("B1:C1", "reject").unwrap();

        // The header write to C1 fails after A1 and B1 would have been overwritten.
        let err = ws
            .put_object(
                XlsxObject::Table(atomic_table(
                    "Wide",
                    "A1:C3",
                    vec![atomic_column("X"), atomic_column("Y"), atomic_column("Z")],
                )),
                &mut styles,
            )
            .unwrap_err();
        assert!(err.to_string().contains("subordinate merged cell"), "{err}");
        assert_eq!(ws.objects.len(), 1);

        // A calculated column that reaches a subordinate cell of a merged body also fails.
        ws.merge("A3:A4", "reject").unwrap();
        let mut calc = atomic_column("Calc");
        calc.formula = Some("1+1".to_owned());
        let err = ws
            .put_object(
                XlsxObject::Table(atomic_table("Calc", "A1:A4", vec![calc])),
                &mut styles,
            )
            .unwrap_err();
        assert!(err.to_string().contains("subordinate merged cell"), "{err}");
        assert_eq!(ws.objects.len(), 1);
    }
    wb.styles = styles;
    assert_eq!(
        atomic_strings(&wb, idx, &["A1", "B1", "A2"]),
        vec![
            Some("old A".to_owned()),
            Some("old B".to_owned()),
            Some("keep 2".to_owned())
        ]
    );
    assert!(atomic_cell(&wb, idx, "C1").is_null());
    assert!(atomic_cell(&wb, idx, "A3").is_null());

    // A valid upsert still writes its headers and installs the table.
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::Table(atomic_table(
                "Fine",
                "H1:I2",
                vec![atomic_column("P"), atomic_column("Q")],
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    assert_eq!(
        atomic_strings(&wb, idx, &["H1", "I1"]),
        vec![Some("P".to_owned()), Some("Q".to_owned())]
    );
    assert_eq!(wb.worksheet_at(idx).unwrap().objects.len(), 2);
}

/// Builds a sheet with `A1 = "source"` and a stale value at `AZ1048576`.
fn sparse_range_workbook() -> (XlsxWorkbook, usize) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set(
            CellCoord::parse_a1("A1").unwrap(),
            str_val("source"),
            &mut styles,
        )
        .unwrap();
        ws.set(
            CellCoord::parse_a1("AZ1048576").unwrap(),
            str_val("stale"),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    (wb, idx)
}

#[test]
fn copy_range_over_a_large_sparse_range_visits_only_stored_cells() {
    let (mut wb, idx) = sparse_range_workbook();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .copy_range("A1:Z1048576", CellCoord::parse_a1("AA1").unwrap(), true)
        .unwrap();
    assert_eq!(value_of(&wb, idx, "AA1"), str_val("source"));
    assert_eq!(value_of(&wb, idx, "A1"), str_val("source"));
    assert_eq!(
        value_of(&wb, idx, "AZ1048576"),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
}

#[test]
fn move_range_over_a_large_sparse_range_visits_only_stored_cells() {
    let (mut wb, idx) = sparse_range_workbook();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .move_range(
            "A1:Z1048576",
            CellCoord::parse_a1("AA1").unwrap(),
            true,
            true,
        )
        .unwrap();
    assert_eq!(value_of(&wb, idx, "AA1"), str_val("source"));
    assert_eq!(
        value_of(&wb, idx, "A1"),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
    assert_eq!(
        value_of(&wb, idx, "AZ1048576"),
        XlsxValue::Scalar(XlsxScalar::Null)
    );
}

/// Builds `A1 = 1`, `A2 = 3`, `B2 = 4`, a stale `C2 = 99`, and a hyperlink on `B2`.
fn overlap_range_workbook() -> (XlsxWorkbook, usize) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        for (a1, v) in [("A1", 1.0), ("A2", 3.0), ("B2", 4.0), ("C2", 99.0)] {
            ws.set(CellCoord::parse_a1(a1).unwrap(), num(v), &mut styles)
                .unwrap();
        }
        ws.links.insert(
            CellCoord::parse_a1("B2").unwrap(),
            anyfiles_office::xlsx::types::XlsxLink {
                target: Some("https://example.com/".to_owned()),
                location: None,
                tooltip: None,
            },
        );
    }
    wb.styles = styles;
    (wb, idx)
}

#[test]
fn copy_and_move_range_keep_overlap_and_blank_source_semantics() {
    let blank = XlsxValue::Scalar(XlsxScalar::Null);
    let b2 = CellCoord::parse_a1("B2").unwrap();

    let (mut wb, idx) = overlap_range_workbook();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .copy_range("A1:B2", b2, true)
        .unwrap();
    assert_eq!(value_of(&wb, idx, "A1"), num(1.0));
    assert_eq!(value_of(&wb, idx, "A2"), num(3.0));
    assert_eq!(value_of(&wb, idx, "B2"), num(1.0));
    // The blank source position B1 clears the stale destination C2.
    assert_eq!(value_of(&wb, idx, "C2"), blank);
    assert_eq!(value_of(&wb, idx, "B3"), num(3.0));
    assert_eq!(value_of(&wb, idx, "C3"), num(4.0));
    let ws = wb.worksheet_at(idx).unwrap();
    assert!(!ws.links.contains_key(&b2));
    assert!(ws.links.contains_key(&CellCoord::parse_a1("C3").unwrap()));

    let (mut wb, idx) = overlap_range_workbook();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .move_range("A1:B2", b2, true, true)
        .unwrap();
    assert_eq!(value_of(&wb, idx, "A1"), blank);
    assert_eq!(value_of(&wb, idx, "A2"), blank);
    assert_eq!(value_of(&wb, idx, "B2"), num(1.0));
    assert_eq!(value_of(&wb, idx, "C2"), blank);
    assert_eq!(value_of(&wb, idx, "B3"), num(3.0));
    assert_eq!(value_of(&wb, idx, "C3"), num(4.0));
    let ws = wb.worksheet_at(idx).unwrap();
    assert!(!ws.links.contains_key(&b2));
    assert!(ws.links.contains_key(&CellCoord::parse_a1("C3").unwrap()));
}

/// Builds a workbook with a header at row 2 and two data rows at rows 3-4 of a table `T`
/// that covers `A2:B4`.
fn workbook_with_table() -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.write_rows(
            CellCoord::parse_a1("A2").unwrap(),
            &[
                row_cells(vec![
                    XlsxInputCell::Value(str_val("Key")),
                    XlsxInputCell::Value(str_val("Value")),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("a")),
                    XlsxInputCell::Value(num(1.0)),
                ]),
                row_cells(vec![
                    XlsxInputCell::Value(str_val("b")),
                    XlsxInputCell::Value(num(2.0)),
                ]),
            ],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
        let column = |name: &str| XlsxTableColumn {
            name: name.to_owned(),
            formula: None,
            total_function: None,
            total_label: None,
            total_formula: None,
            total_cached: None,
            filter_button: None,
            body_style: None,
        };
        ws.put_object(
            XlsxObject::Table(XlsxTable {
                name: "T".to_owned(),
                range: "A2:B4".to_owned(),
                columns: vec![column("Key"), column("Value")],
                style: None,
                totals: None,
                header: None,
                filter: None,
                stripes: None,
                first_column: None,
                last_column: None,
                row_bands: None,
                column_bands: None,
                filter_settings: None,
            }),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;
    wb
}

/// Saves `wb`, reopens it, and returns the range of the table `T` on the sheet `Data`.
fn reopened_table_range(wb: &XlsxWorkbook) -> Option<String> {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let wb2 =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let idx = wb2
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    wb2.worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::Table(t) if t.name == "T" => Some(t.range.clone()),
            _ => None,
        })
}

fn table_range_after_row_splice(
    first: u32,
    delete_count: u32,
    insert_count: u32,
) -> Option<String> {
    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .splice_axis(true, first, delete_count, insert_count, "none", true)
        .unwrap();
    reopened_table_range(&wb)
}

#[test]
fn row_splice_at_first_table_row_moves_the_table() {
    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .splice_axis(true, 2, 0, 1, "none", true)
        .unwrap();
    let ws = wb.worksheet_at(idx).unwrap();
    let proj = XlsxProjection::default();
    let value_at = |a1: &str| {
        ws.get(
            CellCoord::parse_a1(a1).unwrap(),
            &proj,
            wb.date_system,
            &wb.styles,
            false,
        )
        .unwrap()
    };
    assert_eq!(value_at("A3"), str_val("Key"));
    assert_eq!(value_at("B5"), num(2.0));
    assert_eq!(reopened_table_range(&wb).as_deref(), Some("A3:B5"));
}

#[test]
fn row_splice_outside_or_inside_a_table_keeps_the_table_members() {
    // Below the table: unchanged.
    assert_eq!(
        table_range_after_row_splice(5, 0, 1).as_deref(),
        Some("A2:B4")
    );
    // Above the table: moves with its cells.
    assert_eq!(
        table_range_after_row_splice(1, 0, 2).as_deref(),
        Some("A4:B6")
    );
    assert_eq!(
        table_range_after_row_splice(1, 1, 0).as_deref(),
        Some("A1:B3")
    );
    // Inside the table: grows or shrinks around the cells that remain.
    assert_eq!(
        table_range_after_row_splice(3, 0, 1).as_deref(),
        Some("A2:B5")
    );
    assert_eq!(
        table_range_after_row_splice(4, 1, 0).as_deref(),
        Some("A2:B3")
    );
}

#[test]
fn row_splice_removes_or_rejects_a_table_that_loses_its_header_or_body() {
    // The splice deletes every row of the table: the table goes with its cells.
    assert_eq!(table_range_after_row_splice(2, 3, 0), None);

    // The splice deletes the header row only: the splice fails and changes nothing.
    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    assert!(ws.splice_axis(true, 2, 1, 0, "none", true).is_err());
    // The splice deletes every body row but keeps the header row.
    assert!(ws.splice_axis(true, 3, 2, 0, "none", true).is_err());
    assert_eq!(reopened_table_range(&wb).as_deref(), Some("A2:B4"));
}

#[test]
fn row_splice_deleting_the_first_row_of_a_headerless_table_keeps_the_rest() {
    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    for obj in &mut ws.objects {
        if let XlsxObject::Table(t) = obj {
            t.header = Some(false);
        }
    }
    ws.splice_axis(true, 2, 1, 0, "none", true).unwrap();
    assert_eq!(reopened_table_range(&wb).as_deref(), Some("A2:B3"));
    let ws = wb.worksheet_at_mut(idx).unwrap();
    // Deleting every remaining row removes the table with them.
    ws.splice_axis(true, 2, 2, 0, "none", true).unwrap();
    assert_eq!(reopened_table_range(&wb), None);
}

#[test]
fn row_splice_before_the_totals_row_extends_the_table_filter() {
    use anyfiles_office::xlsx::types::XlsxFilter;

    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    // The table covers `A2:B5`; its last row is the totals row and the filter ends above it.
    for obj in &mut ws.objects {
        if let XlsxObject::Table(t) = obj {
            t.range = "A2:B5".to_owned();
            t.totals = Some(true);
            t.filter_settings = Some(XlsxFilter {
                range: "A2:B4".to_owned(),
                columns: None,
                sort: None,
            });
        }
    }
    ws.splice_axis(true, 5, 0, 1, "none", true).unwrap();
    let table = ws
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::Table(t) => Some(t),
            _ => None,
        })
        .unwrap();
    assert_eq!(table.range, "A2:B6");
    assert_eq!(table.filter_settings.as_ref().unwrap().range, "A2:B5");
}

#[test]
fn rejected_table_splice_keeps_the_axis_layouts() {
    use anyfiles_office::xlsx::worksheet::RowAxisData;

    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    let ws = wb.worksheet_at_mut(idx).unwrap();
    for row in [2, 4] {
        ws.row_axes.insert(
            row,
            RowAxisData {
                hidden: Some(true),
                ..RowAxisData::default()
            },
        );
    }
    let before = ws.row_axes.keys().copied().collect::<Vec<_>>();
    // Deleting the header row fails, and row 4 must not shift to row 3.
    assert!(ws.splice_axis(true, 2, 1, 0, "none", true).is_err());
    assert_eq!(ws.row_axes.keys().copied().collect::<Vec<_>>(), before);
    // Deleting every body row fails too.
    assert!(ws.splice_axis(true, 3, 2, 0, "none", true).is_err());
    assert_eq!(ws.row_axes.keys().copied().collect::<Vec<_>>(), before);
}

#[test]
fn column_splice_before_a_table_moves_the_table() {
    let mut wb = workbook_with_table();
    let idx = wb
        .resolve_worksheet_tab_index(&SheetSelector::Name("Data".to_owned()), false)
        .unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .splice_axis(false, 1, 0, 1, "none", true)
        .unwrap();
    assert_eq!(reopened_table_range(&wb).as_deref(), Some("B2:C4"));
}

fn table_ranges(wb: &XlsxWorkbook, idx: usize) -> Vec<String> {
    wb.worksheet_at(idx)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Table(t) => Some(t.range.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn column_splice_that_would_make_two_tables_overlap_is_rejected() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    for (name, range) in [("T1", "B2:C4"), ("T2", "E2:F4")] {
        ws.put_object(
            XlsxObject::Table(atomic_table(
                name,
                range,
                vec![
                    atomic_column(&format!("{name}a")),
                    atomic_column(&format!("{name}b")),
                ],
            )),
            &mut styles,
        )
        .unwrap();
    }
    // Deleting columns C:D crosses T1, which keeps its range, while T2 shifts onto column C.
    assert!(ws.splice_axis(false, 3, 2, 0, "none", true).is_err());
    assert_eq!(table_ranges(&wb, idx), vec!["B2:C4", "E2:F4"]);

    // A splice that keeps the tables apart still succeeds.
    wb.worksheet_at_mut(idx)
        .unwrap()
        .splice_axis(false, 4, 1, 0, "none", true)
        .unwrap();
    assert_eq!(table_ranges(&wb, idx), vec!["B2:C4", "D2:E4"]);
}

fn frozen_sheet_xml(freeze_rows: Option<u32>, freeze_columns: Option<u32>) -> String {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_layout(&anyfiles_office::xlsx::XlsxLayout {
            freeze_rows,
            freeze_columns,
            ..Default::default()
        })
        .unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

#[test]
fn freeze_panes_outside_the_worksheet_grid_are_value_errors() {
    for (rows, columns) in [
        (Some(1_048_576), None),
        (Some(u32::MAX), None),
        (None, Some(16_384)),
        (None, Some(1_000_000)),
        (None, Some(u32::MAX)),
    ] {
        let mut wb = XlsxWorkbook::new();
        let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
        let idx = wb.resolve_worksheet_by_id(sid).unwrap();
        let ws = wb.worksheet_at_mut(idx).unwrap();
        let err = ws
            .set_layout(&anyfiles_office::xlsx::XlsxLayout {
                freeze_rows: rows,
                freeze_columns: columns,
                ..Default::default()
            })
            .expect_err("freeze pane outside the grid must be rejected");
        assert_eq!(err.code, anyfiles_office::xlsx::XlsxErrorCode::Value);
        assert_eq!(ws.layout.freeze_rows, None);
        assert_eq!(ws.layout.freeze_columns, None);
        wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    }
}

#[test]
fn freeze_panes_at_the_grid_boundary_keep_in_grid_references() {
    let xml = frozen_sheet_xml(Some(1_048_575), Some(16_383));
    assert!(xml.contains("topLeftCell=\"XFD1048576\""), "{xml}");
    let xml = frozen_sheet_xml(Some(1), Some(1));
    assert!(xml.contains("xSplit=\"1\""), "{xml}");
    assert!(xml.contains("ySplit=\"1\""), "{xml}");
    assert!(xml.contains("topLeftCell=\"B2\""), "{xml}");
    let xml = frozen_sheet_xml(None, Some(1));
    assert!(xml.contains("topLeftCell=\"B1\""), "{xml}");
}
