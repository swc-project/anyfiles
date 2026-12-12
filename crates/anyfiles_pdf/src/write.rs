//! The writer of the output file, its options, and the rules that resolve
//! them.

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
const MAX_TABLE_OFFSET: u64 = 9_999_999_999;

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
    if xref_offset as u64 > MAX_TABLE_OFFSET {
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
mod tests;
