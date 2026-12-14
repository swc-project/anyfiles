//! Excel worksheet coordinates, A1 ranges, sheet name validation, and quoting.

use std::fmt;

use crate::xlsx::error::{XlsxError, XlsxResult};

/// Maximum valid 1-based worksheet row number in Excel (`1,048,576`).
pub const MAX_ROW: u32 = 1_048_576;
/// Maximum valid 1-based worksheet column number in Excel (`16,384`, column `XFD`).
pub const MAX_COL: u32 = 16_384;
/// Maximum cell text length in Excel (`32,767` characters).
pub const MAX_CELL_TEXT: usize = 32_767;
/// Maximum Excel worksheet tab name length (`31` UTF-16 code units).
pub const MAX_SHEET_NAME_LEN: usize = 31;

/// Returns the `max` of a page break without an explicit last coordinate.
///
/// The value is the zero-based last index along the axis that the break crosses: the last
/// column for `rowBreaks` and the last row for `colBreaks`.
pub(crate) fn default_page_break_max(tag: &str) -> u32 {
    if tag == "colBreaks" {
        MAX_ROW - 1
    } else {
        MAX_COL - 1
    }
}

/// One-based worksheet cell coordinate `(row, col)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct CellCoord {
    /// One-based row number (`1..=1_048_576`).
    pub row: u32,
    /// One-based column number (`1..=16_384`).
    pub col: u32,
}

impl CellCoord {
    /// Creates and validates a 1-based cell coordinate.
    pub fn new(row: u32, col: u32) -> XlsxResult<Self> {
        if row == 0 || row > MAX_ROW {
            return Err(XlsxError::value(format!(
                "row {row} is out of Excel bounds (1..={MAX_ROW})"
            )));
        }
        if col == 0 || col > MAX_COL {
            return Err(XlsxError::value(format!(
                "column {col} is out of Excel bounds (1..={MAX_COL})"
            )));
        }
        Ok(Self { row, col })
    }

    /// Parses an A1 cell coordinate (without a sheet prefix). Optional `$` anchors are accepted.
    pub fn parse_a1(s: &str) -> XlsxResult<Self> {
        let (coord, _, _) = parse_a1_with_abs(s)?;
        Ok(coord)
    }

    /// Formats this coordinate in canonical unanchored A1 notation (e.g. `"B12"`).
    pub fn to_a1(self) -> String {
        let mut out = col_to_letters(self.col);
        out.push_str(&self.row.to_string());
        out
    }

    /// Formats this coordinate in absolute A1 notation (e.g. `"$B$12"`).
    pub fn to_a1_abs(self) -> String {
        format!("${}${}", col_to_letters(self.col), self.row)
    }
}

impl fmt::Display for CellCoord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_a1())
    }
}

/// Parses an A1 coordinate returning `(coord, col_abs, row_abs)`.
pub fn parse_a1_with_abs(s: &str) -> XlsxResult<(CellCoord, bool, bool)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return Err(XlsxError::value("empty cell address"));
    }
    let mut i = 0;
    let col_abs = if bytes[i] == b'$' {
        i += 1;
        true
    } else {
        false
    };
    let col_start = i;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == col_start || i - col_start > 3 {
        return Err(XlsxError::value(format!("invalid A1 cell address {s:?}")));
    }
    let col = letters_to_col(&s[col_start..i])?;
    let row_abs = if i < bytes.len() && bytes[i] == b'$' {
        i += 1;
        true
    } else {
        false
    };
    let row_start = i;
    if row_start >= bytes.len() || bytes[row_start] == b'0' {
        return Err(XlsxError::value(format!("invalid A1 cell address {s:?}")));
    }
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i != bytes.len() || i == row_start {
        return Err(XlsxError::value(format!("invalid A1 cell address {s:?}")));
    }
    let row: u32 = s[row_start..i]
        .parse()
        .map_err(|_| XlsxError::value(format!("invalid A1 cell address {s:?}")))?;
    let coord = CellCoord::new(row, col)?;
    Ok((coord, col_abs, row_abs))
}

/// Converts a 1-based column index (`1..=16_384`) to Excel column letters (`A`..`XFD`).
pub fn col_to_letters(mut col: u32) -> String {
    debug_assert!((1..=MAX_COL).contains(&col));
    let mut buf = [0u8; 4];
    let mut len = 0;
    while col > 0 {
        col -= 1;
        buf[len] = b'A' + (col % 26) as u8;
        col /= 26;
        len += 1;
    }
    buf[..len].reverse();
    String::from_utf8(buf[..len].to_vec()).expect("ASCII letters")
}

