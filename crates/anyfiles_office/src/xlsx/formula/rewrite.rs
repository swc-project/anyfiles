use super::lexer::{FormulaToken, emit_token, next_non_ws, tokenize_formula};
use super::translate::{
    format_a1_with_abs, parse_col_only_with_abs, parse_row_only_with_abs, split_sheet_and_local,
};
use crate::xlsx::address::{
    CellCoord, CellRange, MAX_COL, MAX_ROW, col_to_letters, parse_a1_with_abs, sheet_names_eq,
};

/// Rewrites cell and range references inside `expr` when rows or columns are spliced on `target_sheet`.
///
/// `current_sheet` is the sheet owning `expr` (used to decide whether unqualified references
/// belong to `target_sheet`).
pub fn rewrite_formula_on_splice(
    expr: &str,
    current_sheet: Option<&str>,
    target_sheet: &str,
    is_row: bool,
    first: u32,
    delete_count: u32,
    insert_count: u32,
) -> String {
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let same_sheet = current_sheet.is_some_and(|s| sheet_names_eq(s, target_sheet));
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;

    while i < tokens.len() {
        // Check for cell or whole-axis range (`A1:B2`, `A:C`, `1:3`, or sheet-qualified)
        let operand = match &tokens[i] {
            FormulaToken::Ident(s) => {
                let is_fn = matches!(
                    next_non_ws(&tokens, i + 1).map(|(_, t)| t),
                    Some(FormulaToken::LParen)
                );
                if is_fn {
                    None
                } else {
                    Some(match split_sheet_and_local(s) {
                        Some((sh, loc)) => {
                            let bang = s.rfind('!').expect("bang");
                            let applies = !sh.contains('[') && sheet_names_eq(&sh, target_sheet);
                            (Some(&s[..=bang]), loc, applies, true)
                        }
                        None => (None, *s, same_sheet, true),
                    })
                }
            }
            FormulaToken::Number(s) => Some((None, *s, same_sheet, false)),
            _ => None,
        };

        if let Some((prefix_opt, local_start, applies, is_ident)) = operand {
            if applies {
                // Range `local_start : local_end`
                if let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, i + 1)
                    && let Some((rhs_i, rhs_tok)) = next_non_ws(&tokens, colon_i + 1)
                {
                    let rhs_local = match rhs_tok {
                        FormulaToken::Ident(rhs) if split_sheet_and_local(rhs).is_none() => {
                            Some(*rhs)
                        }
                        FormulaToken::Number(rhs) => Some(*rhs),
                        _ => None,
                    };
                    if let Some(rhs) = rhs_local {
                        if let (Ok((c1, ca1, ra1)), Ok((c2, ca2, ra2))) =
                            (parse_a1_with_abs(local_start), parse_a1_with_abs(rhs))
                        {
                            let r1 = CellRange::from_corners(c1, c2);
                            let rewritten =
                                splice_range_coords(r1, is_row, first, delete_count, insert_count);
                            match rewritten {
                                Some(nr) => {
                                    if let Some(p) = prefix_opt {
                                        out.push_str(p);
                                    }
                                    push_range_with_flags(
                                        &mut out,
                                        nr,
                                        (c1, ca1, ra1),
                                        (c2, ca2, ra2),
                                    );
                                }
                                None => out.push_str("#REF!"),
                            }
                            i = rhs_i + 1;
                            continue;
                        }
                        if let (Some((c1, ca1)), Some((c2, ca2))) = (
                            parse_col_only_with_abs(local_start),
                            parse_col_only_with_abs(rhs),
                        ) {
                            if is_row {
                                for tok in &tokens[i..=rhs_i] {
                                    emit_token(&mut out, tok);
                                }
                            } else {
                                let (s_col, s_abs, e_col, e_abs) = if c1 <= c2 {
                                    (c1, ca1, c2, ca2)
                                } else {
                                    (c2, ca2, c1, ca1)
                                };
                                match splice_axis_interval(
                                    s_col,
                                    e_col,
                                    first,
                                    delete_count,
                                    insert_count,
                                    MAX_COL,
                                ) {
                                    Some((ns, ne)) => {
                                        if let Some(p) = prefix_opt {
                                            out.push_str(p);
                                        }
                                        if s_abs {
                                            out.push('$');
                                        }
                                        out.push_str(&col_to_letters(ns));
                                        out.push(':');
                                        if e_abs {
                                            out.push('$');
                                        }
                                        out.push_str(&col_to_letters(ne));
                                    }
                                    None => out.push_str("#REF!"),
                                }
                            }
                            i = rhs_i + 1;
                            continue;
                        }
                        if let (Some((r1, ra1)), Some((r2, ra2))) = (
                            parse_row_only_with_abs(local_start),
                            parse_row_only_with_abs(rhs),
                        ) {
                            if !is_row {
                                for tok in &tokens[i..=rhs_i] {
                                    emit_token(&mut out, tok);
                                }
                            } else {
                                let (s_row, s_abs, e_row, e_abs) = if r1 <= r2 {
                                    (r1, ra1, r2, ra2)
                                } else {
                                    (r2, ra2, r1, ra1)
                                };
                                match splice_axis_interval(
                                    s_row,
                                    e_row,
                                    first,
                                    delete_count,
                                    insert_count,
                                    MAX_ROW,
                                ) {
                                    Some((ns, ne)) => {
                                        if let Some(p) = prefix_opt {
                                            out.push_str(p);
                                        }
                                        if s_abs {
                                            out.push('$');
                                        }
                                        out.push_str(&ns.to_string());
                                        out.push(':');
                                        if e_abs {
                                            out.push('$');
                                        }
                                        out.push_str(&ne.to_string());
                                    }
                                    None => out.push_str("#REF!"),
                                }
                            }
                            i = rhs_i + 1;
                            continue;
                        }
                    }
                }

                // Single cell
                if is_ident && let Ok((coord, col_abs, row_abs)) = parse_a1_with_abs(local_start) {
                    match splice_single_coord(coord, is_row, first, delete_count, insert_count) {
                        Some(nc) => {
                            if let Some(p) = prefix_opt {
                                out.push_str(p);
                            }
                            out.push_str(&format_a1_with_abs(nc.row, nc.col, col_abs, row_abs));
                        }
                        None => out.push_str("#REF!"),
                    }
                    i += 1;
                    continue;
                }
            } else if is_ident && let Some(rhs_i) = unqualified_range_rhs_end(&tokens, i) {
                // Preserve the entire qualified range verbatim so the unqualified right
                // endpoint is not reinterpreted as a reference on `current_sheet`.
                for tok in &tokens[i..=rhs_i] {
                    emit_token(&mut out, tok);
                }
                i = rhs_i + 1;
                continue;
            }
        }

        emit_token(&mut out, &tokens[i]);
        i += 1;
    }

    out
}

