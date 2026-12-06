//! The writer of the output file, its options, and the rules that resolve
//! them.

// Only the tests call the writer until layer 3's `rotate_pages` uses it.
#![cfg_attr(not(test), allow(dead_code))]

use std::collections::HashMap;
use std::fmt;
use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use lopdf::xref::{XrefEntry, XrefType};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, Writer};
use md5::{Digest, Md5};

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

/// Returns the version of a loaded document: the higher one of the header
/// version and the catalog `/Version` entry. Returns `None` when neither is
/// a version that [`PdfVersion::parse`] reads.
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

/// The comment line after the header: four bytes above 127, so that file
/// transfer tools treat the file as binary.
const BINARY_COMMENT: &[u8] = b"%\xE2\xE3\xCF\xD3\n";

/// The number of objects in one object stream.
const OBJECTS_PER_STREAM: usize = 100;

/// The number of bytes of each `/ID` element that the writer makes.
const DIGEST_LEN: usize = 16;

/// The largest offset that a cross-reference table can hold (10 digits).
const MAX_TABLE_OFFSET: usize = 9_999_999_999;

/// Writes `doc` as a new PDF file.
///
/// Writes only the objects that the trailer `/Root` and `/Info` reach,
/// numbered from 1 in breadth-first order (the catalog is 1), with
/// generation 0. Drops every other trailer entry (`/Encrypt`, `/ID`,
/// `/Prev`, ...). A reference to an object that `doc` does not have is
/// written as `null`. Each stream gets a direct `/Length` and an end-of-line
/// marker before `endstream`. `/ID` is a digest of the output. The same
/// document and parameters give the same bytes.
///
/// Fails with [`Error::parse`] when the trailer has no catalog dictionary.
pub(crate) fn write_document(doc: &Document, params: &WriteParams) -> Result<Vec<u8>> {
    let collected = Collected::new(doc)?;
    let mut objects = collected.renumbered_objects();
    if params.catalog_version
        && let Some(Object::Dictionary(catalog)) = objects.first_mut()
    {
        catalog.set(
            "Version",
            Object::Name(params.version.to_string().into_bytes()),
        );
    }
    let mut out = Vec::new();
    out.extend_from_slice(format!("%PDF-{}\n", params.version).as_bytes());
    out.extend_from_slice(BINARY_COMMENT);
    let trailer = TrailerRefs {
        info: collected.info,
        first_id: params.first_id.as_deref(),
    };
    let id = if params.object_streams {
        write_with_object_streams(&mut out, &objects, &trailer)?
    } else {
        write_with_table(&mut out, &objects, &trailer)?
    };
    id.patch(&mut out);
    Ok(out)
}

/// The objects that the trailer reaches, in the order of their new numbers.
struct Collected<'a> {
    doc: &'a Document,
    /// The new number of each object of `doc` that the output has.
    numbers: HashMap<ObjectId, u32>,
    /// The objects of the output: item `i` is object `i + 1`.
    objects: Vec<&'a Object>,
    /// The number of the document information dictionary.
    info: Option<u32>,
}

impl<'a> Collected<'a> {
    fn new(doc: &'a Document) -> Result<Self> {
        let mut collected = Self {
            doc,
            numbers: HashMap::new(),
            objects: Vec::new(),
            info: None,
        };
        if collected.trailer_dictionary(b"Root").is_none() {
            return Err(Error::parse("the PDF file has no catalog dictionary"));
        }
        collected.info = collected.trailer_dictionary(b"Info");
        let mut next = 0;
        let mut stack = Vec::new();
        while let Some(&object) = collected.objects.get(next) {
            next += 1;
            stack.push(object);
            while let Some(object) = stack.pop() {
                match object {
                    Object::Reference(id) => {
                        collected.number(*id);
                    }
                    Object::Array(items) => stack.extend(items.iter().rev()),
                    Object::Dictionary(dict) => stack.extend(dict.iter().rev().map(|(_, v)| v)),
                    // The writer replaces `/Length`, so the object that an
                    // indirect `/Length` refers to is not written.
                    Object::Stream(stream) => stack.extend(
                        stream
                            .dict
                            .iter()
                            .rev()
                            .filter(|(key, _)| key.as_slice() != b"Length")
                            .map(|(_, v)| v),
                    ),
                    _ => {}
                }
            }
        }
        Ok(collected)
    }