/// Converts Excel column letters (`A`..`XFD`, case-insensitive) to a 1-based column index.
pub fn letters_to_col(s: &str) -> XlsxResult<u32> {
    if s.is_empty() || s.len() > 3 {
        return Err(XlsxError::value(format!("invalid column letters {s:?}")));
    }
    let mut col: u32 = 0;
    for b in s.bytes() {
        let upper = b.to_ascii_uppercase();
        if !upper.is_ascii_uppercase() {
            return Err(XlsxError::value(format!("invalid column letters {s:?}")));
        }
        col = col * 26 + u32::from(upper - b'A') + 1;
    }
    if col == 0 || col > MAX_COL {
        return Err(XlsxError::value(format!(
            "column {s:?} exceeds Excel maximum XFD"
        )));
    }
    Ok(col)
}

/// Inclusive rectangular worksheet cell range (`start <= end` on both axes).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct CellRange {
    /// Top-left inclusive coordinate.
    pub start: CellCoord,
    /// Bottom-right inclusive coordinate.
    pub end: CellCoord,
}

impl CellRange {
    /// Creates a normalized inclusive range from two corners.
    pub fn from_corners(a: CellCoord, b: CellCoord) -> Self {
        Self {
            start: CellCoord {
                row: a.row.min(b.row),
                col: a.col.min(b.col),
            },
            end: CellCoord {
                row: a.row.max(b.row),
                col: a.col.max(b.col),
            },
        }
    }

    /// Creates a single-cell range.
    pub const fn single(c: CellCoord) -> Self {
        Self { start: c, end: c }
    }

    /// Parses a sheet-local A1 range (`"A1"`, `"A1:C5"`, `"$B$2:$D$4"`, `"A:C"`, `"2:10"`).
    pub fn parse_a1(s: &str) -> XlsxResult<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty() || trimmed.contains('!') {
            return Err(XlsxError::value(format!("invalid A1 range {s:?}")));
        }
        if let Some((left, right)) = trimmed.split_once(':') {
            if right.contains(':') {
                return Err(XlsxError::value(format!("invalid A1 range {s:?}")));
            }
            // Full-column range like A:C or $A:$C
            if is_col_only(left) && is_col_only(right) {
                let c1 = letters_to_col(left.trim_start_matches('$'))?;
                let c2 = letters_to_col(right.trim_start_matches('$'))?;
                return Ok(Self::from_corners(
                    CellCoord::new(1, c1)?,
                    CellCoord::new(MAX_ROW, c2)?,
                ));
            }
            // Full-row range like 1:5 or $1:$5
            if is_row_only(left) && is_row_only(right) {
                let r1 = parse_row_num(left.trim_start_matches('$'))?;
                let r2 = parse_row_num(right.trim_start_matches('$'))?;
                return Ok(Self::from_corners(
                    CellCoord::new(r1, 1)?,
                    CellCoord::new(r2, MAX_COL)?,
                ));
            }
            let a = CellCoord::parse_a1(left)?;
            let b = CellCoord::parse_a1(right)?;
            Ok(Self::from_corners(a, b))
        } else {
            let a = CellCoord::parse_a1(trimmed)?;
            Ok(Self::single(a))
        }
    }

    /// Parses a space-separated `sqref` list of one or more A1 ranges.
    pub fn parse_sqref(s: &str) -> XlsxResult<Vec<Self>> {
        let mut out = Vec::new();
        for token in s.split_whitespace() {
            out.push(Self::parse_a1(token)?);
        }
        if out.is_empty() {
            return Err(XlsxError::value("range list cannot be empty"));
        }
        Ok(out)
    }

    /// Formats a space-separated `sqref` string.
    pub fn format_sqref(ranges: &[Self]) -> String {
        ranges.iter().map(Self::to_a1).collect::<Vec<_>>().join(" ")
    }

    /// Formats as `"A1"` when single-cell or `"A1:C5"` when multi-cell.
    pub fn to_a1(&self) -> String {
        if self.start == self.end {
            self.start.to_a1()
        } else {
            format!("{}:{}", self.start.to_a1(), self.end.to_a1())
        }
    }

    /// Formats as `"A1:A1"` or `"A1:C5"` (always two endpoints).
    pub fn to_a1_pair(&self) -> String {
        format!("{}:{}", self.start.to_a1(), self.end.to_a1())
    }

    /// Formats as absolute `"$A$1:$C$5"` (or `"$A$1"` for single cell).
    pub fn to_a1_abs(&self) -> String {
        if self.start == self.end {
            self.start.to_a1_abs()
        } else {
            format!("{}:{}", self.start.to_a1_abs(), self.end.to_a1_abs())
        }
    }

    /// Returns the number of rows spanned.
    pub const fn height(&self) -> u32 {
        self.end.row - self.start.row + 1
    }

    /// Returns the number of columns spanned.
    pub const fn width(&self) -> u32 {
        self.end.col - self.start.col + 1
    }

    /// Returns `true` if `coord` lies within this range.
    pub const fn contains(&self, coord: CellCoord) -> bool {
        coord.row >= self.start.row
            && coord.row <= self.end.row
            && coord.col >= self.start.col
            && coord.col <= self.end.col
    }

    /// Returns `true` if `other` is completely contained within `self`.
    pub const fn contains_range(&self, other: Self) -> bool {
        other.start.row >= self.start.row
            && other.end.row <= self.end.row
            && other.start.col >= self.start.col
            && other.end.col <= self.end.col
    }

    /// Returns `true` if `self` and `other` share at least one cell.
    pub const fn intersects(&self, other: Self) -> bool {
        self.start.row <= other.end.row
            && self.end.row >= other.start.row
            && self.start.col <= other.end.col
            && self.end.col >= other.start.col
    }

    /// Returns the intersection rectangle if `self` and `other` overlap.
    pub fn intersection(&self, other: Self) -> Option<Self> {
        if !self.intersects(other) {
            return None;
        }
        Some(Self {
            start: CellCoord {
                row: self.start.row.max(other.start.row),
                col: self.start.col.max(other.start.col),
            },
            end: CellCoord {
                row: self.end.row.min(other.end.row),
                col: self.end.col.min(other.end.col),
            },
        })
    }

    /// Returns the smallest bounding rectangle covering both `self` and `other`.
    pub fn union(&self, other: Self) -> Self {
        Self {
            start: CellCoord {
                row: self.start.row.min(other.start.row),
                col: self.start.col.min(other.start.col),
            },
            end: CellCoord {
                row: self.end.row.max(other.end.row),
                col: self.end.col.max(other.end.col),
            },
        }
    }

    /// Expands this range to include `coord`.
    pub fn include(&mut self, coord: CellCoord) {
        self.start.row = self.start.row.min(coord.row);
        self.start.col = self.start.col.min(coord.col);
        self.end.row = self.end.row.max(coord.row);
        self.end.col = self.end.col.max(coord.col);
    }
}

