//! Streaming W3C XML 1.0 (Fifth Edition) + Namespaces in XML 1.0 pull parser.
//!
//! Designed for bounded-memory OOXML processing:
//! - Rejects `<!DOCTYPE`, `<!ENTITY`, and all DTD declarations unconditionally.
//! - Resolves XML namespaces with live scope tracking and duplicate-attribute detection.
//! - Supports UTF-8 (fast pass-through), UTF-16LE/BE (BOM or auto-detected), and
//!   declared single-byte encodings via `encoding_rs`.
//! - Enforces XML 1.0 `Char` validation, line-ending normalization, attribute-value
//!   normalization, and configurable element nesting depth limits.

use std::io::{self, BufRead, BufReader, Read};

use encoding_rs::{Decoder, Encoding, UTF_8, UTF_16BE, UTF_16LE};
use memchr::{memchr, memchr2};

use crate::ooxml::error::{Error, Result};
use crate::ooxml::ns::{self, XML, XMLNS};
use crate::ooxml::xml::chars::{
    is_valid_ncname, is_valid_qname, is_xml_char, is_xml_whitespace_byte,
};

/// A namespace-resolved XML qualified name.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct QName {
    /// Resolved namespace URI, if any.
    pub namespace: Option<String>,
    /// Original lexical prefix, if any (preserved for lossless round-tripping).
    pub prefix: Option<String>,
    /// Local name without prefix.
    pub local: String,
}

impl QName {
    /// Creates a new `QName`.
    pub fn new(
        namespace: Option<impl Into<String>>,
        prefix: Option<impl Into<String>>,
        local: impl Into<String>,
    ) -> Self {
        Self {
            namespace: namespace.map(Into::into),
            prefix: prefix.map(Into::into),
            local: local.into(),
        }
    }

    /// Creates an unprefixed `QName` in no namespace.
    pub fn local(local: impl Into<String>) -> Self {
        Self {
            namespace: None,
            prefix: None,
            local: local.into(),
        }
    }

    /// Returns the lexical name (`prefix:local` or `local`).
    pub fn lexical_name(&self) -> String {
        match &self.prefix {
            Some(p) => format!("{p}:{}", self.local),
            None => self.local.clone(),
        }
    }

    /// Checks whether this name matches `expected_ns` and `expected_local`,
    /// treating Strict and Transitional OOXML URIs as equivalent.
    pub fn matches(&self, expected_ns: Option<&str>, expected_local: &str) -> bool {
        self.local == expected_local && ns::ns_eq(self.namespace.as_deref(), expected_ns)
    }

    /// Checks whether this name matches `expected_local` in any namespace.
    pub fn matches_local(&self, expected_local: &str) -> bool {
        self.local == expected_local
    }
}

/// An XML attribute with resolved namespace and normalized value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlAttribute {
    /// Resolved qualified name of the attribute.
    pub name: QName,
    /// Decoded, normalized attribute value.
    pub value: String,
}

/// A namespace declaration (`xmlns="..."` or `xmlns:prefix="..."`) present on an element.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NsDecl {
    /// `None` for the default namespace (`xmlns="..."`), `Some(prefix)` for `xmlns:prefix="..."`.
    pub prefix: Option<String>,
    /// Namespace URI (empty string only valid when `prefix` is `None`).
    pub uri: String,
}

/// Parsed XML declaration (`<?xml version="1.0" ...?>`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlDecl {
    /// Declared XML version (must be `"1.0"`).
    pub version: String,
    /// Declared character encoding, if present.
    pub encoding: Option<String>,
    /// Declared standalone flag, if present.
    pub standalone: Option<bool>,
}

/// Data for a parsed XML start tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartElement {
    /// Resolved element qualified name.
    pub name: QName,
    /// Non-namespace attributes in document order.
    pub attributes: Vec<XmlAttribute>,
    /// Namespace declarations written on this element, in document order.
    pub ns_decls: Vec<NsDecl>,
    /// Whether this start tag was self-closing (`<tag/>`).
    ///
    /// Note: [`XmlReader`] still emits a matching [`XmlEvent::EndElement`] right after
    /// a self-closing start tag so consumers can use uniform open/close handling.
    pub is_empty: bool,
}

