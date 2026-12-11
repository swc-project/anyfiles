//! Built-in Excel number formats, temporal format detection, and invariant en-US display formatting.

use chrono::{Datelike, NaiveDate, NaiveDateTime};

use crate::xlsx::dates::{
    DateEpochMode, DateSystem, NativeDateValue, PrecisionMode, TemporalKind, is_1900_leap_day,
    serial_to_native_datetime,
};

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

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix)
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

/// Formats a temporal serial according to a date/time/duration format section.
fn format_temporal_section(
    serial: f64,
    section: &str,
    kind: TemporalKind,
    date_system: DateSystem,
) -> String {
    if serial < 0.0 {
        return "###".to_owned();
    }

    // Detect 12-hour clock (`AM/PM` or `A/P`).
    let has_ampm = contains_ampm(section);

    // Tokenize section first so we can determine the displayed precision and disambiguate `m`.
    #[derive(Clone, Debug)]
    enum DTok {
        Lit(String),
        Year(usize),
        MonthOrMin(usize),
        Day(usize),
        Hour(usize),
        Sec(usize),
        SubSec(usize),
        ElapsedH(usize),
        ElapsedM(usize),
        ElapsedS(usize),
        AmPm(bool), // true = AM/PM, false = A/P
    }

    let mut toks: Vec<DTok> = Vec::new();
    let bytes = section.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                let mut lit = String::new();
                while i < bytes.len() && bytes[i] != b'"' {
                    let ch = section[i..].chars().next().expect("char");
                    lit.push(ch);
                    i += ch.len_utf8();
                }
                if i < bytes.len() {
                    i += 1;
                }
                toks.push(DTok::Lit(lit));
            }
            b'\\' => {
                i += 1;
                if i < bytes.len() {
                    let ch = section[i..].chars().next().expect("char");
                    toks.push(DTok::Lit(ch.to_string()));
                    i += ch.len_utf8();
                }
            }
            b'_' => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
                toks.push(DTok::Lit(" ".to_owned()));
            }
            b'*' => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = &section[i + 1..i + 1 + end_rel];
                    let lower = inner.to_ascii_lowercase();
                    if lower.bytes().all(|b| b == b'h') && !lower.is_empty() {
                        toks.push(DTok::ElapsedH(lower.len()));
                    } else if lower.bytes().all(|b| b == b'm') && !lower.is_empty() {
                        toks.push(DTok::ElapsedM(lower.len()));
                    } else if lower.bytes().all(|b| b == b's') && !lower.is_empty() {
                        toks.push(DTok::ElapsedS(lower.len()));
                    }
                    // Ignore color / locale / condition brackets like [$-409], [Red], etc.
                    i = i + 1 + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            b'y' | b'Y' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'y' | b'Y') {
                    i += 1;
                }
                toks.push(DTok::Year(i - start));
            }
            b'm' | b'M' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'm' | b'M') {
                    i += 1;
                }
                toks.push(DTok::MonthOrMin(i - start));
            }
            b'd' | b'D' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'd' | b'D') {
                    i += 1;
                }
                toks.push(DTok::Day(i - start));
            }
            b'h' | b'H' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b'h' | b'H') {
                    i += 1;
                }
                toks.push(DTok::Hour(i - start));
            }
            b's' | b'S' => {
                let start = i;
                while i < bytes.len() && matches!(bytes[i], b's' | b'S') {
                    i += 1;
                }
                toks.push(DTok::Sec(i - start));
            }
            b'.' if i + 1 < bytes.len() && bytes[i + 1] == b'0' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] == b'0' {
                    i += 1;
                }
                toks.push(DTok::SubSec(i - start));
            }
            b'a' | b'A' => {
                let rem = &section[i..];
                if starts_with_ignore_ascii_case(rem, "am/pm") {
                    toks.push(DTok::AmPm(true));
                    i += 5;
                } else if starts_with_ignore_ascii_case(rem, "a/p") {
                    toks.push(DTok::AmPm(false));
                    i += 3;
                } else {
                    toks.push(DTok::Lit(section[i..i + 1].to_owned()));
                    i += 1;
                }
            }
            _ => {
                let ch = section[i..].chars().next().expect("char");
                toks.push(DTok::Lit(ch.to_string()));
                i += ch.len_utf8();
            }
        }
    }

    // Round once at the format's displayed time precision so elapsed and clock fields agree.
    let has_time_tok = toks.iter().any(|t| {
        matches!(
            t,
            DTok::Hour(_)
                | DTok::Sec(_)
                | DTok::SubSec(_)
                | DTok::ElapsedH(_)
                | DTok::ElapsedM(_)
                | DTok::ElapsedS(_)
        )
    });
    let max_subsec_digits = toks
        .iter()
        .filter_map(|t| match t {
            DTok::SubSec(n) => Some(*n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        .min(3);

    let (
        day_serial,
        hour,
        minute,
        second,
        subsec_nanos,
        elapsed_hours,
        elapsed_minutes,
        elapsed_seconds,
    ) = if has_time_tok {
        let ticks_per_sec = 10u64.pow(max_subsec_digits as u32);
        let total_ticks = (serial * 86_400.0 * ticks_per_sec as f64).round() as u64;
        let total_secs = total_ticks / ticks_per_sec;
        let rem_ticks = total_ticks % ticks_per_sec;
        let rem_ms = (rem_ticks * (1000 / ticks_per_sec)) as u32;
        let days = (total_secs / 86_400) as f64;
        let h = ((total_secs / 3600) % 24) as u32;
        let m = ((total_secs / 60) % 60) as u32;
        let s = (total_secs % 60) as u32;
        (
            days,
            h,
            m,
            s,
            rem_ms * 1_000_000,
            (total_secs / 3600) as i64,
            (total_secs / 60) as i64,
            total_secs as i64,
        )
    } else {
        (serial.floor(), 0u32, 0u32, 0u32, 0u32, 0i64, 0i64, 0i64)
    };

    // Handle Excel's fictitious leap day 1900-02-29 (60 <= serial < 61) in 1900 mode.
    let (year, month, day, weekday_num) = if is_1900_leap_day(day_serial, date_system) {
        // 1900-02-29 is Wednesday in Excel's calendar (between Tue Feb 28 and Thu Mar 1).
        (1900i32, 2u32, 29u32, 3u32)
    } else {
        match serial_to_native_datetime(
            day_serial,
            date_system,
            DateEpochMode::Excel,
            PrecisionMode::Millisecond,
            false,
        ) {
            Ok(NativeDateValue::NaiveDateTime(ndt)) => {
                let d = ndt.date();
                (
                    d.year(),
                    d.month(),
                    d.day(),
                    d.weekday().num_days_from_sunday(),
                )
            }
            _ => {
                let _ = kind;
                return "###".to_owned();
            }
        }
    };

    const MONTHS_SHORT: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MONTHS_LONG: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const DAYS_LONG: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];

    let mut out = String::new();
    for idx in 0..toks.len() {
        match &toks[idx] {
            DTok::Lit(s) => out.push_str(s),
            DTok::Year(n) => {
                if *n <= 2 {
                    out.push_str(&format!("{:02}", year.rem_euclid(100)));
                } else {
                    out.push_str(&format!("{year:04}"));
                }
            }
            DTok::MonthOrMin(n) => {
                // In Excel, `m` / `mm` immediately after an hour token or immediately before a
                // second token represents minutes; otherwise month.
                let is_minute = *n <= 2 && {
                    let prev_is_hour = toks[..idx].iter().rev().find_map(|t| match t {
                        DTok::Lit(_) => None,
                        DTok::Hour(_) | DTok::ElapsedH(_) => Some(true),
                        _ => Some(false),
                    });
                    let next_is_sec = toks[idx + 1..].iter().find_map(|t| match t {
                        DTok::Lit(_) => None,
                        DTok::Sec(_) | DTok::ElapsedS(_) => Some(true),
                        _ => Some(false),
                    });
                    prev_is_hour == Some(true) || next_is_sec == Some(true)
                };
                if is_minute {
                    if *n == 1 {
                        out.push_str(&minute.to_string());
                    } else {
                        out.push_str(&format!("{minute:02}"));
                    }
                } else {
                    let mi = (month.saturating_sub(1) as usize).min(11);
                    match *n {
                        1 => out.push_str(&month.to_string()),
                        2 => out.push_str(&format!("{month:02}")),
                        3 => out.push_str(MONTHS_SHORT[mi]),
                        4 => out.push_str(MONTHS_LONG[mi]),
                        _ => out.push_str(&MONTHS_LONG[mi][..1]),
                    }
                }
            }
            DTok::Day(n) => {
                let wi = (weekday_num as usize).min(6);
                match *n {
                    1 => out.push_str(&day.to_string()),
                    2 => out.push_str(&format!("{day:02}")),
                    3 => out.push_str(DAYS_SHORT[wi]),
                    _ => out.push_str(DAYS_LONG[wi]),
                }
            }
            DTok::Hour(n) => {
                let h = if has_ampm {
                    match hour % 12 {
                        0 => 12,
                        other => other,
                    }
                } else {
                    hour
                };
                if *n == 1 {
                    out.push_str(&h.to_string());
                } else {
                    out.push_str(&format!("{h:02}"));
                }
            }
            DTok::Sec(n) => {
                if *n == 1 {
                    out.push_str(&second.to_string());
                } else {
                    out.push_str(&format!("{second:02}"));
                }
            }
            DTok::SubSec(n) => {
                out.push('.');
                let ms = subsec_nanos / 1_000_000;
                let s = format!("{ms:03}");
                for k in 0..*n {
                    out.push(s.as_bytes().get(k).copied().unwrap_or(b'0') as char);
                }
            }
            DTok::ElapsedH(n) => {
                out.push_str(&format!("{elapsed_hours:0width$}", width = *n));
            }
            DTok::ElapsedM(n) => {
                out.push_str(&format!("{elapsed_minutes:0width$}", width = *n));
            }
            DTok::ElapsedS(n) => {
                out.push_str(&format!("{elapsed_seconds:0width$}", width = *n));
            }
            DTok::AmPm(full) => {
                if *full {
                    out.push_str(if hour < 12 { "AM" } else { "PM" });
                } else {
                    out.push_str(if hour < 12 { "A" } else { "P" });
                }
            }
        }
    }
    let _ = (NaiveDate::MIN, NaiveDateTime::MIN);
    out
}

fn contains_ampm(section: &str) -> bool {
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
            b'\\' | b'_' | b'*' => i += 2,
            b'[' => {
                if let Some(end) = section[i + 1..].find(']') {
                    i = i + 1 + end + 1;
                } else {
                    i += 1;
                }
            }
            b'a' | b'A' => {
                let rem = &section[i..];
                if starts_with_ignore_ascii_case(rem, "am/pm")
                    || starts_with_ignore_ascii_case(rem, "a/p")
                {
                    return true;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    false
}

/// Formats a numeric value according to a non-date Excel format section.
fn format_numeric_section(mut value: f64, section: &str) -> String {
    // Strip brackets (colors, conditions, locale) and inspect structure.
    let mut clean = String::new();
    let mut percent_count = 0u32;
    let bytes = section.as_bytes();
    let mut i = 0;
    let mut in_quotes = false;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                in_quotes = !in_quotes;
                clean.push('"');
                i += 1;
            }
            b'\\' if !in_quotes => {
                clean.push('\\');
                i += 1;
                if i < bytes.len() {
                    let ch = section[i..].chars().next().expect("char");
                    clean.push(ch);
                    i += ch.len_utf8();
                }
            }
            b'_' if !in_quotes => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
                clean.push_str("\\ ");
            }
            b'*' if !in_quotes => {
                i += 1;
                if i < bytes.len() {
                    i += section[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            b'[' if !in_quotes => {
                if let Some(end_rel) = section[i + 1..].find(']') {
                    let inner = &section[i + 1..i + 1 + end_rel];
                    // Currency literal inside [$EUR-407]
                    if let Some(rest) = inner.strip_prefix('$') {
                        let sym = rest.split('-').next().unwrap_or("");
                        if !sym.is_empty() {
                            clean.push('"');
                            clean.push_str(sym);
                            clean.push('"');
                        }
                    }
                    i = i + 1 + end_rel + 1;
                } else {
                    i += 1;
                }
            }
            b'%' if !in_quotes => {
                percent_count += 1;
                clean.push('%');
                i += 1;
            }
            _ => {
                let ch = section[i..].chars().next().expect("char");
                clean.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    for _ in 0..percent_count {
        value *= 100.0;
    }

    // Check for fraction format (`/` outside quotes).
    if has_unquoted_char(&clean, b'/') && !has_scientific(&clean) {
        return format_fraction_section(value, &clean);
    }

    // Check for scientific notation (`E+` / `E-` / `e+` / `e-` outside quotes).
    if let Some((mant_fmt, exp_sign_plus, exp_fmt)) = split_scientific(&clean) {
        return format_scientific_section(value, mant_fmt, exp_sign_plus, exp_fmt);
    }

    // Ordinary fixed/integer/currency/percentage format.
    format_fixed_section(value, &clean)
}

fn has_unquoted_char(s: &str, target: u8) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            c if !q && c == target => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

fn has_scientific(s: &str) -> bool {
    split_scientific(s).is_some()
}

fn split_scientific(s: &str) -> Option<(&str, bool, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i + 1 < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'E' | b'e' if !q && matches!(b[i + 1], b'+' | b'-') => {
                return Some((&s[..i], b[i + 1] == b'+', &s[i + 2..]));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn format_scientific_section(
    value: f64,
    mant_fmt: &str,
    always_plus: bool,
    exp_fmt: &str,
) -> String {
    let int_digits = count_placeholders_before_dot(mant_fmt).max(1);
    let frac_digits = count_placeholders_after_dot(mant_fmt);
    let exp_min_digits = count_zero_placeholders(exp_fmt).max(1);

    let (neg, abs) = (value < 0.0, value.abs());
    let (mant, exp) = if abs == 0.0 {
        (0.0, 0i32)
    } else {
        let log10 = abs.log10().floor() as i32;
        // Engineering notation when int_digits > 1 (e.g. ##0.0E+0)
        let e = if int_digits > 1 {
            log10.div_euclid(int_digits as i32) * (int_digits as i32)
        } else {
            log10
        };
        let m = abs / 10f64.powi(e);
        (m, e)
    };

    let sign_prefix = if neg { "-" } else { "" };
    let mant_str = format_fixed_section(mant, mant_fmt);
    let exp_sign = if exp < 0 {
        "-"
    } else if always_plus {
        "+"
    } else {
        ""
    };
    let _ = frac_digits;
    format!(
        "{sign_prefix}{mant_str}E{exp_sign}{:0width$}",
        exp.abs(),
        width = exp_min_digits
    )
}

fn format_fraction_section(value: f64, clean: &str) -> String {
    let neg = value < 0.0;
    let abs = value.abs();
    let slash_pos = clean.find('/').unwrap_or(clean.len());
    let before = &clean[..slash_pos];
    let after = &clean[slash_pos + 1..];

    let fixed_denom = parse_literal_fraction_denominator(after);
    let has_whole = before.contains(' ');

    let whole = if has_whole { abs.floor() as u64 } else { 0 };
    let frac = if has_whole { abs - (whole as f64) } else { abs };

    let (best_num, best_den) = if let Some(d) = fixed_denom {
        let n = (frac * (d as f64)).round() as u64;
        (n, d)
    } else {
        let denom_digits = after
            .bytes()
            .filter(|b| matches!(b, b'?' | b'0' | b'#'))
            .count()
            .clamp(1, 4);
        let max_denom: u64 = 10u64.pow(denom_digits as u32) - 1;

        // Best rational approximation with denominator <= max_denom.
        let mut num = 0u64;
        let mut den = 1u64;
        let mut best_err = frac;
        for d in 1..=max_denom {
            let n = (frac * (d as f64)).round() as u64;
            let err = (frac - (n as f64) / (d as f64)).abs();
            if err + 1e-12 < best_err {
                best_err = err;
                num = n;
                den = d;
                if err < 1e-12 {
                    break;
                }
            }
        }
        (num, den)
    };

    let sign = if neg { "-" } else { "" };
    if has_whole {
        if best_num == 0 {
            format!("{sign}{whole}")
        } else if best_num == best_den {
            format!("{sign}{}", whole + 1)
        } else if whole == 0 {
            format!("{sign}{best_num}/{best_den}")
        } else {
            format!("{sign}{whole} {best_num}/{best_den}")
        }
    } else {
        format!("{sign}{best_num}/{best_den}")
    }
}

fn parse_literal_fraction_denominator(after: &str) -> Option<u64> {
    let b = after.as_bytes();
    let mut i = 0;
    let mut q = false;
    let mut digits = String::new();
    let mut started = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            c if !q && c.is_ascii_digit() => {
                started = true;
                digits.push(c as char);
            }
            _ if !q && started => break,
            _ => {}
        }
        i += 1;
    }
    if digits.bytes().any(|c| matches!(c, b'1'..=b'9')) {
        digits.parse::<u64>().ok().filter(|&d| d > 0)
    } else {
        None
    }
}

fn format_fixed_section(value: f64, clean: &str) -> String {
    // Parse prefix literals, numeric template, and suffix literals.
    let mut first_num: Option<usize> = None;
    let mut last_num: Option<usize> = None;
    let b = clean.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'0' | b'#' | b'?' | b'.' if !q => {
                if first_num.is_none() {
                    first_num = Some(i);
                }
                last_num = Some(i);
            }
            _ => {}
        }
        i += 1;
    }

    let Some(start) = first_num else {
        // Pure literal section (e.g. `"-"`)
        return render_format_literals(clean);
    };
    let mut end = last_num.expect("last_num") + 1;
    // Consume trailing scaling commas immediately after numeric placeholders.
    let mut scale_commas = 0u32;
    while end < b.len() && b[end] == b',' {
        scale_commas += 1;
        end += 1;
    }

    let prefix = render_format_literals(&clean[..start]);
    let num_part = &clean[start..end - scale_commas as usize];
    let suffix = render_format_literals(&clean[end..]);

    let scaled = if scale_commas > 0 {
        value / 1000f64.powi(scale_commas as i32)
    } else {
        value
    };

    let (int_tpl, frac_tpl) = split_unquoted_dot(num_part);
    let (int_tokens, has_grouping) = parse_num_template(int_tpl);
    let (frac_tokens, _) = frac_tpl
        .map(parse_num_template)
        .unwrap_or_else(|| (Vec::new(), false));

    let min_int_zeros = int_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(b'0')))
        .count();
    let frac_places = frac_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(_)))
        .count();
    let min_frac_zeros = frac_tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(b'0')))
        .count();

    let neg = scaled < 0.0;
    let abs = scaled.abs();
    let (raw_int, raw_frac) = round_half_away_from_zero_decimal(abs, frac_places);

    let int_has_literals = int_tokens
        .iter()
        .any(|t| matches!(t, NumTemplateToken::Literal(_)));
    let int_formatted = if int_has_literals {
        let digits = if raw_int == "0" && min_int_zeros == 0 {
            ""
        } else {
            raw_int.as_str()
        };
        render_int_template(&int_tokens, digits)
    } else {
        // Integer part with zero padding and optional thousands grouping.
        let int_digits = if raw_int == "0" && min_int_zeros == 0 {
            String::new()
        } else if raw_int.len() < min_int_zeros {
            format!("{}{raw_int}", "0".repeat(min_int_zeros - raw_int.len()))
        } else {
            raw_int
        };

        if has_grouping && int_digits.len() > 3 {
            insert_thousands_commas(&int_digits)
        } else {
            int_digits
        }
    };

    // Fractional part respecting trailing `#` vs `0` vs `?` and any internal literals.
    let mut out = String::new();
    if neg && !prefix.starts_with('-') {
        out.push('-');
    }
    out.push_str(&prefix);
    out.push_str(&int_formatted);

    if frac_tpl.is_some() {
        let frac_has_literals = frac_tokens
            .iter()
            .any(|t| matches!(t, NumTemplateToken::Literal(_)));
        if frac_has_literals {
            let frac_str = render_frac_template(&frac_tokens, &raw_frac);
            if !frac_str.is_empty() || min_frac_zeros > 0 {
                out.push('.');
                out.push_str(&frac_str);
            }
        } else {
            let mut frac_chars: Vec<char> = raw_frac.chars().collect();
            while frac_chars.len() > min_frac_zeros && frac_chars.last() == Some(&'0') {
                frac_chars.pop();
            }
            let frac_str: String = frac_chars.into_iter().collect();
            if !frac_str.is_empty() || min_frac_zeros > 0 {
                out.push('.');
                out.push_str(&frac_str);
            }
        }
    }
    out.push_str(&suffix);
    out
}