impl fmt::Display for CellRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_a1())
    }
}

fn is_col_only(s: &str) -> bool {
    let s = s.strip_prefix('$').unwrap_or(s);
    !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_row_only(s: &str) -> bool {
    let s = s.strip_prefix('$').unwrap_or(s);
    !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_row_num(s: &str) -> XlsxResult<u32> {
    let r: u32 = s
        .parse()
        .map_err(|_| XlsxError::value(format!("invalid row number {s:?}")))?;
    if r == 0 || r > MAX_ROW {
        return Err(XlsxError::value(format!(
            "row {r} is out of Excel bounds (1..={MAX_ROW})"
        )));
    }
    Ok(r)
}

/// Validates an Excel worksheet or chartsheet tab name.
///
/// Rules: non-empty, at most 31 UTF-16 code units, must not contain `\ / ? * [ ] :`,
/// and must not begin or end with `'`.
pub fn validate_sheet_name(name: &str) -> XlsxResult<()> {
    if name.is_empty() {
        return Err(XlsxError::value("sheet name cannot be empty"));
    }
    let utf16_len: usize = name.chars().map(char::len_utf16).sum();
    if utf16_len > MAX_SHEET_NAME_LEN {
        return Err(XlsxError::value(format!(
            "sheet name {name:?} exceeds Excel's 31-character limit"
        )));
    }
    if name.starts_with('\'') || name.ends_with('\'') {
        return Err(XlsxError::value(format!(
            "sheet name {name:?} cannot start or end with an apostrophe"
        )));
    }
    for ch in name.chars() {
        if matches!(ch, '\\' | '/' | '?' | '*' | '[' | ']' | ':') {
            return Err(XlsxError::value(format!(
                "sheet name {name:?} contains invalid character {ch:?}"
            )));
        }
    }
    Ok(())
}

/// Case-insensitive Excel tab name comparison.
pub fn sheet_names_eq(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

/// Quotes a worksheet name for use in Excel formulas/references when needed.
pub fn quote_sheet_name(name: &str) -> String {
    if needs_sheet_quoting(name) {
        let escaped = name.replace('\'', "''");
        format!("'{escaped}'")
    } else {
        name.to_owned()
    }
}

fn needs_sheet_quoting(name: &str) -> bool {
    if name.is_empty() {
        return true;
    }
    let first = name.chars().next().expect("non-empty");
    if !(first.is_ascii_alphabetic() || first == '_') {
        return true;
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return true;
    }
    // Quote names that look like A1 cell references or R1C1 or boolean literals.
    if CellCoord::parse_a1(name).is_ok()
        || name.eq_ignore_ascii_case("true")
        || name.eq_ignore_ascii_case("false")
        || name.eq_ignore_ascii_case("r")
        || name.eq_ignore_ascii_case("c")
    {
        return true;
    }
    // Also quote R<digits>C<digits> patterns.
    let upper = name.to_ascii_uppercase();
    if let Some(rest) = upper.strip_prefix('R')
        && let Some((r, c)) = rest.split_once('C')
        && (r.is_empty() || r.bytes().all(|b| b.is_ascii_digit()))
        && (c.is_empty() || c.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    false
}

/// Parses a sheet-qualified reference such as `Sales!$A$1:$B$10` or `'Sales Q1'!A1`.
///
/// Returns `(sheet_name, local_ref)`.
pub fn split_sheet_qualified_ref(s: &str) -> Option<(String, &str)> {
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_prefix('\'') {
        let mut sheet = String::new();
        let bytes = rest.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\'' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                    sheet.push('\'');
                    i += 2;
                    continue;
                }
                let after = &rest[i + 1..];
                let local = after.strip_prefix('!')?;
                return Some((sheet, local));
            }
            let ch = rest[i..].chars().next()?;
            sheet.push(ch);
            i += ch.len_utf8();
        }
        None
    } else {
        let (sheet, local) = trimmed.split_once('!')?;
        if sheet.is_empty() || local.is_empty() {
            return None;
        }
        Some((sheet.to_owned(), local))
    }
}

/// Parses a single workbook-internal cell reference (e.g. `Sales!A1` or `'Sales Q1'!$B$2`).
/// Rejects external workbook references (`[1]...`) and multi-cell ranges (`A1:B2`).
pub fn parse_internal_single_cell_ref(s: &str) -> XlsxResult<(Option<String>, CellCoord)> {
    let trimmed = s.trim();
    if trimmed.contains('[') || trimmed.contains(']') || trimmed.contains(':') {
        return Err(XlsxError::value(format!(
            "expected workbook-internal single-cell reference, got {s:?}"
        )));
    }
    if let Some((sheet, local)) = split_sheet_qualified_ref(trimmed) {
        let coord = CellCoord::parse_a1(local)?;
        Ok((Some(sheet), coord))
    } else {
        let coord = CellCoord::parse_a1(trimmed)?;
        Ok((None, coord))
    }
}

/// Sheet name collision strategy for `addSheet`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SheetCollision {
    /// Reject colliding names with an error.
    #[default]
    Error,
    /// Increment an existing trailing number or append `1` until unique.
    Number,
    /// Append an integer suffix to the entire requested name (`Data1` -> `Data11`).
    AppendNumber,
}