    /// Numbers the dictionary of a trailer entry, which can be a reference
    /// or a direct dictionary, and returns its number. Returns `None` when
    /// the entry is not a dictionary.
    fn trailer_dictionary(&mut self, key: &[u8]) -> Option<u32> {
        let doc = self.doc;
        match doc.trailer.get(key) {
            Ok(Object::Reference(id)) => match doc.objects.get(id) {
                Some(Object::Dictionary(_)) => self.number(*id),
                _ => None,
            },
            Ok(object @ Object::Dictionary(_)) => Some(self.push(object)),
            _ => None,
        }
    }

    /// Returns the new number of the object `id`, and numbers it when it is
    /// new. Returns `None` when `doc` has no object `id`.
    fn number(&mut self, id: ObjectId) -> Option<u32> {
        if let Some(&number) = self.numbers.get(&id) {
            return Some(number);
        }
        let object = self.doc.objects.get(&id)?;
        let number = self.push(object);
        self.numbers.insert(id, number);
        Some(number)
    }

    /// Adds an object to the output and returns its number.
    fn push(&mut self, object: &'a Object) -> u32 {
        self.objects.push(object);
        // The output has at most the objects of `doc`, which lopdf numbers
        // with a `u32`, and the two trailer dictionaries.
        u32::try_from(self.objects.len()).unwrap_or(u32::MAX)
    }

    /// Returns the objects with the new numbers in their references.
    fn renumbered_objects(&self) -> Vec<Object> {
        self.objects
            .iter()
            .map(|&object| {
                let mut object = object.clone();
                self.renumber(&mut object);
                object
            })
            .collect()
    }

    /// Changes the references in `object` to the new numbers, a reference
    /// to a missing object to `null`, and a real number that is not finite
    /// (PDF has no spelling for it) to 0. Sets the `/Length` of a stream.
    fn renumber(&self, object: &mut Object) {
        let mut stack = vec![object];
        while let Some(object) = stack.pop() {
            match object {
                Object::Reference(id) => {
                    *object = match self.numbers.get(id) {
                        Some(&number) => Object::Reference((number, 0)),
                        None => Object::Null,
                    };
                }
                Object::Real(value) if !value.is_finite() => *object = Object::Real(0.0),
                Object::Array(items) => stack.extend(items.iter_mut()),
                Object::Dictionary(dict) => stack.extend(dict.iter_mut().map(|(_, v)| v)),
                Object::Stream(stream) => {
                    let length = i64::try_from(stream.content.len()).unwrap_or(i64::MAX);
                    stream.dict.set("Length", Object::Integer(length));
                    stack.extend(stream.dict.iter_mut().map(|(_, v)| v));
                }
                _ => {}
            }
        }
    }
}

/// The trailer entries besides `/Size`.
struct TrailerRefs<'a> {
    info: Option<u32>,
    first_id: Option<&'a [u8]>,
}

impl TrailerRefs<'_> {
    /// Writes `/Root`, `/Info`, and `/ID` with a placeholder for each
    /// digest, and returns where the placeholders are.
    fn write(&self, out: &mut Vec<u8>) -> IdSlots {
        out.extend_from_slice(b"/Root 1 0 R");
        if let Some(info) = self.info {
            out.extend_from_slice(format!("/Info {info} 0 R").as_bytes());
        }
        out.extend_from_slice(b"/ID[<");
        let first = match self.first_id {
            Some(first_id) => {
                push_hex(out, first_id);
                None
            }
            None => Some(push_placeholder(out)),
        };
        out.extend_from_slice(b"><");
        let second = push_placeholder(out);
        out.extend_from_slice(b">]");
        IdSlots { first, second }
    }
}

/// Writes `bytes` as uppercase hexadecimal digits.
fn push_hex(out: &mut Vec<u8>, bytes: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)]);
        out.push(DIGITS[usize::from(byte & 0x0F)]);
    }
}

/// Writes the hexadecimal digits of a zero digest, and returns their
/// offset.
fn push_placeholder(out: &mut Vec<u8>) -> usize {
    let offset = out.len();
    out.resize(offset + 2 * DIGEST_LEN, b'0');
    offset
}

/// The offsets of the `/ID` placeholders in the output.
struct IdSlots {
    first: Option<usize>,
    second: usize,
}

impl IdSlots {
    /// Replaces the placeholders with the MD5 digest of the output (with
    /// the placeholders), as the PDF specification suggests.
    fn patch(&self, out: &mut [u8]) {
        let mut hex = Vec::with_capacity(2 * DIGEST_LEN);
        push_hex(&mut hex, &Md5::digest(&*out));
        for offset in self.first.into_iter().chain([self.second]) {
            if let Some(slot) = out.get_mut(offset..offset + hex.len()) {
                slot.copy_from_slice(&hex);
            }
        }
    }
}

