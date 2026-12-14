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
fn splice_keeps_absolute_flags_with_reversed_range_endpoints() {
    // `$B$2` moves to B3 and `A1` moves to A2; the flags must follow their cells.
    assert_eq!(
        rewrite_formula_on_splice("SUM($B$2:A1)", Some("S"), "S", true, 1, 0, 1),
        "SUM(A2:$B$3)"
    );
    // Mixed per-axis flags stay with the axis of the endpoint that owns them.
    assert_eq!(
        rewrite_formula_on_splice("SUM(B$2:$A1)", Some("S"), "S", true, 1, 0, 1),
        "SUM($A2:B$3)"
    );
    // A range reversed on one axis only keeps each flag with its own row or column.
    assert_eq!(
        rewrite_formula_on_splice("SUM($A$1:B2)", Some("S"), "S", true, 1, 0, 1),
        "SUM($A$2:B3)"
    );
    assert_eq!(
        rewrite_formula_on_splice("SUM($A$2:B1)", Some("S"), "S", true, 1, 0, 1),
        "SUM($A2:B$3)"
    );
}

#[test]
fn row_splice_cells_keeps_absolute_flags_with_reversed_range_endpoints() {
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM($B$1:A1)", Some("S"), "S", 1, 1, 0, 1),
        "SUM(B1:$C$1)"
    );
    assert_eq!(
        rewrite_formula_on_row_splice_cells("SUM($A$1:B1)", Some("S"), "S", 1, 1, 0, 1),
        "SUM($B$1:C1)"
    );
}

#[test]
fn reversed_range_rewrite_translates_with_a_fixed_absolute_endpoint() {
    let rewritten = rewrite_formula_on_splice("SUM($B$2:A1)", Some("S"), "S", true, 1, 0, 1);
    assert_eq!(translate_formula(&rewritten, 1, 0), "SUM(A3:$B$3)");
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
