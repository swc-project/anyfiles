use super::lexer::{FormulaToken, emit_token, next_non_ws, tokenize_formula};
use crate::xlsx::address::{
    MAX_COL, MAX_ROW, col_to_letters, letters_to_col, parse_a1_with_abs, quote_sheet_name,
    sheet_names_eq,
};
use crate::xlsx::error::XlsxResult;

/// Extracts all reference operands from a stored Excel formula in lexical order.
///
/// Preserves exact spelling and duplicates, includes A1 ranges (with `:`), sheet-qualified
/// references (`'O''Brien, West'!$A$1:B2`), structured references, and defined names, while
/// skipping function identifiers, string/error/number/boolean literals, and operators.
pub fn formula_references(expr: &str) -> XlsxResult<Vec<String>> {
    let tokens = tokenize_formula(expr)?;
    let mut out = Vec::new();
    let mut idx = 0;

    while idx < tokens.len() {
        // Combine `Ident : Ident` or `Number : Number` (full-row range like `1:5`) or `Ident : Number`
        match tokens[idx] {
            FormulaToken::Ident(tok) => {
                // Look ahead past whitespace to see if this is a function call (`IDENT(`)
                let next_sig = next_non_ws(&tokens, idx + 1);
                if matches!(next_sig.map(|(_, t)| t), Some(FormulaToken::LParen)) {
                    idx += 1;
                    continue;
                }
                // Check for boolean constant
                if tok.eq_ignore_ascii_case("TRUE") || tok.eq_ignore_ascii_case("FALSE") {
                    idx += 1;
                    continue;
                }
                // Check for `tok:rhs` range operand (e.g. `$A$1:B2`, `'O''Brien, West'!$A$1:B2`, `A:C`, `Sheet1!1:5`)
                let mut combined = tok.to_owned();
                let mut end_idx = idx;
                while let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, end_idx + 1) {
                    if let Some((rhs_i, rhs_tok)) = next_non_ws(&tokens, colon_i + 1) {
                        match rhs_tok {
                            FormulaToken::Ident(r) => {
                                combined.push(':');
                                combined.push_str(r);
                                end_idx = rhs_i;
                                continue;
                            }
                            FormulaToken::Number(r) => {
                                combined.push(':');
                                combined.push_str(r);
                                end_idx = rhs_i;
                                continue;
                            }
                            _ => {}
                        }
                    }
                    break;
                }
                out.push(combined);
                idx = end_idx + 1;
            }
            FormulaToken::Number(num) => {
                // Full-row range like `1:5` (only if immediately followed by `:Number`)
                if let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, idx + 1)
                    && let Some((rhs_i, FormulaToken::Number(rhs))) =
                        next_non_ws(&tokens, colon_i + 1)
                    && num.bytes().all(|b| b.is_ascii_digit())
                    && rhs.bytes().all(|b| b.is_ascii_digit())
                {
                    out.push(format!("{num}:{rhs}"));
                    idx = rhs_i + 1;
                    continue;
                }
                idx += 1;
            }
            _ => idx += 1,
        }
    }

    Ok(out)
}

