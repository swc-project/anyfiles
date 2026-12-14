//! Renaming a worksheet must rewrite the endpoints of 3D references.

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::formula::rewrite_formula_on_sheet_rename;
use anyfiles_office::xlsx::types::{
    XlsxCoercion, XlsxFormula, XlsxFormulaKind, XlsxInputCell, XlsxProjection, XlsxReadOptions,
    XlsxRowWrite, XlsxValue, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

#[test]
fn rewrites_the_first_endpoint_of_an_unquoted_3d_reference() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1)", "Jan", "Start"),
        "SUM(Start:Mar!A1)"
    );
}

#[test]
fn rewrites_the_last_endpoint_of_an_unquoted_3d_reference() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1:B2)", "Mar", "End"),
        "SUM(Jan:End!A1:B2)"
    );
}

#[test]
fn rewrites_both_endpoints_when_both_match_case_insensitively() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(jan:Jan!A1)", "Jan", "One"),
        "SUM(One:One!A1)"
    );
}

#[test]
fn quotes_the_3d_prefix_when_the_new_name_needs_it() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1)", "Jan", "My Sheet"),
        "SUM('My Sheet:Mar'!A1)"
    );
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1)", "Mar", "It's"),
        "SUM('Jan:It''s'!A1)"
    );
}

#[test]
fn rewrites_endpoints_of_a_quoted_3d_reference() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM('Sheet 1:Sheet 3'!A1)", "Sheet 1", "Start"),
        "SUM('Start:Sheet 3'!A1)"
    );
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM('Sheet 1:Sheet 3'!A1)", "Sheet 3", "End"),
        "SUM('Sheet 1:End'!A1)"
    );
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM('Sheet 1:Sheet 3'!A1)", "Sheet 3", "Third"),
        "SUM('Sheet 1:Third'!A1)"
    );
}

#[test]
fn keeps_unrelated_and_single_sheet_references() {
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1)+Feb!B1+Other!C1", "Dec", "New"),
        "SUM(Jan:Mar!A1)+Feb!B1+Other!C1"
    );
    // A sheet that sits between the endpoints is not an endpoint.
    assert_eq!(
        rewrite_formula_on_sheet_rename("SUM(Jan:Mar!A1)", "Feb", "New"),
        "SUM(Jan:Mar!A1)"
    );
    assert_eq!(
        rewrite_formula_on_sheet_rename("Jan!A1+SUM(Jan:Mar!A1)", "Jan", "New"),
        "New!A1+SUM(New:Mar!A1)"
    );
}

#[test]
fn saved_workbook_keeps_3d_references_after_each_endpoint_rename() {
    let mut wb = XlsxWorkbook::new();
    let first = wb.add_sheet("Jan", SheetCollision::Error).unwrap();
    wb.add_sheet("Feb", SheetCollision::Error).unwrap();
    let last = wb.add_sheet("Mar", SheetCollision::Error).unwrap();
    let total = wb.add_sheet("Total", SheetCollision::Error).unwrap();

    let formulas = ["SUM(Jan:Mar!A1)", "SUM('Jan:Mar'!A1:B2)"];
    let mut styles = std::mem::take(&mut wb.styles);
    let idx = wb.resolve_worksheet_by_id(total).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[XlsxRowWrite {
                index: None,
                layout: None,
                values: formulas
                    .iter()
                    .map(|f| {
                        XlsxInputCell::Value(XlsxValue::Formula(XlsxFormula {
                            formula: (*f).to_owned(),
                            kind: XlsxFormulaKind::Normal,
                            cached: None,
                            range: None,
                        }))
                    })
                    .collect(),
            }],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;

    wb.rename_sheet(first, "Start").unwrap();
    wb.rename_sheet(last, "End").unwrap();

    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let idx = reopened
        .resolve_worksheet_by_id(reopened.worksheet_at(3).unwrap().id)
        .unwrap();
    let ws = reopened.worksheet_at(idx).unwrap();
    let read = |a1: &str| match ws
        .get(
            CellCoord::parse_a1(a1).unwrap(),
            &XlsxProjection::default(),
            reopened.date_system,
            &reopened.styles,
            false,
        )
        .unwrap()
    {
        XlsxValue::Formula(f) => f.formula,
        other => panic!("expected a formula in {a1}, got {other:?}"),
    };
    assert_eq!(read("A1"), "SUM(Start:End!A1)");
    assert_eq!(read("B1"), "SUM(Start:End!A1:B2)");
}
