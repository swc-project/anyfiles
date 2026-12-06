//! The options of the output file and the rules that resolve them.

use std::fmt;

use lopdf::xref::{XrefEntry, XrefType};
use lopdf::{Document, Object};

use crate::error::{Error, Result};

/// The options of each function that writes a PDF file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Write the objects in compressed object streams and the
    /// cross-reference table as a stream (PDF 1.5). `Some(false)` writes a
    /// classic cross-reference table. `None`: with a base document, as the
    /// base document does; without a base document, `true`; `false` when
    /// `version` is lower than "1.5".
    pub object_streams: Option<bool>,
    /// The version in the header of the output, for example `"1.7"`: one of
    /// `"1.0"` to `"1.7"`, or `"2.0"`. `None`: the highest version of the
    /// inputs, and at least "1.5" when the output has object streams or
    /// optional content. A version lower than "1.5" together with
    /// `object_streams: Some(true)` is an invalid argument.
    pub version: Option<String>,
}

/// A PDF version, for example 1.7.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PdfVersion {
    major: u8,
    minor: u8,
}

impl PdfVersion {
    /// PDF 1.4, the version of an output without known inputs.
    pub(crate) const V1_4: Self = Self { major: 1, minor: 4 };
    /// PDF 1.5: object streams, cross-reference streams, optional content.
    pub(crate) const V1_5: Self = Self { major: 1, minor: 5 };

    /// Parses a version that the PDF specification defines: "1.0" to "1.7"
    /// and "2.0". Returns `None` for other text.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match text.as_bytes() {
            [b'1', b'.', minor @ b'0'..=b'7'] => Some(Self {
                major: 1,
                minor: minor - b'0',
            }),
            b"2.0" => Some(Self { major: 2, minor: 0 }),
            _ => None,
        }
    }
}

impl fmt::Display for PdfVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

// Layer 3's `rotate_pages` and layer 4's copy engine use the items below.
/// Returns the version of a loaded document: the higher one of the header
/// version and the catalog `/Version` entry. Returns `None` when neither is
/// a version that [`PdfVersion::parse`] reads.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn document_version(doc: &Document) -> Option<PdfVersion> {
    let header = PdfVersion::parse(doc.version.trim_ascii());
    let catalog = doc
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"Version").ok())
        .and_then(|version| version.as_name().ok())
        .and_then(|name| std::str::from_utf8(name).ok())
        .and_then(PdfVersion::parse);
    header.max(catalog)
}

/// What the writer keeps of a base document: its layout and its file
/// identifier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BaseLayout {
    /// The base document has object streams or a cross-reference stream.
    pub(crate) object_streams: bool,
    /// The first element of the base document's `/ID`, when it is a
    /// non-empty string.
    pub(crate) first_id: Option<Vec<u8>>,
}

impl BaseLayout {
    /// Reads the layout of a document that lopdf loaded.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn of(doc: &Document) -> Self {
        let table = &doc.reference_table;
        let object_streams = matches!(table.cross_reference_type, XrefType::CrossReferenceStream)
            || table
                .entries
                .values()
                .any(|entry| matches!(entry, XrefEntry::Compressed { .. }));
        let id = match doc.trailer.get(b"ID") {
            Ok(Object::Reference(id)) => doc.objects.get(id),
            Ok(id) => Some(id),
            Err(_) => None,
        };
        let first_id = id
            .and_then(|id| id.as_array().ok())
            .and_then(|id| id.first())
            .and_then(|first| first.as_str().ok())
            .filter(|first| !first.is_empty())
            .map(<[u8]>::to_vec);
        Self {
            object_streams,
            first_id,
        }
    }
}

/// The resolved options of one output file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WriteParams {
    /// Write object streams and a cross-reference stream.
    pub(crate) object_streams: bool,
    /// The header version.
    pub(crate) version: PdfVersion,
    /// The first element of `/ID`. `None`: both elements are the digest.
    pub(crate) first_id: Option<Vec<u8>>,
    /// Set the catalog `/Version` entry to `version`. Set with a base
    /// document.
    pub(crate) catalog_version: bool,
}

