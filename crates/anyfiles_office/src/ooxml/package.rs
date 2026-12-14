//! High-level OPC package reader, lossless editable package, and streaming package builder
//! (ECMA-376 Part 2).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use crate::ooxml::content_types::ContentTypes;
use crate::ooxml::error::{Budget, Error, ErrorReason, Limits, Result};
use crate::ooxml::ns::{self, Dialect, content_type, rel_type};
use crate::ooxml::part_name::{PartKey, PartName};
use crate::ooxml::properties::{CoreProperties, CustomProperties, ExtendedProperties};
use crate::ooxml::relationships::{Relationships, TargetMode};
use crate::ooxml::xml::{XmlDocument, XmlReader, XmlReaderOptions, path as xml_path};
use crate::ooxml::zip::{
    ZipContainer, ZipEntryWriter, ZipPackageWriter, ZipPartReader, ZipSource, ZipWriteOptions,
    write_atomic_file,
};

/// Read-only, disk-backed, streaming OPC package reader.
///
/// Opens the ZIP central directory and reads only `[Content_Types].xml` and `/_rels/.rels`
/// upfront, leaving all document parts uninflated until explicitly opened.
pub struct PackageReader {
    container: ZipContainer,
    limits: Limits,
    budget: Budget,
    content_types: ContentTypes,
    package_rels: Relationships,
    dialect: Dialect,
    is_signed: bool,
}

impl PackageReader {
    /// Opens an OOXML package from `source`, enforcing `limits`.
    pub fn open(source: ZipSource, limits: Limits) -> Result<Self> {
        let container = ZipContainer::open(source, limits)?;
        let budget = Budget::new(limits.max_expanded_bytes);

        let ct_part = PartName::content_types();
        let ct_reader = container.open_part(&ct_part, budget.clone()).map_err(|e| {
            if e.kind == crate::ooxml::ErrorKind::Lookup {
                Error::invalid(
                    Some(ErrorReason::InvalidZip),
                    "OOXML package is missing /[Content_Types].xml",
                )
            } else {
                e
            }
        })?;
        let content_types = ContentTypes::parse(ct_reader, limits.max_xml_depth)?;

        let rels_part = PartName::package_rels();
        let package_rels = if container.contains(&rels_part) {
            let rels_reader = container.open_part(&rels_part, budget.clone())?;
            Relationships::parse(rels_reader, limits.max_xml_depth, &rels_part)?
        } else {
            Relationships::new()
        };

        let is_signed = package_rels
            .first_by_type(rel_type::DIGITAL_SIGNATURE_ORIGIN)
            .is_some();

        let dialect = package_rels
            .first_by_type(rel_type::OFFICE_DOCUMENT)
            .and_then(|r| ns::dialect_of_uri(&r.rel_type))
            .unwrap_or(Dialect::Transitional);

        Ok(Self {
            container,
            limits,
            budget,
            content_types,
            package_rels,
            dialect,
            is_signed,
        })
    }

    /// Returns the configured resource limits.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// Returns the shared expanded-bytes budget tracker.
    pub fn budget(&self) -> &Budget {
        &self.budget
    }

    /// Returns the detected OOXML conformance dialect (`Transitional` or `Strict`).
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// Returns `true` if the package declares an OPC digital signature origin relationship.
    pub fn is_signed(&self) -> bool {
        self.is_signed
    }

    /// Returns the parsed `[Content_Types].xml` manifest.
    pub fn content_types(&self) -> &ContentTypes {
        &self.content_types
    }

    /// Returns the parsed root `/_rels/.rels` relationships.
    pub fn package_rels(&self) -> &Relationships {
        &self.package_rels
    }

    /// Iterates over all OPC part names in archive order.
    pub fn part_names(&self) -> impl Iterator<Item = &PartName> {
        self.container.entries().iter().map(|e| &e.part_name)
    }

    /// Returns `true` if `part` exists in the package (ASCII case-insensitive).
    pub fn has_part(&self, part: &PartName) -> bool {
        self.container.contains(part)
    }

    /// Resolves the media type of `part` from `[Content_Types].xml`.
    pub fn content_type_of(&self, part: &PartName) -> Option<&str> {
        self.content_types.content_type_of(part)
    }

    /// Opens a streaming, CRC-verified, budget-enforced reader for `part`.
    pub fn open_part(&self, part: &PartName) -> Result<ZipPartReader> {
        self.container.open_part(part, self.budget.clone())
    }

    pub(crate) fn open_part_with_budget(
        &self,
        part: &PartName,
        budget: Budget,
    ) -> Result<ZipPartReader> {
        self.container.open_part(part, budget)
    }