impl StartElement {
    /// Returns the value of an unprefixed attribute with local name `local`.
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name.namespace.is_none() && a.name.local == local)
            .map(|a| a.value.as_str())
    }

    /// Returns the value of a namespaced attribute matching `(expected_ns, local)`,
    /// matching both Strict and Transitional OOXML URIs.
    pub fn attr_ns(&self, expected_ns: &str, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name.matches(Some(expected_ns), local))
            .map(|a| a.value.as_str())
    }
}

/// Events yielded by [`XmlReader`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum XmlEvent {
    /// XML declaration at the very beginning of the document.
    XmlDecl(XmlDecl),
    /// Opening tag of an element.
    StartElement(StartElement),
    /// Closing tag of an element (also emitted immediately after empty-element tags).
    EndElement(QName),
    /// Character data with entities decoded and line endings normalized to `\n`.
    Text(String),
    /// CDATA section content with line endings normalized to `\n`.
    CData(String),
    /// XML comment payload with line endings normalized to `\n`.
    Comment(String),
    /// Processing instruction (other than `<?xml ...?>`).
    ProcessingInstruction {
        /// Target name of the processing instruction.
        target: String,
        /// Optional body text following the target.
        data: Option<String>,
    },
    /// End of the XML document.
    Eof,
}

/// Configuration for [`XmlReader`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XmlReaderOptions {
    /// Maximum allowed element nesting depth. Default: 256.
    pub max_depth: usize,
    /// Whether to parse as a fragment (allows text/multiple elements at top level).
    pub fragment: bool,
}

impl Default for XmlReaderOptions {
    fn default() -> Self {
        Self {
            max_depth: 256,
            fragment: false,
        }
    }
}

/// Streaming pull parser for XML 1.0 + Namespaces in XML 1.0.
pub struct XmlReader<R: Read> {
    input: DecodedSource<R>,
    options: XmlReaderOptions,
    /// Open element stack: `(raw_qname, resolved_qname, ns_frame_start)`.
    open_stack: Vec<(String, QName, usize)>,
    /// Flat namespace binding stack: `(Option<prefix>, uri)`.
    ns_stack: Vec<(Option<String>, String)>,
    /// Queued synthetic `EndElement` for an empty-element tag `<a/>`.
    pending_end: Option<QName>,
    /// Document root state for full-document validation.
    seen_root: bool,
    at_start: bool,
    finished: bool,
}

impl<'a> XmlReader<&'a [u8]> {
    /// Creates an `XmlReader` over a byte slice.
    pub fn from_slice(bytes: &'a [u8]) -> Result<Self> {
        Self::new(bytes, XmlReaderOptions::default())
    }
}

impl<R: Read> XmlReader<R> {
    /// Creates a new streaming `XmlReader` over `reader`.
    pub fn new(reader: R, options: XmlReaderOptions) -> Result<Self> {
        let input = DecodedSource::new(reader)?;
        let ns_stack = vec![
            (Some("xml".to_owned()), XML.to_owned()),
            (Some("xmlns".to_owned()), XMLNS.to_owned()),
        ];
        Ok(Self {
            input,
            options,
            open_stack: Vec::new(),
            ns_stack,
            pending_end: None,
            seen_root: false,
            at_start: true,
            finished: false,
        })
    }

    /// Pre-seeds inherited namespace bindings (useful when parsing XML fragments).
    pub fn seed_namespaces(&mut self, bindings: &[(Option<String>, String)]) {
        for (prefix, uri) in bindings {
            if prefix.as_deref() == Some("xml") || prefix.as_deref() == Some("xmlns") {
                continue;
            }
            self.ns_stack.push((prefix.clone(), uri.clone()));
        }
    }

    /// Returns the current nesting depth of open elements.
    pub fn depth(&self) -> usize {
        self.open_stack.len()
    }

    /// Returns all currently active in-scope namespace bindings (excluding built-in `xml`/`xmlns`).
    pub fn in_scope_namespaces(&self) -> Vec<(Option<String>, String)> {
        let mut active: Vec<(Option<String>, String)> = Vec::new();
        for (prefix, uri) in &self.ns_stack {
            if prefix.as_deref() == Some("xml") || prefix.as_deref() == Some("xmlns") {
                continue;
            }
            if let Some(slot) = active.iter_mut().find(|(p, _)| p == prefix) {
                slot.1 = uri.clone();
            } else {
                active.push((prefix.clone(), uri.clone()));
            }
        }
        active.retain(|(p, u)| !(p.is_none() && u.is_empty()));
        active
    }