/// Applies the rules of the write options (§2 `PdfWriteOptions` and §5
/// "Output file" of the design).
///
/// `base` is the base document, `input_versions` are the versions of the
/// inputs (see [`document_version`]), and `min_version` is the version that
/// the features of the output need, for example 1.5 for optional content.
/// Only the default version is raised to `min_version`; an explicit version
/// is always written as given.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn resolve_write_params(
    options: &WriteOptions,
    base: Option<&BaseLayout>,
    input_versions: &[PdfVersion],
    min_version: Option<PdfVersion>,
) -> Result<WriteParams> {
    let explicit = match &options.version {
        Some(text) => Some(PdfVersion::parse(text).ok_or_else(|| {
            Error::invalid_argument(format!(
                "the version {text:?} is not a PDF version; use \"1.0\" to \"1.7\" or \"2.0\""
            ))
        })?),
        None => None,
    };
    let below_1_5 = explicit.is_some_and(|version| version < PdfVersion::V1_5);
    let object_streams = match options.object_streams {
        Some(true) if below_1_5 => {
            return Err(Error::invalid_argument(format!(
                "object streams need PDF 1.5 or later, but the version is {}",
                options.version.as_deref().unwrap_or_default()
            )));
        }
        Some(object_streams) => object_streams,
        None if below_1_5 => false,
        None => base.is_none_or(|base| base.object_streams),
    };
    let version = explicit.unwrap_or_else(|| {
        let mut version = input_versions
            .iter()
            .copied()
            .max()
            .unwrap_or(PdfVersion::V1_4);
        if object_streams {
            version = version.max(PdfVersion::V1_5);
        }
        if let Some(min_version) = min_version {
            version = version.max(min_version);
        }
        version
    });
    Ok(WriteParams {
        object_streams,
        version,
        first_id: base.and_then(|base| base.first_id.clone()),
        catalog_version: base.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use lopdf::{Dictionary, StringFormat};

    use super::*;
    use crate::error::ErrorKind;

    fn version(text: &str) -> PdfVersion {
        PdfVersion::parse(text).unwrap()
    }

    fn options(object_streams: Option<bool>, version: Option<&str>) -> WriteOptions {
        WriteOptions {
            object_streams,
            version: version.map(str::to_owned),
        }
    }

    fn base(object_streams: bool) -> BaseLayout {
        BaseLayout {
            object_streams,
            first_id: None,
        }
    }

    #[test]
    fn parses_versions() {
        for text in [
            "1.0", "1.1", "1.2", "1.3", "1.4", "1.5", "1.6", "1.7", "2.0",
        ] {
            assert_eq!(PdfVersion::parse(text).unwrap().to_string(), text);
        }
        for text in [
            "", "1", "1.8", "2.1", "3.0", "0.9", " 1.7", "1.7 ", "1.70", "v1.7", "1,7",
        ] {
            assert_eq!(PdfVersion::parse(text), None, "{text:?}");
        }
        assert!(version("1.4") < version("1.5"));
        assert!(version("1.7") < version("2.0"));
    }

    #[test]
    fn rejects_invalid_versions() {
        let error = resolve_write_params(&options(None, Some("1.8")), None, &[], None).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert!(error.message().contains("\"1.8\""), "{}", error.message());
        let error = resolve_write_params(&options(None, Some("abc")), None, &[], None).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn rejects_object_streams_below_1_5() {
        for text in ["1.0", "1.4"] {
            let error = resolve_write_params(&options(Some(true), Some(text)), None, &[], None)
                .unwrap_err();
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
            assert!(error.message().contains(text), "{}", error.message());
        }
        let params =
            resolve_write_params(&options(Some(true), Some("1.5")), None, &[], None).unwrap();
        assert!(params.object_streams);
        assert_eq!(params.version, PdfVersion::V1_5);
    }

    #[test]
    fn defaults_object_streams() {
        let resolve = |object_streams, version, base: Option<&BaseLayout>| {
            resolve_write_params(&options(object_streams, version), base, &[], None)
                .unwrap()
                .object_streams
        };
        // Without a base document: true.
        assert!(resolve(None, None, None));
        // With a base document: as the base document.
        assert!(resolve(None, None, Some(&base(true))));
        assert!(!resolve(None, None, Some(&base(false))));
        // false when the version is lower than 1.5.
        assert!(!resolve(None, Some("1.4"), None));
        assert!(!resolve(None, Some("1.4"), Some(&base(true))));
        assert!(resolve(None, Some("1.5"), None));
        assert!(resolve(None, Some("2.0"), None));
        assert!(!resolve(None, Some("1.7"), Some(&base(false))));
        // Explicit values win.
        assert!(!resolve(Some(false), None, None));
        assert!(!resolve(Some(false), Some("1.7"), Some(&base(true))));
        assert!(resolve(Some(true), None, Some(&base(false))));
    }

    #[test]
    fn defaults_the_version() {
        let resolve = |object_streams, inputs: &[&str], min_version: Option<&str>| {
            let inputs: Vec<_> = inputs.iter().map(|text| version(text)).collect();
            resolve_write_params(
                &options(object_streams, None),
                None,
                &inputs,
                min_version.map(version),
            )
            .unwrap()
            .version
            .to_string()
        };
        // The highest version of the inputs.
        assert_eq!(resolve(Some(false), &["1.3", "1.6", "1.4"], None), "1.6");
        assert_eq!(resolve(Some(false), &["2.0", "1.7"], None), "2.0");
        // No input version: 1.4.
        assert_eq!(resolve(Some(false), &[], None), "1.4");
        // At least 1.5 with object streams.
        assert_eq!(resolve(None, &["1.3"], None), "1.5");
        assert_eq!(resolve(Some(true), &["1.4"], None), "1.5");
        assert_eq!(resolve(None, &["1.7"], None), "1.7");
        // At least the version that the features need.
        assert_eq!(resolve(Some(false), &["1.3"], Some("1.5")), "1.5");
        assert_eq!(resolve(Some(false), &["1.6"], Some("1.5")), "1.6");
    }

    #[test]
    fn writes_an_explicit_version_as_given() {
        let params = resolve_write_params(
            &options(Some(false), Some("1.3")),
            None,
            &[version("1.7")],
            Some(PdfVersion::V1_5),
        )
        .unwrap();
        assert_eq!(params.version.to_string(), "1.3");
        // The default object streams are off for 1.4, and the version stays.
        let params = resolve_write_params(
            &options(None, Some("1.4")),
            Some(&base(true)),
            &[version("1.7")],
            Some(PdfVersion::V1_5),
        )
        .unwrap();
        assert_eq!(params.version.to_string(), "1.4");
        assert!(!params.object_streams);
    }

    #[test]
    fn keeps_the_base_identifier_and_sets_the_catalog_version() {
        let layout = BaseLayout {
            object_streams: false,
            first_id: Some(b"base".to_vec()),
        };
        let params =
            resolve_write_params(&WriteOptions::default(), Some(&layout), &[], None).unwrap();
        assert_eq!(params.first_id.as_deref(), Some(&b"base"[..]));
        assert!(params.catalog_version);
        let params = resolve_write_params(&WriteOptions::default(), None, &[], None).unwrap();
        assert_eq!(params.first_id, None);
        assert!(!params.catalog_version);
    }

    fn document(version: &str, catalog: Dictionary) -> Document {
        let mut doc = Document::with_version(version);
        let root = doc.add_object(catalog);
        doc.trailer.set("Root", root);
        doc
    }

    #[test]
    fn reads_the_document_version() {
        let catalog = |version: Option<&str>| {
            let mut catalog = Dictionary::new();
            catalog.set("Type", Object::Name(b"Catalog".to_vec()));
            if let Some(version) = version {
                catalog.set("Version", Object::Name(version.as_bytes().to_vec()));
            }
            catalog
        };
        let read = |header, entry| document_version(&document(header, catalog(entry)));
        assert_eq!(read("1.4", None), Some(version("1.4")));
        assert_eq!(read("1.4", Some("1.7")), Some(version("1.7")));
        assert_eq!(read("1.7", Some("1.4")), Some(version("1.7")));
        assert_eq!(read("x", Some("1.6")), Some(version("1.6")));
        assert_eq!(read("x", Some("9.9")), None);
    }

    #[test]
    fn reads_the_base_layout() {
        let mut doc = document("1.7", Dictionary::new());
        doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
        assert_eq!(BaseLayout::of(&doc), base(false));
        doc.reference_table.insert(
            7,
            XrefEntry::Compressed {
                container: 3,
                index: 0,
            },
        );
        assert!(BaseLayout::of(&doc).object_streams);
        doc.reference_table.entries.clear();
        doc.reference_table.cross_reference_type = XrefType::CrossReferenceStream;
        assert!(BaseLayout::of(&doc).object_streams);

        let id = |first: &[u8]| {
            Object::Array(vec![
                Object::String(first.to_vec(), StringFormat::Hexadecimal),
                Object::String(b"second".to_vec(), StringFormat::Hexadecimal),
            ])
        };
        doc.trailer.set("ID", id(b"first"));
        assert_eq!(
            BaseLayout::of(&doc).first_id.as_deref(),
            Some(&b"first"[..])
        );
        doc.trailer.set("ID", id(b""));
        assert_eq!(BaseLayout::of(&doc).first_id, None);
        let id = doc.add_object(id(b"indirect"));
        doc.trailer.set("ID", id);
        assert_eq!(
            BaseLayout::of(&doc).first_id.as_deref(),
            Some(&b"indirect"[..])
        );
        doc.trailer.set("ID", Object::Integer(1));
        assert_eq!(BaseLayout::of(&doc).first_id, None);
    }
}