/// Rewrites references inside `expr` when a single physical row's cells are spliced horizontally
/// starting at `start_coord` (for `spliceCells`).
pub fn rewrite_formula_on_row_splice_cells(
    expr: &str,
    current_sheet: Option<&str>,
    target_sheet: &str,
    row: u32,
    first_col: u32,
    delete_count: u32,
    insert_count: u32,
) -> String {
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let same_sheet = current_sheet.is_some_and(|s| sheet_names_eq(s, target_sheet));
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;

    while i < tokens.len() {
        if let FormulaToken::Ident(s) = tokens[i] {
            let is_fn = matches!(
                next_non_ws(&tokens, i + 1).map(|(_, t)| t),
                Some(FormulaToken::LParen)
            );
            if !is_fn {
                let (prefix_opt, local_start, applies) = match split_sheet_and_local(s) {
                    Some((sh, loc)) => {
                        let bang = s.rfind('!').expect("bang");
                        let applies = !sh.contains('[') && sheet_names_eq(&sh, target_sheet);
                        (Some(&s[..=bang]), loc, applies)
                    }
                    None => (None, s, same_sheet),
                };

                if applies {
                    if let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, i + 1)
                        && let Some((rhs_i, FormulaToken::Ident(rhs))) =
                            next_non_ws(&tokens, colon_i + 1)
                        && let (Ok((c1, ca1, ra1)), Ok((c2, ca2, ra2))) =
                            (parse_a1_with_abs(local_start), parse_a1_with_abs(rhs))
                    {
                        let r1 = CellRange::from_corners(c1, c2);
                        if r1.start.row == row && r1.end.row == row {
                            match splice_range_coords(
                                r1,
                                false,
                                first_col,
                                delete_count,
                                insert_count,
                            ) {
                                Some(nr) => {
                                    if let Some(p) = prefix_opt {
                                        out.push_str(p);
                                    }
                                    push_range_with_flags(
                                        &mut out,
                                        nr,
                                        (c1, ca1, ra1),
                                        (c2, ca2, ra2),
                                    );
                                }
                                None => out.push_str("#REF!"),
                            }
                        } else {
                            for tok in &tokens[i..=rhs_i] {
                                emit_token(&mut out, tok);
                            }
                        }
                        i = rhs_i + 1;
                        continue;
                    }

                    if let Ok((coord, col_abs, row_abs)) = parse_a1_with_abs(local_start)
                        && coord.row == row
                    {
                        match splice_single_coord(
                            coord,
                            false,
                            first_col,
                            delete_count,
                            insert_count,
                        ) {
                            Some(nc) => {
                                if let Some(p) = prefix_opt {
                                    out.push_str(p);
                                }
                                out.push_str(&format_a1_with_abs(nc.row, nc.col, col_abs, row_abs));
                            }
                            None => out.push_str("#REF!"),
                        }
                        i += 1;
                        continue;
                    }
                } else if let Some(rhs_i) = unqualified_range_rhs_end(&tokens, i) {
                    for tok in &tokens[i..=rhs_i] {
                        emit_token(&mut out, tok);
                    }
                    i = rhs_i + 1;
                    continue;
                }
            }
        }
        emit_token(&mut out, &tokens[i]);
        i += 1;
    }
    out
}