/// Serializes `object` to the end of `out`.
fn push_object(out: &mut Vec<u8>, object: &Object) -> Result<()> {
    Writer::write_object(out, object).map_err(write_error)
}

fn write_error(error: std::io::Error) -> Error {
    Error::parse(format!("cannot write the PDF file: {error}"))
}

/// Writes `N 0 obj ... endobj` and returns the offset of the object.
fn push_indirect(out: &mut Vec<u8>, number: u32, object: &Object) -> Result<usize> {
    let offset = out.len();
    out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
    push_object(out, object)?;
    out.extend_from_slice(b"\nendobj\n");
    Ok(offset)
}

/// Writes the objects, a classic cross-reference table, and the trailer.
fn write_with_table(
    out: &mut Vec<u8>,
    objects: &[Object],
    trailer: &TrailerRefs,
) -> Result<IdSlots> {
    let mut offsets = Vec::with_capacity(objects.len());
    for (number, object) in (1..).zip(objects) {
        offsets.push(push_indirect(out, number, object)?);
    }
    let xref_offset = out.len();
    if xref_offset > MAX_TABLE_OFFSET {
        return Err(Error::unsupported(
            "the output is too large for a cross-reference table; write object streams",
        ));
    }
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f\r\n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n\r\n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<</Size {size}").as_bytes());
    let id = trailer.write(out);
    out.extend_from_slice(format!(">>\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes());
    Ok(id)
}

/// Where the cross-reference stream finds an object.
#[derive(Clone, Copy)]
enum Location {
    /// At an offset of the file.
    Offset(usize),
    /// In the object stream `stream`, at `index`.
    Compressed { stream: u32, index: u16 },
}

/// Writes the streams as indirect objects, the other objects in object
/// streams, and a cross-reference stream with the trailer entries.
fn write_with_object_streams(
    out: &mut Vec<u8>,
    objects: &[Object],
    trailer: &TrailerRefs,
) -> Result<IdSlots> {
    let mut locations = Vec::with_capacity(objects.len() + 2);
    let mut packed = Vec::new();
    for (number, object) in (1..).zip(objects) {
        // A stream cannot be in an object stream, and an object in an
        // object stream cannot be only a reference.
        if matches!(object, Object::Stream(_) | Object::Reference(_)) {
            locations.push(Location::Offset(push_indirect(out, number, object)?));
        } else {
            // Set when the object stream is written.
            locations.push(Location::Offset(0));
            packed.push((number, object));
        }
    }
    let mut stream_number = u32::try_from(objects.len()).unwrap_or(u32::MAX);
    for chunk in packed.chunks(OBJECTS_PER_STREAM) {
        stream_number = stream_number.saturating_add(1);
        let mut header = Vec::new();
        let mut body = Vec::new();
        for (index, &(number, object)) in (0..).zip(chunk) {
            header.extend_from_slice(format!("{number} {} ", body.len()).as_bytes());
            push_object(&mut body, object)?;
            body.push(b'\n');
            if let Some(location) = locations.get_mut(number as usize - 1) {
                *location = Location::Compressed {
                    stream: stream_number,
                    index,
                };
            }
        }
        let first = header.len();
        header.extend_from_slice(&body);
        let content = deflate(&header)?;
        let mut dict = Dictionary::new();
        dict.set("Type", Object::Name(b"ObjStm".to_vec()));
        dict.set("N", Object::Integer(chunk.len() as i64));
        dict.set("First", Object::Integer(first as i64));
        dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
        dict.set("Length", Object::Integer(content.len() as i64));
        let stream = Object::Stream(Stream::new(dict, content));
        locations.push(Location::Offset(push_indirect(
            out,
            stream_number,
            &stream,
        )?));
    }

    let xref_number = stream_number.saturating_add(1);
    let xref_offset = out.len();
    locations.push(Location::Offset(xref_offset));
    let size = locations.len() + 1;
    // Field 2 holds an offset or the number of an object stream; the offset
    // of the cross-reference stream and the size are larger than all.
    let largest = xref_offset.max(size);
    let width = (usize::BITS - largest.leading_zeros()).div_ceil(8).max(1) as usize;
    let mut data = Vec::with_capacity(size * (width + 3));
    // Object 0: free, with generation 65535.
    data.push(0);
    data.resize(data.len() + width, 0);
    data.extend_from_slice(&u16::MAX.to_be_bytes());
    for location in locations {
        let (kind, field2, field3) = match location {
            Location::Offset(offset) => (1, offset, 0),
            Location::Compressed { stream, index } => (2, stream as usize, index),
        };
        data.push(kind);
        let field2 = field2.to_be_bytes();
        data.extend_from_slice(field2.get(field2.len() - width..).unwrap_or_default());
        data.extend_from_slice(&field3.to_be_bytes());
    }
    let content = deflate(&data)?;
    out.extend_from_slice(
        format!("{xref_number} 0 obj\n<</Type/XRef/Size {size}/W[1 {width} 2]").as_bytes(),
    );
    let id = trailer.write(out);
    out.extend_from_slice(
        format!("/Filter/FlateDecode/Length {}>>stream\n", content.len()).as_bytes(),
    );
    out.extend_from_slice(&content);
    out.extend_from_slice(
        format!("\nendstream\nendobj\nstartxref\n{xref_offset}\n%%EOF\n").as_bytes(),
    );
    Ok(id)
}

/// Compresses `data` in the zlib format of `/FlateDecode`.
fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data).map_err(write_error)?;
    encoder.finish().map_err(write_error)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use lopdf::StringFormat;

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

    fn name(text: &str) -> Object {
        Object::Name(text.as_bytes().to_vec())
    }

    fn literal(bytes: &[u8]) -> Object {
        Object::String(bytes.to_vec(), StringFormat::Literal)
    }

    fn params(object_streams: bool) -> WriteParams {
        WriteParams {
            object_streams,
            version: PdfVersion::parse("1.7").unwrap(),
            first_id: None,
            catalog_version: false,
        }
    }

    /// A document with one page, a content stream, a font, and an
    /// information dictionary. `filler` objects are added before each
    /// object, so that the object numbers of the input differ.
    fn sample(filler: usize) -> Document {
        let mut doc = Document::with_version("1.7");
        let fill = |doc: &mut Document| {
            for index in 0..filler {
                doc.add_object(literal(format!("filler {index}").as_bytes()));
            }
        };
        fill(&mut doc);
        let content = doc.add_object(Stream::new(
            Dictionary::new(),
            b"BT /F1 12 Tf 72 712 Td (Hello) Tj ET".to_vec(),
        ));
        fill(&mut doc);
        let font = doc.add_object(Dictionary::from_iter([
            ("Type", name("Font")),
            ("Subtype", name("Type1")),
            ("BaseFont", name("Helvetica")),
        ]));
        fill(&mut doc);
        let pages_id = doc.new_object_id();
        let page = doc.add_object(Dictionary::from_iter([
            ("Type", name("Page")),
            ("Parent", Object::Reference(pages_id)),
            (
                "MediaBox",
                Object::Array(vec![0.into(), 0.into(), 612.into(), Object::Real(792.5)]),
            ),
            (
                "Resources",
                Object::Dictionary(Dictionary::from_iter([(
                    "Font",
                    Object::Dictionary(Dictionary::from_iter([("F1", Object::Reference(font))])),
                )])),
            ),
            ("Contents", Object::Reference(content)),
        ]));
        doc.objects.insert(
            pages_id,
            Object::Dictionary(Dictionary::from_iter([
                ("Type", name("Pages")),
                ("Kids", Object::Array(vec![Object::Reference(page)])),
                ("Count", 1.into()),
            ])),
        );
        fill(&mut doc);
        let catalog = doc.add_object(Dictionary::from_iter([
            ("Type", name("Catalog")),
            ("Pages", Object::Reference(pages_id)),
        ]));
        let info = doc.add_object(Dictionary::from_iter([("Title", literal(b"Sample"))]));
        doc.trailer.set("Root", catalog);
        doc.trailer.set("Info", info);
        doc
    }

    /// Loads an output and checks that lopdf did not repair it.
    fn load(data: &[u8]) -> Document {
        let doc = Document::load_mem(data).unwrap();
        assert!(doc.xref_recovery.is_none(), "{:?}", doc.xref_recovery);
        doc
    }

    /// Checks that `b` of the output is the same object graph as `a` of the
    /// input. A reference to a missing object of `a` must be `null` in `b`,
    /// and a real number that is not finite must be 0.
    fn assert_same(a_doc: &Document, a: &Object, b_doc: &Document, b: &Object) {
        let mut seen = HashSet::new();
        let mut stack = vec![(a, b)];
        while let Some((a, b)) = stack.pop() {
            match (a, b) {
                (Object::Reference(a_id), _) => match a_doc.objects.get(a_id) {
                    None => assert_eq!(b, &Object::Null),
                    Some(a_object) => {
                        let Object::Reference(b_id) = b else {
                            panic!("{b:?} is not a reference to {a_object:?}");
                        };
                        assert_eq!(b_id.1, 0);
                        if seen.insert((*a_id, *b_id)) {
                            stack.push((a_object, b_doc.objects.get(b_id).unwrap()));
                        }
                    }
                },
                (Object::Real(a), Object::Real(b)) if !a.is_finite() => assert_eq!(*b, 0.0),
                (Object::Array(a), Object::Array(b)) => {
                    assert_eq!(a.len(), b.len());
                    stack.extend(a.iter().zip(b));
                }
                (Object::Dictionary(a), Object::Dictionary(b)) => {
                    let a_keys: Vec<_> = a.iter().map(|(key, _)| key).collect();
                    let b_keys: Vec<_> = b.iter().map(|(key, _)| key).collect();
                    assert_eq!(a_keys, b_keys);
                    stack.extend(a.iter().map(|(_, v)| v).zip(b.iter().map(|(_, v)| v)));
                }
                (Object::Stream(a), Object::Stream(b)) => {
                    assert_eq!(a.content, b.content);
                    assert_eq!(
                        b.dict.get(b"Length").unwrap(),
                        &Object::Integer(b.content.len() as i64)
                    );
                    let a_keys: Vec<_> = a.dict.iter().map(|(key, _)| key).collect();
                    let b_keys: Vec<_> = b.dict.iter().map(|(key, _)| key).collect();
                    assert_eq!(a_keys, b_keys);
                    for ((key, a), (_, b)) in a.dict.iter().zip(b.dict.iter()) {
                        if key != b"Length" {
                            stack.push((a, b));
                        }
                    }
                }
                (a, b) => assert_eq!(a, b),
            }
        }
    }

    /// Checks that the output has the objects of `input` from the trailer.
    fn assert_round_trip(input: &Document, output: &Document) {
        for key in [&b"Root"[..], b"Info"] {
            if let Ok(a) = input.trailer.get(key) {
                let mut b = output.trailer.get(key).unwrap();
                // The writer makes a direct dictionary indirect.
                if let (Object::Dictionary(_), Object::Reference(id)) = (a, b) {
                    b = output.objects.get(id).unwrap();
                }
                assert_same(input, a, output, b);
            }
        }
    }

    /// Returns the objects of an output without the object streams and the
    /// cross-reference stream, which lopdf keeps.
    fn content_objects(doc: &Document) -> Vec<&Object> {
        doc.objects
            .values()
            .filter(|object| match object {
                Object::Stream(stream) => {
                    !stream.dict.has_type(b"ObjStm") && !stream.dict.has_type(b"XRef")
                }
                _ => true,
            })
            .collect()
    }

    /// Returns the `/ID` of an output.
    fn file_id(doc: &Document) -> (Vec<u8>, Vec<u8>) {
        let id = doc.trailer.get(b"ID").unwrap().as_array().unwrap();
        assert_eq!(id.len(), 2);
        let first = id[0].as_str().unwrap().to_vec();
        let second = id[1].as_str().unwrap().to_vec();
        (first, second)
    }

    #[test]
    fn writes_the_classic_layout() {
        let mut doc = Document::with_version("1.7");
        let catalog = doc.add_object(Dictionary::from_iter([("Type", name("Catalog"))]));
        let stream = doc.add_object(Stream::new(Dictionary::new(), b"abc".to_vec()));
        doc.trailer.set("Root", catalog);
        doc.get_dictionary_mut(catalog)
            .unwrap()
            .set("Data", Object::Reference(stream));
        let mut params = params(false);
        params.version = PdfVersion::parse("1.4").unwrap();
        let output = write_document(&doc, &params).unwrap();

        let id_start = output.windows(5).position(|w| w == b"/ID[<").unwrap() + 5;
        let id = std::str::from_utf8(&output[id_start..id_start + 32])
            .unwrap()
            .to_owned();
        let mut expected = Vec::new();
        expected.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let object_1 = expected.len();
        expected.extend_from_slice(b"1 0 obj\n<</Type/Catalog/Data 2 0 R>>\nendobj\n");
        let object_2 = expected.len();
        expected.extend_from_slice(b"2 0 obj\n<</Length 3>>stream\nabc\nendstream\nendobj\n");
        let xref = expected.len();
        expected.extend_from_slice(
            format!(
                "xref\n0 3\n0000000000 65535 f\r\n{object_1:010} 00000 n\r\n\
                 {object_2:010} 00000 n\r\ntrailer\n<</Size 3/Root 1 0 R/ID[<{id}><{id}>]>>\n\
                 startxref\n{xref}\n%%EOF\n"
            )
            .as_bytes(),
        );
        assert_eq!(
            String::from_utf8_lossy(&output),
            String::from_utf8_lossy(&expected)
        );
        assert_eq!(output, expected);

        // `/ID` is the MD5 digest of the output with zeros in its place.
        let mut zeroed = output.clone();
        for offset in [id_start, id_start + 34] {
            zeroed[offset..offset + 32].fill(b'0');
        }
        let mut digest = Vec::new();
        push_hex(&mut digest, &Md5::digest(&zeroed));
        assert_eq!(id.as_bytes(), digest);
    }

    #[test]
    fn round_trips_through_lopdf() {
        for object_streams in [false, true] {
            let input = sample(0);
            let data = write_document(&input, &params(object_streams)).unwrap();
            let output = load(&data);
            assert_eq!(output.version, "1.7");
            assert_round_trip(&input, &output);
            assert_eq!(output.get_pages().len(), 1);
        }
    }

    #[test]
    fn is_deterministic_and_ignores_the_input_numbers() {
        for object_streams in [false, true] {
            let params = params(object_streams);
            let first = write_document(&sample(0), &params).unwrap();
            assert_eq!(first, write_document(&sample(0), &params).unwrap());
            assert_eq!(first, write_document(&sample(3), &params).unwrap());
        }
    }

    #[test]
    fn renumbers_in_breadth_first_order() {
        let input = sample(2);
        let data = write_document(&input, &params(false)).unwrap();
        let output = load(&data);
        // Catalog, info, pages, page, font, content.
        let ids: Vec<_> = output.objects.keys().copied().collect();
        assert_eq!(ids, (1..=6).map(|number| (number, 0)).collect::<Vec<_>>());
        assert_eq!(
            output.trailer.get(b"Root").unwrap(),
            &Object::Reference((1, 0))
        );
        assert_eq!(
            output.trailer.get(b"Info").unwrap(),
            &Object::Reference((2, 0))
        );
        let type_of = |number| {
            output
                .get_dictionary((number, 0))
                .ok()
                .and_then(|dict| dict.get(b"Type").ok())
                .cloned()
        };
        assert_eq!(type_of(3), Some(name("Pages")));
        assert_eq!(type_of(4), Some(name("Page")));
        // The font of `/Resources` comes before `/Contents`.
        assert_eq!(type_of(5), Some(name("Font")));
        assert!(matches!(output.objects[&(6, 0)], Object::Stream(_)));
    }

    #[test]
    fn writes_only_reachable_objects() {
        for object_streams in [false, true] {
            let mut input = sample(0);
            input.add_object(literal(b"unreachable"));
            let encrypt = input.add_object(Dictionary::from_iter([("Filter", name("Standard"))]));
            input.trailer.set("Encrypt", encrypt);
            input.trailer.set("Prev", 1234);
            input.trailer.set("XRefStm", 5678);
            input.trailer.set(
                "ID",
                Object::Array(vec![literal(b"old id"), literal(b"old id")]),
            );
            input.trailer.set("Custom", name("Value"));
            let data = write_document(&input, &params(object_streams)).unwrap();
            let output = load(&data);
            let objects = content_objects(&output);
            assert_eq!(objects.len(), 6);
            for object in objects {
                assert_ne!(object, &literal(b"unreachable"));
            }
            for key in [&b"Encrypt"[..], b"Prev", b"XRefStm", b"Custom"] {
                assert!(output.trailer.get(key).is_err(), "{key:?}");
            }
            assert_ne!(file_id(&output).0, b"old id");
            if !object_streams {
                let keys: Vec<_> = output.trailer.iter().map(|(key, _)| key.clone()).collect();
                assert_eq!(keys, [&b"Size"[..], b"Root", b"Info", b"ID"]);
                assert_eq!(output.trailer.get(b"Size").unwrap(), &Object::Integer(7));
            }
        }
    }

    #[test]
    fn writes_dangling_references_as_null() {
        let mut input = sample(0);
        let catalog = input.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let catalog = input.get_dictionary_mut(catalog).unwrap();
        catalog.set("Missing", Object::Reference((999, 0)));
        catalog.set(
            "List",
            Object::Array(vec![Object::Reference((998, 3)), 1.into()]),
        );
        let data = write_document(&input, &params(false)).unwrap();
        let output = load(&data);
        assert_round_trip(&input, &output);
        let catalog = output.catalog().unwrap();
        assert_eq!(catalog.get(b"Missing").unwrap(), &Object::Null);
    }

    #[test]
    fn handles_cycles_and_direct_trailer_dictionaries() {
        let mut input = Document::with_version("1.7");
        let a_id = input.new_object_id();
        let b_id = input.add_object(Dictionary::from_iter([("Next", Object::Reference(a_id))]));
        input.objects.insert(
            a_id,
            Object::Dictionary(Dictionary::from_iter([("Next", Object::Reference(b_id))])),
        );
        input.trailer.set(
            "Root",
            Dictionary::from_iter([("Type", name("Catalog")), ("A", Object::Reference(a_id))]),
        );
        input.trailer.set(
            "Info",
            Dictionary::from_iter([("Title", literal(b"Direct"))]),
        );
        let data = write_document(&input, &params(false)).unwrap();
        let output = load(&data);
        assert_eq!(output.objects.len(), 4);
        assert_eq!(
            output.trailer.get(b"Info").unwrap(),
            &Object::Reference((2, 0))
        );
        assert_round_trip(&input, &output);
    }

    #[test]
    fn drops_an_info_entry_that_is_not_a_dictionary() {
        let mut input = sample(0);
        let info = input.add_object(literal(b"not a dictionary"));
        input.trailer.set("Info", info);
        let output = load(&write_document(&input, &params(false)).unwrap());
        assert!(output.trailer.get(b"Info").is_err());
        input.trailer.set("Info", Object::Reference((999, 0)));
        let output = load(&write_document(&input, &params(false)).unwrap());
        assert!(output.trailer.get(b"Info").is_err());
    }

    #[test]
    fn fails_without_a_catalog() {
        let mut input = sample(0);
        for root in [None, Some(Object::Reference((999, 0))), Some(literal(b"x"))] {
            match root {
                Some(root) => input.trailer.set("Root", root),
                None => {
                    input.trailer.remove(b"Root");
                }
            }
            let error = write_document(&input, &params(false)).unwrap_err();
            assert_eq!(error.kind(), &ErrorKind::Parse);
        }
        let info = input.trailer.get(b"Info").unwrap().clone();
        input.trailer.set("Root", info.clone());
        assert!(write_document(&input, &params(false)).is_ok());
    }

    #[test]
    fn writes_object_streams() {
        let mut input = sample(0);
        let catalog = input.trailer.get(b"Root").unwrap().as_reference().unwrap();
        let many: Vec<_> = (0..250)
            .map(|index| Object::Reference(input.add_object(Object::Integer(index))))
            .collect();
        // An object that is only a reference stays out of the object streams.
        let alias = input.add_object(Object::Reference(catalog));
        input
            .get_dictionary_mut(catalog)
            .unwrap()
            .set("Many", Object::Array(many));
        input
            .get_dictionary_mut(catalog)
            .unwrap()
            .set("Alias", Object::Reference(alias));

        let data = write_document(&input, &params(true)).unwrap();
        let count = |needle: &[u8]| data.windows(needle.len()).filter(|w| *w == needle).count();
        // 255 objects without the stream: 3 object streams.
        assert_eq!(count(b"/Type/ObjStm"), 3);
        assert_eq!(count(b"/Type/XRef"), 1);
        assert_eq!(count(b"\nxref\n"), 0);
        assert_eq!(count(b"trailer"), 0);
        assert_eq!(count(b" 0 obj\n1 0 R\nendobj\n"), 1);
        let output = load(&data);
        assert_round_trip(&input, &output);
        assert_eq!(output.version, "1.7");
        let size = output.trailer.get(b"Size").unwrap().as_i64().unwrap();
        // 257 objects, 3 object streams, the cross-reference stream, and 0.
        assert_eq!(size, 257 + 3 + 1 + 1);

        let classic = write_document(&input, &params(false)).unwrap();
        assert!(!classic.windows(6).any(|w| w == b"ObjStm"));
        assert!(classic.windows(6).any(|w| w == b"\nxref\n"));
        assert_round_trip(&input, &load(&classic));
    }

    #[test]
    fn writes_the_version() {
        for object_streams in [false, true] {
            let mut input = sample(0);
            let catalog = input.trailer.get(b"Root").unwrap().as_reference().unwrap();
            input
                .get_dictionary_mut(catalog)
                .unwrap()
                .set("Version", name("1.6"));
            let mut params = params(object_streams);
            params.version = PdfVersion::parse("2.0").unwrap();
            let data = write_document(&input, &params).unwrap();
            assert!(data.starts_with(b"%PDF-2.0\n%\xE2\xE3\xCF\xD3\n"));
            let output = load(&data);
            assert_eq!(output.version, "2.0");
            assert_eq!(
                output.catalog().unwrap().get(b"Version").unwrap(),
                &name("1.6")
            );

            params.catalog_version = true;
            let output = load(&write_document(&input, &params).unwrap());
            assert_eq!(
                output.catalog().unwrap().get(b"Version").unwrap(),
                &name("2.0")
            );
        }
    }

    #[test]
    fn makes_the_file_identifier() {
        for object_streams in [false, true] {
            let mut params = params(object_streams);
            let data = write_document(&sample(0), &params).unwrap();
            let (first, second) = file_id(&load(&data));
            assert_eq!(first.len(), 16);
            assert_eq!(first, second);

            // Another document has another identifier.
            let mut other = sample(0);
            other.trailer.set(
                "Info",
                Dictionary::from_iter([("Title", literal(b"Other"))]),
            );
            let (other_first, _) = file_id(&load(&write_document(&other, &params).unwrap()));
            assert_ne!(first, other_first);

            // With a base document, the first element is the base's.
            params.first_id = Some(b"base\x00\xFFid".to_vec());
            let based = write_document(&sample(0), &params).unwrap();
            let (based_first, based_second) = file_id(&load(&based));
            assert_eq!(based_first, b"base\x00\xFFid");
            assert_eq!(based_second.len(), 16);
            assert_ne!(based_second, second);
            assert_eq!(based, write_document(&sample(0), &params).unwrap());
        }
    }

    #[test]
    fn writes_streams_with_binary_data() {
        for object_streams in [false, true] {
            let mut input = sample(0);
            let mut content: Vec<u8> = (0..=255).collect();
            content.extend_from_slice(b"\nendstream\nendobj\n");
            content.push(b'\r');
            // A wrong indirect `/Length`, which the output does not keep.
            let length = input.add_object(Object::Integer(5));
            let mut stream = Stream::new(Dictionary::new(), content.clone());
            stream.dict.set("Length", Object::Reference(length));
            stream.dict.set("Filter", Object::Null);
            let stream = input.add_object(stream);
            let empty = input.add_object(Stream::new(Dictionary::new(), Vec::new()));
            let catalog = input.trailer.get(b"Root").unwrap().as_reference().unwrap();
            let catalog = input.get_dictionary_mut(catalog).unwrap();
            catalog.set("Binary", Object::Reference(stream));
            catalog.set("Empty", Object::Reference(empty));

            let data = write_document(&input, &params(object_streams)).unwrap();
            let output = load(&data);
            assert_round_trip(&input, &output);
            // The content stream of the page and the two new streams.
            let streams = content_objects(&output)
                .into_iter()
                .filter(|object| matches!(object, Object::Stream(_)))
                .count();
            assert_eq!(streams, 3);
            assert!(
                !output
                    .objects
                    .values()
                    .any(|object| object == &Object::Integer(5))
            );
            // An end-of-line marker before each `endstream`.
            for (index, _) in data
                .windows(9)
                .enumerate()
                .filter(|(_, w)| w == b"endstream")
            {
                assert_eq!(data[index - 1], b'\n');
            }
        }
    }

    #[test]
    fn writes_strings_names_and_numbers() {
        let values = [
            literal(b"balanced (parentheses) (in (nested))"),
            literal(b"unbalanced ) and ( parentheses"),
            literal(b"back\\slash and \\) escape"),
            literal(b"line\rbreaks\r\nand\n"),
            literal(b"\x00\x01\x7F\x80\xFF bytes"),
            literal(b""),
            Object::String(b"\x00\x01\xFE\xFF".to_vec(), StringFormat::Hexadecimal),
            name("A B#C/D(E)[F]<G>%H"),
            Object::Name(b"\xE9t\xE9".to_vec()),
            Object::Real(0.1),
            Object::Real(-3.5),
            Object::Real(1e-7),
            Object::Real(123456.789),
            Object::Real(42.0),
            Object::Real(f64::NAN),
            Object::Real(f64::INFINITY),
            Object::Integer(i64::MAX),
            Object::Integer(-42),
            Object::Boolean(true),
            Object::Boolean(false),
            Object::Null,
        ];
        for object_streams in [false, true] {
            let mut input = sample(0);
            let catalog = input.trailer.get(b"Root").unwrap().as_reference().unwrap();
            let direct = Object::Array(values.to_vec());
            let indirect = values
                .iter()
                .map(|value| Object::Reference(input.add_object(value.clone())))
                .collect();
            let catalog = input.get_dictionary_mut(catalog).unwrap();
            catalog.set("Direct", direct);
            catalog.set("Indirect", Object::Array(indirect));
            catalog.set(
                "Nested",
                Dictionary::from_iter([(
                    "A",
                    Object::Array(vec![Object::Array(vec![]), Dictionary::new().into()]),
                )]),
            );
            let data = write_document(&input, &params(object_streams)).unwrap();
            assert_round_trip(&input, &load(&data));
        }
    }
}