/// Translates relative A1 coordinates in `expr` by `(drow, dcol)` (for shared formulas & `copyRange`).
///
/// Absolute (`$`) axes remain anchored. Coordinates shifted out of Excel bounds become `#REF!`.
pub fn translate_formula(expr: &str, drow: i64, dcol: i64) -> String {
    if drow == 0 && dcol == 0 {
        return expr.to_owned();
    }
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let mut out = String::with_capacity(expr.len());
    let mut i = 0;
    while i < tokens.len() {
        // Recognize whole-column (`A:C`, `$A:C`, `Sheet1!A:C`) and whole-row
        // (`1:5`, `$1:5`, `Sheet1!1:5`) ranges before handling individual tokens.
        if let Some((colon_i, FormulaToken::Colon)) = next_non_ws(&tokens, i + 1)
            && let Some((rhs_i, rhs_tok)) = next_non_ws(&tokens, colon_i + 1)
            && let Some((lhs_prefix, lhs_local)) = split_range_operand(&tokens[i])
            && let Some((rhs_prefix, rhs_local)) = split_range_operand(rhs_tok)
        {
            if let (Some((c1, abs1)), Some((c2, abs2))) = (
                parse_col_only_with_abs(lhs_local),
                parse_col_only_with_abs(rhs_local),
            ) {
                let nc1 = if abs1 {
                    i64::from(c1)
                } else {
                    i64::from(c1) + dcol
                };
                let nc2 = if abs2 {
                    i64::from(c2)
                } else {
                    i64::from(c2) + dcol
                };
                if nc1 < 1 || nc1 > i64::from(MAX_COL) || nc2 < 1 || nc2 > i64::from(MAX_COL) {
                    out.push_str("#REF!");
                } else {
                    if let Some(p) = lhs_prefix {
                        out.push_str(p);
                    }
                    if abs1 {
                        out.push('$');
                    }
                    out.push_str(&col_to_letters(nc1 as u32));
                    for mid in &tokens[i + 1..rhs_i] {
                        emit_token(&mut out, mid);
                    }
                    if let Some(p) = rhs_prefix {
                        out.push_str(p);
                    }
                    if abs2 {
                        out.push('$');
                    }
                    out.push_str(&col_to_letters(nc2 as u32));
                }
                i = rhs_i + 1;
                continue;
            }
            if let (Some((r1, abs1)), Some((r2, abs2))) = (
                parse_row_only_with_abs(lhs_local),
                parse_row_only_with_abs(rhs_local),
            ) {
                let nr1 = if abs1 {
                    i64::from(r1)
                } else {
                    i64::from(r1) + drow
                };
                let nr2 = if abs2 {
                    i64::from(r2)
                } else {
                    i64::from(r2) + drow
                };
                if nr1 < 1 || nr1 > i64::from(MAX_ROW) || nr2 < 1 || nr2 > i64::from(MAX_ROW) {
                    out.push_str("#REF!");
                } else {
                    if let Some(p) = lhs_prefix {
                        out.push_str(p);
                    }
                    if abs1 {
                        out.push('$');
                    }
                    out.push_str(&nr1.to_string());
                    for mid in &tokens[i + 1..rhs_i] {
                        emit_token(&mut out, mid);
                    }
                    if let Some(p) = rhs_prefix {
                        out.push_str(p);
                    }
                    if abs2 {
                        out.push('$');
                    }
                    out.push_str(&nr2.to_string());
                }
                i = rhs_i + 1;
                continue;
            }
        }

        match &tokens[i] {
            FormulaToken::Ident(s) => {
                let is_fn = matches!(
                    next_non_ws(&tokens, i + 1).map(|(_, t)| t),
                    Some(FormulaToken::LParen)
                );
                if is_fn {
                    out.push_str(s);
                } else {
                    out.push_str(&translate_ident_token(s, drow, dcol));
                }
            }
            other => emit_token(&mut out, other),
        }
        i += 1;
    }
    out
}

fn split_range_operand<'a>(tok: &'a FormulaToken<'a>) -> Option<(Option<&'a str>, &'a str)> {
    match tok {
        FormulaToken::Ident(s) => match split_formula_sheet_prefix(s) {
            Some((prefix, local)) => Some((Some(prefix), local)),
            None => Some((None, s)),
        },
        FormulaToken::Number(s) => Some((None, s)),
        _ => None,
    }
}

pub(super) fn parse_col_only_with_abs(local: &str) -> Option<(u32, bool)> {
    let (rest, abs) = match local.strip_prefix('$') {
        Some(r) => (r, true),
        None => (local, false),
    };
    if rest.is_empty() || rest.len() > 3 || !rest.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let col = letters_to_col(rest).ok()?;
    Some((col, abs))
}

