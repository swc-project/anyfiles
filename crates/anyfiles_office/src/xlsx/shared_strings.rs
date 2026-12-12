//! Shared strings table (`xl/sharedStrings.xml`): streaming scanner, random-access table,
//! and deduplicating writer table.

use std::collections::HashMap;
use std::io::{Read, Write};

use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::chars::{
    escape_excel_xstring, needs_xml_space_preserve, unescape_excel_xstring,
};
use crate::ooxml::xml::{
    XmlDocument, XmlElement, XmlEvent, XmlNode, XmlReader, XmlReaderOptions, XmlWriter,
};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::{build_font_element_tagged, parse_font_element};
use crate::xlsx::types::{XlsxRun, XlsxSharedStringEntry};

/// Pull-based streaming iterator over `<si>` entries in `xl/sharedStrings.xml`.
///
/// Consumes entries one at a time without retaining the whole table in memory.
pub struct SharedStringScanner<R: Read> {
    reader: Option<XmlReader<R>>,
    next_index: u32,
    in_sst: bool,
    finished: bool,
}

impl<R: Read> SharedStringScanner<R> {
    /// Creates an empty scanner (for workbooks with no shared-strings part).
    pub fn empty() -> Self {
        Self {
            reader: None,
            next_index: 0,
            in_sst: false,
            finished: true,
        }
    }

    /// Creates a streaming scanner over an XML reader for `xl/sharedStrings.xml`.
    pub fn new(reader: R, max_depth: usize) -> XlsxResult<Self> {
        let xml = XmlReader::new(
            reader,
            XmlReaderOptions {
                max_depth,
                fragment: false,
            },
        )?;
        Ok(Self {
            reader: Some(xml),
            next_index: 0,
            in_sst: false,
            finished: false,
        })
    }

    /// Pulls the next `<si>` entry in file order, or `Ok(None)` at EOF.
    pub fn next_entry(&mut self) -> XlsxResult<Option<XlsxSharedStringEntry>> {
        if self.finished {
            return Ok(None);
        }
        let Some(xml) = self.reader.as_mut() else {
            self.finished = true;
            return Ok(None);
        };

        loop {
            match xml.next_event()? {
                XmlEvent::StartElement(se) => {
                    if !self.in_sst {
                        if !se.name.matches(Some(SPREADSHEETML), "sst") {
                            self.finished = true;
                            return Err(XlsxError::invalid(
                                Some(XlsxErrorReason::InvalidXml),
                                format!(
                                    "unexpected root element <{}> in sharedStrings.xml",
                                    se.name.lexical_name()
                                ),
                            ));
                        }
                        self.in_sst = true;
                        continue;
                    }
                    if se.name.matches(Some(SPREADSHEETML), "si") {
                        let entry = read_si_entry(xml, self.next_index)?;
                        self.next_index = self.next_index.saturating_add(1);
                        return Ok(Some(entry));
                    }
                    xml.skip_element()?;
                }
                XmlEvent::Eof => {
                    self.finished = true;
                    if !self.in_sst {
                        return Err(XlsxError::invalid(
                            Some(XlsxErrorReason::InvalidXml),
                            "empty sharedStrings.xml",
                        ));
                    }
                    return Ok(None);
                }
                _ => {}
            }
        }
    }
}

/// Reads a single `<si>` element body after its start tag has been consumed.
pub(crate) fn read_si_entry<R: Read>(
    xml: &mut XmlReader<R>,
    index: u32,
) -> XlsxResult<XlsxSharedStringEntry> {
    let mut plain_text = String::new();
    let mut runs: Vec<XlsxRun> = Vec::new();
    let mut is_rich = false;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "t") {
                    let raw = read_element_text(xml)?;
                    plain_text.push_str(&unescape_excel_xstring(&raw));
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "r") {
                    is_rich = true;
                    let run = read_rich_run(xml)?;
                    plain_text.push_str(&run.text);
                    runs.push(run);
                } else if depth == 1
                    && (se.name.matches(Some(SPREADSHEETML), "rPh")
                        || se.name.matches(Some(SPREADSHEETML), "phoneticPr"))
                {
                    // Exclude phonetic annotations per spec.
                    xml.skip_element()?;
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => {
                depth -= 1;
            }
            XmlEvent::Eof => {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    "unexpected EOF inside <si>",
                ));
            }
            _ => {}
        }
    }

    Ok(XlsxSharedStringEntry {
        index,
        text: plain_text,
        runs: if is_rich { Some(runs) } else { None },
    })
}

/// Reads `<r>` contents after its start tag has been consumed.
pub(crate) fn read_rich_run<R: Read>(xml: &mut XmlReader<R>) -> XlsxResult<XlsxRun> {
    let mut text = String::new();
    let mut font = None;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "t") {
                    let raw = read_element_text(xml)?;
                    text.push_str(&unescape_excel_xstring(&raw));
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "rPr") {
                    let rpr_el = read_subtree_element(xml, se)?;
                    font = Some(parse_font_element(&rpr_el));
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    "unexpected EOF inside <r>",
                ));
            }
            _ => {}
        }
    }

    Ok(XlsxRun { text, font })
}

