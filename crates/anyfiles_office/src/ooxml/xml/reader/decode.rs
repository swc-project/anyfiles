use memchr::memchr;

use super::XmlDecl;
use crate::ooxml::error::{Error, Result};
use crate::ooxml::xml::chars::{is_xml_char, is_xml_whitespace_byte};

pub(super) fn is_xml_ws_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

pub(super) fn validate_xml_utf8(bytes: &[u8]) -> Result<String> {
    let s = std::str::from_utf8(bytes).map_err(|e| Error::xml(format!("invalid UTF-8: {e}")))?;
    for c in s.chars() {
        if !is_xml_char(c) {
            return Err(Error::xml(format!(
                "illegal XML 1.0 character U+{:04X}",
                c as u32
            )));
        }
    }
    Ok(s.to_owned())
}

pub(super) fn normalize_line_endings(s: &str) -> String {
    if !s.contains('\r') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// Decodes XML character data or attribute value, enforcing XML 1.0 `Char`, `]]>` prohibition
/// (for element text), line-ending normalization, attribute whitespace normalization, and
/// predefined/numeric entity expansion.
pub(super) fn decode_text(raw: &[u8], is_attr: bool) -> Result<String> {
    let s = std::str::from_utf8(raw).map_err(|e| Error::xml(format!("invalid UTF-8: {e}")))?;
    if !is_attr && s.contains("]]>") {
        return Err(Error::xml(
            "']]>' is not allowed in XML character data outside CDATA",
        ));
    }

    // Fast path: no '&', '\r', and (for attrs) no '\n' or '\t', and all chars valid.
    let needs_processing = s
        .as_bytes()
        .iter()
        .any(|&b| b == b'&' || b == b'\r' || (is_attr && (b == b'\n' || b == b'\t')) || b < 0x20);
    if !needs_processing {
        for c in s.chars() {
            if !is_xml_char(c) {
                return Err(Error::xml(format!(
                    "illegal XML 1.0 character U+{:04X}",
                    c as u32
                )));
            }
        }
        return Ok(s.to_owned());
    }

    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'&' => {
                let Some(rel_semi) = memchr(b';', &bytes[i + 1..]) else {
                    return Err(Error::xml("unterminated XML entity reference"));
                };
                let entity = &s[i + 1..i + 1 + rel_semi];
                let ch = resolve_entity(entity)?;
                out.push(ch);
                i += rel_semi + 2;
            }
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 2;
                } else {
                    i += 1;
                }
                out.push(if is_attr { ' ' } else { '\n' });
            }
            b'\n' | b'\t' if is_attr => {
                out.push(' ');
                i += 1;
            }
            _ => {
                let ch = s[i..].chars().next().expect("valid UTF-8");
                if !is_xml_char(ch) {
                    return Err(Error::xml(format!(
                        "illegal XML 1.0 character U+{:04X}",
                        ch as u32
                    )));
                }
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    Ok(out)
}

fn resolve_entity(entity: &str) -> Result<char> {
    match entity {
        "amp" => Ok('&'),
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        s if s.starts_with("#x") => {
            let hex = &s[2..];
            if hex.is_empty() || hex.len() > 8 {
                return Err(Error::xml(format!("invalid character reference &#x{hex};")));
            }
            let cp = u32::from_str_radix(hex, 16)
                .map_err(|_| Error::xml(format!("invalid hex character reference &#x{hex};")))?;
            let ch = char::from_u32(cp)
                .filter(|&c| is_xml_char(c))
                .ok_or_else(|| {
                    Error::xml(format!(
                        "character reference &#x{hex}; is not a valid XML 1.0 Char"
                    ))
                })?;
            Ok(ch)
        }
        s if s.starts_with('#') => {
            let dec = &s[1..];
            if dec.is_empty() || dec.len() > 10 {
                return Err(Error::xml(format!("invalid character reference &#{dec};")));
            }
            let cp = dec
                .parse::<u32>()
                .map_err(|_| Error::xml(format!("invalid decimal character reference &#{dec};")))?;
            let ch = char::from_u32(cp)
                .filter(|&c| is_xml_char(c))
                .ok_or_else(|| {
                    Error::xml(format!(
                        "character reference &#{dec}; is not a valid XML 1.0 Char"
                    ))
                })?;
            Ok(ch)
        }
        other => Err(Error::xml(format!(
            "unknown or forbidden XML entity reference &{other};"
        ))),
    }
}

