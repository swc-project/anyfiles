//! XML 1.0 character classes, name validation, and Excel `ST_Xstring` escaping.

/// Returns `true` if `c` matches the W3C XML 1.0 (Fifth Edition) `Char` production:
/// `#x9 | #xA | #xD | [#x20-#xD7FF] | [#xE000-#xFFFD] | [#x10000-#x10FFFF]`.
#[inline]
pub const fn is_xml_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10FFFF
    )
}

/// Returns `true` if `c` is a character discouraged by XML 1.0 Fifth Edition §2.2
/// (or a Unicode noncharacter on any plane):
/// `U+007F..=U+0084`, `U+0086..=U+009F`, `U+FDD0..=U+FDEF`, and `U+nFFFE`/`U+nFFFF`.
#[inline]
pub const fn is_xml_discouraged(c: char) -> bool {
    let cp = c as u32;
    matches!(cp, 0x007F..=0x0084 | 0x0086..=0x009F | 0xFDD0..=0xFDEF) || (cp & 0xFFFE) == 0xFFFE
}

/// Returns `true` if `b` is XML 1.0 whitespace (`S`: `#x20 | #x9 | #xD | #xA`).
#[inline]
pub const fn is_xml_whitespace_byte(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n')
}

/// Returns `true` if `c` matches the XML 1.0 Fifth Edition `NameStartChar` production.
#[inline]
pub const fn is_name_start_char(c: char) -> bool {
    let cp = c as u32;
    matches!(
        cp,
        0x3A // ':'
            | 0x41..=0x5A // 'A'..='Z'
            | 0x5F // '_'
            | 0x61..=0x7A // 'a'..='z'
            | 0xC0..=0xD6
            | 0xD8..=0xF6
            | 0xF8..=0x2FF
            | 0x370..=0x37D
            | 0x37F..=0x1FFF
            | 0x200C..=0x200D
            | 0x2070..=0x218F
            | 0x2C00..=0x2FEF
            | 0x3001..=0xD7FF
            | 0xF900..=0xFDCF
            | 0xFDF0..=0xFFFD
            | 0x10000..=0xEFFFF
    )
}

/// Returns `true` if `c` matches the XML 1.0 Fifth Edition `NameChar` production.
#[inline]
pub const fn is_name_char(c: char) -> bool {
    if is_name_start_char(c) {
        return true;
    }
    let cp = c as u32;
    matches!(
        cp,
        0x2D // '-'
            | 0x2E // '.'
            | 0x30..=0x39 // '0'..='9'
            | 0xB7
            | 0x0300..=0x036F
            | 0x203F..=0x2040
    )
}

/// Returns `true` if `s` is a valid XML 1.0 `Name` (the first character is a `NameStartChar`
/// and the rest are `NameChar`s; `:` is allowed).
pub fn is_valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    is_name_start_char(first) && chars.all(is_name_char)
}

/// Returns `true` if `s` is a valid XML 1.0 `NCName` (a `Name` containing no `:`).
pub fn is_valid_ncname(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if first == ':' || !is_name_start_char(first) {
        return false;
    }
    chars.all(|c| c != ':' && is_name_char(c))
}

/// Returns `true` if `s` is a valid Namespaces in XML 1.0 `QName` (`NCName` or `NCName:NCName`).
pub fn is_valid_qname(s: &str) -> bool {
    match s.split_once(':') {
        Some((prefix, local)) => is_valid_ncname(prefix) && is_valid_ncname(local),
        None => is_valid_ncname(s),
    }
}

/// Removes characters outside the XML 1.0 `Char` production from `s`.
pub fn strip_illegal_xml_chars(s: &str) -> String {
    s.chars().filter(|&c| is_xml_char(c)).collect()
}

/// Removes characters outside XML 1.0 `Char` as well as XML 1.0 discouraged characters
/// and Unicode noncharacters from `s`.
pub fn strip_discouraged_xml_chars(s: &str) -> String {
    s.chars()
        .filter(|&c| is_xml_char(c) && !is_xml_discouraged(c))
        .collect()
}