/// Reads all character data inside the currently opened element and consumes its closing tag.
pub(crate) fn read_element_text<R: Read>(xml: &mut XmlReader<R>) -> XlsxResult<String> {
    let mut out = String::new();
    let mut depth = 1usize;
    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::Text(t) | XmlEvent::CData(t) => out.push_str(&t),
            XmlEvent::StartElement(_) => depth += 1,
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    "unexpected EOF reading text element",
                ));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Reads an element subtree starting from an already-consumed [`StartElement`].
pub(crate) fn read_subtree_element<R: Read>(
    xml: &mut XmlReader<R>,
    start: crate::ooxml::xml::StartElement,
) -> XlsxResult<XmlElement> {
    let mut stack = vec![XmlElement {
        name: start.name,
        ns_decls: start.ns_decls,
        attributes: start.attributes,
        children: Vec::new(),
    }];

    while stack.last().is_some() {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                stack.push(XmlElement {
                    name: se.name,
                    ns_decls: se.ns_decls,
                    attributes: se.attributes,
                    children: Vec::new(),
                });
            }
            XmlEvent::EndElement(_) => {
                let done = stack.pop().expect("non-empty stack");
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode::Element(done));
                } else {
                    return Ok(done);
                }
            }
            XmlEvent::Text(t) => {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode::Text(t));
                }
            }
            XmlEvent::CData(c) => {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode::CData(c));
                }
            }
            XmlEvent::Comment(c) => {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode::Comment(c));
                }
            }
            XmlEvent::ProcessingInstruction { target, data } => {
                if let Some(parent) = stack.last_mut() {
                    parent
                        .children
                        .push(XmlNode::ProcessingInstruction { target, data });
                }
            }
            XmlEvent::XmlDecl(_) => {}
            XmlEvent::Eof => {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    "unexpected EOF inside XML subtree",
                ));
            }
        }
    }
    unreachable!()
}

/// In-memory shared string table for workbook editing and shared-string writing.
#[derive(Clone, Debug, Default)]
pub struct SharedStringTable {
    entries: Vec<XlsxSharedStringEntry>,
    plain_index: HashMap<String, u32>,
    total_count: u64,
}

impl SharedStringTable {
    /// Creates an empty shared-string table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads an entire `xl/sharedStrings.xml` stream into memory.
    pub fn load<R: Read>(reader: R, max_depth: usize) -> XlsxResult<Self> {
        let mut scanner = SharedStringScanner::new(reader, max_depth)?;
        let mut table = Self::new();
        while let Some(entry) = scanner.next_entry()? {
            if entry.runs.is_none() {
                table
                    .plain_index
                    .entry(entry.text.clone())
                    .or_insert(entry.index);
            }
            table.entries.push(entry);
        }
        Ok(table)
    }

    /// Returns the number of unique `<si>` entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up an entry by zero-based index.
    pub fn get(&self, index: u32) -> Option<&XlsxSharedStringEntry> {
        self.entries.get(index as usize)
    }

    /// Returns all entries in index order.
    pub fn entries(&self) -> &[XlsxSharedStringEntry] {
        &self.entries
    }

    /// Interns a plain string and returns its zero-based index.
    pub fn intern_plain(&mut self, text: &str) -> u32 {
        self.total_count += 1;
        if let Some(&idx) = self.plain_index.get(text) {
            return idx;
        }
        let idx = self.entries.len() as u32;
        self.entries.push(XlsxSharedStringEntry {
            index: idx,
            text: text.to_owned(),
            runs: None,
        });
        self.plain_index.insert(text.to_owned(), idx);
        idx
    }

    /// Interns a rich-text entry and returns its zero-based index.
    pub fn intern_rich(&mut self, runs: &[XlsxRun]) -> u32 {
        self.total_count += 1;
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.runs.as_deref() == Some(runs))
        {
            return pos as u32;
        }
        let idx = self.entries.len() as u32;
        self.entries.push(XlsxSharedStringEntry {
            index: idx,
            text,
            runs: Some(runs.to_vec()),
        });
        idx
    }

    /// Writes `xl/sharedStrings.xml` in `dialect` to `writer`.
    pub fn write_to<W: Write>(&self, writer: W, dialect: Dialect) -> XlsxResult<()> {
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
        let mut w = XmlWriter::new(writer);
        w.write_xml_decl(Some(true))?;
        let mut root = w.start_element("sst")?;
        root.ns(None, s_ns)?;
        root.attr(
            "count",
            &self.total_count.max(self.entries.len() as u64).to_string(),
        )?;
        root.attr("uniqueCount", &self.entries.len().to_string())?;
        root.finish()?;

        for entry in &self.entries {
            w.start_element("si")?.finish()?;
            if let Some(runs) = &entry.runs {
                write_rich_runs_xml(&mut w, runs, s_ns)?;
            } else {
                write_t_element(&mut w, &entry.text)?;
            }
            w.end_element("si")?;
        }
        w.end_element("sst")?;
        Ok(())
    }

    /// Serializes `xl/sharedStrings.xml` into owned bytes.
    pub fn to_bytes(&self, dialect: Dialect) -> XlsxResult<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out, dialect)?;
        Ok(out)
    }
}