    /// Reads the complete uncompressed bytes of `part`.
    pub fn read_part_bytes(&self, part: &PartName) -> Result<Vec<u8>> {
        self.container.read_part_bytes(part, self.budget.clone())
    }

    /// Opens a streaming pull [`XmlReader`] directly over the deflated stream of `part`.
    pub fn open_xml_part(&self, part: &PartName) -> Result<XmlReader<ZipPartReader>> {
        let reader = self.open_part(part)?;
        XmlReader::new(
            reader,
            XmlReaderOptions {
                max_depth: self.limits.max_xml_depth,
                fragment: false,
            },
        )
        .map_err(|e| e.with_part(part.as_str()))
    }

    /// Parses an XML part into a lossless [`XmlDocument`].
    pub fn read_xml_part(&self, part: &PartName) -> Result<XmlDocument> {
        let reader = self.open_part(part)?;
        XmlDocument::parse(reader, self.limits.max_xml_depth)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Reads the `.rels` relationships belonging to `part` (or returns empty if absent).
    pub fn read_part_rels(&self, part: &PartName) -> Result<Relationships> {
        let rels_part = part.rels_part();
        if !self.has_part(&rels_part) {
            return Ok(Relationships::new());
        }
        let reader = self.open_part(&rels_part)?;
        Relationships::parse(reader, self.limits.max_xml_depth, &rels_part)
    }

    /// Resolves the first package-level relationship matching `rel_type` (Strict or Transitional).
    pub fn resolve_package_rel(&self, rel_type: &str) -> Result<Option<PartName>> {
        let Some(rel) = self.package_rels.first_by_type(rel_type) else {
            return Ok(None);
        };
        let target = rel.resolve_internal(None)?;
        if !self.has_part(&target) {
            return Err(Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("relationship {} targets missing part {target}", rel.id),
            )
            .with_part(target.as_str()));
        }
        Ok(Some(target))
    }

