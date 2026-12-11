//! Clean-room Excel formula lexer, reference extraction, translation, rewriting,
//! future-function prefix expansion, and dynamic-array function detection.

use crate::xlsx::address::{
    CellCoord, CellRange, MAX_COL, MAX_ROW, col_to_letters, letters_to_col, parse_a1_with_abs,
    quote_sheet_name, sheet_names_eq,
};
use crate::xlsx::error::{XlsxError, XlsxResult};

/// A lexical token in an Excel formula expression.
#[derive(Clone, Debug, Eq, PartialEq)]
enum FormulaToken<'a> {
    /// String literal `"..."` (including quotes).
    StringLit(&'a str),
    /// Error literal such as `#REF!`, `#N/A`, `#DIV/0!`.
    ErrorLit(&'a str),
    /// Numeric literal (including exponent such as `1E+10`).
    Number(&'a str),
    /// Whitespace run.
    Whitespace(&'a str),
    /// Sheet-qualified reference or identifier/range/structured-ref/function name.
    Ident(&'a str),
    /// Opening parenthesis `(`.
    LParen,
    /// Closing parenthesis `)`.
    RParen,
    /// Opening brace `{`.
    LBrace,
    /// Closing brace `}`.
    RBrace,
    /// Colon `:` range operator.
    Colon,
    /// Other operator or punctuation (`+`, `-`, `*`, `/`, `,`, `;`, `=`, `<`, `>`, etc.).
    Punct(&'a str),
}

fn tokenize_formula(expr: &str) -> XlsxResult<Vec<FormulaToken<'_>>> {
    let bytes = expr.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut tokens = Vec::new();
    let mut paren_depth: i32 = 0;
    let mut brace_depth: i32 = 0;

    while i < len {
        let b = bytes[i];
        // Whitespace
        if b.is_ascii_whitespace() {
            let start = i;
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            tokens.push(FormulaToken::Whitespace(&expr[start..i]));
            continue;
        }

        // String literal `"..."` with `""` escaping
        if b == b'"' {
            let start = i;
            i += 1;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'"' {
                    if i + 1 < len && bytes[i + 1] == b'"' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed {
                return Err(XlsxError::value(format!(
                    "unterminated string literal in formula {expr:?}"
                )));
            }
            tokens.push(FormulaToken::StringLit(&expr[start..i]));
            continue;
        }

        // Error literal `#...`
        if b == b'#' {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric()
                    || matches!(bytes[i], b'/' | b'_' | b'!' | b'?' | b'.'))
            {
                let c = bytes[i];
                i += 1;
                if c == b'!' || c == b'?' {
                    break;
                }
            }
            tokens.push(FormulaToken::ErrorLit(&expr[start..i]));
            continue;
        }

        // Quoted sheet prefix `'...'!` (may include `[book]sheet` or 3D `'S1:S2'!`)
        if b == b'\'' {
            let start = i;
            i += 1;
            let mut closed = false;
            while i < len {
                if bytes[i] == b'\'' {
                    if i + 1 < len && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            if !closed || i >= len || bytes[i] != b'!' {
                return Err(XlsxError::value(format!(
                    "unterminated or invalid quoted sheet reference in formula {expr:?}"
                )));
            }
            i += 1; // consume '!'
            // Consume following cell/range/name token after `!`
            i = consume_ref_tail(expr, i)?;
            tokens.push(FormulaToken::Ident(&expr[start..i]));
            continue;
        }

        // External workbook prefix `[1]Sheet!A1` or `[1]!Name`
        if b == b'[' {
            let start = i;
            i = consume_bracketed(expr, i)?;
            // Optionally consume sheet name + `!` + ref tail
            while i < len && is_ident_char(expr, i) {
                i += expr[i..].chars().next().map_or(1, char::len_utf8);
            }
            if i < len && bytes[i] == b'!' {
                i += 1;
                i = consume_ref_tail(expr, i)?;
            }
            tokens.push(FormulaToken::Ident(&expr[start..i]));
            continue;
        }

        // Number literal (including optional decimal and exponent `1E+10`, `2.5e-3`)
        if b.is_ascii_digit() || (b == b'.' && i + 1 < len && bytes[i + 1].is_ascii_digit()) {
            let start = i;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < len && bytes[i] == b'.' {
                i += 1;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < len && matches!(bytes[i], b'e' | b'E') {
                let exp_pos = i;
                i += 1;
                if i < len && matches!(bytes[i], b'+' | b'-') {
                    i += 1;
                }
                let dig_start = i;
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == dig_start {
                    // Not actually an exponent; rewind.
                    i = exp_pos;
                }
            }
            // Note: a row-only range like `1:5` is handled as Number, Colon, Number.
            tokens.push(FormulaToken::Number(&expr[start..i]));
            continue;
        }

        // Identifier, cell reference (`$A$1`), structured reference (`Table1[Col]`), or sheet-qualified ref (`Sheet1!A1`)
        if b == b'$' || b == b'_' || b == b'\\' || is_unicode_alpha(expr, i) {
            let start = i;
            i = consume_ident_or_ref(expr, i)?;
            tokens.push(FormulaToken::Ident(&expr[start..i]));
            continue;
        }

        match b {
            b'(' => {
                paren_depth += 1;
                tokens.push(FormulaToken::LParen);
                i += 1;
            }
            b')' => {
                paren_depth -= 1;
                if paren_depth < 0 {
                    return Err(XlsxError::value(format!(
                        "unmatched closing parenthesis in formula {expr:?}"
                    )));
                }
                tokens.push(FormulaToken::RParen);
                i += 1;
            }
            b'{' => {
                brace_depth += 1;
                tokens.push(FormulaToken::LBrace);
                i += 1;
            }
            b'}' => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return Err(XlsxError::value(format!(
                        "unmatched closing brace in formula {expr:?}"
                    )));
                }
                tokens.push(FormulaToken::RBrace);
                i += 1;
            }
            b':' => {
                tokens.push(FormulaToken::Colon);
                i += 1;
            }
            b'<' if i + 1 < len && matches!(bytes[i + 1], b'=' | b'>') => {
                tokens.push(FormulaToken::Punct(&expr[i..i + 2]));
                i += 2;
            }
            b'>' if i + 1 < len && bytes[i + 1] == b'=' => {
                tokens.push(FormulaToken::Punct(&expr[i..i + 2]));
                i += 2;
            }
            b'+' | b'-' | b'*' | b'/' | b'^' | b'&' | b'=' | b'<' | b'>' | b',' | b';' | b'%'
            | b'@' | b'!' => {
                tokens.push(FormulaToken::Punct(&expr[i..i + 1]));
                i += 1;
            }
            _ => {
                return Err(XlsxError::value(format!(
                    "unexpected character {:?} in formula {expr:?}",
                    expr[i..].chars().next().unwrap_or('?')
                )));
            }
        }
    }

    if paren_depth != 0 {
        return Err(XlsxError::value(format!(
            "unclosed parenthesis in formula {expr:?}"
        )));
    }
    if brace_depth != 0 {
        return Err(XlsxError::value(format!(
            "unclosed brace in formula {expr:?}"
        )));
    }

    Ok(tokens)
}

fn is_unicode_alpha(s: &str, idx: usize) -> bool {
    s[idx..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_')
}

fn is_ident_char(s: &str, idx: usize) -> bool {
    s[idx..]
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$' | '\\' | '?'))
}

fn consume_bracketed(expr: &str, mut i: usize) -> XlsxResult<usize> {
    let bytes = expr.as_bytes();
    let len = bytes.len();
    debug_assert_eq!(bytes[i], b'[');
    let mut depth = 0i32;
    while i < len {
        match bytes[i] {
            b'\'' if i + 1 < len && matches!(bytes[i + 1], b'[' | b']' | b'\'' | b'#') => {
                // Excel structured-reference escape
                i += 2;
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Ok(i);
                }
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    Err(XlsxError::value(format!(
        "unclosed '[' in formula {expr:?}"
    )))
}

fn consume_ref_tail(expr: &str, mut i: usize) -> XlsxResult<usize> {
    let bytes = expr.as_bytes();
    let len = bytes.len();
    // Handle `#REF!` after `!`
    if i < len && bytes[i] == b'#' {
        i += 1;
        while i < len && bytes[i] != b'!' && bytes[i] != b'?' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < len && matches!(bytes[i], b'!' | b'?') {
            i += 1;
        }
        return Ok(i);
    }
    while i < len && is_ident_char(expr, i) {
        i += expr[i..].chars().next().map_or(1, char::len_utf8);
    }
    if i < len && bytes[i] == b'[' {
        i = consume_bracketed(expr, i)?;
    }
    Ok(i)
}

fn consume_ident_or_ref(expr: &str, mut i: usize) -> XlsxResult<usize> {
    let bytes = expr.as_bytes();
    let len = bytes.len();
    while i < len && is_ident_char(expr, i) {
        i += expr[i..].chars().next().map_or(1, char::len_utf8);
    }
    // Structured reference `Table1[...]`
    if i < len && bytes[i] == b'[' {
        i = consume_bracketed(expr, i)?;
        return Ok(i);
    }
    // Sheet-qualified reference `Sheet1!A1` or 3D `Sheet1:Sheet3!A1`
    if i < len && bytes[i] == b'!' {
        i += 1;
        i = consume_ref_tail(expr, i)?;
        return Ok(i);
    }
    // Check for unquoted 3D sheet ref `Sheet1:Sheet3!A1`
    if i < len && bytes[i] == b':' {
        let mut j = i + 1;
        while j < len && is_ident_char(expr, j) {
            j += expr[j..].chars().next().map_or(1, char::len_utf8);
        }
        if j < len && bytes[j] == b'!' {
            i = consume_ref_tail(expr, j + 1)?;
        }
    }
    Ok(i)
}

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

fn next_non_ws<'a>(
    tokens: &'a [FormulaToken<'a>],
    mut i: usize,
) -> Option<(usize, &'a FormulaToken<'a>)> {
    while i < tokens.len() {
        if !matches!(tokens[i], FormulaToken::Whitespace(_)) {
            return Some((i, &tokens[i]));
        }
        i += 1;
    }
    None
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

fn parse_col_only_with_abs(local: &str) -> Option<(u32, bool)> {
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

fn parse_row_only_with_abs(local: &str) -> Option<(u32, bool)> {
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

fn format_a1_with_abs(row: u32, col: u32, col_abs: bool, row_abs: bool) -> String {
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
                    && !sheet_raw.contains(':')
                    && sheet_names_eq(&sheet_raw, old_name)
                {
                    out.push_str(&quoted_new);
                    out.push('!');
                    out.push_str(local);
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

fn split_sheet_and_local(tok: &str) -> Option<(String, &str)> {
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
                                    out.push_str(&format_a1_with_abs(
                                        nr.start.row,
                                        nr.start.col,
                                        ca1,
                                        ra1,
                                    ));
                                    out.push(':');
                                    out.push_str(&format_a1_with_abs(
                                        nr.end.row, nr.end.col, ca2, ra2,
                                    ));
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
                                    out.push_str(&format_a1_with_abs(
                                        nr.start.row,
                                        nr.start.col,
                                        ca1,
                                        ra1,
                                    ));
                                    out.push(':');
                                    out.push_str(&format_a1_with_abs(
                                        nr.end.row, nr.end.col, ca2, ra2,
                                    ));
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

fn emit_token(out: &mut String, tok: &FormulaToken<'_>) {
    match tok {
        FormulaToken::Ident(s)
        | FormulaToken::StringLit(s)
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

/// Future functions requiring `_xlfn._xlws.` prefix per MS-XLSX.
const XLWS_FUTURE_FUNCTIONS: &[&str] = &["FILTER", "SORT", "PY"];

/// Future functions requiring `_xlfn.` prefix per MS-XLSX §2.2.2 / §2.5.198.
const XLFN_FUTURE_FUNCTIONS: &[&str] = &[
    "ACOT",
    "ACOTH",
    "AGGREGATE",
    "ANCHORARRAY",
    "ARABIC",
    "ARRAYTOTEXT",
    "BASE",
    "BETA.DIST",
    "BETA.INV",
    "BINOM.DIST",
    "BINOM.DIST.RANGE",
    "BINOM.INV",
    "BITAND",
    "BITLSHIFT",
    "BITOR",
    "BITRSHIFT",
    "BITXOR",
    "BYCOL",
    "BYROW",
    "CEILING.MATH",
    "CEILING.PRECISE",
    "CHISQ.DIST",
    "CHISQ.DIST.RT",
    "CHISQ.INV",
    "CHISQ.INV.RT",
    "CHISQ.TEST",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "COMBINA",
    "CONCAT",
    "CONFIDENCE.NORM",
    "CONFIDENCE.T",
    "COT",
    "COTH",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "CSC",
    "CSCH",
    "DAYS",
    "DECIMAL",
    "DROP",
    "ENCODEURL",
    "ERF.PRECISE",
    "ERFC.PRECISE",
    "EXPAND",
    "EXPON.DIST",
    "F.DIST",
    "F.DIST.RT",
    "F.INV",
    "F.INV.RT",
    "F.TEST",
    "FIELDVALUE",
    "FILTERXML",
    "FLOOR.MATH",
    "FLOOR.PRECISE",
    "FORECAST.ETS",
    "FORECAST.ETS.CONFINT",
    "FORECAST.ETS.SEASONALITY",
    "FORECAST.ETS.STAT",
    "FORECAST.LINEAR",
    "FORMULATEXT",
    "GAMMA",
    "GAMMA.DIST",
    "GAMMA.INV",
    "GAMMALN.PRECISE",
    "GAUSS",
    "GROUPBY",
    "HSTACK",
    "HYPGEOM.DIST",
    "IFNA",
    "IFS",
    "IMAGE",
    "IMCOSH",
    "IMCOT",
    "IMCSC",
    "IMCSCH",
    "IMSEC",
    "IMSECH",
    "IMSINH",
    "IMTAN",
    "ISFORMULA",
    "ISOMITTED",
    "ISO.CEILING",
    "ISOWEEKNUM",
    "LAMBDA",
    "LET",
    "LOGNORM.DIST",
    "LOGNORM.INV",
    "MAKEARRAY",
    "MAP",
    "MAXIFS",
    "MINIFS",
    "MODE.MULT",
    "MODE.SNGL",
    "MUNIT",
    "NEGBINOM.DIST",
    "NORM.DIST",
    "NORM.INV",
    "NORM.S.DIST",
    "NORM.S.INV",
    "NUMBERVALUE",
    "PDURATION",
    "PERCENTILE.EXC",
    "PERCENTILE.INC",
    "PERCENTOF",
    "PERCENTRANK.EXC",
    "PERCENTRANK.INC",
    "PERMUTATIONA",
    "PHI",
    "PIVOTBY",
    "POISSON.DIST",
    "QUARTILE.EXC",
    "QUARTILE.INC",
    "RANDARRAY",
    "RANK.AVG",
    "RANK.EQ",
    "REDUCE",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "REGEXTEST",
    "RRI",
    "SCAN",
    "SEC",
    "SECH",
    "SEQUENCE",
    "SHEET",
    "SHEETS",
    "SINGLE",
    "SKEW.P",
    "SORTBY",
    "STDEV.P",
    "STDEV.S",
    "STOCKHISTORY",
    "SWITCH",
    "T.DIST",
    "T.DIST.2T",
    "T.DIST.RT",
    "T.INV",
    "T.INV.2T",
    "T.TEST",
    "TAKE",
    "TEXTAFTER",
    "TEXTBEFORE",
    "TEXTJOIN",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "TRIMRANGE",
    "UNICHAR",
    "UNICODE",
    "UNIQUE",
    "VALUETOTEXT",
    "VAR.P",
    "VAR.S",
    "VSTACK",
    "WEBSERVICE",
    "WEIBULL.DIST",
    "WRAPCOLS",
    "WRAPROWS",
    "XLOOKUP",
    "XMATCH",
    "XOR",
    "Z.TEST",
];

/// Dynamic-array-returning Excel functions recognized by `dynamicFunctions: 'detect'`.
const DYNAMIC_ARRAY_FUNCTIONS: &[&str] = &[
    "ANCHORARRAY",
    "BYCOL",
    "BYROW",
    "CHOOSECOLS",
    "CHOOSEROWS",
    "DROP",
    "EXPAND",
    "FILTER",
    "GROUPBY",
    "HSTACK",
    "MAKEARRAY",
    "MAP",
    "MUNIT",
    "PIVOTBY",
    "RANDARRAY",
    "REGEXEXTRACT",
    "REGEXREPLACE",
    "SCAN",
    "SEQUENCE",
    "SORT",
    "SORTBY",
    "STOCKHISTORY",
    "TAKE",
    "TEXTSPLIT",
    "TOCOL",
    "TOROW",
    "UNIQUE",
    "VSTACK",
    "WRAPCOLS",
    "WRAPROWS",
];

/// Returns the required OOXML future-function prefix (`"_xlfn._xlws."` or `"_xlfn."`) for an
/// unqualified Excel function name, if any.
pub fn future_function_prefix(name: &str) -> Option<&'static str> {
    let upper = name.to_ascii_uppercase();
    if upper.starts_with("_XLFN.") || upper.starts_with("_XLWS.") {
        return None;
    }
    if XLWS_FUTURE_FUNCTIONS.contains(&upper.as_str()) {
        return Some("_xlfn._xlws.");
    }
    if XLFN_FUTURE_FUNCTIONS.contains(&upper.as_str()) {
        return Some("_xlfn.");
    }
    None
}

/// Inserts documented OOXML `_xlfn.` / `_xlfn._xlws.` prefixes for future function calls inside
/// `expr` (`futureFunctions: 'expand'`).
///
/// Idempotent and preserves quoted strings, quoted sheet names, structured references,
/// already-qualified names, whitespace, and unrecognized identifiers.
pub fn expand_future_functions(expr: &str) -> String {
    let Ok(tokens) = tokenize_formula(expr) else {
        return expr.to_owned();
    };
    let mut out = String::with_capacity(expr.len() + 16);
    for (idx, tok) in tokens.iter().enumerate() {
        if let FormulaToken::Ident(name) = tok
            && matches!(
                next_non_ws(&tokens, idx + 1).map(|(_, t)| t),
                Some(FormulaToken::LParen)
            )
            && !name.contains('!')
            && !name.contains('[')
            && let Some(prefix) = future_function_prefix(name)
        {
            out.push_str(prefix);
            out.push_str(name);
            continue;
        }
        emit_token(&mut out, tok);
    }
    out
}

/// Returns `true` if `expr` invokes a recognized Excel dynamic-array-returning function
/// outside string literals (`dynamicFunctions: 'detect'`).
pub fn contains_dynamic_function(expr: &str) -> bool {
    let Ok(tokens) = tokenize_formula(expr) else {
        return false;
    };
    for (idx, tok) in tokens.iter().enumerate() {
        if let FormulaToken::Ident(name) = tok
            && matches!(
                next_non_ws(&tokens, idx + 1).map(|(_, t)| t),
                Some(FormulaToken::LParen)
            )
            && !name.contains('!')
            && !name.contains('[')
        {
            let upper = name.to_ascii_uppercase();
            let base = upper
                .strip_prefix("_XLFN._XLWS.")
                .or_else(|| upper.strip_prefix("_XLFN."))
                .or_else(|| upper.strip_prefix("_XLWS."))
                .unwrap_or(&upper);
            if DYNAMIC_ARRAY_FUNCTIONS.contains(&base) {
                return true;
            }
        }
    }
    false
}

/// Unwraps a legacy braced array formula string `{=expression}` when `legacyArrayFormulas: true`.
///
/// Returns `Some(inner_expression)` (without `{=`, `}`) if `s` has the exact form `{=...}`.
pub fn unwrap_legacy_array_formula(s: &str) -> Option<&str> {
    let inner = s.strip_prefix("{=")?.strip_suffix('}')?;
    if inner.is_empty() {
        return None;
    }
    Some(inner)
}

/// Normalizes a column-only range like `A:C` to `$A:$C` or validates it; returns `(c1, c2)`.
pub fn parse_repeat_columns(s: &str) -> XlsxResult<(u32, u32)> {
    let trimmed = s.trim();
    let (a, b) = trimmed.split_once(':').unwrap_or((trimmed, trimmed));
    let c1 = letters_to_col(a.trim_start_matches('$'))?;
    let c2 = letters_to_col(b.trim_start_matches('$'))?;
    Ok((c1.min(c2), c1.max(c2)))
}

/// Parses a repeat-rows string like `1:2` or `$1:$2`; returns `(r1, r2)`.
pub fn parse_repeat_rows(s: &str) -> XlsxResult<(u32, u32)> {
    let trimmed = s.trim();
    let (a, b) = trimmed.split_once(':').unwrap_or((trimmed, trimmed));
    let r1: u32 = a
        .trim_start_matches('$')
        .parse()
        .map_err(|_| XlsxError::value(format!("invalid repeatRows {s:?}")))?;
    let r2: u32 = b
        .trim_start_matches('$')
        .parse()
        .map_err(|_| XlsxError::value(format!("invalid repeatRows {s:?}")))?;
    if r1 == 0 || r1 > MAX_ROW || r2 == 0 || r2 > MAX_ROW {
        return Err(XlsxError::value(format!(
            "repeatRows {s:?} out of Excel bounds"
        )));
    }
    Ok((r1.min(r2), r1.max(r2)))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
