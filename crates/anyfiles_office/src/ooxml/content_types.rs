//! OPC `[Content_Types].xml` parsing and serialization (ECMA-376 Part 2 §10.1.2).

use std::io::{Read, Write};

use crate::ooxml::error::{Error, Result};
use crate::ooxml::ns::{CONTENT_TYPES, content_type};
use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::{XmlEvent, XmlReader, XmlReaderOptions, XmlWriter};

/// A `<Default Extension="..." ContentType="..."/>` entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefaultContentType {
    /// File extension without leading dot (matched ASCII case-insensitively).
    pub extension: String,
    /// Media type string.
    pub content_type: String,
}

/// An `<Override PartName="..." ContentType="..."/>` entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OverrideContentType {
    /// Canonical OPC part name (starting with `/`).
    pub part_name: PartName,
    /// Media type string.
    pub content_type: String,
}

/// Parsed `[Content_Types].xml` manifest for an OPC package.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ContentTypes {
    defaults: Vec<DefaultContentType>,
    overrides: Vec<OverrideContentType>,
}

impl ContentTypes {
    /// Creates an empty content types manifest.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Creates a new manifest pre-populated with standard `.rels` and `.xml` defaults.
    pub fn standard() -> Self {
        let mut ct = Self::empty();
        ct.set_default("rels", content_type::RELATIONSHIPS);
        ct.set_default("xml", content_type::XML);
        ct
    }

    /// Returns all `<Default>` entries in stored order.
    pub fn defaults(&self) -> &[DefaultContentType] {
        &self.defaults
    }

    /// Returns all `<Override>` entries in stored order.
    pub fn overrides(&self) -> &[OverrideContentType] {
        &self.overrides
    }

    /// Resolves the media type for `part_name` per ECMA-376 Part 2 §10.1.2.2:
    /// checks `<Override>` entries first (case-insensitively), then `<Default>` by extension.
    pub fn content_type_of(&self, part_name: &PartName) -> Option<&str> {
        if let Some(ov) = self
            .overrides
            .iter()
            .find(|o| o.part_name.eq_ignore_ascii_case(part_name))
        {
            return Some(&ov.content_type);
        }
        let ext = part_name.extension()?;
        self.defaults
            .iter()
            .find(|d| d.extension.eq_ignore_ascii_case(ext))
            .map(|d| d.content_type.as_str())
    }

    /// Adds or updates a `<Default>` extension mapping.
    pub fn set_default(&mut self, extension: impl Into<String>, media_type: impl Into<String>) {
        let ext = extension.into();
        let ext_trimmed = ext.strip_prefix('.').unwrap_or(&ext);
        let ct = media_type.into();
        if let Some(existing) = self
            .defaults
            .iter_mut()
            .find(|d| d.extension.eq_ignore_ascii_case(ext_trimmed))
        {
            existing.content_type = ct;
        } else {
            self.defaults.push(DefaultContentType {
                extension: ext_trimmed.to_owned(),
                content_type: ct,
            });
        }
    }

    /// Adds or updates an `<Override>` mapping for `part_name`.
    pub fn set_override(&mut self, part_name: PartName, media_type: impl Into<String>) {
        let ct = media_type.into();
        if let Some(existing) = self
            .overrides
            .iter_mut()
            .find(|o| o.part_name.eq_ignore_ascii_case(&part_name))
        {
            existing.part_name = part_name;
            existing.content_type = ct;
        } else {
            self.overrides.push(OverrideContentType {
                part_name,
                content_type: ct,
            });
        }
    }

    /// Removes any `<Override>` entry matching `part_name`.
    pub fn remove_override(&mut self, part_name: &PartName) -> bool {
        let before = self.overrides.len();
        self.overrides
            .retain(|o| !o.part_name.eq_ignore_ascii_case(part_name));
        self.overrides.len() != before
    }

    /// Ensures `part_name` resolves to `media_type`, adding an `<Override>` only if
    /// the current `<Default>` mapping does not already match `media_type`.
    pub fn ensure_part_type(&mut self, part_name: &PartName, media_type: &str) {
        if self
            .content_type_of(part_name)
            .is_some_and(|existing| existing.eq_ignore_ascii_case(media_type))
        {
            return;
        }
        self.set_override(part_name.clone(), media_type);
    }