    /// Resolves a relationship ID on `source_part` to its target internal OPC part.
    pub fn resolve_part_rel_by_id(&self, source_part: &PartName, id: &str) -> Result<PartName> {
        let rels = self.read_part_rels(source_part)?;
        let rel = rels.by_id(id).ok_or_else(|| {
            Error::lookup(
                Some(ErrorReason::MissingRelationship),
                format!("relationship {id:?} not found on {source_part}"),
            )
            .with_part(source_part.as_str())
        })?;
        let target = rel.resolve_internal(Some(source_part))?;
        if !self.has_part(&target) {
            return Err(Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("relationship {id:?} targets missing part {target}"),
            )
            .with_part(target.as_str()));
        }
        Ok(target)
    }

    /// Reads Core Properties (`docProps/core.xml`) via package relationships, if present.
    pub fn read_core_properties(&self) -> Result<Option<CoreProperties>> {
        let Some(part) = self.resolve_package_rel(rel_type::CORE_PROPERTIES)? else {
            return Ok(None);
        };
        let reader = self.open_part(&part)?;
        CoreProperties::parse(reader, self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Reads Extended Properties (`docProps/app.xml`) via package relationships, if present.
    pub fn read_extended_properties(&self) -> Result<Option<ExtendedProperties>> {
        let Some(part) = self.resolve_package_rel(rel_type::EXTENDED_PROPERTIES)? else {
            return Ok(None);
        };
        let reader = self.open_part(&part)?;
        ExtendedProperties::parse(reader, self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Reads Custom Properties (`docProps/custom.xml`) via package relationships, if present.
    pub fn read_custom_properties(&self) -> Result<Option<CustomProperties>> {
        let Some(part) = self.resolve_package_rel(rel_type::CUSTOM_PROPERTIES)? else {
            return Ok(None);
        };
        let reader = self.open_part(&part)?;
        CustomProperties::parse(reader, self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(part.as_str()))
    }
}

enum StoredPart {
    /// Untouched part backed directly by the original `PackageReader`.
    Source(PartName),
    /// Modified or newly added binary/raw payload.
    Bytes(PartName, Vec<u8>),
    /// Parsed or edited XML document.
    Xml(PartName, Box<XmlDocument>),
}

impl StoredPart {
    fn name(&self) -> &PartName {
        match self {
            Self::Source(n) | Self::Bytes(n, _) | Self::Xml(n, _) => n,
        }
    }
}

/// Editable, lossless round-trip OPC package.
///
/// Untouched parts preserve their exact original uncompressed bytes on save.
/// Edited XML parts are serialized from their lossless [`XmlDocument`] trees.
/// Digitally signed packages can be inspected, but editing or saving them is rejected.
pub struct Package {
    source: Option<PackageReader>,
    limits: Limits,
    dialect: Dialect,
    is_signed: bool,
    content_types: ContentTypes,
    package_rels: Relationships,
    part_order: Vec<PartKey>,
    parts: HashMap<PartKey, StoredPart>,
    /// Loaded/edited per-part `.rels` keyed by the *owner* part's [`PartKey`].
    part_rels: HashMap<PartKey, Relationships>,
}

impl Package {
    /// Creates a new empty OPC package with the given [`Dialect`].
    pub fn new(dialect: Dialect) -> Self {
        Self {
            source: None,
            limits: Limits::default(),
            dialect,
            is_signed: false,
            content_types: ContentTypes::standard(),
            package_rels: Relationships::new(),
            part_order: Vec::new(),
            parts: HashMap::new(),
            part_rels: HashMap::new(),
        }
    }

    /// Opens an existing OOXML package for lossless inspection and editing.
    pub fn open(source: ZipSource, limits: Limits) -> Result<Self> {
        let reader = PackageReader::open(source, limits)?;
        Ok(Self::from_reader(reader))
    }

    /// Wraps an already-opened [`PackageReader`] in an editable `Package`.
    pub fn from_reader(reader: PackageReader) -> Self {
        let limits = reader.limits;
        let dialect = reader.dialect;
        let is_signed = reader.is_signed;
        let content_types = reader.content_types.clone();
        let package_rels = reader.package_rels.clone();

        let ct_key = PartName::content_types().key();
        let pkg_rels_key = PartName::package_rels().key();

        let mut part_order = Vec::new();
        let mut parts = HashMap::new();
        for name in reader.part_names() {
            let key = name.key();
            if key == ct_key || key == pkg_rels_key {
                continue;
            }
            part_order.push(key.clone());
            parts.insert(key, StoredPart::Source(name.clone()));
        }

        Self {
            source: Some(reader),
            limits,
            dialect,
            is_signed,
            content_types,
            package_rels,
            part_order,
            parts,
            part_rels: HashMap::new(),
        }
    }

    /// Returns the OOXML conformance dialect of this package.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// Returns `true` if this package is digitally signed.
    pub fn is_signed(&self) -> bool {
        self.is_signed
    }

    /// Rejects mutations or publication on digitally signed packages.
    pub fn ensure_writable(&self) -> Result<()> {
        if self.is_signed {
            return Err(Error::unsupported(
                Some(ErrorReason::SignedPackage),
                "cannot edit or save a digitally signed OOXML package",
            ));
        }
        Ok(())
    }

    /// Returns a reference to `[Content_Types].xml`.
    pub fn content_types(&self) -> &ContentTypes {
        &self.content_types
    }

    /// Returns a mutable reference to `[Content_Types].xml`.
    pub fn content_types_mut(&mut self) -> Result<&mut ContentTypes> {
        self.ensure_writable()?;
        Ok(&mut self.content_types)
    }

    /// Returns a reference to the package-level `/_rels/.rels` relationships.
    pub fn package_rels(&self) -> &Relationships {
        &self.package_rels
    }

    /// Returns a mutable reference to the package-level `/_rels/.rels` relationships.
    pub fn package_rels_mut(&mut self) -> Result<&mut Relationships> {
        self.ensure_writable()?;
        Ok(&mut self.package_rels)
    }

    /// Returns all non-manifest part names currently in the package, in order.
    pub fn part_names(&self) -> Vec<PartName> {
        self.part_order
            .iter()
            .filter_map(|k| self.parts.get(k).map(|p| p.name().clone()))
            .collect()
    }

    /// Returns `true` if `part` exists in this package (ASCII case-insensitive).
    pub fn has_part(&self, part: &PartName) -> bool {
        self.parts.contains_key(&part.key())
    }

    /// Reads the uncompressed bytes of `part` (whether untouched, modified bytes, or edited XML).
    pub fn read_part_bytes(&self, part: &PartName) -> Result<Vec<u8>> {
        let key = part.key();
        // Check if this is an edited part `.rels` override first.
        if part.is_rels_part()
            && let Some(owner_key) = owner_key_of_rels_part(part)
            && let Some(rels) = self.part_rels.get(&owner_key)
        {
            return rels.to_bytes();
        }
        let stored = self.parts.get(&key).ok_or_else(|| {
            Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("OPC part {part} not found in package"),
            )
            .with_part(part.as_str())
        })?;
        match stored {
            StoredPart::Source(orig) => self
                .source
                .as_ref()
                .expect("source exists for Source part")
                .read_part_bytes(orig),
            StoredPart::Bytes(_, b) => Ok(b.clone()),
            StoredPart::Xml(_, doc) => doc.to_bytes(),
        }
    }

    /// Ensures `part` is parsed into an [`XmlDocument`] and returns a shared reference to it.
    pub fn part_xml(&mut self, part: &PartName) -> Result<&XmlDocument> {
        self.ensure_xml_loaded(part)?;
        let key = part.key();
        match self.parts.get(&key) {
            Some(StoredPart::Xml(_, doc)) => Ok(doc),
            _ => unreachable!("xml loaded"),
        }
    }

    /// Ensures `part` is parsed into an [`XmlDocument`] and returns a mutable reference to it.
    pub fn part_xml_mut(&mut self, part: &PartName) -> Result<&mut XmlDocument> {
        self.ensure_writable()?;
        self.ensure_xml_loaded(part)?;
        let key = part.key();
        match self.parts.get_mut(&key) {
            Some(StoredPart::Xml(_, doc)) => Ok(doc),
            _ => unreachable!("xml loaded"),
        }
    }

    fn ensure_xml_loaded(&mut self, part: &PartName) -> Result<()> {
        let key = part.key();
        let needs_parse = match self.parts.get(&key) {
            Some(StoredPart::Xml(_, _)) => return Ok(()),
            Some(StoredPart::Source(_)) | Some(StoredPart::Bytes(_, _)) => true,
            None => {
                return Err(Error::lookup(
                    Some(ErrorReason::MissingPart),
                    format!("OPC part {part} not found in package"),
                )
                .with_part(part.as_str()));
            }
        };
        if needs_parse {
            let bytes = self.read_part_bytes(part)?;
            let doc = XmlDocument::parse(&bytes[..], self.limits.max_xml_depth)
                .map_err(|e| e.with_part(part.as_str()))?;
            let orig_name = self.parts[&key].name().clone();
            self.parts
                .insert(key, StoredPart::Xml(orig_name, Box::new(doc)));
        }
        Ok(())
    }

    /// Inserts or replaces a binary/raw part and ensures its content type is registered.
    ///
    /// Fails for `/[Content_Types].xml` and `/_rels/.rels`, which the package generates.
    pub fn set_part_bytes(
        &mut self,
        part: PartName,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<()> {
        self.ensure_writable()?;
        ensure_not_reserved_manifest(&part)?;
        let key = part.key();
        if !self.parts.contains_key(&key) {
            self.part_order.push(key.clone());
        }
        self.content_types.ensure_part_type(&part, media_type);
        self.parts.insert(key, StoredPart::Bytes(part, bytes));
        Ok(())
    }

    /// Inserts or replaces an XML part and ensures its content type is registered.
    pub fn set_part_xml(
        &mut self,
        part: PartName,
        media_type: &str,
        doc: XmlDocument,
    ) -> Result<()> {
        self.ensure_writable()?;
        ensure_not_reserved_manifest(&part)?;
        let key = part.key();
        if !self.parts.contains_key(&key) {
            self.part_order.push(key.clone());
        }
        self.content_types.ensure_part_type(&part, media_type);
        self.parts.insert(key, StoredPart::Xml(part, Box::new(doc)));
        Ok(())
    }

    /// Removes `part` (along with its `.rels` part and `<Override>` entry, if any).
    pub fn remove_part(&mut self, part: &PartName) -> Result<bool> {
        self.ensure_writable()?;
        let key = part.key();
        let existed = self.parts.remove(&key).is_some();
        if existed {
            self.part_order.retain(|k| k != &key);
            self.content_types.remove_override(part);
            self.part_rels.remove(&key);
            let rels_part = part.rels_part();
            let rels_key = rels_part.key();
            if self.parts.remove(&rels_key).is_some() {
                self.part_order.retain(|k| k != &rels_key);
                self.content_types.remove_override(&rels_part);
            }
        }
        Ok(existed)
    }

    /// Reads the relationships belonging to `part` (returning empty if none exist).
    pub fn part_rels(&self, part: &PartName) -> Result<Relationships> {
        let key = part.key();
        if let Some(cached) = self.part_rels.get(&key) {
            return Ok(cached.clone());
        }
        let rels_part = part.rels_part();
        if !self.has_part(&rels_part) {
            return Ok(Relationships::new());
        }
        let bytes = self.read_part_bytes(&rels_part)?;
        Relationships::parse(&bytes[..], self.limits.max_xml_depth, &rels_part)
    }

    /// Loads and returns a mutable reference to the relationships of `part`.
    pub fn part_rels_mut(&mut self, part: &PartName) -> Result<&mut Relationships> {
        self.ensure_writable()?;
        let key = part.key();
        if !self.part_rels.contains_key(&key) {
            let loaded = self.part_rels(part)?;
            self.part_rels.insert(key.clone(), loaded);
        }
        Ok(self.part_rels.get_mut(&key).expect("inserted"))
    }

    /// Resolves a relationship ID on `source_part` to its target internal OPC part.
    pub fn related_part(&self, source_part: &PartName, rel_id: &str) -> Result<PartName> {
        let rels = self.part_rels(source_part)?;
        let rel = rels.by_id(rel_id).ok_or_else(|| {
            Error::lookup(
                Some(ErrorReason::MissingRelationship),
                format!("relationship {rel_id:?} not found on {source_part}"),
            )
            .with_part(source_part.as_str())
        })?;
        let target = rel.resolve_internal(Some(source_part))?;
        if !self.has_part(&target) {
            return Err(Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("relationship {rel_id:?} targets missing part {target}"),
            )
            .with_part(target.as_str()));
        }
        Ok(target)
    }

    /// Allocates the first unused OPC part name of the form `/{dir}/{prefix}{n}.{ext}`.
    pub fn allocate_part_name(&self, dir: &str, prefix: &str, ext: &str) -> PartName {
        let clean_dir = dir.trim_matches('/');
        let mut n: u64 = 1;
        loop {
            let candidate_str = if clean_dir.is_empty() {
                format!("/{prefix}{n}.{ext}")
            } else {
                format!("/{clean_dir}/{prefix}{n}.{ext}")
            };
            let candidate = PartName::parse(&candidate_str).expect("valid generated part name");
            if !self.has_part(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Creates a new internal binary part, registers its content type, attaches a
    /// relationship from `source_part`, and returns the new relationship ID (`rIdN`).
    pub fn attach_part(
        &mut self,
        source_part: &PartName,
        relationship_type: &str,
        target_part: PartName,
        media_type: &str,
        data: Vec<u8>,
    ) -> Result<String> {
        self.ensure_writable()?;
        if !self.has_part(source_part) {
            return Err(Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("source part {source_part} does not exist"),
            )
            .with_part(source_part.as_str()));
        }
        self.set_part_bytes(target_part.clone(), media_type, data)?;
        let rel_target = target_part.relative_to(Some(source_part));
        let rel_type_uri = ns::rel_type_for_dialect(relationship_type, self.dialect);
        let id =
            self.part_rels_mut(source_part)?
                .add(rel_type_uri, rel_target, TargetMode::Internal);
        Ok(id)
    }

    /// Reads an attribute or element text at QName `path` relative to the root of `part`.
    pub fn xml_read(&mut self, part: &PartName, path: &str) -> Result<Option<String>> {
        let dialect = self.dialect;
        let doc = self.part_xml(part)?;
        xml_path::read(&doc.root, &[], path, dialect).map_err(|e| e.with_part(part.as_str()))
    }

    /// Returns self-contained XML strings for every element matching QName `path` in `part`.
    pub fn xml_nodes(&mut self, part: &PartName, path: &str) -> Result<Vec<String>> {
        let dialect = self.dialect;
        let doc = self.part_xml(part)?;
        xml_path::nodes(&doc.root, &[], path, dialect).map_err(|e| e.with_part(part.as_str()))
    }

    /// Sets a scalar attribute or element text at QName `path` in `part` (or removes when `None`).
    pub fn xml_set(&mut self, part: &PartName, path: &str, value: Option<&str>) -> Result<()> {
        let dialect = self.dialect;
        let doc = self.part_xml_mut(part)?;
        xml_path::set(&mut doc.root, &[], path, value, dialect)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Appends a single namespace-well-formed XML element under `parent_path` in `part`.
    pub fn xml_append(
        &mut self,
        part: &PartName,
        parent_path: &str,
        xml: &str,
        schema_order: Option<&[&str]>,
    ) -> Result<()> {
        let dialect = self.dialect;
        let doc = self.part_xml_mut(part)?;
        xml_path::append(&mut doc.root, &[], parent_path, xml, dialect, schema_order)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Replaces (or removes when `xml` is `None`) the element at `path` in `part`.
    pub fn xml_replace(&mut self, part: &PartName, path: &str, xml: Option<&str>) -> Result<()> {
        let dialect = self.dialect;
        let doc = self.part_xml_mut(part)?;
        xml_path::replace(&mut doc.root, &[], path, xml, dialect)
            .map_err(|e| e.with_part(part.as_str()))
    }

    /// Reads Core Properties (`docProps/core.xml`), if present.
    pub fn read_core_properties(&self) -> Result<Option<CoreProperties>> {
        let Some(rel) = self.package_rels.first_by_type(rel_type::CORE_PROPERTIES) else {
            return Ok(None);
        };
        let target = rel.resolve_internal(None)?;
        if !self.has_part(&target) {
            return Ok(None);
        }
        let bytes = self.read_part_bytes(&target)?;
        CoreProperties::parse(&bytes[..], self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(target.as_str()))
    }

    /// Writes or updates Core Properties (`docProps/core.xml`) and its package relationship.
    pub fn set_core_properties(&mut self, props: &CoreProperties) -> Result<()> {
        self.ensure_writable()?;
        let target = if let Some(rel) = self.package_rels.first_by_type(rel_type::CORE_PROPERTIES) {
            rel.resolve_internal(None)?
        } else {
            let p = PartName::parse("/docProps/core.xml")?;
            self.package_rels.add(
                rel_type::CORE_PROPERTIES,
                p.relative_to(None),
                TargetMode::Internal,
            );
            p
        };
        let bytes = props.to_bytes()?;
        self.set_part_bytes(target, content_type::CORE_PROPERTIES, bytes)
    }

    /// Reads Extended Properties (`docProps/app.xml`), if present.
    pub fn read_extended_properties(&self) -> Result<Option<ExtendedProperties>> {
        let Some(rel) = self
            .package_rels
            .first_by_type(rel_type::EXTENDED_PROPERTIES)
        else {
            return Ok(None);
        };
        let target = rel.resolve_internal(None)?;
        if !self.has_part(&target) {
            return Ok(None);
        }
        let bytes = self.read_part_bytes(&target)?;
        ExtendedProperties::parse(&bytes[..], self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(target.as_str()))
    }

    /// Writes or updates Extended Properties (`docProps/app.xml`) and its package relationship.
    pub fn set_extended_properties(&mut self, props: &ExtendedProperties) -> Result<()> {
        self.ensure_writable()?;
        let target = if let Some(rel) = self
            .package_rels
            .first_by_type(rel_type::EXTENDED_PROPERTIES)
        {
            rel.resolve_internal(None)?
        } else {
            let p = PartName::parse("/docProps/app.xml")?;
            let rtype = ns::rel_type_for_dialect(rel_type::EXTENDED_PROPERTIES, self.dialect);
            self.package_rels
                .add(rtype, p.relative_to(None), TargetMode::Internal);
            p
        };
        let bytes = props.to_bytes(self.dialect)?;
        self.set_part_bytes(target, content_type::EXTENDED_PROPERTIES, bytes)
    }

    /// Reads Custom Properties (`docProps/custom.xml`), if present.
    pub fn read_custom_properties(&self) -> Result<Option<CustomProperties>> {
        let Some(rel) = self.package_rels.first_by_type(rel_type::CUSTOM_PROPERTIES) else {
            return Ok(None);
        };
        let target = rel.resolve_internal(None)?;
        if !self.has_part(&target) {
            return Ok(None);
        }
        let bytes = self.read_part_bytes(&target)?;
        CustomProperties::parse(&bytes[..], self.limits.max_xml_depth)
            .map(Some)
            .map_err(|e| e.with_part(target.as_str()))
    }

    /// Writes or updates Custom Properties (`docProps/custom.xml`) and its package relationship.
    pub fn set_custom_properties(&mut self, props: &CustomProperties) -> Result<()> {
        self.ensure_writable()?;
        if props.is_empty() {
            if let Some(rel) = self
                .package_rels
                .first_by_type(rel_type::CUSTOM_PROPERTIES)
                .cloned()
            {
                self.package_rels.remove(&rel.id);
                if let Ok(target) = rel.resolve_internal(None) {
                    self.remove_part(&target)?;
                }
            }
            return Ok(());
        }
        let target = if let Some(rel) = self.package_rels.first_by_type(rel_type::CUSTOM_PROPERTIES)
        {
            rel.resolve_internal(None)?
        } else {
            let p = PartName::parse("/docProps/custom.xml")?;
            let rtype = ns::rel_type_for_dialect(rel_type::CUSTOM_PROPERTIES, self.dialect);
            self.package_rels
                .add(rtype, p.relative_to(None), TargetMode::Internal);
            p
        };
        let bytes = props.to_bytes(self.dialect)?;
        self.set_part_bytes(target, content_type::CUSTOM_PROPERTIES, bytes)
    }

    /// Serializes the package into any `Write` sink.
    pub fn save_to_writer<W: Write>(&self, writer: W, options: &ZipWriteOptions) -> Result<W> {
        self.ensure_writable()?;
        let mut zip = ZipPackageWriter::new(writer, options.clone())?;

        // Build effective content types (ensuring `.rels` default exists whenever any `.rels` is emitted).
        let mut ct = self.content_types.clone();
        if !self.package_rels.is_empty() || self.part_rels.values().any(|r| !r.is_empty()) {
            let rels_sample = PartName::package_rels();
            if ct.content_type_of(&rels_sample).is_none() {
                ct.set_default("rels", content_type::RELATIONSHIPS);
            }
        }

        // 1. Write `[Content_Types].xml`.
        let ct_bytes = ct.to_bytes()?;
        zip.write_entry(&PartName::content_types(), &ct_bytes)?;

        // 2. Write `/_rels/.rels` if non-empty.
        if !self.package_rels.is_empty() {
            let pkg_rels_bytes = self.package_rels.to_bytes()?;
            zip.write_entry(&PartName::package_rels(), &pkg_rels_bytes)?;
        }

        // Track which edited part `.rels` have already been written.
        let mut written_rels_keys: HashSet<PartKey> = HashSet::new();

        let save_budget = Budget::new(self.limits.max_expanded_bytes);

        // 3. Write parts in preserved order.
        for key in &self.part_order {
            let Some(stored) = self.parts.get(key) else {
                continue;
            };
            let part_name = stored.name();

            // If this slot is an original `.rels` part whose owner was edited, emit the edited
            // version (or skip if all relationships were removed).
            if part_name.is_rels_part()
                && let Some(owner_key) = owner_key_of_rels_part(part_name)
                && let Some(edited_rels) = self.part_rels.get(&owner_key)
            {
                written_rels_keys.insert(owner_key);
                if !edited_rels.is_empty() {
                    let bytes = edited_rels.to_bytes()?;
                    zip.write_entry(part_name, &bytes)?;
                }
                continue;
            }

            match stored {
                StoredPart::Source(orig) => {
                    // Copy untouched part payload verbatim (streaming through ZIP writer).
                    let source = self.source.as_ref().expect("source exists");
                    let mut reader = source.open_part_with_budget(orig, save_budget.clone())?;
                    let mut entry = zip.begin_entry(orig)?;
                    std::io::copy(&mut reader, &mut entry)?;
                    entry.finish()?;
                }
                StoredPart::Bytes(name, bytes) => {
                    zip.write_entry(name, bytes)?;
                }
                StoredPart::Xml(name, doc) => {
                    let bytes = doc.to_bytes()?;
                    zip.write_entry(name, &bytes)?;
                }
            }
        }

        // 4. Write newly created per-part `.rels` files that were not already in `part_order`.
        for key in &self.part_order {
            if written_rels_keys.contains(key) {
                continue;
            }
            if let Some(rels) = self.part_rels.get(key)
                && !rels.is_empty()
                && let Some(owner) = self.parts.get(key)
            {
                let rels_part = owner.name().rels_part();
                let bytes = rels.to_bytes()?;
                zip.write_entry(&rels_part, &bytes)?;
                written_rels_keys.insert(key.clone());
            }
        }

        zip.finish()
    }

    /// Serializes the package into an owned `Vec<u8>`.
    pub fn save_to_bytes(&self, options: &ZipWriteOptions) -> Result<Vec<u8>> {
        self.save_to_writer(Vec::new(), options)
    }

    /// Atomically publishes the package to `path` via a sibling temporary file.
    pub fn save_to_file(&self, path: impl AsRef<Path>, options: &ZipWriteOptions) -> Result<()> {
        self.ensure_writable()?;
        write_atomic_file(path, |file| {
            self.save_to_writer(file, options)?;
            Ok(())
        })
    }
}

/// Forward-only streaming OPC package builder for incremental exports (such as `streamXlsxRows`).
///
/// Parts can be streamed directly into the ZIP output without buffering entire sheets in RAM,
/// and `[Content_Types].xml` plus `.rels` parts are written automatically on [`finish`](Self::finish).
pub struct PackageBuilder<W: Write> {
    zip: ZipPackageWriter<W>,
    dialect: Dialect,
    content_types: ContentTypes,
    package_rels: Relationships,
    part_rels: Vec<(PartName, Relationships)>,
    written_parts: HashSet<PartKey>,
}

impl<W: Write> PackageBuilder<W> {
    /// Creates a new streaming `PackageBuilder`.
    pub fn new(writer: W, dialect: Dialect, options: ZipWriteOptions) -> Result<Self> {
        let zip = ZipPackageWriter::new(writer, options)?;
        Ok(Self {
            zip,
            dialect,
            content_types: ContentTypes::standard(),
            package_rels: Relationships::new(),
            part_rels: Vec::new(),
            written_parts: HashSet::new(),
        })
    }

    /// Returns the dialect configured on this builder.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    /// Returns a mutable reference to `[Content_Types].xml`.
    pub fn content_types_mut(&mut self) -> &mut ContentTypes {
        &mut self.content_types
    }

    /// Returns a mutable reference to `/_rels/.rels`.
    pub fn package_rels_mut(&mut self) -> &mut Relationships {
        &mut self.package_rels
    }

    /// Returns a mutable reference to the relationships of `part`.
    pub fn part_rels_mut(&mut self, part: &PartName) -> &mut Relationships {
        if let Some(pos) = self
            .part_rels
            .iter()
            .position(|(p, _)| p.eq_ignore_ascii_case(part))
        {
            return &mut self.part_rels[pos].1;
        }
        self.part_rels.push((part.clone(), Relationships::new()));
        &mut self.part_rels.last_mut().expect("just pushed").1
    }

    /// Writes a buffered OPC part and registers its content type.
    ///
    /// Fails for `/[Content_Types].xml` and `/_rels/.rels`, which `finish` generates.
    pub fn write_part(&mut self, part: &PartName, media_type: &str, bytes: &[u8]) -> Result<()> {
        ensure_not_reserved_manifest(part)?;
        let key = part.key();
        if !self.written_parts.insert(key) {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                format!("part {part} was already written to streaming package"),
            ));
        }
        self.content_types.ensure_part_type(part, media_type);
        self.zip.write_entry(part, bytes)
    }

    /// Begins streaming an OPC part directly into the ZIP stream and registers its content type.
    pub fn begin_part(
        &mut self,
        part: &PartName,
        media_type: &str,
    ) -> Result<ZipEntryWriter<'_, W>> {
        ensure_not_reserved_manifest(part)?;
        let key = part.key();
        if !self.written_parts.insert(key) {
            return Err(Error::value(
                Some(ErrorReason::InvalidPartName),
                format!("part {part} was already written to streaming package"),
            ));
        }
        self.content_types.ensure_part_type(part, media_type);
        self.zip.begin_entry(part)
    }

    /// Writes a part directly from any `Read` stream (such as a spooled worksheet).
    pub fn copy_part<R: Read>(
        &mut self,
        part: &PartName,
        media_type: &str,
        reader: &mut R,
    ) -> Result<()> {
        let mut entry = self.begin_part(part, media_type)?;
        std::io::copy(reader, &mut entry)?;
        entry.finish()
    }

    /// Finalizes all pending `.rels` parts, `/_rels/.rels`, `[Content_Types].xml`,
    /// and the ZIP central directory, returning the underlying writer.
    pub fn finish(mut self) -> Result<W> {
        for (owner, rels) in &self.part_rels {
            if !rels.is_empty() {
                let rels_part = owner.rels_part();
                let bytes = rels.to_bytes()?;
                self.zip.write_entry(&rels_part, &bytes)?;
            }
        }
        if !self.package_rels.is_empty() {
            let bytes = self.package_rels.to_bytes()?;
            self.zip.write_entry(&PartName::package_rels(), &bytes)?;
        }
        let ct_bytes = self.content_types.to_bytes()?;
        self.zip
            .write_entry(&PartName::content_types(), &ct_bytes)?;
        self.zip.finish()
    }
}

/// Rejects the names of the manifests that the package writers generate themselves.
///
/// `[Content_Types].xml` and `/_rels/.rels` are always emitted from the content types and the
/// package relationships, so an ordinary part with either name would duplicate the entry.
fn ensure_not_reserved_manifest(part: &PartName) -> Result<()> {
    let key = part.key();
    if key == PartName::content_types().key() || key == PartName::package_rels().key() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPartName),
            format!("part {part} is generated by the package writer and cannot be set directly"),
        )
        .with_part(part.as_str()));
    }
    Ok(())
}

/// Maps a part's `.rels` path (e.g. `/xl/_rels/workbook.xml.rels`) back to its owner part's
/// [`PartKey`] (e.g. `/xl/workbook.xml`). Returns `None` for `/_rels/.rels`.
fn owner_key_of_rels_part(rels_part: &PartName) -> Option<PartKey> {
    let s = rels_part.as_str();
    let lower = s.to_ascii_lowercase();
    if lower == "/_rels/.rels" {
        return None;
    }
    let idx = lower.rfind("/_rels/")?;
    let dir = &s[..idx];
    let file = &s[idx + "/_rels/".len()..];
    // The suffix is ASCII case-insensitive, like `PartName::is_rels_part`.
    let owner_file = file.get(..file.len().checked_sub(".rels".len())?)?;
    if !file[owner_file.len()..].eq_ignore_ascii_case(".rels") {
        return None;
    }
    if owner_file.is_empty() {
        return None;
    }
    let owner_str = format!("{dir}/{owner_file}");
    PartName::parse(&owner_str).ok().map(|p| p.key())
}
