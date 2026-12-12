use super::lexer::{FormulaToken, emit_token, next_non_ws, tokenize_formula};
use crate::xlsx::address::{MAX_ROW, letters_to_col};
use crate::xlsx::error::{XlsxError, XlsxResult};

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