/// Resolves a requested sheet name against existing tab names using `collision`.
pub fn resolve_sheet_name(
    requested: &str,
    existing: &[String],
    collision: SheetCollision,
) -> XlsxResult<String> {
    validate_sheet_name(requested)?;
    let exists = |cand: &str| existing.iter().any(|e| sheet_names_eq(e, cand));
    if !exists(requested) {
        return Ok(requested.to_owned());
    }
    match collision {
        SheetCollision::Error => Err(XlsxError::value(format!(
            "sheet name {requested:?} already exists"
        ))),
        SheetCollision::Number => {
            // Split trailing ASCII digits if any.
            let digit_start = requested
                .bytes()
                .rposition(|b| !b.is_ascii_digit())
                .map_or(0, |p| p + 1);
            let (prefix, mut n): (&str, u128) = if digit_start < requested.len() {
                let parsed = requested[digit_start..].parse::<u128>().map_err(|_| {
                    XlsxError::value(format!(
                        "cannot increment numeric suffix for sheet name {requested:?}"
                    ))
                })?;
                let next = parsed.checked_add(1).ok_or_else(|| {
                    XlsxError::value(format!(
                        "numeric suffix overflow while resolving sheet name {requested:?}"
                    ))
                })?;
                (&requested[..digit_start], next)
            } else {
                (requested, 1)
            };
            loop {
                let suffix = n.to_string();
                if suffix.len() > MAX_SHEET_NAME_LEN {
                    return Err(XlsxError::value(format!(
                        "unable to resolve unique sheet name for {requested:?} within {MAX_SHEET_NAME_LEN} characters"
                    )));
                }
                let cand = truncate_with_suffix(prefix, &suffix);
                if !exists(&cand) {
                    validate_sheet_name(&cand)?;
                    return Ok(cand);
                }
                n = n.checked_add(1).ok_or_else(|| {
                    XlsxError::value(format!(
                        "numeric suffix overflow while resolving sheet name {requested:?}"
                    ))
                })?;
            }
        }
        SheetCollision::AppendNumber => {
            // Choose 1 + maximum numeric suffix appended to the whole requested name (case-insensitively).
            let req_lower = requested.to_lowercase();
            let mut max_suffix: u128 = 0;
            for name in existing {
                let lower = name.to_lowercase();
                if let Some(rest) = lower.strip_prefix(&req_lower)
                    && !rest.is_empty()
                    && rest.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(v) = rest.parse::<u128>()
                {
                    max_suffix = max_suffix.max(v);
                }
            }
            let mut n = max_suffix.checked_add(1).ok_or_else(|| {
                XlsxError::value(format!(
                    "numeric suffix overflow while resolving sheet name {requested:?}"
                ))
            })?;
            loop {
                let suffix = n.to_string();
                if suffix.len() > MAX_SHEET_NAME_LEN {
                    return Err(XlsxError::value(format!(
                        "unable to resolve unique sheet name for {requested:?} within {MAX_SHEET_NAME_LEN} characters"
                    )));
                }
                let cand = truncate_with_suffix(requested, &suffix);
                if !exists(&cand) {
                    validate_sheet_name(&cand)?;
                    return Ok(cand);
                }
                n = n.checked_add(1).ok_or_else(|| {
                    XlsxError::value(format!(
                        "numeric suffix overflow while resolving sheet name {requested:?}"
                    ))
                })?;
            }
        }
    }
}