/// Rewrites references inside `expr` pointing into `source_range` on `target_sheet` to follow a
/// `moveRange(source_range, target_top_left)` operation.
pub fn rewrite_formula_on_move_range(
    expr: &str,
    current_sheet: Option<&str>,
    target_sheet: &str,
    source_range: CellRange,
    target_top_left: CellCoord,
) -> String {
    let drow = i64::from(target_top_left.row) - i64::from(source_range.start.row);
    let dcol = i64::from(target_top_left.col) - i64::from(source_range.start.col);
    if drow == 0 && dcol == 0 {
        return expr.to_owned();
    }
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let same_sheet = current_sheet.is_some_and(|s| sheet_names_eq(s, target_sheet));
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;

    while i < tokens.len() {
        if let FormulaToken::Ident(s) = tokens[i] {
            let is_fn = matches!(
                next_non_ws(&tokens, i + 1).map(|(_, t)| t),
                Some(FormulaToken::LParen)
            );
            if !is_fn {
                let (prefix_opt, local_start, applies) = match split_sheet_and_local(s) {
                    Some((sh, loc)) => {
                        let bang = s.rfind('!').expect("bang");
                        let applies = !sh.contains('[') && sheet_names_eq(&sh, target_sheet);
                        (Some(&s[..=bang]), loc, applies)
                    }
                    None => (None, s, same_sheet),
                };

                if applies {
                    // Range reference wholly inside source_range
                    if let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, i + 1)
                        && let Some((rhs_i, FormulaToken::Ident(rhs))) =
                            next_non_ws(&tokens, colon_i + 1)
                        && let (Ok((c1, ca1, ra1)), Ok((c2, ca2, ra2))) =
                            (parse_a1_with_abs(local_start), parse_a1_with_abs(rhs))
                    {
                        let r = CellRange::from_corners(c1, c2);
                        if source_range.contains_range(r) {
                            let nc1 = CellCoord {
                                row: (i64::from(c1.row) + drow) as u32,
                                col: (i64::from(c1.col) + dcol) as u32,
                            };
                            let nc2 = CellCoord {
                                row: (i64::from(c2.row) + drow) as u32,
                                col: (i64::from(c2.col) + dcol) as u32,
                            };
                            if let Some(p) = prefix_opt {
                                out.push_str(p);
                            }
                            out.push_str(&format_a1_with_abs(nc1.row, nc1.col, ca1, ra1));
                            out.push(':');
                            out.push_str(&format_a1_with_abs(nc2.row, nc2.col, ca2, ra2));
                        } else {
                            for tok in &tokens[i..=rhs_i] {
                                emit_token(&mut out, tok);
                            }
                        }
                        i = rhs_i + 1;
                        continue;
                    }

                    // Single cell inside source_range
                    if let Ok((c, ca, ra)) = parse_a1_with_abs(local_start)
                        && source_range.contains(c)
                    {
                        let nc = CellCoord {
                            row: (i64::from(c.row) + drow) as u32,
                            col: (i64::from(c.col) + dcol) as u32,
                        };
                        if let Some(p) = prefix_opt {
                            out.push_str(p);
                        }
                        out.push_str(&format_a1_with_abs(nc.row, nc.col, ca, ra));
                        i += 1;
                        continue;
                    }
                } else if let Some(rhs_i) = unqualified_range_rhs_end(&tokens, i) {
                    for tok in &tokens[i..=rhs_i] {
                        emit_token(&mut out, tok);
                    }
                    i = rhs_i + 1;
                    continue;
                }
            }
        }
        emit_token(&mut out, &tokens[i]);
        i += 1;
    }
    out
}

