use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    XlsxCellWrite, XlsxFormulaGroup, XlsxFormulaKind, XlsxReadOptions, XlsxScalar, XlsxValue,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::num;

fn coord(a1: &str) -> CellCoord {
    CellCoord::parse_a1(a1).unwrap()
}

fn group(kind: &str, formula: &str) -> XlsxFormulaGroup {
    XlsxFormulaGroup {
        master: "A1".to_owned(),
        range: "A1:A2".to_owned(),
        kind: kind.to_owned(),
        formula: Some(formula.to_owned()),
        input1: None,
        input2: None,
        row_input: None,
        two_dimensional: None,
        deleted1: None,
        deleted2: None,
    }
}

fn reopen(wb: &mut XlsxWorkbook) -> XlsxWorkbook {
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap()
}

fn scalar_write_leaves_no_overlap(kind: &str, formula: &str, stored: bool) {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sheet", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_formula_group(group(kind, formula)).unwrap();
        if stored {
            ws.set_stored_cell(
                coord("C1"),
                Some(&XlsxCellWrite {
                    value: Some(num(1.0)),
                    ..XlsxCellWrite::default()
                }),
                &mut styles,
            )
            .unwrap();
            ws.set_stored_cell(
                coord("A2"),
                Some(&XlsxCellWrite {
                    value: Some(num(7.0)),
                    ..XlsxCellWrite::default()
                }),
                &mut styles,
            )
            .unwrap();
        } else {
            ws.set(coord("C1"), num(1.0), &mut styles).unwrap();
            ws.set(coord("A2"), num(7.0), &mut styles).unwrap();
        }
    }
    wb.styles = styles;

    let mut wb2 = reopen(&mut wb);
    let ws2 = wb2.worksheet_at(0).unwrap();
    let a2 = ws2.stored_cell(coord("A2"), &wb2.styles).unwrap();
    assert_eq!(a2.value, XlsxValue::Scalar(XlsxScalar::Number(7.0)));
    assert!(a2.formula_group.is_none());
    for (master, grp) in &ws2.formula_groups {
        let range = anyfiles_office::xlsx::address::CellRange::parse_a1(&grp.range).unwrap();
        assert!(!range.contains(coord("A2")), "{master:?} still covers A2");
    }
    let a1 = ws2.stored_cell(coord("A1"), &wb2.styles).unwrap();
    let XlsxValue::Formula(f) = a1.value else {
        panic!("master must stay a formula");
    };
    assert_eq!(f.formula, formula);
    let expected = if kind == "dynamic" {
        XlsxFormulaKind::Dynamic
    } else {
        XlsxFormulaKind::Array
    };
    assert_eq!(f.kind, expected);
    assert_eq!(f.range.as_deref(), Some("A1"));
    assert_eq!(a1.formula_group.unwrap().kind, kind);
    // Writing through the reopened workbook keeps the file valid.
    let _ = reopen(&mut wb2);
}

#[test]
fn scalar_write_into_blank_array_member_leaves_no_overlapping_group() {
    scalar_write_leaves_no_overlap("array", "1", false);
    scalar_write_leaves_no_overlap("array", "1", true);
}

#[test]
fn scalar_write_into_blank_dynamic_member_leaves_no_overlapping_group() {
    scalar_write_leaves_no_overlap("dynamic", "SEQUENCE(2)", false);
    scalar_write_leaves_no_overlap("dynamic", "SEQUENCE(2)", true);
}

#[test]
fn scalar_write_outside_array_group_keeps_its_range() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("Sheet", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    {
        let ws = wb.worksheet_at_mut(idx).unwrap();
        ws.set_formula_group(group("array", "1")).unwrap();
        ws.set(coord("B1"), num(7.0), &mut styles).unwrap();
        // A blank write inside the range keeps the range, too.
        ws.set(
            coord("A2"),
            XlsxValue::Scalar(XlsxScalar::Null),
            &mut styles,
        )
        .unwrap();
    }
    wb.styles = styles;

    let wb2 = reopen(&mut wb);
    let ws2 = wb2.worksheet_at(0).unwrap();
    let grp = ws2.formula_groups.get(&coord("A1")).unwrap();
    assert_eq!(grp.range, "A1:A2");
    assert_eq!(
        ws2.stored_cell(coord("B1"), &wb2.styles).unwrap().value,
        XlsxValue::Scalar(XlsxScalar::Number(7.0))
    );
}
