use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::XlsxFormulaGroup;
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::num;

fn coord(a1: &str) -> CellCoord {
    CellCoord::parse_a1(a1).unwrap()
}

fn group(kind: &str, master: &str, range: &str) -> XlsxFormulaGroup {
    XlsxFormulaGroup {
        master: master.to_owned(),
        range: range.to_owned(),
        kind: kind.to_owned(),
        formula: (kind != "whatIf").then(|| "1".to_owned()),
        input1: (kind == "whatIf").then(|| "D1".to_owned()),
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
fn large_sparse_group_assignment_does_not_scan_blank_coordinates() {
    // The full grid has 17,179,869,184 coordinates. A scan of each one would not finish.
    for kind in ["array", "dynamic", "whatIf"] {
        let mut wb = workbook();
        let mut styles = std::mem::take(&mut wb.styles);
        let ws = wb.worksheet_at_mut(0).unwrap();
        ws.set(coord("XFD1048576"), num(3.0), &mut styles).unwrap();
        ws.set_formula_group(group(kind, "A1", "A1:XFD1048576"))
            .unwrap();
        let far = ws.stored_cell(coord("XFD1048576"), &styles).unwrap();
        assert_eq!(far.formula_group.unwrap().master, "A1", "{kind}");
        let master = ws.stored_cell(coord("A1"), &styles).unwrap();
        assert_eq!(master.formula_group.unwrap().kind, kind);
    }
}

#[test]
fn small_group_tags_only_stored_cells_inside_the_range() {
    for kind in ["array", "dynamic", "whatIf"] {
        let mut wb = workbook();
        let mut styles = std::mem::take(&mut wb.styles);
        let ws = wb.worksheet_at_mut(0).unwrap();
        for a1 in ["A2", "B1", "C1", "A3"] {
            ws.set(coord(a1), num(1.0), &mut styles).unwrap();
        }
        ws.set_formula_group(group(kind, "A1", "A1:B2")).unwrap();
        for a1 in ["A1", "A2", "B1"] {
            let cell = ws.stored_cell(coord(a1), &styles).unwrap();
            assert_eq!(cell.formula_group.unwrap().master, "A1", "{kind} {a1}");
        }
        for a1 in ["C1", "A3"] {
            let cell = ws.stored_cell(coord(a1), &styles).unwrap();
            assert!(cell.formula_group.is_none(), "{kind} {a1}");
        }
        assert!(ws.stored_cell(coord("B2"), &styles).is_none());
    }
}

#[test]
fn group_with_master_outside_range_is_rejected_without_changes() {
    let mut wb = workbook();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.set(coord("A1"), num(1.0), &mut styles).unwrap();
    let err = ws
        .set_formula_group(group("array", "B1", "A1:A2"))
        .unwrap_err();
    assert!(err.to_string().contains("outside range"), "{err}");
    assert!(ws.formula_groups.is_empty());
    assert!(
        ws.stored_cell(coord("A1"), &styles)
            .unwrap()
            .formula_group
            .is_none()
    );
    assert!(ws.stored_cell(coord("B1"), &styles).is_none());
}