fn truncate_with_suffix(base: &str, suffix: &str) -> String {
    let suffix_len: usize = suffix.chars().map(char::len_utf16).sum();
    let max_base = MAX_SHEET_NAME_LEN.saturating_sub(suffix_len);
    let mut out = String::new();
    let mut used = 0usize;
    for ch in base.chars() {
        let clen = ch.len_utf16();
        if used + clen > max_base {
            break;
        }
        out.push(ch);
        used += clen;
    }
    out.push_str(suffix);
    out
}

/// Validates and truncates cell text according to Excel's 32,767-character limit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LongTextPolicy {
    /// Reject strings exceeding 32,767 Unicode scalar values.
    #[default]
    Reject,
    /// Truncate at 32,767 Unicode scalar values.
    Truncate,
    /// Truncate at the last complete Unicode scalar fitting within 32,767 UTF-16 code units.
    TruncateUtf16,
}

/// Applies `policy` to a cell string value.
pub fn apply_long_text_policy(s: &str, policy: LongTextPolicy) -> XlsxResult<String> {
    match policy {
        LongTextPolicy::Reject => {
            if s.chars().count() > MAX_CELL_TEXT {
                return Err(XlsxError::limit(format!(
                    "cell text length exceeds Excel limit of {MAX_CELL_TEXT} characters"
                )));
            }
            Ok(s.to_owned())
        }
        LongTextPolicy::Truncate => {
            if s.len() <= MAX_CELL_TEXT {
                return Ok(s.to_owned());
            }
            Ok(s.chars().take(MAX_CELL_TEXT).collect())
        }
        LongTextPolicy::TruncateUtf16 => {
            let mut out = String::new();
            let mut units = 0usize;
            for ch in s.chars() {
                let u = ch.len_utf16();
                if units + u > MAX_CELL_TEXT {
                    break;
                }
                out.push(ch);
                units += u;
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_sheet_name_handles_u64_max_and_31_digit_overflow() {
        let u64_max_name = format!("Data{}", u64::MAX);
        let resolved_num = resolve_sheet_name(
            &u64_max_name,
            std::slice::from_ref(&u64_max_name),
            SheetCollision::Number,
        )
        .unwrap();
        assert_eq!(resolved_num, format!("Data{}", u128::from(u64::MAX) + 1));

        let resolved_append = resolve_sheet_name(
            "Data",
            &["Data".to_owned(), u64_max_name],
            SheetCollision::AppendNumber,
        )
        .unwrap();
        assert_eq!(resolved_append, format!("Data{}", u128::from(u64::MAX) + 1));

        let max_nines = "9".repeat(MAX_SHEET_NAME_LEN);
        let err = resolve_sheet_name(
            &max_nines,
            std::slice::from_ref(&max_nines),
            SheetCollision::Number,
        );
        assert!(err.is_err());
    }
}