    /// Reads the next [`XmlEvent`] from the stream.
    pub fn next_event(&mut self) -> Result<XmlEvent> {
        if let Some(end_name) = self.pending_end.take() {
            return Ok(XmlEvent::EndElement(end_name));
        }
        if self.finished {
            return Ok(XmlEvent::Eof);
        }

        let Some(first) = self.input.peek_byte()? else {
            return self.handle_eof();
        };

        if first == b'<' {
            let was_start = self.at_start;
            self.at_start = false;
            self.parse_markup(was_start)
        } else {
            self.at_start = false;
            self.parse_text()
        }
    }

    /// Skips all remaining events inside the most recently opened element, consuming its
    /// matching [`XmlEvent::EndElement`].
    pub fn skip_element(&mut self) -> Result<()> {
        let target_depth = self.open_stack.len().saturating_sub(1);
        if let Some(end_name) = self.pending_end.take() {
            let _ = end_name;
            return Ok(());
        }
        while self.open_stack.len() > target_depth {
            if self.next_event()? == XmlEvent::Eof {
                return Err(Error::xml("unexpected EOF while skipping XML element"));
            }
        }
        Ok(())
    }

    /// Reads and concatenates text/CDATA inside the current element until its matching
    /// [`XmlEvent::EndElement`]. Rejects nested child elements.
    pub fn read_text_element(&mut self) -> Result<String> {
        let mut out = String::new();
        loop {
            match self.next_event()? {
                XmlEvent::Text(t) | XmlEvent::CData(t) => out.push_str(&t),
                XmlEvent::Comment(_) | XmlEvent::ProcessingInstruction { .. } => {}
                XmlEvent::EndElement(_) => return Ok(out),
                XmlEvent::StartElement(se) => {
                    return Err(Error::xml(format!(
                        "unexpected nested element <{}> inside text element",
                        se.name.lexical_name()
                    )));
                }
                XmlEvent::XmlDecl(_) | XmlEvent::Eof => {
                    return Err(Error::xml("unexpected EOF inside text element"));
                }
            }
        }
    }

    fn handle_eof(&mut self) -> Result<XmlEvent> {
        self.finished = true;
        if let Some((raw, _, _)) = self.open_stack.last() {
            return Err(Error::xml(format!("unclosed XML element <{raw}> at EOF")));
        }
        if !self.options.fragment && !self.seen_root {
            return Err(Error::xml("XML document has no root element"));
        }
        Ok(XmlEvent::Eof)
    }

    fn parse_text(&mut self) -> Result<XmlEvent> {
        let mut raw = Vec::new();
        self.input.read_until_byte(b'<', &mut raw)?;
        let text = decode_text(&raw, false)?;

        if !self.options.fragment && self.open_stack.is_empty() {
            if text.bytes().any(|b| !is_xml_whitespace_byte(b)) {
                return Err(Error::xml("unexpected character data outside root element"));
            }
            // Skip prolog/epilog whitespace and fetch next event.
            return self.next_event();
        }

        Ok(XmlEvent::Text(text))
    }

    fn parse_markup(&mut self, at_start: bool) -> Result<XmlEvent> {
        // Consume '<'.
        self.input.consume(1)?;
        let Some(next) = self.input.peek_byte()? else {
            return Err(Error::xml("unexpected EOF after '<'"));
        };
        match next {
            b'?' => self.parse_pi_or_decl(at_start),
            b'!' => self.parse_bang(),
            b'/' => self.parse_end_tag(),
            _ => self.parse_start_tag(),
        }
    }