enum NumTemplateToken {
    Placeholder(u8),
    Literal(char),
}

fn split_unquoted_dot(s: &str) -> (&str, Option<&str>) {
    let b = s.as_bytes();
    let mut i = 0;
    let mut q = false;
    while i < b.len() {
        match b[i] {
            b'"' => q = !q,
            b'\\' if !q => i += 1,
            b'.' if !q => return (&s[..i], Some(&s[i + 1..])),
            _ => {}
        }
        i += 1;
    }
    (s, None)
}

fn parse_num_template(s: &str) -> (Vec<NumTemplateToken>, bool) {
    let mut tokens = Vec::new();
    let mut has_grouping = false;
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    let ch = s[i..].chars().next().expect("char");
                    tokens.push(NumTemplateToken::Literal(ch));
                    i += ch.len_utf8();
                }
                if i < b.len() {
                    i += 1;
                }
            }
            b'\\' => {
                i += 1;
                if i < b.len() {
                    let ch = s[i..].chars().next().expect("char");
                    tokens.push(NumTemplateToken::Literal(ch));
                    i += ch.len_utf8();
                }
            }
            b'0' | b'#' | b'?' => {
                tokens.push(NumTemplateToken::Placeholder(b[i]));
                i += 1;
            }
            b',' => {
                has_grouping = true;
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next().expect("char");
                tokens.push(NumTemplateToken::Literal(ch));
                i += ch.len_utf8();
            }
        }
    }
    (tokens, has_grouping)
}