    /// Parses `[Content_Types].xml` from `reader`.
    pub fn parse<R: Read>(reader: R, max_depth: usize) -> Result<Self> {
        let mut xml = XmlReader::new(
            reader,
            XmlReaderOptions {
                max_depth,
                fragment: false,
            },
        )?;
        let mut ct = Self::empty();
        let mut in_types = false;

        loop {
            match xml.next_event()? {
                XmlEvent::StartElement(se) => {
                    if !in_types {
                        if !se.name.matches(Some(CONTENT_TYPES), "Types") {
                            return Err(Error::xml(format!(
                                "unexpected root element <{}> in [Content_Types].xml",
                                se.name.lexical_name()
                            ))
                            .with_part("/[Content_Types].xml"));
                        }
                        in_types = true;
                        continue;
                    }
                    if se.name.matches(Some(CONTENT_TYPES), "Default") {
                        let ext =
                            se.attr("Extension")
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    Error::xml("Default element missing Extension attribute")
                                        .with_part("/[Content_Types].xml")
                                })?;
                        let media = se
                            .attr("ContentType")
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                Error::xml("Default element missing ContentType attribute")
                                    .with_part("/[Content_Types].xml")
                            })?;
                        if let Some(existing) = ct
                            .defaults
                            .iter()
                            .find(|d| d.extension.eq_ignore_ascii_case(ext))
                        {
                            if !existing.content_type.eq_ignore_ascii_case(media) {
                                return Err(Error::xml(format!(
                                    "conflicting duplicate Default extension {ext:?} in [Content_Types].xml"
                                ))
                                .with_part("/[Content_Types].xml"));
                            }
                        } else {
                            ct.defaults.push(DefaultContentType {
                                extension: ext.to_owned(),
                                content_type: media.to_owned(),
                            });
                        }
                        xml.skip_element()?;
                    } else if se.name.matches(Some(CONTENT_TYPES), "Override") {
                        let raw_part =
                            se.attr("PartName")
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| {
                                    Error::xml("Override element missing PartName attribute")
                                        .with_part("/[Content_Types].xml")
                                })?;
                        let part_name = PartName::parse(raw_part)
                            .map_err(|e| e.with_part("/[Content_Types].xml"))?;
                        let media = se
                            .attr("ContentType")
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                Error::xml("Override element missing ContentType attribute")
                                    .with_part("/[Content_Types].xml")
                            })?;
                        if let Some(existing) = ct
                            .overrides
                            .iter()
                            .find(|o| o.part_name.eq_ignore_ascii_case(&part_name))
                        {
                            if !existing.content_type.eq_ignore_ascii_case(media) {
                                return Err(Error::xml(format!(
                                    "conflicting duplicate Override PartName {part_name} in [Content_Types].xml"
                                ))
                                .with_part("/[Content_Types].xml"));
                            }
                        } else {
                            ct.overrides.push(OverrideContentType {
                                part_name,
                                content_type: media.to_owned(),
                            });
                        }
                        xml.skip_element()?;
                    } else {
                        xml.skip_element()?;
                    }
                }
                XmlEvent::Eof => break,
                _ => {}
            }
        }

        if !in_types {
            return Err(Error::xml("empty [Content_Types].xml").with_part("/[Content_Types].xml"));
        }
        Ok(ct)
    }

    /// Writes `[Content_Types].xml` to `writer`.
    pub fn write_to<W: Write>(&self, writer: W) -> Result<()> {
        let mut w = XmlWriter::new(writer);
        w.write_xml_decl(Some(true))?;
        let mut root = w.start_element("Types")?;
        root.ns(None, CONTENT_TYPES)?;
        root.finish()?;

        for d in &self.defaults {
            let mut el = w.start_element("Default")?;
            el.attr("Extension", &d.extension)?;
            el.attr("ContentType", &d.content_type)?;
            el.finish_empty()?;
        }
        for o in &self.overrides {
            let mut el = w.start_element("Override")?;
            el.attr("PartName", o.part_name.as_str())?;
            el.attr("ContentType", &o.content_type)?;
            el.finish_empty()?;
        }

        w.end_element("Types")?;
        Ok(())
    }

    /// Serializes `[Content_Types].xml` to UTF-8 bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out)?;
        Ok(out)
    }
}
