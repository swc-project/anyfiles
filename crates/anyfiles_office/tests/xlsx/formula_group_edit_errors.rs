use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{XlsxCellWrite, XlsxFormulaGroup, XlsxScalar, XlsxValue};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::num;

fn coord(a1: &str) -> CellCoord {
    CellCoord::parse_a1(a1).unwrap()
}

fn shared_group() -> XlsxFormulaGroup {
    XlsxFormulaGroup {
        master: "A1".to_owned(),
        range: "A1:A2".to_owned(),
        kind: "shared".to_owned(),
        formula: Some("B1*2".to_owned()),
        input1: None,
        input2: None,
        row_input: None,
        two_dimensional: None,
        deleted1: None,
        deleted2: None,
    }
}

#[test]
fn failed_stored_cell_edit_keeps_shared_formula_group() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sheet", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.set_formula_group(shared_group()).unwrap();

    let before_a1 = ws.stored_cell(coord("A1"), &styles).unwrap();
    let before_a2 = ws.stored_cell(coord("A2"), &styles).unwrap();
    assert!(before_a2.formula_group.is_some());

    let err = ws
        .set_stored_cell(
            coord("A2"),
            Some(&XlsxCellWrite {
                value: Some(num(5.0)),
                style_name: Some("missing".to_owned()),
                ..XlsxCellWrite::default()
            }),
            &mut styles,
        )
        .unwrap_err();
    assert!(err.to_string().contains("missing"), "{err}");

    assert_eq!(ws.stored_cell(coord("A1"), &styles).unwrap(), before_a1);
    assert_eq!(ws.stored_cell(coord("A2"), &styles).unwrap(), before_a2);
    assert!(ws.formula_groups.contains_key(&coord("A1")));
}

#[test]
fn successful_stored_cell_edit_still_dissolves_shared_formula_group() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sheet", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(idx).unwrap();
    ws.set_formula_group(shared_group()).unwrap();

    ws.set_stored_cell(
        coord("A2"),
        Some(&XlsxCellWrite {
            value: Some(num(5.0)),
            ..XlsxCellWrite::default()
        }),
        &mut styles,
    )
    .unwrap();

    let a2 = ws.stored_cell(coord("A2"), &styles).unwrap();
    assert_eq!(a2.value, XlsxValue::Scalar(XlsxScalar::Number(5.0)));
    assert!(a2.formula_group.is_none());
    assert!(ws.formula_groups.is_empty());
    assert!(
        ws.stored_cell(coord("A1"), &styles)
            .unwrap()
            .formula_group
            .is_none()
    );

    // A successful edit outside any group stores its value.
    ws.set_stored_cell(
        coord("C3"),
        Some(&XlsxCellWrite {
            value: Some(num(9.0)),
            ..XlsxCellWrite::default()
        }),
        &mut styles,
    )
    .unwrap();
    assert_eq!(
        ws.stored_cell(coord("C3"), &styles).unwrap().value,
        XlsxValue::Scalar(XlsxScalar::Number(9.0))
    );
}