fn render_int_template(tokens: &[NumTemplateToken], digits: &str) -> String {
    let placeholder_count = tokens
        .iter()
        .filter(|t| matches!(t, NumTemplateToken::Placeholder(_)))
        .count();
    let digit_bytes = digits.as_bytes();
    let mut out = String::with_capacity(tokens.len() + digit_bytes.len());
    let mut p_idx = 0usize;
    for tok in tokens {
        match *tok {
            NumTemplateToken::Literal(ch) => out.push(ch),
            NumTemplateToken::Placeholder(ph) => {
                let pos_from_right = placeholder_count - 1 - p_idx;
                if p_idx == 0 && digit_bytes.len() > placeholder_count {
                    let overflow_end = digit_bytes.len() - placeholder_count + 1;
                    for &d in &digit_bytes[..overflow_end] {
                        out.push(d as char);
                    }
                } else if digit_bytes.len() > pos_from_right {
                    out.push(digit_bytes[digit_bytes.len() - 1 - pos_from_right] as char);
                } else {
                    match ph {
                        b'0' => out.push('0'),
                        b'?' => out.push(' '),
                        _ => {}
                    }
                }
                p_idx += 1;
            }
        }
    }
    out
}

fn render_frac_template(tokens: &[NumTemplateToken], raw_frac: &str) -> String {
    let frac_bytes = raw_frac.as_bytes();
    // Index of last significant (non-zero) fractional digit for `#` trimming.
    let last_nonzero = frac_bytes.iter().rposition(|&d| d != b'0');
    let mut out = String::with_capacity(tokens.len());
    let mut p_idx = 0usize;
    for tok in tokens {
        match *tok {
            NumTemplateToken::Literal(ch) => out.push(ch),
            NumTemplateToken::Placeholder(ph) => {
                let digit = frac_bytes.get(p_idx).copied().unwrap_or(b'0');
                let past_significant = last_nonzero.is_none_or(|last| p_idx > last);
                if !past_significant || ph == b'0' {
                    out.push(digit as char);
                } else if ph == b'?' {
                    out.push(' ');
                }
                p_idx += 1;
            }
        }
    }
    out
}

