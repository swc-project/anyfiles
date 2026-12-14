//! Streaming W3C XML 1.0 (Fifth Edition) + Namespaces in XML 1.0 pull parser.
//!
//! Designed for bounded-memory OOXML processing:
//! - Rejects `<!DOCTYPE`, `<!ENTITY`, and all DTD declarations unconditionally.
//! - Resolves XML namespaces with live scope tracking and duplicate-attribute detection.
//! - Supports UTF-8 (fast pass-through), UTF-16LE/BE (BOM or auto-detected), and
//!   declared single-byte encodings via `encoding_rs`.
//! - Enforces XML 1.0 `Char` validation, line-ending normalization, attribute-value
//!   normalization, and configurable element nesting depth limits.

mod decode;
mod source;

use std::collections::HashSet;
use std::io::{self, Read};

use decode::{
    TagCursor, decode_text, is_xml_ws_char, normalize_line_endings, parse_xml_decl,
    validate_xml_utf8,
};
use source::DecodedSource;

use crate::ooxml::error::{Error, Result};
use crate::ooxml::ns::{self, XML, XMLNS};
use crate::ooxml::xml::chars::{
    is_valid_name, is_valid_ncname, is_valid_qname, is_xml_whitespace_byte,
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
        let (target, data) = match s.find(is_xml_ws_char) {
            Some(pos) => (&s[..pos], Some(s[pos..].trim_start_matches(is_xml_ws_char))),
            None => (s.as_str(), None),
        };

        // XML 1.0 `PITarget` is a `Name`, which allows ':'.
        if !is_valid_name(target) {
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
        let mut seen_raw_names: HashSet<&str> = HashSet::new();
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
            if !seen_raw_names.insert(attr_name) {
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
        let mut seen_expanded_names: HashSet<(Option<String>, String)> = HashSet::new();
        for (name, val) in raw_attrs {
            if name == "xmlns" || name.starts_with("xmlns:") {
                continue;
            }
            let attr_qname = self.resolve_qname(name, false)?;
            if !seen_expanded_names.insert((attr_qname.namespace.clone(), attr_qname.local.clone()))
            {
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

impl From<io::Error> for XmlReader<io::Empty> {
    fn from(_: io::Error) -> Self {
        unreachable!()
    }
}
