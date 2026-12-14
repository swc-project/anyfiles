//! Streaming XML 1.0 writer.

use std::io::Write;

use crate::ooxml::error::{Error, Result};
use crate::ooxml::xml::chars::{is_valid_name, is_xml_char};
use crate::ooxml::xml::reader::NsDecl;

/// Streaming XML 1.0 writer writing directly to any `io::Write`.
pub struct XmlWriter<W: Write> {
    writer: W,
}

impl<W: Write> XmlWriter<W> {
    /// Creates a new `XmlWriter` wrapping `writer`.
    pub fn new(writer: W) -> Self {
        Self { writer }
    }

    /// Returns a mutable reference to the underlying writer.
    pub fn inner_mut(&mut self) -> &mut W {
        &mut self.writer
    }

    /// Consumes the writer and returns the underlying sink.
    pub fn into_inner(self) -> W {
        self.writer
    }

    /// Writes `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>` (or without `standalone`).
    pub fn write_xml_decl(&mut self, standalone: Option<bool>) -> Result<()> {
        match standalone {
            Some(true) => {
                self.writer
                    .write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>")?;
            }
            Some(false) => {
                self.writer
                    .write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>")?;
            }
            None => {
                self.writer
                    .write_all(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>")?;
            }
        }
        Ok(())
    }

    /// Begins writing a start tag `<name` and returns a builder for namespace declarations
    /// and attributes.
    pub fn start_element(&mut self, name: &str) -> Result<ElementStart<'_, W>> {
        self.writer.write_all(b"<")?;
        self.writer.write_all(name.as_bytes())?;
        Ok(ElementStart {
            writer: &mut self.writer,
        })
    }

    /// Writes a closing tag `</name>`.
    pub fn end_element(&mut self, name: &str) -> Result<()> {
        self.writer.write_all(b"</")?;
        self.writer.write_all(name.as_bytes())?;
        self.writer.write_all(b">")?;
        Ok(())
    }

    /// Writes escaped XML character data.
    ///
    /// Escapes `&`, `<`, `>`, and `\r` (preserving `\r` across XML line-ending normalization).
    pub fn write_text(&mut self, text: &str) -> Result<()> {
        write_escaped_text(&mut self.writer, text)
    }

    /// Writes a CDATA section (`<![CDATA[...]]>`), splitting any interior `]]>` safely.
    pub fn write_cdata(&mut self, text: &str) -> Result<()> {
        for c in text.chars() {
            if !is_xml_char(c) {
                return Err(Error::xml(format!(
                    "cannot write illegal XML 1.0 character U+{:04X} in CDATA",
                    c as u32
                )));
            }
        }
        self.writer.write_all(b"<![CDATA[")?;
        let mut rest = text;
        while let Some(pos) = rest.find("]]>") {
            self.writer.write_all(&rest.as_bytes()[..pos])?;
            self.writer.write_all(b"]]]]><![CDATA[>")?;
            rest = &rest[pos + 3..];
        }
        self.writer.write_all(rest.as_bytes())?;
        self.writer.write_all(b"]]>")?;
        Ok(())
    }

    /// Writes an XML comment (`<!--...-->`).
    pub fn write_comment(&mut self, text: &str) -> Result<()> {
        if text.contains("--") || text.ends_with('-') {
            return Err(Error::xml(
                "XML comment cannot contain '--' or end with '-'",
            ));
        }
        for c in text.chars() {
            if !is_xml_char(c) {
                return Err(Error::xml(format!(
                    "cannot write illegal XML 1.0 character U+{:04X} in comment",
                    c as u32
                )));
            }
        }
        self.writer.write_all(b"<!--")?;
        self.writer.write_all(text.as_bytes())?;
        self.writer.write_all(b"-->")?;
        Ok(())
    }

