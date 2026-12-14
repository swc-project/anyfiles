//! Built-in Excel number formats, temporal format detection, and invariant en-US display formatting.

mod numeric;
mod temporal;
#[cfg(test)]
mod tests;

use numeric::format_numeric_section;
use temporal::format_temporal_section;

use crate::xlsx::dates::{DateSystem, TemporalKind};

/// Returns the ECMA-376 Part 1 §18.8.30 built-in format code for `num_fmt_id` in the `en-US` locale.
pub fn builtin_number_format(num_fmt_id: u32) -> Option<&'static str> {
    match num_fmt_id {
        0 => Some("General"),
        1 => Some("0"),
        2 => Some("0.00"),
        3 => Some("#,##0"),
        4 => Some("#,##0.00"),
        9 => Some("0%"),
        10 => Some("0.00%"),
        11 => Some("0.00E+00"),
        12 => Some("# ?/?"),
        13 => Some("# ??/??"),
        14 => Some("mm-dd-yy"),
        15 => Some("d-mmm-yy"),
        16 => Some("d-mmm"),
        17 => Some("mmm-yy"),
        18 => Some("h:mm AM/PM"),
        19 => Some("h:mm:ss AM/PM"),
        20 => Some("h:mm"),
        21 => Some("h:mm:ss"),
        22 => Some("m/d/yy h:mm"),
        37 => Some("#,##0 ;(#,##0)"),
        38 => Some("#,##0 ;[Red](#,##0)"),
        39 => Some("#,##0.00;(#,##0.00)"),
        40 => Some("#,##0.00;[Red](#,##0.00)"),
        45 => Some("mm:ss"),
        46 => Some("[h]:mm:ss"),
        47 => Some("mmss.0"),
        48 => Some("##0.0E+0"),
        49 => Some("@"),
        // Common currency/accounting built-in slots used by Excel
        5 => Some("$#,##0_);($#,##0)"),
        6 => Some("$#,##0_);[Red]($#,##0)"),
        7 => Some("$#,##0.00_);($#,##0.00)"),
        8 => Some("$#,##0.00_);[Red]($#,##0.00)"),
        41 => Some("_(* #,##0_);_(* (#,##0);_(* \"-\"_);_(@_)"),
        42 => Some("_($* #,##0_);_($* (#,##0);_($* \"-\"_);_(@_)"),
        43 => Some("_(* #,##0.00_);_(* (#,##0.00);_(* \"-\"??_);_(@_)"),
        44 => Some("_($* #,##0.00_);_($* (#,##0.00);_($* \"-\"??_);_(@_)"),
        _ => None,
    }
}

/// Returns the built-in format code for display purposes (using `m/d/yyyy` or override for ID 14).
pub fn builtin_display_format(num_fmt_id: u32, date_format_override: Option<&str>) -> Option<&str> {
    if num_fmt_id == 14 {
        return Some(date_format_override.unwrap_or("m/d/yyyy"));
    }
    builtin_number_format(num_fmt_id)
}

/// Default Excel number format mask assigned when writing a native temporal without an explicit format.
pub const fn default_format_for_temporal(kind: TemporalKind) -> &'static str {
    match kind {
        TemporalKind::Date => "yyyy-mm-dd",
        TemporalKind::DateTime => "yyyy-mm-dd hh:mm:ss",
        TemporalKind::Time => "hh:mm:ss",
        TemporalKind::Duration => "[h]:mm:ss",
    }
}