pub(super) fn parse_row_only_with_abs(local: &str) -> Option<(u32, bool)> {
    let (rest, abs) = match local.strip_prefix('$') {
        Some(r) => (r, true),
        None => (local, false),
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row: u32 = rest.parse().ok()?;
    if row == 0 || row > MAX_ROW {
        return None;
    }
    Some((row, abs))
}

fn translate_ident_token(tok: &str, drow: i64, dcol: i64) -> String {
    if let Some((prefix, local)) = split_formula_sheet_prefix(tok) {
        let translated = translate_local_ref(local, drow, dcol);
        if translated == "#REF!" {
            "#REF!".to_owned()
        } else {
            format!("{prefix}{translated}")
        }
    } else {
        translate_local_ref(tok, drow, dcol)
    }
}

fn split_formula_sheet_prefix(tok: &str) -> Option<(&str, &str)> {
    // Handles `'Sheet Name'!A1`, `Sheet1!A1`, `[1]Sheet1!A1`
    let bang = tok.rfind('!')?;
    Some((&tok[..=bang], &tok[bang + 1..]))
}

fn translate_local_ref(local: &str, drow: i64, dcol: i64) -> String {
    // Full-cell A1 reference
    if let Ok((coord, col_abs, row_abs)) = parse_a1_with_abs(local) {
        let new_row = if row_abs {
            i64::from(coord.row)
        } else {
            i64::from(coord.row) + drow
        };
        let new_col = if col_abs {
            i64::from(coord.col)
        } else {
            i64::from(coord.col) + dcol
        };
        if new_row < 1
            || new_row > i64::from(MAX_ROW)
            || new_col < 1
            || new_col > i64::from(MAX_COL)
        {
            return "#REF!".to_owned();
        }
        return format_a1_with_abs(new_row as u32, new_col as u32, col_abs, row_abs);
    }
    // Column-only reference (e.g. `A` or `$A` inside `A:C`) — only translate if col-only and not a word?
    // Safe: only translate column-only tokens when called from range-aware rewriters; here leave names alone.
    local.to_owned()
}

pub(super) fn format_a1_with_abs(row: u32, col: u32, col_abs: bool, row_abs: bool) -> String {
    let mut out = String::new();
    if col_abs {
        out.push('$');
    }
    out.push_str(&col_to_letters(col));
    if row_abs {
        out.push('$');
    }
    out.push_str(&row.to_string());
    out
}

/// Rewrites sheet-qualified references inside `expr` when worksheet `old_name` is renamed to `new_name`.
pub fn rewrite_formula_on_sheet_rename(expr: &str, old_name: &str, new_name: &str) -> String {
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let quoted_new = quote_sheet_name(new_name);
    let mut out = String::with_capacity(expr.len());
    for tok in &tokens {
        match tok {
            FormulaToken::Ident(s) => {
                if let Some((sheet_raw, local)) = split_sheet_and_local(s)
                    && !sheet_raw.contains('[')
                {
                    if let Some((first, last)) = sheet_raw.split_once(':') {
                        // 3D reference: rename each matching endpoint.
                        let first_match = sheet_names_eq(first, old_name);
                        let last_match = sheet_names_eq(last, old_name);
                        if first_match || last_match {
                            let first = if first_match { new_name } else { first };
                            let last = if last_match { new_name } else { last };
                            out.push_str(&quote_3d_sheet_prefix(first, last));
                            out.push('!');
                            out.push_str(local);
                        } else {
                            out.push_str(s);
                        }
                    } else if sheet_names_eq(&sheet_raw, old_name) {
                        out.push_str(&quoted_new);
                        out.push('!');
                        out.push_str(local);
                    } else {
                        out.push_str(s);
                    }
                } else {
                    out.push_str(s);
                }
            }
            FormulaToken::StringLit(s)
            | FormulaToken::ErrorLit(s)
            | FormulaToken::Number(s)
            | FormulaToken::Whitespace(s)
            | FormulaToken::Punct(s) => out.push_str(s),
            FormulaToken::LParen => out.push('('),
            FormulaToken::RParen => out.push(')'),
            FormulaToken::LBrace => out.push('{'),
            FormulaToken::RBrace => out.push('}'),
            FormulaToken::Colon => out.push(':'),
        }
    }
    out
}

/// Builds the sheet prefix of a 3D reference. It uses one pair of quotes around both names when
/// either name needs quoting.
fn quote_3d_sheet_prefix(first: &str, last: &str) -> String {
    if quote_sheet_name(first) == first && quote_sheet_name(last) == last {
        format!("{first}:{last}")
    } else {
        format!(
            "'{}:{}'",
            first.replace('\'', "''"),
            last.replace('\'', "''")
        )
    }
}

/// Returns `true` if `expr` references `sheet_name` (used for sheet deletion safety checks).
pub fn formula_references_sheet(expr: &str, sheet_name: &str) -> bool {
    let Ok(tokens) = tokenize_formula(expr) else {
        return false;
    };
    for tok in tokens {
        if let FormulaToken::Ident(s) = tok
            && let Some((sheet_raw, _)) = split_sheet_and_local(s)
            && !sheet_raw.contains('[')
        {
            if let Some((a, b)) = sheet_raw.split_once(':') {
                if sheet_names_eq(a, sheet_name) || sheet_names_eq(b, sheet_name) {
                    return true;
                }
            } else if sheet_names_eq(&sheet_raw, sheet_name) {
                return true;
            }
        }
    }
    false
}

pub(super) fn split_sheet_and_local(tok: &str) -> Option<(String, &str)> {
    let bang = tok.rfind('!')?;
    let sheet_part = &tok[..bang];
    let local = &tok[bang + 1..];
    if sheet_part.starts_with('\'') && sheet_part.ends_with('\'') && sheet_part.len() >= 2 {
        let inner = &sheet_part[1..sheet_part.len() - 1];
        Some((inner.replace("''", "'"), local))
    } else {
        Some((sheet_part.to_owned(), local))
    }
}