    /// Writes a processing instruction (`<?target data?>`).
    ///
    /// The target must be an XML 1.0 `Name` other than `xml` (in any case), and the target
    /// and data must contain only XML 1.0 `Char`s.
    pub fn write_pi(&mut self, target: &str, data: Option<&str>) -> Result<()> {
        if !is_valid_name(target) || target.eq_ignore_ascii_case("xml") {
            return Err(Error::xml(format!(
                "invalid processing instruction target {target:?}"
            )));
        }
        if let Some(d) = data {
            if d.contains("?>") {
                return Err(Error::xml("processing instruction cannot contain '?>'"));
            }
            if let Some(c) = d.chars().find(|&c| !is_xml_char(c)) {
                return Err(Error::xml(format!(
                    "cannot write illegal XML 1.0 character U+{:04X} in processing instruction",
                    c as u32
                )));
            }
        }
        self.writer.write_all(b"<?")?;
        self.writer.write_all(target.as_bytes())?;
        if let Some(d) = data
            && !d.is_empty()
        {
            self.writer.write_all(b" ")?;
            self.writer.write_all(d.as_bytes())?;
        }
        self.writer.write_all(b"?>")?;
        Ok(())
    }
}

/// Builder for namespace declarations and attributes on an open XML start tag.
pub struct ElementStart<'a, W: Write> {
    writer: &'a mut W,
}

impl<W: Write> ElementStart<'_, W> {
    /// Writes a namespace declaration (`xmlns="..."` or `xmlns:prefix="..."`).
    pub fn ns(&mut self, prefix: Option<&str>, uri: &str) -> Result<&mut Self> {
        match prefix {
            Some(p) => {
                self.writer.write_all(b" xmlns:")?;
                self.writer.write_all(p.as_bytes())?;
            }
            None => {
                self.writer.write_all(b" xmlns")?;
            }
        }
        self.writer.write_all(b"=\"")?;
        write_escaped_attr(self.writer, uri)?;
        self.writer.write_all(b"\"")?;
        Ok(self)
    }

    /// Writes a [`NsDecl`].
    pub fn ns_decl(&mut self, decl: &NsDecl) -> Result<&mut Self> {
        self.ns(decl.prefix.as_deref(), &decl.uri)
    }

    /// Writes an attribute (`name="value"`).
    pub fn attr(&mut self, name: &str, value: &str) -> Result<&mut Self> {
        self.writer.write_all(b" ")?;
        self.writer.write_all(name.as_bytes())?;
        self.writer.write_all(b"=\"")?;
        write_escaped_attr(self.writer, value)?;
        self.writer.write_all(b"\"")?;
        Ok(self)
    }

    /// Closes the start tag with `>`.
    pub fn finish(self) -> Result<()> {
        self.writer.write_all(b">")?;
        Ok(())
    }

    /// Closes the start tag as a self-closing empty element with `/>`.
    pub fn finish_empty(self) -> Result<()> {
        self.writer.write_all(b"/>")?;
        Ok(())
    }
}

/// Writes XML text content with escaping for `&`, `<`, `>`, and `\r`.
///
/// Rejects characters outside the XML 1.0 `Char` production.
pub fn write_escaped_text<W: Write>(writer: &mut W, text: &str) -> Result<()> {
    for c in text.chars() {
        if !is_xml_char(c) {
            return Err(Error::xml(format!(
                "cannot write illegal XML 1.0 character U+{:04X} in text",
                c as u32
            )));
        }
    }
    let bytes = text.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let esc: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'\r' => b"&#xD;",
            _ => continue,
        };
        if i > last {
            writer.write_all(&bytes[last..i])?;
        }
        writer.write_all(esc)?;
        last = i + 1;
    }
    if last < bytes.len() {
        writer.write_all(&bytes[last..])?;
    }
    Ok(())
}

/// Writes XML attribute value content with escaping for `&`, `<`, `>`, `"`, `\r`, `\n`, and `\t`.
///
/// Rejects characters outside the XML 1.0 `Char` production.
pub fn write_escaped_attr<W: Write>(writer: &mut W, value: &str) -> Result<()> {
    for c in value.chars() {
        if !is_xml_char(c) {
            return Err(Error::xml(format!(
                "cannot write illegal XML 1.0 character U+{:04X} in attribute",
                c as u32
            )));
        }
    }
    let bytes = value.as_bytes();
    let mut last = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        let esc: &[u8] = match b {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            b'\r' => b"&#xD;",
            b'\n' => b"&#xA;",
            b'\t' => b"&#x9;",
            _ => continue,
        };
        if i > last {
            writer.write_all(&bytes[last..i])?;
        }
        writer.write_all(esc)?;
        last = i + 1;
    }
    if last < bytes.len() {
        writer.write_all(&bytes[last..])?;
    }
    Ok(())
}
