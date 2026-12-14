use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::types::{XlsxFormulaGroup, XlsxScalar, XlsxValue};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::num;

fn coord(a1: &str) -> CellCoord {
    CellCoord::parse_a1(a1).unwrap()
}

fn shared(range: &str) -> XlsxFormulaGroup {
    XlsxFormulaGroup {
        master: "B1".to_owned(),
        range: range.to_owned(),
        kind: "shared".to_owned(),
        formula: Some("A1*2".to_owned()),
        input1: None,
        input2: None,
        row_input: None,
        two_dimensional: None,
        deleted1: None,
        deleted2: None,
    }
}

fn workbook() -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Sheet", SheetCollision::Error).unwrap();
    wb
}

#[test]
fn over_budget_shared_group_returns_a_limit_error_and_changes_nothing() {
    let mut wb = workbook();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.set(coord("B2"), num(5.0), &mut styles).unwrap();

    // 4 cells exceed a budget of 3.
    let err = ws
        .set_formula_group_with_cell_budget(shared("B1:B4"), 3)
        .unwrap_err();
    assert_eq!(err.code, XlsxErrorCode::Limit);
    assert!(ws.formula_groups.is_empty());
    assert_eq!(ws.cells.len(), 1);
    assert_eq!(
        ws.stored_cell(coord("B2"), &styles).unwrap().value,
        XlsxValue::Scalar(XlsxScalar::Number(5.0))
    );

    // The default budget rejects a group that covers the full worksheet grid, without allocating.
    let err = ws.set_formula_group(shared("A1:XFD1048576")).unwrap_err();
    assert_eq!(err.code, XlsxErrorCode::Limit);
    assert_eq!(ws.cells.len(), 1);
}

#[test]
fn shared_group_within_budget_keeps_translated_formulas() {
    let mut wb = workbook();
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.set_formula_group_with_cell_budget(shared("B1:B4"), 4)
        .unwrap();
    let styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at(0).unwrap();
    for (a1, expected) in [("B1", "A1*2"), ("B2", "A2*2"), ("B4", "A4*2")] {
        let cell = ws.stored_cell(coord(a1), &styles).unwrap();
        let XlsxValue::Formula(f) = cell.value else {
            panic!("{a1} must hold a formula");
        };
        assert_eq!(f.formula, expected);
        assert_eq!(cell.formula_group.unwrap().master, "B1");
    }
}