/// Classifies whether an Excel number format ID / format code represents a temporal value,
/// and if so returns its [`TemporalKind`].
///
/// If `extra_date_format` is provided, an exact match against `format_code` forces temporal
/// classification (defaulting to [`TemporalKind::Date`] if tokens don't distinguish time/duration).
pub fn classify_temporal_format(
    num_fmt_id: Option<u32>,
    format_code: Option<&str>,
    extra_date_format: Option<&str>,
) -> Option<TemporalKind> {
    if let Some(code) = format_code {
        if let Some(kind) = classify_format_code(code) {
            return Some(kind);
        }
        if let Some(extra) = extra_date_format
            && code == extra
        {
            return Some(TemporalKind::Date);
        }
        // Only fall back to built-in ID when format_code is absent; if an explicit custom code
        // was present and is NOT a date format, respect the code.
        return None;
    }
    let id = num_fmt_id?;
    match id {
        14..=17 | 27..=31 | 36 | 50..=58 => Some(TemporalKind::Date),
        18..=21 | 32..=35 | 45 | 47 => Some(TemporalKind::Time),
        22 => Some(TemporalKind::DateTime),
        46 => Some(TemporalKind::Duration),
        _ => {
            if let Some(extra) = extra_date_format
                && let Some(builtin) = builtin_number_format(id)
                && builtin == extra
            {
                return Some(TemporalKind::Date);
            }
            None
        }
    }
}