    fn parse_pi_or_decl(&mut self, at_start: bool) -> Result<XmlEvent> {
        // Consume '?'.
        self.input.consume(1)?;
        let mut content = Vec::new();
        self.input.read_until_seq(b"?>", &mut content)?;
        let s = validate_xml_utf8(&content)?;

        // Split target and optional data.
        let (target, data) = match s.find(|c: char| is_xml_whitespace_byte(c as u8)) {
            Some(pos) => (&s[..pos], Some(s[pos..].trim_start_matches(is_xml_ws_char))),
            None => (s.as_str(), None),
        };

        if !is_valid_ncname(target) {
            return Err(Error::xml(format!(
                "invalid processing instruction target {target:?}"
            )));
        }

        if target.eq_ignore_ascii_case("xml") {
            if !at_start || target != "xml" || self.options.fragment {
                return Err(Error::xml(
                    "XML declaration is only allowed at the very start of a document with lowercase 'xml'",
                ));
            }
            let decl = parse_xml_decl(data.unwrap_or(""))?;
            if let Some(enc) = &decl.encoding {
                self.input.apply_declared_encoding(enc)?;
            }
            return Ok(XmlEvent::XmlDecl(decl));
        }

        let normalized_data = data.map(normalize_line_endings);
        Ok(XmlEvent::ProcessingInstruction {
            target: target.to_owned(),
            data: normalized_data,
        })
    }

    fn parse_bang(&mut self) -> Result<XmlEvent> {
        // Consume '!'.
        self.input.consume(1)?;
        if self.input.starts_with(b"--")? {
            self.input.consume(2)?;
            let mut body = Vec::new();
            self.input.read_until_seq(b"-->", &mut body)?;
            let s = validate_xml_utf8(&body)?;
            if s.contains("--") || s.ends_with('-') {
                return Err(Error::xml(
                    "XML comment must not contain '--' or end with '-'",
                ));
            }
            return Ok(XmlEvent::Comment(normalize_line_endings(&s)));
        }
        if self.input.starts_with(b"[CDATA[")? {
            if !self.options.fragment && self.open_stack.is_empty() {
                return Err(Error::xml(
                    "CDATA section is not allowed outside root element",
                ));
            }
            self.input.consume(7)?;
            let mut body = Vec::new();
            self.input.read_until_seq(b"]]>", &mut body)?;
            let s = validate_xml_utf8(&body)?;
            return Ok(XmlEvent::CData(normalize_line_endings(&s)));
        }
        if self.input.starts_with(b"DOCTYPE")?
            || self.input.starts_with(b"ENTITY")?
            || self.input.starts_with(b"ELEMENT")?
            || self.input.starts_with(b"ATTLIST")?
            || self.input.starts_with(b"NOTATION")?
        {
            return Err(Error::xml(
                "DTD and entity declarations are forbidden in OOXML documents",
            ));
        }
        Err(Error::xml("unexpected '<!' markup declaration in XML"))
    }