pub(super) fn parse_xml_decl(body: &str) -> Result<XmlDecl> {
    let mut cursor = TagCursor::new(body);
    cursor.skip_ws();

    // version is required first.
    let v_name = cursor.read_name()?;
    if v_name != "version" {
        return Err(Error::xml("XML declaration must begin with 'version'"));
    }
    cursor.skip_ws();
    cursor.expect_byte(b'=')?;
    cursor.skip_ws();
    let version = cursor.read_quoted()?.to_owned();
    if version != "1.0" {
        return Err(Error::xml(format!(
            "unsupported XML version {version:?} (expected \"1.0\")"
        )));
    }

    let mut encoding = None;
    let mut standalone = None;

    let had_ws = cursor.skip_ws();
    if !cursor.is_eof() {
        if !had_ws {
            return Err(Error::xml("missing whitespace in XML declaration"));
        }
        let next_name = cursor.read_name()?;
        cursor.skip_ws();
        cursor.expect_byte(b'=')?;
        cursor.skip_ws();
        let val = cursor.read_quoted()?;

        match next_name {
            "encoding" => {
                if val.is_empty() || !val.as_bytes()[0].is_ascii_alphabetic() {
                    return Err(Error::xml(format!("invalid XML encoding name {val:?}")));
                }
                encoding = Some(val.to_owned());
                let had_ws2 = cursor.skip_ws();
                if !cursor.is_eof() {
                    if !had_ws2 {
                        return Err(Error::xml("missing whitespace in XML declaration"));
                    }
                    let third_name = cursor.read_name()?;
                    if third_name != "standalone" {
                        return Err(Error::xml(format!(
                            "unexpected attribute {third_name:?} in XML declaration"
                        )));
                    }
                    cursor.skip_ws();
                    cursor.expect_byte(b'=')?;
                    cursor.skip_ws();
                    standalone = Some(parse_standalone(cursor.read_quoted()?)?);
                }
            }
            "standalone" => {
                standalone = Some(parse_standalone(val)?);
            }
            other => {
                return Err(Error::xml(format!(
                    "unexpected attribute {other:?} in XML declaration"
                )));
            }
        }
    }

    cursor.skip_ws();
    if !cursor.is_eof() {
        return Err(Error::xml("trailing data in XML declaration"));
    }

    Ok(XmlDecl {
        version,
        encoding,
        standalone,
    })
}

fn parse_standalone(val: &str) -> Result<bool> {
    match val {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => Err(Error::xml(format!(
            "invalid XML standalone value {other:?} (expected \"yes\" or \"no\")"
        ))),
    }
}

pub(super) struct TagCursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> TagCursor<'a> {
    pub(super) fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    pub(super) fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    pub(super) fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() && is_xml_whitespace_byte(bytes[self.pos]) {
            self.pos += 1;
        }
        self.pos > start
    }

    pub(super) fn read_name(&mut self) -> Result<&'a str> {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len()
            && !is_xml_whitespace_byte(bytes[self.pos])
            && !matches!(bytes[self.pos], b'=' | b'/' | b'>' | b'"' | b'\'')
        {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(Error::xml("expected XML name"));
        }
        Ok(&self.src[start..self.pos])
    }

    pub(super) fn expect_byte(&mut self, expected: u8) -> Result<()> {
        let bytes = self.src.as_bytes();
        if self.pos < bytes.len() && bytes[self.pos] == expected {
            self.pos += 1;
            Ok(())
        } else {
            Err(Error::xml(format!("expected '{}'", expected as char)))
        }
    }

    pub(super) fn read_quoted(&mut self) -> Result<&'a str> {
        let bytes = self.src.as_bytes();
        if self.pos >= bytes.len() || !matches!(bytes[self.pos], b'"' | b'\'') {
            return Err(Error::xml("expected quoted XML attribute value"));
        }
        let quote = bytes[self.pos];
        self.pos += 1;
        let start = self.pos;
        let Some(rel) = memchr(quote, &bytes[start..]) else {
            return Err(Error::xml("unterminated XML attribute value"));
        };
        let value = &self.src[start..start + rel];
        if value.contains('<') {
            return Err(Error::xml("'<' is not allowed in XML attribute values"));
        }
        self.pos = start + rel + 1;
        Ok(value)
    }
}
