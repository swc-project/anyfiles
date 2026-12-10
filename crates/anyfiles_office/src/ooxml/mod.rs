//! Clean-room Open Packaging Conventions (OPC) and Office Open XML (OOXML) library.
//!
//! Implements ECMA-376 Part 2 (OPC), Part 3 (Markup Compatibility), and the shared XML 1.0
//! + Namespaces + Strict/Transitional infrastructure required for XLSX, DOCX, and PPTX:
//!
//! - [`xml`]: Streaming XML 1.0 + Namespaces pull parser and writer, lossless DOM,
//!   Excel `ST_Xstring` escaping, and namespace-aware QName path query/mutation (`XlsxXml`).
//! - [`zip`]: Disk-backed random-access ZIP reader (with CFB/encryption/legacy-XLS
//!   detection and CRC/budget verification) and streaming ZIP32/ZIP64 writer.
//! - [`part_name`]: ECMA-376 Part 2 part name validation, normalization, and relative URI resolution.
//! - [`content_types`]: `[Content_Types].xml` manifest parsing and generation.
//! - [`relationships`]: `.rels` parsing, Strict/Transitional matching, and internal target resolution.
//! - [`properties`]: Core (`docProps/core.xml`), Extended (`docProps/app.xml`), and Custom
//!   (`docProps/custom.xml`) document properties.
//! - [`package`]: Read-only streaming [`PackageReader`], lossless editable [`Package`],
//!   and forward-only streaming [`PackageBuilder`].
//! - [`spool`]: Bounded-memory / private disk spooling with custom directory support.

pub mod content_types;
pub mod error;
pub mod ns;
pub mod package;
pub mod part_name;
pub mod properties;
pub mod relationships;
pub mod spool;
pub mod xml;
pub mod zip;

pub use content_types::{ContentTypes, DefaultContentType, OverrideContentType};
pub use error::{Budget, Error, ErrorKind, ErrorReason, Limits, Result};
pub use ns::Dialect;
pub use package::{Package, PackageBuilder, PackageReader};
pub use part_name::{PartKey, PartName};
pub use properties::{
    CoreProperties, CustomProperties, CustomProperty, CustomPropertyValue, ExtendedProperties,
};
pub use relationships::{Relationship, Relationships, TargetMode};
pub use spool::{Spool, SpoolConfig, SpoolMode, SpoolParts, SpoolReader};
pub use zip::{Zip64Mode, ZipContainer, ZipPartEntry, ZipPartReader, ZipSource, ZipWriteOptions};