    fn parse_start_tag(&mut self) -> Result<XmlEvent> {
        if !self.options.fragment && self.open_stack.is_empty() {
            if self.seen_root {
                return Err(Error::xml("XML document contains multiple root elements"));
            }
            self.seen_root = true;
        }
        if self.open_stack.len() >= self.options.max_depth {
            return Err(Error::limit(format!(
                "XML element nesting depth exceeds limit of {}",
                self.options.max_depth
            )));
        }

        let mut tag_bytes = Vec::new();
        self.input.read_tag_body(&mut tag_bytes)?;
        let tag_str = validate_xml_utf8(&tag_bytes)?;

        let (body, is_empty) = if let Some(stripped) = tag_str.strip_suffix('/') {
            (stripped, true)
        } else {
            (tag_str.as_str(), false)
        };

        let mut cursor = TagCursor::new(body);
        let raw_name = cursor.read_name()?;
        if !is_valid_qname(raw_name) {
            return Err(Error::xml(format!("invalid XML element name {raw_name:?}")));
        }

        let mut raw_attrs: Vec<(&str, String)> = Vec::new();
        let mut ns_decls: Vec<NsDecl> = Vec::new();

        loop {
            let had_ws = cursor.skip_ws();
            if cursor.is_eof() {
                break;
            }
            if !had_ws {
                return Err(Error::xml(format!(
                    "missing whitespace before attribute in <{raw_name}>"
                )));
            }
            let attr_name = cursor.read_name()?;
            if !is_valid_qname(attr_name) {
                return Err(Error::xml(format!(
                    "invalid XML attribute name {attr_name:?}"
                )));
            }
            cursor.skip_ws();
            cursor.expect_byte(b'=')?;
            cursor.skip_ws();
            let raw_val = cursor.read_quoted()?;
            let attr_val = decode_text(raw_val.as_bytes(), true)?;

            // Check duplicate raw attribute names immediately.
            if raw_attrs.iter().any(|(n, _)| *n == attr_name) {
                return Err(Error::xml(format!(
                    "duplicate attribute {attr_name:?} on <{raw_name}>"
                )));
            }
            raw_attrs.push((attr_name, attr_val));
        }

        let ns_frame_start = self.ns_stack.len();

        // First pass: extract and validate namespace declarations.
        for (name, val) in &raw_attrs {
            if *name == "xmlns" {
                if val == XML || val == XMLNS {
                    return Err(Error::xml(format!(
                        "default namespace cannot be bound to reserved URI {val:?}"
                    )));
                }
                ns_decls.push(NsDecl {
                    prefix: None,
                    uri: val.clone(),
                });
                self.ns_stack.push((None, val.clone()));
            } else if let Some(prefix) = name.strip_prefix("xmlns:") {
                if !is_valid_ncname(prefix) {
                    return Err(Error::xml(format!("invalid namespace prefix {prefix:?}")));
                }
                if val.is_empty() {
                    return Err(Error::xml(format!(
                        "namespace prefix {prefix:?} cannot be bound to empty URI in XML 1.0"
                    )));
                }
                if prefix == "xmlns" {
                    return Err(Error::xml("prefix 'xmlns' cannot be declared"));
                }
                if prefix == "xml" && val != XML {
                    return Err(Error::xml(
                        "prefix 'xml' can only be bound to http://www.w3.org/XML/1998/namespace",
                    ));
                }
                if prefix != "xml" && (val == XML || val == XMLNS) {
                    return Err(Error::xml(format!(
                        "prefix {prefix:?} cannot be bound to reserved URI {val:?}"
                    )));
                }
                ns_decls.push(NsDecl {
                    prefix: Some(prefix.to_owned()),
                    uri: val.clone(),
                });
                self.ns_stack.push((Some(prefix.to_owned()), val.clone()));
            }
        }

        // Resolve element QName.
        let elem_qname = self.resolve_qname(raw_name, true)?;

        // Second pass: resolve non-namespace attributes and check expanded-name uniqueness.
        let mut attributes = Vec::with_capacity(raw_attrs.len().saturating_sub(ns_decls.len()));
        for (name, val) in raw_attrs {
            if name == "xmlns" || name.starts_with("xmlns:") {
                continue;
            }
            let attr_qname = self.resolve_qname(name, false)?;
            if attributes.iter().any(|existing: &XmlAttribute| {
                existing.name.local == attr_qname.local
                    && existing.name.namespace == attr_qname.namespace
            }) {
                return Err(Error::xml(format!(
                    "duplicate expanded attribute name {{{}}}{} on <{raw_name}>",
                    attr_qname.namespace.as_deref().unwrap_or(""),
                    attr_qname.local
                )));
            }
            attributes.push(XmlAttribute {
                name: attr_qname,
                value: val,
            });
        }

        if is_empty {
            // Pop namespace bindings immediately and schedule matching EndElement.
            self.ns_stack.truncate(ns_frame_start);
            self.pending_end = Some(elem_qname.clone());
        } else {
            self.open_stack
                .push((raw_name.to_owned(), elem_qname.clone(), ns_frame_start));
        }

        Ok(XmlEvent::StartElement(StartElement {
            name: elem_qname,
            attributes,
            ns_decls,
            is_empty,
        }))
    }

    fn parse_end_tag(&mut self) -> Result<XmlEvent> {
        // Consume '/'.
        self.input.consume(1)?;
        let mut raw_bytes = Vec::new();
        self.input.read_until_byte(b'>', &mut raw_bytes)?;
        if self.input.peek_byte()? != Some(b'>') {
            return Err(Error::xml("unterminated XML end tag"));
        }
        self.input.consume(1)?;

        let s = validate_xml_utf8(&raw_bytes)?;
        let raw_name = s.trim_end_matches(is_xml_ws_char);
        if raw_name.is_empty() || !is_valid_qname(raw_name) {
            return Err(Error::xml(format!("invalid XML end tag name {raw_name:?}")));
        }

        let Some((expected_raw, resolved_qname, ns_frame_start)) = self.open_stack.pop() else {
            return Err(Error::xml(format!(
                "unexpected closing tag </{raw_name}> with no open element"
            )));
        };

        if expected_raw != raw_name {
            return Err(Error::xml(format!(
                "mismatched closing tag </{raw_name}>, expected </{expected_raw}>"
            )));
        }

        self.ns_stack.truncate(ns_frame_start);
        Ok(XmlEvent::EndElement(resolved_qname))
    }