fn insert_thousands_commas(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn render_format_literals(s: &str) -> String {
    let mut out = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    let ch = s[i..].chars().next().expect("char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
                if i < b.len() {
                    i += 1;
                }
            }
            b'\\' => {
                i += 1;
                if i < b.len() {
                    let ch = s[i..].chars().next().expect("char");
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
            _ => {
                let ch = s[i..].chars().next().expect("char");
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn count_placeholders_before_dot(s: &str) -> usize {
    let before = s.split('.').next().unwrap_or(s);
    before
        .bytes()
        .filter(|b| matches!(b, b'0' | b'#' | b'?'))
        .count()
}

fn count_placeholders_after_dot(s: &str) -> usize {
    s.split_once('.').map_or(0, |(_, after)| {
        after
            .bytes()
            .filter(|b| matches!(b, b'0' | b'#' | b'?'))
            .count()
    })
}

fn round_half_away_from_zero_decimal(abs: f64, frac_places: usize) -> (String, String) {
    if !abs.is_finite() || abs == 0.0 {
        return ("0".to_owned(), "0".repeat(frac_places));
    }
    // `f64::to_string()` uses shortest round-trip decimal formatting without scientific notation.
    let s = abs.to_string();
    let (int_part, frac_part) = match s.split_once('.') {
        Some((ip, fp)) => (ip, fp),
        None => (s.as_str(), ""),
    };
    let mut digits: Vec<u8> = Vec::with_capacity(int_part.len() + frac_places + 1);
    digits.extend_from_slice(int_part.as_bytes());
    let frac_bytes = frac_part.as_bytes();
    let take = frac_bytes.len().min(frac_places);
    digits.extend_from_slice(&frac_bytes[..take]);
    if take < frac_places {
        digits.resize(digits.len() + (frac_places - take), b'0');
    }
    let round_up = frac_bytes.get(frac_places).is_some_and(|&d| d >= b'5');
    let mut int_len = int_part.len();
    if round_up {
        let mut carry = true;
        for d in digits.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == b'9' {
                *d = b'0';
            } else {
                *d += 1;
                carry = false;
            }
        }
        if carry {
            digits.insert(0, b'1');
            int_len += 1;
        }
    }
    let raw_int = String::from_utf8(digits[..int_len].to_vec()).expect("ascii digits");
    let raw_frac = String::from_utf8(digits[int_len..].to_vec()).expect("ascii digits");
    (raw_int, raw_frac)
}

fn count_zero_placeholders(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'0').count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_uses_excel_half_away_from_zero_rounding() {
        assert_eq!(
            format_excel_number(2.5, "0", DateSystem::Epoch1900, None),
            "3"
        );
        assert_eq!(
            format_excel_number(-2.5, "0", DateSystem::Epoch1900, None),
            "-3"
        );
        assert_eq!(
            format_excel_number(1.25, "0.0", DateSystem::Epoch1900, None),
            "1.3"
        );
        assert_eq!(
            format_excel_number(1.005, "0.00", DateSystem::Epoch1900, None),
            "1.01"
        );
        assert_eq!(
            format_excel_number(9.95, "0.0", DateSystem::Epoch1900, None),
            "10.0"
        );
        assert_eq!(
            format_excel_number(0.125, "0.0%", DateSystem::Epoch1900, None),
            "12.5%"
        );
        assert_eq!(
            format_excel_number(0.025, "0%", DateSystem::Epoch1900, None),
            "3%"
        );
    }

    #[test]
    fn fraction_honors_literal_denominators() {
        assert_eq!(
            format_excel_number(0.5, "# ?/8", DateSystem::Epoch1900, None),
            "4/8"
        );
        assert_eq!(
            format_excel_number(0.3, "# ?/8", DateSystem::Epoch1900, None),
            "2/8"
        );
        assert_eq!(
            format_excel_number(1.5, "# ?/10", DateSystem::Epoch1900, None),
            "1 5/10"
        );
        assert_eq!(
            format_excel_number(0.5, "# ?/?", DateSystem::Epoch1900, None),
            "1/2"
        );
    }

    #[test]
    fn fixed_point_preserves_internal_literals_between_placeholders() {
        assert_eq!(
            format_excel_number(123456789.0, "000-00-0000", DateSystem::Epoch1900, None),
            "123-45-6789"
        );
        assert_eq!(
            format_excel_number(42.0, "000-00-0000", DateSystem::Epoch1900, None),
            "000-00-0042"
        );
        assert_eq!(
            format_excel_number(5551234567.0, "(000) 000-0000", DateSystem::Epoch1900, None),
            "(555) 123-4567"
        );
        assert_eq!(
            format_excel_number(12345.0, "00-00", DateSystem::Epoch1900, None),
            "123-45"
        );
        assert_eq!(
            format_excel_number(1234.5, "#,##0.00", DateSystem::Epoch1900, None),
            "1,234.50"
        );
    }

    #[test]
    fn elapsed_and_clock_fields_use_consistent_rounding() {
        assert_eq!(
            format_excel_number(3599.6 / 86_400.0, "[h]:mm:ss", DateSystem::Epoch1900, None),
            "1:00:00"
        );
        assert_eq!(
            format_excel_number(
                3599.6 / 86_400.0,
                "[h]:mm:ss.0",
                DateSystem::Epoch1900,
                None
            ),
            "0:59:59.6"
        );
        assert_eq!(
            format_excel_number(
                3599.96 / 86_400.0,
                "[h]:mm:ss.0",
                DateSystem::Epoch1900,
                None
            ),
            "1:00:00.0"
        );
        assert_eq!(
            format_excel_number(59.6 / 86_400.0, "[m]:ss", DateSystem::Epoch1900, None),
            "1:00"
        );
    }

    #[test]
    fn general_section_recognized_after_stripping_directives() {
        assert_eq!(
            format_excel_number(123.0, "[Red]General", DateSystem::Epoch1900, None),
            "123"
        );
        assert_eq!(
            format_excel_number(-123.0, "[Red]General", DateSystem::Epoch1900, None),
            "-123"
        );
        assert_eq!(
            format_excel_number(123.0, "[>=100]General;0", DateSystem::Epoch1900, None),
            "123"
        );
        assert_eq!(
            format_excel_number(-123.0, "0;[Red]General", DateSystem::Epoch1900, None),
            "123"
        );
    }
}
