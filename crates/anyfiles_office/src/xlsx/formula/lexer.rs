use crate::xlsx::error::{XlsxError, XlsxResult};

/// A lexical token in an Excel formula expression.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum FormulaToken<'a> {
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

pub(super) fn tokenize_formula(expr: &str) -> XlsxResult<Vec<FormulaToken<'_>>> {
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

pub(super) fn next_non_ws<'a>(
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

pub(super) fn emit_token(out: &mut String, tok: &FormulaToken<'_>) {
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