/// Writes a `<t>` element with `ST_Xstring` escaping and `xml:space="preserve"` when needed.
pub fn write_t_element<W: Write>(w: &mut XmlWriter<W>, text: &str) -> XlsxResult<()> {
    let escaped = escape_excel_xstring(text);
    let mut t = w.start_element("t")?;
    if needs_xml_space_preserve(&escaped) {
        t.attr("xml:space", "preserve")?;
    }
    if escaped.is_empty() {
        t.finish_empty()?;
    } else {
        t.finish()?;
        w.write_text(&escaped)?;
        w.end_element("t")?;
    }
    Ok(())
}

/// Writes a sequence of `<r>` rich-text run elements to `w`.
pub fn write_rich_runs_xml<W: Write>(
    w: &mut XmlWriter<W>,
    runs: &[XlsxRun],
    s_ns: &str,
) -> XlsxResult<()> {
    for run in runs {
        w.start_element("r")?.finish()?;
        if let Some(font) = &run.font {
            let rpr = build_font_element_tagged(font, s_ns, true);
            if !rpr.children.is_empty() {
                // Serialize rPr directly using a tiny doc helper
                write_xml_element_raw(w, &rpr)?;
            }
        }
        write_t_element(w, &run.text)?;
        w.end_element("r")?;
    }
    Ok(())
}

/// Helper to write an [`XmlElement`] onto an active [`XmlWriter`].
pub fn write_xml_element_raw<W: Write>(w: &mut XmlWriter<W>, el: &XmlElement) -> XlsxResult<()> {
    let lexical = el.name.lexical_name();
    let mut start = w.start_element(&lexical)?;
    for decl in &el.ns_decls {
        start.ns_decl(decl)?;
    }
    for attr in &el.attributes {
        start.attr(&attr.name.lexical_name(), &attr.value)?;
    }
    if el.children.is_empty() {
        start.finish_empty()?;
    } else {
        start.finish()?;
        for child in &el.children {
            match child {
                XmlNode::Element(c) => write_xml_element_raw(w, c)?,
                XmlNode::Text(t) => w.write_text(t)?,
                XmlNode::CData(c) => w.write_cdata(c)?,
                XmlNode::Comment(c) => w.write_comment(c)?,
                XmlNode::ProcessingInstruction { target, data } => {
                    w.write_pi(target, data.as_deref())?;
                }
            }
        }
        w.end_element(&lexical)?;
    }
    Ok(())
}

/// Builds an `<is>` (inline string) [`XmlElement`] for DOM-based worksheet serialization.
pub fn build_inline_str_element(
    text: Option<&str>,
    runs: Option<&[XlsxRun]>,
    s_ns: &str,
) -> XmlElement {
    let mut is_el = XmlElement::new(crate::ooxml::xml::QName::new(
        Some(s_ns),
        None::<&str>,
        "is",
    ));
    if let Some(runs) = runs {
        for run in runs {
            let mut r_el =
                XmlElement::new(crate::ooxml::xml::QName::new(Some(s_ns), None::<&str>, "r"));
            if let Some(font) = &run.font {
                let rpr = build_font_element_tagged(font, s_ns, true);
                if !rpr.children.is_empty() {
                    r_el.children.push(XmlNode::Element(rpr));
                }
            }
            let escaped = escape_excel_xstring(&run.text);
            let mut t_el =
                XmlElement::new(crate::ooxml::xml::QName::new(Some(s_ns), None::<&str>, "t"));
            if needs_xml_space_preserve(&escaped) {
                t_el.set_attr(
                    crate::ooxml::xml::QName::new(Some(ns::XML), Some("xml"), "space"),
                    "preserve",
                );
            }
            t_el.set_text(escaped);
            r_el.children.push(XmlNode::Element(t_el));
            is_el.children.push(XmlNode::Element(r_el));
        }
    } else if let Some(text) = text {
        let escaped = escape_excel_xstring(text);
        let mut t_el =
            XmlElement::new(crate::ooxml::xml::QName::new(Some(s_ns), None::<&str>, "t"));
        if needs_xml_space_preserve(&escaped) {
            t_el.set_attr(
                crate::ooxml::xml::QName::new(Some(ns::XML), Some("xml"), "space"),
                "preserve",
            );
        }
        t_el.set_text(escaped);
        is_el.children.push(XmlNode::Element(t_el));
    }
    let _ = XmlDocument::new;
    is_el
}
