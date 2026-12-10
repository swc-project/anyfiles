//! OPC `.rels` relationship parsing, resolution, and serialization (ECMA-376 Part 2 §9.3).

use std::io::{Read, Write};

use crate::ooxml::error::{Error, ErrorReason, Result};
use crate::ooxml::ns::{self, PACKAGE_RELS};
use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::chars::is_valid_ncname;
use crate::ooxml::xml::{XmlEvent, XmlReader, XmlReaderOptions, XmlWriter};

/// Whether an OPC relationship target points to an internal package part or an external resource.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum TargetMode {
    /// Target is an OPC part inside this package (default when omitted in XML).
    #[default]
    Internal,
    /// Target is an external URI (never fetched or dereferenced by this library).
    External,
}

/// A single `<Relationship>` entry inside a `.rels` part.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Relationship {
    /// Relationship identifier, unique within its `.rels` part (e.g. `"rId1"`).
    pub id: String,
    /// Relationship type URI (preserving Strict or Transitional spelling).
    pub rel_type: String,
    /// Target URI as stored (relative/absolute OPC path for Internal, or external URI).
    pub target: String,
    /// Target mode (`Internal` or `External`).
    pub target_mode: TargetMode,
}

impl Relationship {
    /// Resolves an internal relationship target relative to `source_part` (or package root
    /// when `source_part` is `None`).
    ///
    /// Rejects external relationships without ever touching the network or filesystem.
    pub fn resolve_internal(&self, source_part: Option<&PartName>) -> Result<PartName> {
        if self.target_mode == TargetMode::External {
            return Err(Error::unsupported(
                Some(ErrorReason::UnsupportedEdit),
                format!(
                    "relationship {} has External target mode and cannot be resolved as a package part",
                    self.id
                ),
            ));
        }
        match source_part {
            Some(src) => src.resolve_relative(&self.target),
            None => PartName::resolve_from_root(&self.target),
        }
    }
}

/// Ordered collection of OPC relationships belonging to the package root or a single part.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Relationships {
    items: Vec<Relationship>,
}

impl Relationships {
    /// Creates an empty relationship collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if there are no relationships.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Returns the number of relationships.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns all relationships in stored order.
    pub fn all(&self) -> &[Relationship] {
        &self.items
    }

    /// Looks up a relationship by exact `Id`.
    pub fn by_id(&self, id: &str) -> Option<&Relationship> {
        self.items.iter().find(|r| r.id == id)
    }

    /// Mutably looks up a relationship by exact `Id`.
    pub fn by_id_mut(&mut self, id: &str) -> Option<&mut Relationship> {
        self.items.iter_mut().find(|r| r.id == id)
    }