    fn resolve_qname(&self, raw: &str, is_element: bool) -> Result<QName> {
        if let Some((prefix, local)) = raw.split_once(':') {
            let uri = self.lookup_ns(Some(prefix)).ok_or_else(|| {
                Error::xml(format!(
                    "undeclared XML namespace prefix {prefix:?} in {raw:?}"
                ))
            })?;
            Ok(QName {
                namespace: Some(uri.to_owned()),
                prefix: Some(prefix.to_owned()),
                local: local.to_owned(),
            })
        } else {
            let namespace = if is_element {
                self.lookup_ns(None)
                    .filter(|u| !u.is_empty())
                    .map(str::to_owned)
            } else {
                None
            };
            Ok(QName {
                namespace,
                prefix: None,
                local: raw.to_owned(),
            })
        }
    }

    fn lookup_ns(&self, prefix: Option<&str>) -> Option<&str> {
        for (p, uri) in self.ns_stack.iter().rev() {
            if p.as_deref() == prefix {
                return Some(uri.as_str());
            }
        }
        None
    }
}

#[inline]
fn is_xml_ws_char(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

fn validate_xml_utf8(bytes: &[u8]) -> Result<String> {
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

fn normalize_line_endings(s: &str) -> String {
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
fn decode_text(raw: &[u8], is_attr: bool) -> Result<String> {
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

fn parse_xml_decl(body: &str) -> Result<XmlDecl> {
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

struct TagCursor<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> TagCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.src.len()
    }

    fn skip_ws(&mut self) -> bool {
        let start = self.pos;
        let bytes = self.src.as_bytes();
        while self.pos < bytes.len() && is_xml_whitespace_byte(bytes[self.pos]) {
            self.pos += 1;
        }
        self.pos > start
    }

    fn read_name(&mut self) -> Result<&'a str> {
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

    fn expect_byte(&mut self, expected: u8) -> Result<()> {
        let bytes = self.src.as_bytes();
        if self.pos < bytes.len() && bytes[self.pos] == expected {
            self.pos += 1;
            Ok(())
        } else {
            Err(Error::xml(format!("expected '{}'", expected as char)))
        }
    }

    fn read_quoted(&mut self) -> Result<&'a str> {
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

/// Streaming byte source that transparently decodes UTF-8 (fast path), UTF-16LE/BE,
/// or declared single-byte encodings into a UTF-8 buffer.
struct DecodedSource<R: Read> {
    reader: BufReader<R>,
    /// Optional `encoding_rs` streaming decoder when input is not UTF-8.
    decoder: Option<Decoder>,
    /// Current decoded UTF-8 buffer.
    utf8_buf: Vec<u8>,
    utf8_pos: usize,
    raw_eof: bool,
    bom_checked: bool,
    encoding_locked: bool,
}

impl<R: Read> DecodedSource<R> {
    fn new(reader: R) -> Result<Self> {
        let mut src = Self {
            reader: BufReader::with_capacity(32 * 1024, reader),
            decoder: None,
            utf8_buf: Vec::new(),
            utf8_pos: 0,
            raw_eof: false,
            bom_checked: false,
            encoding_locked: false,
        };
        src.detect_bom()?;
        Ok(src)
    }

    fn detect_bom(&mut self) -> Result<()> {
        if self.bom_checked {
            return Ok(());
        }
        self.bom_checked = true;

        // Ensure we have up to 4 initial bytes to inspect BOM / UTF-16 signature.
        let mut prefix = [0u8; 4];
        let mut got = 0usize;
        while got < 4 {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                self.raw_eof = true;
                break;
            }
            let take = chunk.len().min(4 - got);
            prefix[got..got + take].copy_from_slice(&chunk[..take]);
            self.reader.consume(take);
            got += take;
        }
        let p = &prefix[..got];

        if p.starts_with(&[0xEF, 0xBB, 0xBF]) {
            // UTF-8 BOM: strip BOM and buffer remaining byte if any.
            self.utf8_buf.extend_from_slice(&p[3..]);
            self.encoding_locked = true;
        } else if p.starts_with(&[0xFF, 0xFE]) {
            // UTF-16LE BOM.
            self.decoder = Some(UTF_16LE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(&p[2..], self.raw_eof)?;
        } else if p.starts_with(&[0xFE, 0xFF]) {
            // UTF-16BE BOM.
            self.decoder = Some(UTF_16BE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(&p[2..], self.raw_eof)?;
        } else if got >= 4 && p[0] == 0x00 && p[1] == b'<' && p[2] == 0x00 {
            // UTF-16BE without BOM.
            self.decoder = Some(UTF_16BE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(p, self.raw_eof)?;
        } else if got >= 4 && p[0] == b'<' && p[1] == 0x00 && p[3] == 0x00 {
            // UTF-16LE without BOM.
            self.decoder = Some(UTF_16LE.new_decoder_without_bom_handling());
            self.encoding_locked = true;
            self.decode_raw_chunk(p, self.raw_eof)?;
        } else {
            // Default UTF-8 (may still switch encoding after `<?xml ... encoding="..." ?>`).
            self.utf8_buf.extend_from_slice(p);
        }
        Ok(())
    }

    fn apply_declared_encoding(&mut self, label: &str) -> Result<()> {
        let Some(enc) = Encoding::for_label(label.as_bytes()) else {
            return Err(Error::xml(format!("unsupported XML encoding {label:?}")));
        };
        if enc == UTF_8 {
            self.encoding_locked = true;
            return Ok(());
        }
        if self.encoding_locked {
            // BOM already determined UTF-8 or UTF-16; allow compatible UTF-16 declaration.
            if (enc == UTF_16LE || enc == UTF_16BE) && self.decoder.is_some() {
                return Ok(());
            }
            return Ok(());
        }
        // Switch decoder for remaining buffered bytes + stream.
        let remaining = self.utf8_buf[self.utf8_pos..].to_vec();
        self.utf8_buf.clear();
        self.utf8_pos = 0;
        self.decoder = Some(enc.new_decoder_without_bom_handling());
        self.encoding_locked = true;
        if !remaining.is_empty() {
            self.decode_raw_chunk(&remaining, self.raw_eof)?;
        }
        Ok(())
    }

    fn decode_raw_chunk(&mut self, raw: &[u8], last: bool) -> Result<()> {
        let Some(dec) = self.decoder.as_mut() else {
            self.utf8_buf.extend_from_slice(raw);
            return Ok(());
        };
        let mut src = raw;
        let mut tmp = [0u8; 8192];
        loop {
            let (result, read, written, had_errors) = dec.decode_to_utf8(src, &mut tmp, last);
            if had_errors {
                return Err(Error::xml(
                    "invalid byte sequence for declared XML encoding",
                ));
            }
            self.utf8_buf.extend_from_slice(&tmp[..written]);
            src = &src[read..];
            match result {
                encoding_rs::CoderResult::InputEmpty => break,
                encoding_rs::CoderResult::OutputFull => continue,
            }
        }
        Ok(())
    }

    fn fill(&mut self) -> Result<&[u8]> {
        if self.utf8_pos < self.utf8_buf.len() {
            return Ok(&self.utf8_buf[self.utf8_pos..]);
        }
        self.utf8_buf.clear();
        self.utf8_pos = 0;

        if self.raw_eof {
            return Ok(&[]);
        }

        let chunk = self.reader.fill_buf()?;
        if chunk.is_empty() {
            self.raw_eof = true;
            if self.decoder.is_some() {
                self.decode_raw_chunk(&[], true)?;
            }
            return Ok(&self.utf8_buf[self.utf8_pos..]);
        }

        let copy = chunk.to_vec();
        self.reader.consume(copy.len());
        if self.decoder.is_some() {
            self.decode_raw_chunk(&copy, false)?;
        } else {
            self.utf8_buf = copy;
        }
        Ok(&self.utf8_buf[self.utf8_pos..])
    }

    fn ensure_len(&mut self, needed: usize) -> Result<&[u8]> {
        while self.utf8_buf.len() - self.utf8_pos < needed && !self.raw_eof {
            if self.utf8_pos > 0 {
                self.utf8_buf.drain(..self.utf8_pos);
                self.utf8_pos = 0;
            }
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                self.raw_eof = true;
                if self.decoder.is_some() {
                    self.decode_raw_chunk(&[], true)?;
                }
                break;
            }
            let copy = chunk.to_vec();
            self.reader.consume(copy.len());
            if self.decoder.is_some() {
                self.decode_raw_chunk(&copy, false)?;
            } else {
                self.utf8_buf.extend_from_slice(&copy);
            }
        }
        Ok(&self.utf8_buf[self.utf8_pos..])
    }

    fn peek_byte(&mut self) -> Result<Option<u8>> {
        let buf = self.fill()?;
        Ok(buf.first().copied())
    }

    fn starts_with(&mut self, prefix: &[u8]) -> Result<bool> {
        let buf = self.ensure_len(prefix.len())?;
        Ok(buf.starts_with(prefix))
    }

    fn consume(&mut self, n: usize) -> Result<()> {
        let _ = self.ensure_len(n)?;
        if self.utf8_buf.len() - self.utf8_pos < n {
            return Err(Error::xml("unexpected EOF in XML stream"));
        }
        self.utf8_pos += n;
        Ok(())
    }

    fn read_until_byte(&mut self, needle: u8, out: &mut Vec<u8>) -> Result<()> {
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                return Ok(());
            }
            if let Some(pos) = memchr(needle, buf) {
                out.extend_from_slice(&buf[..pos]);
                self.utf8_pos += pos;
                return Ok(());
            }
            out.extend_from_slice(buf);
            self.utf8_pos = self.utf8_buf.len();
        }
    }

    fn read_until_seq(&mut self, seq: &[u8], out: &mut Vec<u8>) -> Result<()> {
        debug_assert!(!seq.is_empty());
        let first = seq[0];
        loop {
            let buf = self.ensure_len(seq.len())?;
            if buf.len() < seq.len() {
                return Err(Error::xml(format!(
                    "unexpected EOF while searching for '{}'",
                    String::from_utf8_lossy(seq)
                )));
            }
            if let Some(pos) = memchr(first, buf) {
                if pos + seq.len() <= buf.len() {
                    if &buf[pos..pos + seq.len()] == seq {
                        out.extend_from_slice(&buf[..pos]);
                        self.utf8_pos += pos + seq.len();
                        return Ok(());
                    }
                    out.extend_from_slice(&buf[..=pos]);
                    self.utf8_pos += pos + 1;
                } else {
                    out.extend_from_slice(&buf[..pos]);
                    self.utf8_pos += pos;
                }
            } else {
                out.extend_from_slice(buf);
                self.utf8_pos = self.utf8_buf.len();
            }
        }
    }

    /// Reads the inside of a start tag up to the closing `>` (respecting quoted strings)
    /// and consumes the closing `>`.
    fn read_tag_body(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let mut quote: Option<u8> = None;
        loop {
            let buf = self.fill()?;
            if buf.is_empty() {
                return Err(Error::xml("unterminated XML start tag"));
            }
            if let Some(q) = quote {
                if let Some(pos) = memchr(q, buf) {
                    out.extend_from_slice(&buf[..=pos]);
                    self.utf8_pos += pos + 1;
                    quote = None;
                } else {
                    out.extend_from_slice(buf);
                    self.utf8_pos = self.utf8_buf.len();
                }
            } else {
                // Find the earliest of '>', '"', '\''.
                let gt = memchr(b'>', buf);
                let q = memchr2(b'"', b'\'', buf);
                match (gt, q) {
                    (Some(g), Some(qp)) if g < qp => {
                        out.extend_from_slice(&buf[..g]);
                        self.utf8_pos += g + 1;
                        return Ok(());
                    }
                    (Some(g), None) => {
                        out.extend_from_slice(&buf[..g]);
                        self.utf8_pos += g + 1;
                        return Ok(());
                    }
                    (_, Some(qp)) => {
                        quote = Some(buf[qp]);
                        out.extend_from_slice(&buf[..=qp]);
                        self.utf8_pos += qp + 1;
                    }
                    (None, None) => {
                        out.extend_from_slice(buf);
                        self.utf8_pos = self.utf8_buf.len();
                    }
                }
            }
        }
    }
}

impl From<io::Error> for XmlReader<io::Empty> {
    fn from(_: io::Error) -> Self {
        unreachable!()
    }
}