/// Inspects an Excel custom number format code string to determine if it is a temporal format.
pub fn classify_format_code(code: &str) -> Option<TemporalKind> {
    // Inspect the first (positive/general) section.
    let section = split_format_sections(code)
        .into_iter()
        .next()
        .unwrap_or(code);
    let trimmed = section.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("general") || trimmed == "@" {
        return None;
    }

    let bytes = trimmed.as_bytes();
    let mut i = 0;
    let mut has_date = false;
    let mut has_time = false;
    let mut has_duration = false;
    let mut has_m = false;

    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            b'\\' | b'_' | b'*' => {
                i += 1;
                if i < bytes.len() {
                    let ch = trimmed[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch;
                }
            }
            b'[' => {
                let start = i + 1;
                if let Some(end_rel) = trimmed[start..].find(']') {
                    let inside = &trimmed[start..start + end_rel];
                    let lower = inside.to_ascii_lowercase();
                    if lower == "h"
                        || lower == "hh"
                        || lower == "m"
                        || lower == "mm"
                        || lower == "s"
                        || lower == "ss"
                    {
                        has_duration = true;
                    }
                    i = start + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            b'y' | b'Y' | b'd' | b'D' => {
                has_date = true;
                i += 1;
            }
            b'h' | b'H' | b's' | b'S' => {
                has_time = true;
                i += 1;
            }
            b'm' | b'M' => {
                has_m = true;
                i += 1;
            }
            b'a' | b'A' => {
                let rem = &trimmed[i..];
                if starts_with_ignore_ascii_case(rem, "am/pm") {
                    has_time = true;
                    i += 5;
                } else if starts_with_ignore_ascii_case(rem, "a/p") {
                    has_time = true;
                    i += 3;
                } else {
                    i += 1;
                }
            }
            b'g' | b'G' => {
                // `g` / `gg` / `ggg` era marker in Japanese/CJK date formats, avoid `General`.
                if starts_with_ignore_ascii_case(&trimmed[i..], "general") {
                    i += 7;
                } else {
                    has_date = true;
                    i += 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    if has_duration {
        return Some(TemporalKind::Duration);
    }
    if has_date && has_time {
        return Some(TemporalKind::DateTime);
    }
    if has_date {
        return Some(TemporalKind::Date);
    }
    if has_time {
        return Some(TemporalKind::Time);
    }
    if has_m {
        // Standalone `m`/`mm`/`mmm`/`mmmm` without h/s is month (date).
        return Some(TemporalKind::Date);
    }
    None
}

pub(super) fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    // Compare bytes: slicing `s` at `prefix.len()` can split a multi-byte character.
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Splits an Excel number format code into `;`-separated sections, respecting quotes and escapes.
pub fn split_format_sections(code: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let bytes = code.as_bytes();
    let mut start = 0;
    let mut i = 0;
    let mut in_quotes = false;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                in_quotes = !in_quotes;
                i += 1;
            }
            b'\\' | b'_' | b'*' if !in_quotes => {
                i += 1;
                if i < bytes.len() {
                    i += code[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b';' if !in_quotes => {
                sections.push(&code[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    sections.push(&code[start..]);
    sections
}

#[derive(Clone, Copy, Debug)]
enum SectionCondOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Clone, Copy, Debug)]
struct SectionCond {
    op: SectionCondOp,
    val: f64,
}

impl SectionCond {
    fn matches(self, x: f64) -> bool {
        match self.op {
            SectionCondOp::Eq => x == self.val,
            SectionCondOp::Ne => x != self.val,
            SectionCondOp::Lt => x < self.val,
            SectionCondOp::Le => x <= self.val,
            SectionCondOp::Gt => x > self.val,
            SectionCondOp::Ge => x >= self.val,
        }
    }
}

fn extract_section_condition(section: &str) -> Option<SectionCond> {
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                i += 1;
            }
            b'\\' | b'_' | b'*' => {
                i += 2;
            }
            b'[' => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = section[i + 1..i + 1 + end_rel].trim();
                    let (op, rest) = if let Some(r) = inner.strip_prefix(">=") {
                        (Some(SectionCondOp::Ge), r)
                    } else if let Some(r) = inner.strip_prefix("<=") {
                        (Some(SectionCondOp::Le), r)
                    } else if let Some(r) = inner.strip_prefix("<>") {
                        (Some(SectionCondOp::Ne), r)
                    } else if let Some(r) = inner.strip_prefix('>') {
                        (Some(SectionCondOp::Gt), r)
                    } else if let Some(r) = inner.strip_prefix('<') {
                        (Some(SectionCondOp::Lt), r)
                    } else if let Some(r) = inner.strip_prefix('=') {
                        (Some(SectionCondOp::Eq), r)
                    } else {
                        (None, inner)
                    };
                    if let Some(op) = op
                        && let Ok(val) = rest.trim().parse::<f64>()
                    {
                        return Some(SectionCond { op, val });
                    }
                    i = i + 1 + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Formats a numeric value using an Excel number format code in the invariant `en-US` locale.
pub fn format_excel_number(
    value: f64,
    format_code: &str,
    date_system: DateSystem,
    date_format_override: Option<&str>,
) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "#NUM!".to_owned()
        } else {
            "#DIV/0!".to_owned()
        };
    }

    let effective_code = if format_code == "mm-dd-yy" {
        date_format_override.unwrap_or("m/d/yyyy")
    } else {
        format_code
    };

    let sections = split_format_sections(effective_code);
    let conds: Vec<Option<SectionCond>> = sections
        .iter()
        .map(|s| extract_section_condition(s))
        .collect();
    let has_any_cond = conds.iter().any(Option::is_some);

    let (chosen, implicit_sign) = if has_any_cond {
        let mut found = None;
        for (idx, sec) in sections.iter().enumerate() {
            if let Some(c) = conds[idx] {
                if c.matches(value) {
                    found = Some((*sec, false));
                    break;
                }
            } else if idx < 3 {
                // Default fallback section when previous conditional sections didn't match.
                found = Some((*sec, value < 0.0 && idx == 0));
                break;
            }
        }
        found.unwrap_or(("", false))
    } else {
        match sections.len() {
            0 => ("General", value < 0.0),
            1 => (sections[0], value < 0.0),
            2 => {
                if value < 0.0 {
                    (sections[1], false)
                } else {
                    (sections[0], false)
                }
            }
            _ => {
                if value > 0.0 {
                    (sections[0], false)
                } else if value < 0.0 {
                    (sections[1], false)
                } else {
                    (sections[2], false)
                }
            }
        }
    };

    let trimmed = chosen.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if strip_non_rendering_directives(trimmed).eq_ignore_ascii_case("general") {
        let abs_val = if implicit_sign || (!has_any_cond && sections.len() >= 2 && value < 0.0) {
            value.abs()
        } else {
            value
        };
        let rendered = format_general_number(abs_val);
        return if implicit_sign && value < 0.0 {
            format!("-{rendered}")
        } else {
            rendered
        };
    }

    if let Some(kind) = classify_format_code(trimmed) {
        return format_temporal_section(value, trimmed, kind, date_system);
    }

    let abs_val = if implicit_sign || (!has_any_cond && sections.len() >= 2 && value < 0.0) {
        value.abs()
    } else {
        value
    };
    let rendered = format_numeric_section(abs_val, trimmed);
    if implicit_sign && value < 0.0 {
        format!("-{rendered}")
    } else {
        rendered
    }
}

/// Strips bracketed color, locale, and condition directives that do not emit visible text.
fn strip_non_rendering_directives(section: &str) -> String {
    let mut out = String::with_capacity(section.len());
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                out.push_str(&section[start..i]);
            }
            b'\\' => {
                let start = i;
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
                out.push_str(&section[start..i]);
            }
            b'[' => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = &section[i + 1..i + 1 + end_rel];
                    let has_currency_symbol = inner
                        .strip_prefix('$')
                        .map(|rest| !rest.split('-').next().unwrap_or("").is_empty())
                        .unwrap_or(false);
                    if has_currency_symbol {
                        out.push_str(&section[i..=i + 1 + end_rel]);
                    }
                    i = i + 1 + end_rel + 1;
                } else {
                    out.push('[');
                    i += 1;
                }
            }
            _ => {
                let ch = section[i..].chars().next().expect("valid char");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out.trim().to_owned()
}

/// Formats a text value using an Excel number format code (applying section 4 if present).
pub fn format_excel_text(text: &str, format_code: &str) -> String {
    let sections = split_format_sections(format_code);
    let text_sec = if sections.len() >= 4 {
        Some(sections[3])
    } else if sections.len() == 1 && sections[0].contains('@') {
        Some(sections[0])
    } else {
        None
    };
    let Some(sec) = text_sec else {
        return text.to_owned();
    };
    let mut out = String::new();
    let bytes = sec.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'@' => {
                out.push_str(text);
                i += 1;
            }
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    let ch = sec[i..].chars().next().expect("valid char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
                if i < bytes.len() {
                    i += 1;
                }
            }
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    let ch = sec[i..].chars().next().expect("valid char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            b'_' => {
                i += 1;
                if i < bytes.len() {
                    i += sec[i..].chars().next().map_or(1, char::len_utf8);
                }
                out.push(' ');
            }
            b'*' => {
                i += 1;
                if i < bytes.len() {
                    i += sec[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' => {
                if let Some(end) = sec[i + 1..].find(']') {
                    i = i + 1 + end + 1;
                } else {
                    i += 1;
                }
            }
            _ => {
                let ch = sec[i..].chars().next().expect("valid char");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

/// Formats a binary64 value in Excel's `General` format.
pub fn format_general_number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    let abs = value.abs();
    // Excel switches to scientific notation for very small (< 1e-4 or < 1e-9 depending on width)
    // or >= 1e11 numbers. Use shortest round-trip for ordinary numbers within 1e-4..1e11.
    if abs >= 1e11 || (abs > 0.0 && abs < 1e-9) {
        let s = format!("{value:.5E}");
        return normalize_exponent_str(&s);
    }
    // Shortest representation without trailing .0
    let s = format!("{value}");
    if s == "-0" { "0".to_owned() } else { s }
}

fn normalize_exponent_str(s: &str) -> String {
    if let Some((mant, exp)) = s.split_once('E') {
        let mant_clean = if mant.contains('.') {
            mant.trim_end_matches('0').trim_end_matches('.')
        } else {
            mant
        };
        let (sign, digits) = if let Some(d) = exp.strip_prefix('-') {
            ('-', d)
        } else if let Some(d) = exp.strip_prefix('+') {
            ('+', d)
        } else {
            ('+', exp)
        };
        let exp_num: i32 = digits.parse().unwrap_or(0);
        format!("{mant_clean}E{sign}{exp_num:02}")
    } else {
        s.to_owned()
    }
}