fn unqualified_range_rhs_end(tokens: &[FormulaToken<'_>], lhs_idx: usize) -> Option<usize> {
    let (colon_i, FormulaToken::Colon) = next_non_ws(tokens, lhs_idx + 1)? else {
        return None;
    };
    let (rhs_i, rhs_tok) = next_non_ws(tokens, colon_i + 1)?;
    let is_unqualified_endpoint = match rhs_tok {
        FormulaToken::Ident(rhs) => split_sheet_and_local(rhs).is_none(),
        FormulaToken::Number(_) => true,
        _ => false,
    };
    is_unqualified_endpoint.then_some(rhs_i)
}

fn splice_single_coord(
    coord: CellCoord,
    is_row: bool,
    first: u32,
    delete_count: u32,
    insert_count: u32,
) -> Option<CellCoord> {
    let val = if is_row { coord.row } else { coord.col };
    let max = if is_row { MAX_ROW } else { MAX_COL };
    let del_end = first.saturating_add(delete_count);
    let new_val = if val < first {
        val
    } else if val < del_end {
        return None;
    } else {
        let shifted = i64::from(val) - i64::from(delete_count) + i64::from(insert_count);
        if shifted < 1 || shifted > i64::from(max) {
            return None;
        }
        shifted as u32
    };
    Some(if is_row {
        CellCoord {
            row: new_val,
            col: coord.col,
        }
    } else {
        CellCoord {
            row: coord.row,
            col: new_val,
        }
    })
}

fn splice_axis_interval(
    s: u32,
    e: u32,
    first: u32,
    delete_count: u32,
    insert_count: u32,
    max: u32,
) -> Option<(u32, u32)> {
    let del_end = first.saturating_add(delete_count);
    if delete_count > 0 && s >= first && e < del_end {
        return None;
    }
    let delta = i64::from(insert_count) - i64::from(delete_count);
    let ns = if s < first {
        i64::from(s)
    } else if s < del_end {
        i64::from(first) + i64::from(insert_count)
    } else {
        i64::from(s) + delta
    };
    let ne = if e < first {
        i64::from(e)
    } else if e < del_end {
        i64::from(first).saturating_sub(1)
    } else {
        i64::from(e) + delta
    };
    if ns < 1 || ne < ns || ne > i64::from(max) {
        return None;
    }
    Some((ns as u32, ne as u32))
}

/// Writes the rewritten range `nr` (normalized corners) and keeps each `$` flag with the row or
/// column it came from, even when the source range names its corners in reverse order.
fn push_range_with_flags(
    out: &mut String,
    nr: CellRange,
    first: (CellCoord, bool, bool),
    second: (CellCoord, bool, bool),
) {
    let (c1, ca1, ra1) = first;
    let (c2, ca2, ra2) = second;
    // When both corners share a row or column, the other axis decides which corner is first, so
    // the flags of one corner stay together.
    let row_first = if c1.row != c2.row {
        c1.row < c2.row
    } else {
        c1.col <= c2.col
    };
    let col_first = if c1.col != c2.col {
        c1.col < c2.col
    } else {
        c1.row <= c2.row
    };
    let (start_col_abs, end_col_abs) = if col_first { (ca1, ca2) } else { (ca2, ca1) };
    let (start_row_abs, end_row_abs) = if row_first { (ra1, ra2) } else { (ra2, ra1) };
    out.push_str(&format_a1_with_abs(
        nr.start.row,
        nr.start.col,
        start_col_abs,
        start_row_abs,
    ));
    out.push(':');
    out.push_str(&format_a1_with_abs(
        nr.end.row,
        nr.end.col,
        end_col_abs,
        end_row_abs,
    ));
}

fn splice_range_coords(
    range: CellRange,
    is_row: bool,
    first: u32,
    delete_count: u32,
    insert_count: u32,
) -> Option<CellRange> {
    let (s, e, max) = if is_row {
        (range.start.row, range.end.row, MAX_ROW)
    } else {
        (range.start.col, range.end.col, MAX_COL)
    };
    let (ns, ne) = splice_axis_interval(s, e, first, delete_count, insert_count, max)?;
    Some(if is_row {
        CellRange {
            start: CellCoord {
                row: ns,
                col: range.start.col,
            },
            end: CellCoord {
                row: ne,
                col: range.end.col,
            },
        }
    } else {
        CellRange {
            start: CellCoord {
                row: range.start.row,
                col: ns,
            },
            end: CellCoord {
                row: range.end.row,
                col: ne,
            },
        }
    })
}