/// Returns `true` if `s` contains leading or trailing XML whitespace (meaning SpreadsheetML
/// `<t>` elements should emit `xml:space="preserve"`).
pub fn needs_xml_space_preserve(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    is_xml_whitespace_byte(bytes[0])
        || is_xml_whitespace_byte(bytes[bytes.len() - 1])
        || bytes.contains(&b'\n')
        || bytes.contains(&b'\r')
        || bytes.contains(&b'\t')
}

/// Encodes a string into ECMA-376 Part 1 §22.9.2.19 `ST_Xstring` representation.
///
/// Characters illegal in XML 1.0 are escaped as `_xHHHH_` (uppercase 4-digit hex),
/// and any existing literal `_xHHHH_` pattern has its leading `_` escaped as `_x005F_`
/// so that round-tripping through [`unescape_excel_xstring`] is lossless.
pub fn escape_excel_xstring(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let mut idx = 0usize;

    while idx < bytes.len() {
        let ch = s[idx..].chars().next().expect("valid UTF-8 boundary");
        let ch_len = ch.len_utf8();

        if !is_xml_char(ch) {
            out.push_str(&s[last..idx]);
            let cp = ch as u32;
            debug_assert!(cp <= 0xFFFF, "all XML 1.0 illegal scalars are in BMP");
            push_x_escape(&mut out, cp as u16);
            idx += ch_len;
            last = idx;
        } else if ch == '_' && is_x_escape_at(bytes, idx) {
            out.push_str(&s[last..idx]);
            out.push_str("_x005F_");
            idx += 1;
            last = idx;
        } else {
            idx += ch_len;
        }
    }

    out.push_str(&s[last..]);
    out
}

/// Decodes ECMA-376 Part 1 §22.9.2.19 `ST_Xstring` `_xHHHH_` escape sequences.
///
/// Adjacent UTF-16 surrogate escapes (`_xD800_`..`_xDBFF_` followed by `_xDC00_`..`_xDFFF_`)
/// are combined into a single Unicode scalar value. Unpaired surrogate escapes are left literal.
pub fn unescape_excel_xstring(s: &str) -> String {
    let bytes = s.as_bytes();
    if !bytes.contains(&b'_') {
        return s.to_owned();
    }

    let mut out = String::with_capacity(s.len());
    let mut last = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'_'
            && let Some(unit) = parse_x_escape_at(bytes, i)
        {
            if (0xD800..=0xDBFF).contains(&unit)
                && let Some(low) = parse_x_escape_at(bytes, i + 7)
                && (0xDC00..=0xDFFF).contains(&low)
            {
                let cp = 0x10000 + (((u32::from(unit) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                if let Some(ch) = char::from_u32(cp) {
                    out.push_str(&s[last..i]);
                    out.push(ch);
                    i += 14;
                    last = i;
                    continue;
                }
            } else if let Some(ch) = char::from_u32(u32::from(unit)) {
                out.push_str(&s[last..i]);
                out.push(ch);
                i += 7;
                last = i;
                continue;
            }
        }
        i += 1;
    }

    out.push_str(&s[last..]);
    out
}

#[inline]
fn is_x_escape_at(bytes: &[u8], i: usize) -> bool {
    parse_x_escape_at(bytes, i).is_some()
}

#[inline]
fn parse_x_escape_at(bytes: &[u8], i: usize) -> Option<u16> {
    if i + 7 > bytes.len() {
        return None;
    }
    if bytes[i] != b'_' || !matches!(bytes[i + 1], b'x' | b'X') || bytes[i + 6] != b'_' {
        return None;
    }
    let h0 = hex_digit(bytes[i + 2])?;
    let h1 = hex_digit(bytes[i + 3])?;
    let h2 = hex_digit(bytes[i + 4])?;
    let h3 = hex_digit(bytes[i + 5])?;
    Some((u16::from(h0) << 12) | (u16::from(h1) << 8) | (u16::from(h2) << 4) | u16::from(h3))
}

#[inline]
const fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn push_x_escape(out: &mut String, unit: u16) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push_str("_x");
    out.push(HEX[((unit >> 12) & 0xF) as usize] as char);
    out.push(HEX[((unit >> 8) & 0xF) as usize] as char);
    out.push(HEX[((unit >> 4) & 0xF) as usize] as char);
    out.push(HEX[(unit & 0xF) as usize] as char);
    out.push('_');
}