    /// Iterates over all relationships matching `rel_type` (matching both Strict and
    /// Transitional OOXML variants).
    pub fn by_type<'a, 'b>(
        &'a self,
        rel_type: &'b str,
    ) -> impl Iterator<Item = &'a Relationship> + use<'a, 'b> {
        self.items
            .iter()
            .filter(move |r| ns::rel_type_matches(&r.rel_type, rel_type))
    }

    /// Returns the first relationship matching `rel_type` (Strict or Transitional).
    pub fn first_by_type(&self, rel_type: &str) -> Option<&Relationship> {
        self.items
            .iter()
            .find(|r| ns::rel_type_matches(&r.rel_type, rel_type))
    }

    /// Generates the next unused `rIdN` identifier (1-based).
    pub fn next_id(&self) -> String {
        let mut n: u64 = 1;
        loop {
            let candidate = format!("rId{n}");
            if self.by_id(&candidate).is_none() {
                return candidate;
            }
            n += 1;
        }
    }

    /// Adds a new relationship with an automatically assigned `rIdN` and returns its ID.
    pub fn add(
        &mut self,
        rel_type: impl Into<String>,
        target: impl Into<String>,
        target_mode: TargetMode,
    ) -> String {
        let id = self.next_id();
        self.items.push(Relationship {
            id: id.clone(),
            rel_type: rel_type.into(),
            target: target.into(),
            target_mode,
        });
        id
    }

    /// Adds a relationship with a caller-specified `Id`, rejecting duplicate or invalid IDs.
    pub fn add_with_id(&mut self, rel: Relationship) -> Result<()> {
        if !is_valid_ncname(&rel.id) {
            return Err(Error::value(
                None,
                format!("invalid relationship Id {:?}", rel.id),
            ));
        }
        if self.by_id(&rel.id).is_some() {
            return Err(Error::value(
                None,
                format!("duplicate relationship Id {:?}", rel.id),
            ));
        }
        self.items.push(rel);
        Ok(())
    }

    /// Removes the relationship with the given `Id` and returns it if present.
    pub fn remove(&mut self, id: &str) -> Option<Relationship> {
        let pos = self.items.iter().position(|r| r.id == id)?;
        Some(self.items.remove(pos))
    }

    /// Removes all relationships matching `rel_type` (Strict or Transitional) and returns them.
    pub fn remove_by_type(&mut self, rel_type: &str) -> Vec<Relationship> {
        let mut removed = Vec::new();
        let mut i = 0;
        while i < self.items.len() {
            if ns::rel_type_matches(&self.items[i].rel_type, rel_type) {
                removed.push(self.items.remove(i));
            } else {
                i += 1;
            }
        }
        removed
    }

    /// Parses a `.rels` XML part from `reader`.
    pub fn parse<R: Read>(reader: R, max_depth: usize, part_name: &PartName) -> Result<Self> {
        let mut xml = XmlReader::new(
            reader,
            XmlReaderOptions {
                max_depth,
                fragment: false,
            },
        )?;
        let mut rels = Self::new();
        let mut in_root = false;

        loop {
            match xml.next_event()? {
                XmlEvent::StartElement(se) => {
                    if !in_root {
                        if !se.name.matches(Some(PACKAGE_RELS), "Relationships") {
                            return Err(Error::xml(format!(
                                "unexpected root element <{}> in relationships part",
                                se.name.lexical_name()
                            ))
                            .with_part(part_name.as_str()));
                        }
                        in_root = true;
                        continue;
                    }
                    if se.name.matches(Some(PACKAGE_RELS), "Relationship") {
                        let id = se
                            .attr("Id")
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                Error::xml("Relationship element missing Id attribute")
                                    .with_part(part_name.as_str())
                            })?
                            .to_owned();
                        let rel_type = se
                            .attr("Type")
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                Error::xml("Relationship element missing Type attribute")
                                    .with_part(part_name.as_str())
                            })?
                            .to_owned();
                        let target = se
                            .attr("Target")
                            .ok_or_else(|| {
                                Error::xml("Relationship element missing Target attribute")
                                    .with_part(part_name.as_str())
                            })?
                            .to_owned();
                        let target_mode = match se.attr("TargetMode") {
                            None | Some("Internal") => TargetMode::Internal,
                            Some("External") => TargetMode::External,
                            Some(other) => {
                                return Err(Error::xml(format!(
                                    "invalid Relationship TargetMode {other:?}"
                                ))
                                .with_part(part_name.as_str()));
                            }
                        };
                        if !is_valid_ncname(&id) {
                            return Err(Error::xml(format!("invalid Relationship Id {id:?}"))
                                .with_part(part_name.as_str()));
                        }
                        if rels.by_id(&id).is_some() {
                            return Err(Error::xml(format!("duplicate Relationship Id {id:?}"))
                                .with_part(part_name.as_str()));
                        }
                        rels.items.push(Relationship {
                            id,
                            rel_type,
                            target,
                            target_mode,
                        });
                        xml.skip_element()?;
                    } else {
                        xml.skip_element()?;
                    }
                }
                XmlEvent::Eof => break,
                _ => {}
            }
        }

        if !in_root {
            return Err(Error::xml("empty relationships part").with_part(part_name.as_str()));
        }
        Ok(rels)
    }

    /// Writes this relationship collection as a `.rels` XML part to `writer`.
    pub fn write_to<W: Write>(&self, writer: W) -> Result<()> {
        let mut w = XmlWriter::new(writer);
        w.write_xml_decl(Some(true))?;
        let mut root = w.start_element("Relationships")?;
        root.ns(None, PACKAGE_RELS)?;
        root.finish()?;

        for rel in &self.items {
            let mut el = w.start_element("Relationship")?;
            el.attr("Id", &rel.id)?;
            el.attr("Type", &rel.rel_type)?;
            el.attr("Target", &rel.target)?;
            if rel.target_mode == TargetMode::External {
                el.attr("TargetMode", "External")?;
            }
            el.finish_empty()?;
        }

        w.end_element("Relationships")?;
        Ok(())
    }

    /// Serializes this relationship collection to UTF-8 bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out)?;
        Ok(out)
    }
}
