use super::*;
use crate::xlsx::address::{CellCoord, CellRange};

#[test]
fn splice_preserves_other_sheet_qualified_range() {
    assert_eq!(
        rewrite_formula_on_splice(
            "SUM(Other!A1:B2)+SUM(A1:B2)",
            Some("Current"),
            "Current",
            true,
            1,
            0,
            1,
        ),
        "SUM(Other!A1:B2)+SUM(A2:B3)"
    );
    assert_eq!(
        rewrite_formula_on_row_splice_cells(
            "SUM(Other!A1:B1)+A1",
            Some("Current"),
            "Current",
            1,
            1,
            0,
            1,
        ),
        "SUM(Other!A1:B1)+B1"
    );
    assert_eq!(
        rewrite_formula_on_move_range(
            "SUM(Other!A1:B2)+SUM(A1:B2)",
            Some("Current"),
            "Current",
            CellRange::from_corners(CellCoord { row: 1, col: 1 }, CellCoord { row: 2, col: 2 }),
            CellCoord { row: 5, col: 3 },
        ),
        "SUM(Other!A1:B2)+SUM(C5:D6)"
    );
}

#[test]
fn translate_formula_shifts_whole_row_and_column_ranges() {
    assert_eq!(
        translate_formula("SUM(A:A)+SUM(1:1)", 1, 1),
        "SUM(B:B)+SUM(2:2)"
    );
    assert_eq!(
        translate_formula("SUM($A:C)+SUM($1:3)", 2, 2),
        "SUM($A:E)+SUM($1:5)"
    );
    assert_eq!(
        translate_formula("SUM(Sheet1!A:$B)+SUM('Data Sheet'!1:$2)", 1, 3),
        "SUM(Sheet1!D:$B)+SUM('Data Sheet'!2:$2)"
    );
    assert_eq!(
        translate_formula("SUM(A:B)+SUM(1:2)", -1, -1),
        "SUM(#REF!)+SUM(#REF!)"
    );
}

#[test]
fn splice_rewrites_whole_row_and_column_ranges() {
    assert_eq!(
        rewrite_formula_on_splice("SUM(A:C)", Some("S"), "S", false, 2, 0, 1),
        "SUM(A:D)"
    );
    assert_eq!(
        rewrite_formula_on_splice("SUM(1:3)+SUM(S!$2:4)", Some("S"), "S", true, 2, 0, 1),
        "SUM(1:4)+SUM(S!$3:5)"
    );
    assert_eq!(
        rewrite_formula_on_splice("SUM(A:B)", Some("S"), "S", false, 1, 2, 0),
        "SUM(#REF!)"
    );
    assert_eq!(
        rewrite_formula_on_splice("SUM(Other!A:C)+SUM(A:C)", Some("S"), "S", false, 2, 0, 1),
        "SUM(Other!A:C)+SUM(A:D)"
    );
}

#[test]
fn row_splice_cells_shrinks_partially_surviving_ranges() {
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM(A1:C1)", Some("S"), "S", 1, 1, 1, 0),
        "SUM(A1:B1)"
    );
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM(A1:C1)", Some("S"), "S", 1, 3, 1, 0),
        "SUM(A1:B1)"
    );
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM(A1:B1)", Some("S"), "S", 1, 1, 2, 0),
        "SUM(#REF!)"
    );
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM(A1:C1)", Some("S"), "S", 1, 2, 0, 2),
        "SUM(A1:E1)"
    );
}
