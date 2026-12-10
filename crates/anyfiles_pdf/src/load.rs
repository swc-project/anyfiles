//! Loading of PDF files: parsing, decryption, and the repair flag.
//!
//! lopdf parses the file. Its loader decrypts a file only with the empty
//! password or with a password given as text, which it encodes in its own
//! way, so a password given as bytes, or text that must be tried in more than
//! one encoding, cannot go through it. For an encrypted file that needs a
//! password, [`load`] therefore lets lopdf parse the objects without
//! decryption, and decrypts them with the key that the password gives:
//!
//! 1. A first load without a password reads the cross-reference data, the
//!    trailer, and the encryption dictionary.
//! 2. The password is checked against the encryption dictionary.
//! 3. A second load parses a copy of the file with an incremental update
//!    appended. The trailer of the update has no `/Encrypt`, so lopdf reads
//!    every object as it is in the file. A load filter renames the `/Type` of
//!    object streams, so that lopdf does not try to expand their encrypted
//!    data.
//! 4. Each object is decrypted, and the object streams are expanded.

use std::collections::HashSet;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use lopdf::encryption::{DecryptionError, decrypt_object};
use lopdf::xref::{XrefEntry, XrefRecovery};
use lopdf::{
    DecompressError, Dictionary, Document, EncryptionState, LoadOptions, Object, ObjectId,
    ObjectStream,
};

use crate::tree::{PageNodes, PageRef, walk};
use crate::{Error, Result};

/// The password of an encrypted PDF file.
#[derive(Clone, PartialEq, Eq)]
pub enum Password {
    /// A password as text. It is encoded as the security handler of the file
    /// requires: for revisions 2 to 4 in PDFDocEncoding, and then in UTF-8
    /// and Latin-1; for revisions 5 and 6 with SASLprep in UTF-8, and then as
    /// the UTF-8 bytes of the text. Each form is cut to 127 bytes.
    Text(String),
    /// A password as bytes, used as is.
    Bytes(Vec<u8>),
}

impl fmt::Debug for Password {
    /// Does not show the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(_) => f.write_str("Text(\"***\")"),
            Self::Bytes(_) => f.write_str("Bytes(***)"),
        }
    }
}

/// The largest size of a decompressed object stream or cross-reference
/// stream: 256 MiB.
const MAX_DECOMPRESSED_SIZE: usize = 256 << 20;

/// The `/Type` that the load filter gives to object streams of an encrypted
/// file, so that lopdf does not expand them before they are decrypted.
const HELD_OBJECT_STREAM: &[u8] = b"AnyfilesEncryptedObjStm";

/// A loaded and decrypted PDF file.
pub(crate) struct Loaded {
    /// The document. It is not encrypted: its trailer has no `/Encrypt`, and
    /// its strings and streams are decrypted.
    pub(crate) document: Document,
    /// The version of the header, for example `"1.7"`.
    pub(crate) version: String,
    /// true when the file has an encryption dictionary.
    pub(crate) encrypted: bool,
    /// true when the cross-reference data of the file was corrected, an
    /// object that it lists did not load, or the walk corrected the page
    /// tree.
    pub(crate) repaired: bool,
    /// The pages, from a walk of the page tree.
    pub(crate) pages: Vec<PageRef>,
    /// The root and the `/Pages` nodes that the walk read.
    pub(crate) nodes: PageNodes,
}

/// Loads and decrypts a PDF file.
///
/// The page tree is walked as [`walk`] describes.
///
/// Errors: [`Error::password`] when the password (or the empty password,
/// without `password`) does not open an encrypted file,
/// [`Error::unsupported`] for a security handler other than the standard
/// one, and [`Error::parse`] for a file that cannot be read.
pub(crate) fn load(data: &[u8], password: Option<&Password>) -> Result<Loaded> {
    guard(|| load_unguarded(data, password))
}

/// Runs `f`, and reports a panic as [`Error::parse`]. lopdf can panic on
/// hostile input.
pub(crate) fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".to_owned());
        Err(Error::parse(format!(
            "the PDF file cannot be read: the parser failed ({message})"
        )))
    })
}

fn load_unguarded(data: &[u8], password: Option<&Password>) -> Result<Loaded> {
    // The empty password is the same as no password.
    let password = password.filter(|password| match password {
        Password::Text(text) => !text.is_empty(),
        Password::Bytes(bytes) => !bytes.is_empty(),
    });
    // lopdf reads the file from its `%PDF-` header, and the offsets of the
    // cross-reference data count from there.
    let body = data
        .windows(5)
        .position(|window| window == b"%PDF-")
        .and_then(|start| data.get(start..))
        .ok_or_else(|| Error::parse("the data is not a PDF file: it has no %PDF- header"))?;

    let mut first = read(data, false, None)?;
    let mut repaired = first.xref_recovery.is_some();
    if first.xref_recovery != Some(XrefRecovery::Reconstructed)
        && !entries_point_at_objects(body, &first)
    {
        // Rebuild the table now, so that no object load repairs the file
        // later.
        repaired = true;
        first = read(data, true, None)?;
    }
    let reconstructed = first.xref_recovery == Some(XrefRecovery::Reconstructed);

    let (mut document, encrypted, encrypt_id) = if first.encryption_state.is_some() {
        // lopdf opened the file with the empty password.
        let encrypt_id = first
            .encryption_state
            .as_ref()
            .and_then(EncryptionState::encrypt_object_id);
        match password {
            None => (first, true, encrypt_id),
            Some(password) => {
                let mut document = read_raw(data, &first, reconstructed)?;
                let dictionary = encrypt_id
                    .and_then(|id| document.objects.get(&id))
                    .and_then(|object| object.as_dict().ok())
                    .ok_or_else(|| Error::parse("the encryption dictionary cannot be read"))?;
                let state = unlock(dictionary, &first.trailer, Some(password))?;
                decrypt(&mut document, &state, encrypt_id)?;
                restore_trailer(&mut document, &first);
                (document, true, encrypt_id)
            }
        }
    } else if first.trailer.has(b"Encrypt") {
        let (encrypt_id, dictionary) = match first.trailer.get(b"Encrypt") {
            Ok(Object::Reference(id)) => {
                let dictionary = first.objects.get(id).and_then(|o| o.as_dict().ok());
                let listed = first.reference_table.get(id.0).is_some_and(|entry| {
                    !matches!(entry, XrefEntry::Free | XrefEntry::UnusableFree)
                });
                if dictionary.is_none() && listed {
                    return Err(Error::parse(
                        "the PDF file cannot be read: its encryption dictionary cannot be read",
                    ));
                }
                (Some(*id), dictionary)
            }
            Ok(Object::Dictionary(dictionary)) => (None, Some(dictionary)),
            _ => (None, None),
        };
        match dictionary {
            Some(dictionary) => {
                let state = unlock(dictionary, &first.trailer, password)?;
                let mut document = read_raw(data, &first, reconstructed)?;
                decrypt(&mut document, &state, encrypt_id)?;
                restore_trailer(&mut document, &first);
                (document, true, encrypt_id)
            }
            None => {
                // `/Encrypt` is null or names no dictionary, so the file is
                // not encrypted.
                let mut document = read_raw(data, &first, reconstructed)?;
                expand_object_streams(&mut document)?;
                restore_trailer(&mut document, &first);
                (document, false, None)
            }
        }
    } else {
        (first, false, None)
    };

    if let Some(id) = encrypt_id {
        document.objects.remove(&id);
    }
    document.trailer.remove(b"Encrypt");
    document.encryption_state = None;
    repaired |= !listed_objects_loaded(&document, encrypt_id);
    let tree = walk(&mut document)?;

    Ok(Loaded {
        version: document.version.clone(),
        document,
        encrypted,
        repaired: repaired || tree.repaired,
        pages: tree.pages,
        nodes: tree.nodes,
    })
}

/// Parses `data` with lopdf, without a password.
fn read(
    data: &[u8],
    force_reconstruct: bool,
    filter: Option<lopdf::FilterFunc>,
) -> Result<Document> {
    let options = LoadOptions {
        password: None,
        filter,
        strict: false,
        max_decompressed_size: Some(MAX_DECOMPRESSED_SIZE),
        force_reconstruct,
    };
    Document::load_mem_with_options(data, options).map_err(map_error)
}

/// Converts a lopdf error that prevents a load.
fn map_error(error: lopdf::Error) -> Error {
    match error {
        lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. }) => Error::parse(
            "the PDF file cannot be read: a decompressed object stream or cross-reference \
             stream is larger than 256 MiB",
        ),
        lopdf::Error::InvalidPassword => Error::password(),
        lopdf::Error::Decryption(DecryptionError::IncorrectPassword) => Error::password(),
        lopdf::Error::UnsupportedSecurityHandler(name) => unsupported_handler(&name),
        lopdf::Error::Decryption(
            error @ (DecryptionError::UnsupportedEncryption
            | DecryptionError::UnsupportedVersion
            | DecryptionError::UnsupportedRevision
            | DecryptionError::InvalidVersion),
        ) => Error::unsupported(format!(
            "the encryption of the PDF file is not supported: {error}"
        )),
        lopdf::Error::Parse(lopdf::ParseError::InvalidFileHeader) => {
            Error::parse("the data is not a PDF file: its %PDF- header is not valid")
        }
        error => {
            let mut message = format!("the PDF file cannot be read: {error}");
            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                message.push_str(": ");
                message.push_str(&cause.to_string());
                source = cause.source();
            }
            Error::parse(message)
        }
    }
}

fn unsupported_handler(name: &[u8]) -> Error {
    Error::unsupported(format!(
        "the security handler /{} is not supported: only the standard security handler is",
        String::from_utf8_lossy(name)
    ))
}

/// Checks that each in-use entry of the cross-reference data points at the
/// header of its object, `n g obj`.
fn entries_point_at_objects(body: &[u8], document: &Document) -> bool {
    document
        .reference_table
        .entries
        .iter()
        .all(|(&number, entry)| match *entry {
            XrefEntry::Normal { offset, generation } => body
                .get(offset as usize..)
                .and_then(object_header)
                .is_some_and(|id| id == (number, generation)),
            _ => true,
        })
}

fn is_white_space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// Reads `n g obj`, treating whitespace and line comments as token separators.
fn object_header(data: &[u8]) -> Option<ObjectId> {
    let mut rest = data;
    let skip_space = |rest: &mut &[u8], required: bool| {
        let original_len = rest.len();
        loop {
            let count = rest.iter().take_while(|&&b| is_white_space(b)).count();
            *rest = &rest[count..];
            if rest.first() != Some(&b'%') {
                return !required || rest.len() < original_len;
            }
            let comment = rest
                .iter()
                .take_while(|&&b| b != b'\r' && b != b'\n')
                .count();
            *rest = &rest[comment..];
        }
    };
    let number = |rest: &mut &[u8]| {
        let count = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        let digits = rest.get(..count)?;
        *rest = rest.get(count..).unwrap_or_default();
        std::str::from_utf8(digits).ok()?.parse::<u64>().ok()
    };
    skip_space(&mut rest, false);
    let object_number = u32::try_from(number(&mut rest)?).ok()?;
    skip_space(&mut rest, true).then_some(())?;
    let generation = u16::try_from(number(&mut rest)?).ok()?;
    skip_space(&mut rest, true).then_some(())?;
    let keyword = rest.get(..3)?;
    let after = rest.get(3).copied();
    (keyword == b"obj" && after.is_none_or(|b| !b.is_ascii_alphanumeric()))
        .then_some((object_number, generation))
}

/// Whether every object that the cross-reference data lists as in use is in
/// the document.
fn listed_objects_loaded(document: &Document, encrypt_id: Option<ObjectId>) -> bool {
    document
        .reference_table
        .entries
        .iter()
        .all(|(&number, entry)| {
            let id = match *entry {
                XrefEntry::Normal { generation, .. } => (number, generation),
                XrefEntry::Compressed { .. } => (number, 0),
                XrefEntry::Free | XrefEntry::UnusableFree => return true,
            };
            Some(id) == encrypt_id || document.objects.contains_key(&id)
        })
}

/// The load filter of [`read_raw`]: renames the `/Type` of object streams.
fn hold_object_streams(id: ObjectId, object: &mut Object) -> Option<(ObjectId, Object)> {
    if let Object::Stream(stream) = object
        && stream.dict.has_type(b"ObjStm")
    {
        stream
            .dict
            .set("Type", Object::Name(HELD_OBJECT_STREAM.to_vec()));
    }
    // lopdf keeps the object that the filter changed in place, and uses the
    // returned object only for members of object streams, which this load
    // does not expand.
    Some((id, Object::Null))
}

/// Parses `data` as if it had no `/Encrypt`: strings and streams stay as the
/// file has them, and object streams are not expanded.
///
/// The copy of the file has an incremental update with a catalog and an
/// empty page tree of its own, so that lopdf finds a page tree and does not
/// parse the file again. They are removed after the load.
fn read_raw(data: &[u8], first: &Document, reconstructed: bool) -> Result<Document> {
    let start = data
        .windows(5)
        .position(|window| window == b"%PDF-")
        .unwrap_or(0);
    let mut used: HashSet<u32> = first.reference_table.entries.keys().copied().collect();
    used.extend(first.objects.keys().map(|id| id.0));
    let mut free = (1..=u32::MAX).filter(|n| !used.contains(n));
    let (Some(catalog), Some(pages)) = (free.next(), free.next()) else {
        return Err(Error::parse("the PDF file has too many objects"));
    };

    let mut copy = Vec::with_capacity(data.len() + 512);
    copy.extend_from_slice(data);
    copy.push(b'\n');
    let catalog_offset = copy.len() - start;
    copy.extend_from_slice(
        format!("{catalog} 0 obj\n<< /Type /Catalog /Pages {pages} 0 R >>\nendobj\n").as_bytes(),
    );
    let pages_offset = copy.len() - start;
    copy.extend_from_slice(
        format!("{pages} 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n").as_bytes(),
    );
    let xref_offset = copy.len() - start;
    let size = u64::from(first.max_id.max(catalog).max(pages)) + 1;
    let prev = if reconstructed || first.xref_start == 0 {
        String::new()
    } else {
        format!(" /Prev {}", first.xref_start)
    };
    copy.extend_from_slice(
        format!(
            "xref\n0 1\n0000000000 65535 f \n{catalog} 1\n{catalog_offset:010} 00000 n \n\
             {pages} 1\n{pages_offset:010} 00000 n \n\
             trailer\n<< /Size {size} /Root {catalog} 0 R{prev} >>\n\
             startxref\n{xref_offset}\n%%EOF\n"
        )
        .as_bytes(),
    );

    let mut document = read(&copy, reconstructed, Some(hold_object_streams))?;
    for number in [catalog, pages] {
        document.objects.remove(&(number, 0));
        document.reference_table.entries.remove(&number);
    }
    document.max_id = first.max_id.max(
        document
            .objects
            .keys()
            .next_back()
            .map_or(0, |&(number, _)| number),
    );
    Ok(document)
}

/// Gives `document`, from [`read_raw`], the trailer of the file without
/// `/Encrypt`, and the cross-reference type of the file: the update that
/// [`read_raw`] appends has a classic table, but the writer keeps the
/// layout of the file (see `BaseLayout`).
fn restore_trailer(document: &mut Document, first: &Document) {
    document.trailer = first.trailer.clone();
    document.trailer.remove(b"Encrypt");
    document.xref_start = first.xref_start;
    document.reference_table.cross_reference_type = first.reference_table.cross_reference_type;
}

/// Decrypts the objects of `document`, from [`read_raw`], and expands its
/// object streams.
fn decrypt(
    document: &mut Document,
    state: &EncryptionState,
    encrypt_id: Option<ObjectId>,
) -> Result<()> {
    for (&id, object) in &mut document.objects {
        if Some(id) == encrypt_id {
            continue;
        }
        // As lopdf does, an object that cannot be fully decrypted keeps the
        // parts that could be decrypted. lopdf leaves the `/Contents` of a
        // signature dictionary as it is.
        let _ = decrypt_object(state, id, object);
    }
    expand_object_streams(document)
}

/// Expands the object streams that [`read_raw`] held.
fn expand_object_streams(document: &mut Document) -> Result<()> {
    expand_held_object_streams(document, MAX_DECOMPRESSED_SIZE).map_err(|_| {
        Error::parse(
            "the PDF file cannot be read: decoded object streams exceed the 256 MiB load budget",
        )
    })
}

/// Counts decoded bytes from every held stream before parsing its members.
fn expand_held_object_streams(document: &mut Document, mut remaining: usize) -> lopdf::Result<()> {
    let containers: Vec<ObjectId> = document
        .objects
        .iter()
        .filter(|(_, object)| {
            object
                .as_stream()
                .is_ok_and(|stream| stream.dict.has_type(HELD_OBJECT_STREAM))
        })
        .map(|(&id, _)| id)
        .collect();
    for container in containers {
        let Some(Object::Stream(stream)) = document.objects.get_mut(&container) else {
            continue;
        };
        stream.dict.set("Type", Object::Name(b"ObjStm".to_vec()));
        let members = match decode_held_object_stream(stream, &mut remaining) {
            Ok(object_stream) => object_stream.objects,
            Err(error @ lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                return Err(error);
            }
            // The members that the cross-reference data lists are missing,
            // which sets `repaired`.
            Err(_) => continue,
        };
        for (id, object) in members {
            // As lopdf does: an object that the cross-reference data puts in
            // another object stream, or lists as free, is not taken from
            // this one, and an object from the file body wins.
            let listed_here = match document.reference_table.get(id.0) {
                Some(XrefEntry::Compressed { container: c, .. }) => *c == container.0,
                Some(XrefEntry::Free | XrefEntry::UnusableFree) => false,
                Some(XrefEntry::Normal { .. }) | None => true,
            };
            if listed_here {
                document.objects.entry(id).or_insert(object);
            }
        }
    }
    Ok(())
}

fn decode_held_object_stream(
    stream: &lopdf::Stream,
    remaining: &mut usize,
) -> lopdf::Result<ObjectStream> {
    let content = stream.get_plain_content_with_limit(*remaining)?;
    *remaining -= content.len();

    // The object stream parser needs these fields and the decoded bytes.
    // Keep the original stream so that saving preserves its filters.
    let mut dictionary = Dictionary::new();
    for key in [b"First".as_slice(), b"N"] {
        if let Ok(value) = stream.dict.get(key).and_then(Object::as_i64) {
            dictionary.set(key, value);
        }
    }
    ObjectStream::new(&lopdf::Stream::new(dictionary, content))
}

/// Checks the security handler of the encryption dictionary, and returns the
/// decryption state of the first form of the password that opens the file.
fn unlock(
    dictionary: &Dictionary,
    trailer: &Dictionary,
    password: Option<&Password>,
) -> Result<EncryptionState> {
    let revision = check_handler(dictionary)?;

    // A document with only the encryption dictionary and the file
    // identifier, which is what lopdf needs to check a password.
    let mut document = Document::new();
    document
        .objects
        .insert((1, 0), Object::Dictionary(dictionary.clone()));
    document.trailer.set("Encrypt", Object::Reference((1, 0)));
    if let Ok(id) = trailer.get(b"ID") {
        document.trailer.set("ID", id.clone());
    }

    for candidate in password_candidates(password, revision) {
        match document.authenticate_raw_password(&candidate) {
            Ok(()) => return EncryptionState::decode(&document, &candidate).map_err(map_error),
            Err(
                lopdf::Error::InvalidPassword
                | lopdf::Error::Decryption(DecryptionError::IncorrectPassword),
            ) => {}
            Err(error) => return Err(map_error(error)),
        }
    }
    Err(Error::password())
}

/// Checks that the encryption dictionary uses the standard security handler
/// in a form that lopdf can decrypt, and returns its revision.
fn check_handler(dictionary: &Dictionary) -> Result<i64> {
    match dictionary.get(b"Filter") {
        Ok(Object::Name(name)) if name == b"Standard" => {}
        Ok(Object::Name(name)) => return Err(unsupported_handler(name)),
        _ => {
            return Err(Error::parse(
                "the encryption dictionary of the PDF file names no security handler",
            ));
        }
    }
    let integer = |key: &[u8]| dictionary.get(key).and_then(Object::as_i64).ok();
    let version = integer(b"V").unwrap_or(0);
    let revision = integer(b"R").unwrap_or(0);
    if !matches!(version, 1 | 2 | 4 | 5) || !(2..=6).contains(&revision) {
        return Err(Error::unsupported(format!(
            "the standard security handler with /V {version} and /R {revision} is not supported"
        )));
    }
    if version >= 4 {
        let filters = dictionary.get(b"CF").and_then(Object::as_dict).ok();
        for (_, filter) in filters.into_iter().flat_map(Dictionary::iter) {
            let method = filter
                .as_dict()
                .ok()
                .and_then(|filter| filter.get(b"CFM").ok());
            match method {
                None => {}
                Some(Object::Name(name))
                    if matches!(name.as_slice(), b"Identity" | b"V2" | b"AESV2" | b"AESV3") => {}
                Some(Object::Name(name)) => {
                    return Err(Error::unsupported(format!(
                        "the crypt filter method /{} is not supported",
                        String::from_utf8_lossy(name)
                    )));
                }
                Some(_) => {
                    return Err(Error::parse(
                        "the encryption dictionary of the PDF file has an invalid crypt filter",
                    ));
                }
            }
        }
        for key in [b"StmF".as_slice(), b"StrF"] {
            if let Ok(Object::Name(name)) = dictionary.get(key)
                && name != b"Identity"
                && !filters.is_some_and(|filters| filters.has(name))
            {
                return Err(Error::parse(format!(
                    "the encryption dictionary of the PDF file uses the crypt filter /{}, which it \
                     does not define",
                    String::from_utf8_lossy(name)
                )));
            }
        }
    }
    Ok(revision)
}

/// The longest password that the standard security handler uses.
const MAX_PASSWORD_LEN: usize = 127;

/// The byte forms of `password` to try, in order.
fn password_candidates(password: Option<&Password>, revision: i64) -> Vec<Vec<u8>> {
    let text = match password {
        None => return vec![Vec::new()],
        Some(Password::Bytes(bytes)) => return vec![bytes.clone()],
        Some(Password::Text(text)) => text,
    };
    let forms = if revision <= 4 {
        vec![
            pdf_doc_encode(text),
            Some(text.as_bytes().to_vec()),
            latin1_encode(text),
        ]
    } else {
        vec![
            stringprep::saslprep(text)
                .ok()
                .map(|text| text.as_bytes().to_vec()),
            Some(text.as_bytes().to_vec()),
        ]
    };
    let mut candidates: Vec<Vec<u8>> = Vec::new();
    for mut form in forms.into_iter().flatten() {
        form.truncate(MAX_PASSWORD_LEN);
        if !candidates.contains(&form) {
            candidates.push(form);
        }
    }
    candidates
}

/// Encodes `text` in Latin-1, or returns `None` when a character is not in
/// Latin-1.
fn latin1_encode(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| u8::try_from(u32::from(c)).ok())
        .collect()
}

/// The characters of the PDFDocEncoding codes 0x18 to 0x1F.
const PDF_DOC_18: [char; 8] = [
    '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}',
];

/// The characters of the PDFDocEncoding codes 0x80 to 0xA0. 0x9F has no
/// character.
const PDF_DOC_80: [Option<char>; 33] = [
    Some('\u{2022}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{2026}'),
    Some('\u{2014}'),
    Some('\u{2013}'),
    Some('\u{0192}'),
    Some('\u{2044}'),
    Some('\u{2039}'),
    Some('\u{203A}'),
    Some('\u{2212}'),
    Some('\u{2030}'),
    Some('\u{201E}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201A}'),
    Some('\u{2122}'),
    Some('\u{FB01}'),
    Some('\u{FB02}'),
    Some('\u{0141}'),
    Some('\u{0152}'),
    Some('\u{0160}'),
    Some('\u{0178}'),
    Some('\u{017D}'),
    Some('\u{0131}'),
    Some('\u{0142}'),
    Some('\u{0153}'),
    Some('\u{0161}'),
    Some('\u{017E}'),
    None,
    Some('\u{20AC}'),
];

/// Encodes one character in PDFDocEncoding (ISO 32000-2, Annex D).
fn pdf_doc_byte(c: char) -> Option<u8> {
    let code = u32::from(c);
    match code {
        0x09 | 0x0A | 0x0D | 0x20..=0x7E => u8::try_from(code).ok(),
        0xA1..=0xFF if code != 0xAD => u8::try_from(code).ok(),
        _ => {
            if let Some(index) = PDF_DOC_18.iter().position(|&d| d == c) {
                return u8::try_from(0x18 + index).ok();
            }
            let index = PDF_DOC_80.iter().position(|&d| d == Some(c))?;
            u8::try_from(0x80 + index).ok()
        }
    }
}

/// Encodes `text` in PDFDocEncoding, or returns `None` when a character is
/// not in PDFDocEncoding.
pub(crate) fn pdf_doc_encode(text: &str) -> Option<Vec<u8>> {
    text.chars().map(pdf_doc_byte).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use lopdf::encryption::crypt_filters::{
        Aes128CryptFilter, Aes256CryptFilter, CryptFilter, Rc4CryptFilter,
    };
    use lopdf::encryption::encrypt_object;
    use lopdf::{EncryptionVersion, Permissions, Stream, dictionary};

    use super::*;
    use crate::ErrorKind;
    use crate::test_pdf::{PdfBuilder, hex, object_stream_data, simple_pdf, zlib_spaces};

    const FILE_ID: &[u8] = b"0123456789abcdef";

    /// A one-page document with a string in its information dictionary and
    /// a content stream.
    fn sample_document() -> Document {
        let mut document = Document::with_version("1.7");
        let pages = document.new_object_id();
        let content =
            document.add_object(Stream::new(dictionary! {}, b"BT (Hello) Tj ET".to_vec()));
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "Contents" => content,
        });
        document.objects.insert(
            pages,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page.into()],
                "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 300.into()],
            }),
        );
        let catalog = document.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages,
        });
        let info = document.add_object(dictionary! {
            "Title" => Object::string_literal("Secret title"),
        });
        document.trailer.set("Root", catalog);
        document.trailer.set("Info", info);
        document.trailer.set(
            "ID",
            vec![
                Object::string_literal(FILE_ID),
                Object::string_literal(FILE_ID),
            ],
        );
        document
    }

    #[derive(Clone, Copy, Debug)]
    enum Scheme {
        R2,
        R3,
        R4Rc4,
        R4Aes,
        R5,
        R6,
    }

    const SCHEMES: [Scheme; 6] = [
        Scheme::R2,
        Scheme::R3,
        Scheme::R4Rc4,
        Scheme::R4Aes,
        Scheme::R5,
        Scheme::R6,
    ];

    fn filters(filter: Arc<dyn CryptFilter>) -> BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> {
        BTreeMap::from([(b"StdCF".to_vec(), filter)])
    }

    /// The encryption state that lopdf makes for `scheme`.
    #[allow(deprecated)]
    fn state(
        document: &Document,
        scheme: Scheme,
        user: &str,
        owner: &str,
        encrypt_metadata: bool,
    ) -> EncryptionState {
        let key = [7u8; 32];
        let version = match scheme {
            Scheme::R2 => EncryptionVersion::V1 {
                document,
                owner_password: owner,
                user_password: user,
                permissions: Permissions::all(),
            },
            Scheme::R3 => EncryptionVersion::V2 {
                document,
                owner_password: owner,
                user_password: user,
                key_length: 128,
                permissions: Permissions::all(),
            },
            Scheme::R4Rc4 | Scheme::R4Aes => EncryptionVersion::V4 {
                document,
                encrypt_metadata,
                crypt_filters: filters(if matches!(scheme, Scheme::R4Rc4) {
                    Arc::new(Rc4CryptFilter)
                } else {
                    Arc::new(Aes128CryptFilter)
                }),
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: owner,
                user_password: user,
                permissions: Permissions::all(),
            },
            Scheme::R5 => EncryptionVersion::R5 {
                encrypt_metadata,
                crypt_filters: filters(Arc::new(Aes256CryptFilter)),
                file_encryption_key: &key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: owner,
                user_password: user,
                permissions: Permissions::all(),
            },
            Scheme::R6 => EncryptionVersion::V5 {
                encrypt_metadata,
                crypt_filters: filters(Arc::new(Aes256CryptFilter)),
                file_encryption_key: &key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password: owner,
                user_password: user,
                permissions: Permissions::all(),
            },
        };
        EncryptionState::try_from(version).unwrap()
    }

    fn save(document: &mut Document) -> Vec<u8> {
        let mut out = Vec::new();
        document.save_to(&mut out).unwrap();
        out
    }

    /// The sample document, encrypted by lopdf.
    fn encrypted(scheme: Scheme, user: &str, owner: &str) -> Vec<u8> {
        let mut document = sample_document();
        let state = state(&document, scheme, user, owner, true);
        document.encrypt(&state).unwrap();
        save(&mut document)
    }

    fn title(loaded: &Loaded) -> Vec<u8> {
        let document = &loaded.document;
        let info = document
            .trailer
            .get(b"Info")
            .unwrap()
            .as_reference()
            .unwrap();
        let info = document.get_dictionary(info).unwrap();
        info.get(b"Title").unwrap().as_str().unwrap().to_vec()
    }

    fn content(loaded: &Loaded) -> Vec<u8> {
        let document = &loaded.document;
        let page = loaded.pages[0].id;
        let page = document.get_dictionary(page).unwrap();
        let id = page.get(b"Contents").unwrap().as_reference().unwrap();
        document
            .get_object(id)
            .unwrap()
            .as_stream()
            .unwrap()
            .content
            .clone()
    }

    fn text(password: &str) -> Password {
        Password::Text(password.to_owned())
    }

    fn kind(result: Result<Loaded>) -> ErrorKind {
        result.err().unwrap().kind().clone()
    }

    fn assert_opens(data: &[u8], password: Option<&Password>) -> Loaded {
        let loaded = load(data, password).unwrap();
        assert!(loaded.encrypted);
        assert!(!loaded.repaired);
        assert_eq!(title(&loaded), b"Secret title");
        assert_eq!(content(&loaded), b"BT (Hello) Tj ET");
        assert!(!loaded.document.trailer.has(b"Encrypt"));
        loaded
    }

    #[test]
    fn loads_a_plain_file() {
        let loaded = load(&simple_pdf(), None).unwrap();
        assert_eq!(loaded.version, "1.7");
        assert!(!loaded.encrypted);
        assert!(!loaded.repaired);
        assert_eq!(loaded.pages.len(), 1);
    }

    #[test]
    fn accepts_comments_between_object_header_tokens() {
        use std::fmt::Write as _;

        let mut pdf = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for object in [
            "1 % object number\r\n0 obj\n<< /Type /Catalog /Pages 2 0 R >>",
            "2 0 % generation\nobj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>",
        ] {
            offsets.push(pdf.len());
            writeln!(pdf, "{object}\nendobj").unwrap();
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 4\n0000000000 65535 f \n");
        for offset in offsets {
            writeln!(pdf, "{offset:010} 00000 n ").unwrap();
        }
        writeln!(
            pdf,
            "trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
        )
        .unwrap();
        let info = crate::read_pdf_info(pdf.as_bytes(), None).unwrap();
        assert_eq!(info.pages.len(), 1);
        assert!(!info.repaired);
    }

    #[test]
    fn ignores_a_password_for_a_file_that_is_not_encrypted() {
        let loaded = load(&simple_pdf(), Some(&text("secret"))).unwrap();
        assert!(!loaded.encrypted);
    }

    #[test]
    fn loads_object_streams() {
        let data = PdfBuilder::new("1.5")
            .object_stream(
                5,
                &[
                    (1, "<< /Type /Catalog /Pages 2 0 R >>"),
                    (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
                    (3, "<< /Type /Page /Parent 2 0 R >>"),
                ],
            )
            .build_xref_stream(6, "/Root 1 0 R", &[(1, 5, 0), (2, 5, 1), (3, 5, 2)]);
        let loaded = load(&data, None).unwrap();
        assert!(!loaded.repaired);
        assert_eq!(loaded.version, "1.5");
        assert_eq!(loaded.pages.len(), 1);
    }

    #[test]
    fn walks_the_page_tree() {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 2 0 R 3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        assert!(loaded.repaired);
        assert_eq!(loaded.pages.len(), 2);

        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        assert!(!loaded.repaired);
        assert!(loaded.pages.is_empty());
    }

    #[test]
    fn rejects_data_that_is_not_pdf() {
        assert_eq!(kind(load(b"not a PDF file", None)), ErrorKind::Parse);
        assert_eq!(kind(load(b"", None)), ErrorKind::Parse);
        assert_eq!(kind(load(b"%PDF-1.7\ngarbage", None)), ErrorKind::Parse);
    }

    #[test]
    fn reports_a_panic_as_a_parse_error() {
        let error = guard::<()>(|| panic!("boom")).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert!(error.message().contains("boom"));
    }

    #[test]
    fn repairs_a_wrong_startxref() {
        let data = simple_pdf();
        let text = String::from_utf8_lossy(&data).into_owned();
        let at = text.rfind("startxref\n").unwrap() + "startxref\n".len();
        let end = at + text[at..].find('\n').unwrap();
        let mut damaged = data[..at].to_vec();
        damaged.extend_from_slice(b"12");
        damaged.extend_from_slice(&data[end..]);
        let loaded = load(&damaged, None).unwrap();
        assert!(loaded.repaired);
        assert_eq!(loaded.pages.len(), 1);
    }

    #[test]
    fn repairs_wrong_offsets() {
        let builder = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>")
            .stream(4, "", b"content");
        // The entry of object 3 points at object 4.
        let data = builder.build_with_offsets("/Root 1 0 R", |number, offset| {
            if number == 3 { offset + 60 } else { offset }
        });
        let loaded = load(&data, None).unwrap();
        assert!(loaded.repaired);
        assert!(loaded.document.objects.contains_key(&(3, 0)));
        assert!(loaded.document.objects.contains_key(&(4, 0)));

        // A small shift that lopdf would read correctly still sets
        // `repaired`.
        let data = builder.build_with_offsets("/Root 1 0 R", |number, offset| {
            if number == 4 { offset + 2 } else { offset }
        });
        let loaded = load(&data, None).unwrap();
        assert!(loaded.repaired);
        assert!(loaded.document.objects.contains_key(&(4, 0)));

        // White space before the object header is not damage.
        let data = builder.build_with_offsets("/Root 1 0 R", |number, offset| {
            if number == 4 { offset - 1 } else { offset }
        });
        assert!(!load(&data, None).unwrap().repaired);
    }

    #[test]
    fn repairs_a_table_that_is_not_zero_based() {
        let data = simple_pdf();
        let text = String::from_utf8_lossy(&data).into_owned();
        let damaged = text.replacen("xref\n0 5\n", "xref\n1 5\n", 1);
        assert_ne!(text, damaged);
        let loaded = load(damaged.as_bytes(), None).unwrap();
        assert!(loaded.repaired);
        assert_eq!(loaded.pages.len(), 1);
    }

    #[test]
    fn repairs_a_listed_object_that_does_not_parse() {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>")
            .object(4, "<< /A [1 2 >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        assert!(loaded.repaired);
        assert!(!loaded.document.objects.contains_key(&(4, 0)));
        assert_eq!(loaded.pages.len(), 1);
    }

    #[test]
    fn opens_each_revision_with_the_user_and_the_owner_password() {
        for scheme in SCHEMES {
            let data = encrypted(scheme, "user", "owner");
            assert_eq!(kind(load(&data, None)), ErrorKind::Password, "{scheme:?}");
            assert_eq!(
                kind(load(&data, Some(&text("wrong")))),
                ErrorKind::Password,
                "{scheme:?}"
            );
            assert_eq!(
                kind(load(&data, Some(&text("")))),
                ErrorKind::Password,
                "{scheme:?}"
            );
            assert_opens(&data, Some(&text("user")));
            assert_opens(&data, Some(&text("owner")));
            assert_opens(&data, Some(&Password::Bytes(b"owner".to_vec())));
        }
    }

    #[test]
    fn opens_each_revision_with_the_empty_password() {
        for scheme in SCHEMES {
            let data = encrypted(scheme, "", "owner");
            assert_opens(&data, None);
            assert_opens(&data, Some(&text("")));
            assert_opens(&data, Some(&Password::Bytes(Vec::new())));
            assert_opens(&data, Some(&text("owner")));
            // The given password must open the file, also when the empty
            // password would.
            assert_eq!(
                kind(load(&data, Some(&text("wrong")))),
                ErrorKind::Password,
                "{scheme:?}"
            );
        }
    }

    #[test]
    fn encodes_text_passwords_for_revisions_2_to_4() {
        for scheme in [Scheme::R2, Scheme::R3, Scheme::R4Aes] {
            // lopdf encodes the passwords of these files in PDFDocEncoding.
            // PDFDocEncoding: "é" is E9, and "€" is A0.
            let data = encrypted(scheme, "é€", "owner");
            assert_opens(&data, Some(&text("é€")));
            assert_opens(&data, Some(&Password::Bytes(vec![0xE9, 0xA0])));
            assert_eq!(
                kind(load(
                    &data,
                    Some(&Password::Bytes("é€".as_bytes().to_vec()))
                )),
                ErrorKind::Password
            );

            // A password whose bytes are the UTF-8 bytes of "é".
            let data = encrypted(scheme, "Ã©", "owner");
            assert_opens(&data, Some(&text("é")));
            assert_opens(&data, Some(&Password::Bytes(vec![0xC3, 0xA9])));

            // A password whose byte is 0x80, the Latin-1 byte of U+0080,
            // which PDFDocEncoding does not have.
            let data = encrypted(scheme, "\u{2022}", "owner");
            assert_opens(&data, Some(&text("\u{80}")));
            assert_opens(&data, Some(&text("\u{2022}")));
        }
    }

    #[test]
    fn encodes_text_passwords_for_revisions_5_and_6() {
        for scheme in [Scheme::R5, Scheme::R6] {
            // lopdf normalizes the password with SASLprep: "Ⅸ" becomes "IX".
            let data = encrypted(scheme, "\u{2168}", "owner");
            assert_opens(&data, Some(&text("\u{2168}")));
            assert_opens(&data, Some(&text("IX")));
            assert_opens(&data, Some(&Password::Bytes(b"IX".to_vec())));
            assert_eq!(
                kind(load(
                    &data,
                    Some(&Password::Bytes("\u{2168}".as_bytes().to_vec()))
                )),
                ErrorKind::Password
            );

            // Passwords are cut to 127 bytes.
            let long = "a".repeat(127);
            let data = encrypted(scheme, &long, "owner");
            assert_opens(&data, Some(&text(&"a".repeat(200))));
        }
    }

    /// The sample document, encrypted with revision 5 and the user password
    /// `password` as bytes, which lopdf cannot make itself.
    fn r5_with_user_password(password: &[u8]) -> Vec<u8> {
        use aes::Aes256;
        use aes::cipher::{BlockCipherEncrypt, KeyInit};
        use sha2::{Digest, Sha256};

        let mut document = sample_document();
        let state = state(&document, Scheme::R5, "", "owner", true);
        for (&id, object) in &mut document.objects {
            encrypt_object(&state, id, object).unwrap();
        }
        let validation_salt = [1u8; 8];
        let key_salt = [2u8; 8];
        let mut user = Sha256::new()
            .chain_update(password)
            .chain_update(validation_salt)
            .finalize()
            .to_vec();
        user.extend_from_slice(&validation_salt);
        user.extend_from_slice(&key_salt);
        let key = Sha256::new()
            .chain_update(password)
            .chain_update(key_salt)
            .finalize();
        // AES-256 in CBC mode with a zero initialization vector.
        let cipher = Aes256::new_from_slice(&key).unwrap();
        let file_key = [7u8; 32];
        let mut previous = [0u8; 16];
        let mut user_encrypted = Vec::new();
        for chunk in file_key.chunks(16) {
            let mut block = [0u8; 16];
            for (i, byte) in block.iter_mut().enumerate() {
                *byte = chunk[i] ^ previous[i];
            }
            let mut block = aes::Block::from(block);
            cipher.encrypt_block(&mut block);
            previous.copy_from_slice(&block);
            user_encrypted.extend_from_slice(&block);
        }
        let mut dictionary = state.encode().unwrap();
        dictionary.set("U", Object::string_literal(user));
        dictionary.set("UE", Object::string_literal(user_encrypted));
        let id = document.add_object(dictionary);
        document.trailer.set("Encrypt", id);
        save(&mut document)
    }

    #[test]
    fn opens_revision_5_with_raw_utf8_and_byte_passwords() {
        // SASLprep changes "Ⅸ", so its UTF-8 bytes are tried next.
        let data = r5_with_user_password("\u{2168}".as_bytes());
        assert_eq!(kind(load(&data, None)), ErrorKind::Password);
        assert_opens(&data, Some(&text("\u{2168}")));
        assert_eq!(kind(load(&data, Some(&text("IX")))), ErrorKind::Password);

        // SASLprep rejects a control character.
        let data = r5_with_user_password(b"a\x07b");
        assert_opens(&data, Some(&text("a\u{7}b")));

        // Bytes that are not UTF-8.
        let data = r5_with_user_password(&[0xFF, 0x00, 0x01]);
        assert_opens(&data, Some(&Password::Bytes(vec![0xFF, 0x00, 0x01])));
        assert_eq!(
            kind(load(&data, Some(&Password::Bytes(vec![0xFF])))),
            ErrorKind::Password
        );
    }

    #[test]
    fn keeps_unencrypted_metadata() {
        for scheme in [Scheme::R4Rc4, Scheme::R4Aes, Scheme::R6] {
            let mut document = sample_document();
            let metadata = document.add_object(Stream::new(
                dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
                b"<x:xmpmeta/>".to_vec(),
            ));
            let catalog = document
                .trailer
                .get(b"Root")
                .unwrap()
                .as_reference()
                .unwrap();
            document
                .get_dictionary_mut(catalog)
                .unwrap()
                .set("Metadata", metadata);
            let state = state(&document, scheme, "user", "owner", false);
            document.encrypt(&state).unwrap();
            let data = save(&mut document);
            assert!(data.windows(12).any(|w| w == b"<x:xmpmeta/>"));
            let loaded = assert_opens(&data, Some(&text("user")));
            let stream = loaded
                .document
                .get_object(metadata)
                .unwrap()
                .as_stream()
                .unwrap();
            assert_eq!(stream.content, b"<x:xmpmeta/>");
        }
    }

    /// An encrypted file with its page tree in an object stream and a
    /// signature dictionary, built by hand because lopdf does not write
    /// object streams in encrypted files.
    fn encrypted_with_object_streams(scheme: Scheme, damaged: bool) -> (Vec<u8>, Vec<u8>) {
        let document = sample_document();
        let state = state(&document, scheme, "user", "owner", true);
        let encrypt = state.encode().unwrap();
        let signature = [0xAB, 0xCD, 0xEF];

        // The members of an object stream are not encrypted on their own.
        let (first, members) = object_stream_data(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Sig << /ByteRange [0 1 2 3] \
                     /Contents {} >> >>",
                    hex(&signature)
                ),
            ),
        ]);
        let mut container = Object::Stream(Stream::new(
            dictionary! { "Type" => "ObjStm", "N" => 3, "First" => first as i64 },
            members,
        ));
        encrypt_object(&state, (5, 0), &mut container).unwrap();
        let mut content = Object::Stream(Stream::new(dictionary! {}, b"BT (Hello) Tj ET".to_vec()));
        encrypt_object(&state, (4, 0), &mut content).unwrap();
        let mut info = Object::Dictionary(dictionary! {
            "Title" => Object::string_literal("Secret title"),
        });
        encrypt_object(&state, (7, 0), &mut info).unwrap();

        let serialize = |object: &Object| {
            let mut out = Vec::new();
            lopdf::Writer::write_object(&mut out, object).unwrap();
            out
        };
        let mut builder = PdfBuilder::new("1.7");
        for (number, object) in [
            (4, &content),
            (5, &container),
            (6, &Object::Dictionary(encrypt)),
            (7, &info),
        ] {
            builder = builder.object_bytes(number, 0, serialize(object));
        }
        let trailer = format!(
            "/Root 1 0 R /Info 7 0 R /Encrypt 6 0 R /ID [{} {}]",
            hex(FILE_ID),
            hex(FILE_ID)
        );
        let compressed = [(1, 5, 0), (2, 5, 1), (3, 5, 2)];
        let mut data = builder.build_xref_stream(8, &trailer, &compressed);
        if damaged {
            // Insert bytes before the objects, so that every offset is wrong.
            data.splice(9..9, b"% inserted comment\n".iter().copied());
        }
        (data, signature.to_vec())
    }

    #[test]
    fn decrypts_object_streams() {
        for scheme in SCHEMES {
            for damaged in [false, true] {
                let (data, signature) = encrypted_with_object_streams(scheme, damaged);
                assert_eq!(kind(load(&data, None)), ErrorKind::Password);
                for password in ["user", "owner"] {
                    let loaded = load(&data, Some(&text(password))).unwrap();
                    assert!(loaded.encrypted);
                    assert_eq!(loaded.repaired, damaged, "{scheme:?}");
                    assert_eq!(title(&loaded), b"Secret title", "{scheme:?}");
                    assert_eq!(content(&loaded), b"BT (Hello) Tj ET", "{scheme:?}");
                    let page = loaded.document.get_dictionary((3, 0)).unwrap();
                    let sig = page.get(b"Sig").unwrap().as_dict().unwrap();
                    assert_eq!(sig.get(b"Contents").unwrap().as_str().unwrap(), signature);
                    assert!(!loaded.document.objects.contains_key(&(6, 0)));
                }
            }
        }
    }

    #[test]
    fn keeps_the_cross_reference_type_of_an_encrypted_file() {
        // lopdf writes an encrypted file with a cross-reference stream and
        // without object streams.
        let modern = |user: &str| {
            let mut document = sample_document();
            let state = state(&document, Scheme::R6, user, "owner", true);
            document.encrypt(&state).unwrap();
            let mut data = Vec::new();
            document.save_modern(&mut data).unwrap();
            data
        };
        // The empty password goes through lopdf, a password through the
        // second load.
        for (user, password) in [("", None), ("user", Some(text("user")))] {
            let loaded = load(&modern(user), password.as_ref()).unwrap();
            assert!(loaded.encrypted);
            assert!(
                matches!(
                    loaded.document.reference_table.cross_reference_type,
                    lopdf::xref::XrefType::CrossReferenceStream
                ),
                "{user:?}"
            );
        }
    }

    #[test]
    fn decrypts_a_damaged_file_with_the_empty_password() {
        let data = encrypted(Scheme::R4Aes, "", "owner");
        let mut damaged = data.clone();
        damaged.splice(9..9, b"% inserted comment\n".iter().copied());
        for password in [None, Some(text("owner"))] {
            let loaded = load(&damaged, password.as_ref()).unwrap();
            assert!(loaded.repaired);
            assert_eq!(title(&loaded), b"Secret title");
            assert_eq!(content(&loaded), b"BT (Hello) Tj ET");
        }
    }

    fn with_encrypt(entries: &str) -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, &format!("<< {entries} >>"))
            .build(&format!(
                "/Root 1 0 R /Encrypt 4 0 R /ID [{} {}]",
                hex(FILE_ID),
                hex(FILE_ID)
            ))
    }

    #[test]
    fn rejects_other_security_handlers() {
        let o = hex(&[1; 32]);
        let data = with_encrypt(&format!(
            "/Filter /Adobe.PubSec /V 4 /R 4 /O {o} /U {o} /P -4"
        ));
        let error = load(&data, None).err().unwrap();
        assert_eq!(error.kind(), &ErrorKind::Unsupported);
        assert!(error.message().contains("Adobe.PubSec"), "{error}");
        assert_eq!(
            kind(load(&data, Some(&text("user")))),
            ErrorKind::Unsupported
        );

        let data = with_encrypt(&format!("/Filter /Standard /V 3 /R 3 /O {o} /U {o} /P -4"));
        assert_eq!(kind(load(&data, None)), ErrorKind::Unsupported);
        let data = with_encrypt(&format!("/Filter /Standard /V 4 /R 7 /O {o} /U {o} /P -4"));
        assert_eq!(kind(load(&data, None)), ErrorKind::Unsupported);
        let data = with_encrypt(&format!(
            "/Filter /Standard /V 4 /R 4 /O {o} /U {o} /P -4 /CF << /StdCF << /CFM /Other >> >> \
             /StmF /StdCF /StrF /StdCF"
        ));
        assert_eq!(kind(load(&data, None)), ErrorKind::Unsupported);
    }

    #[test]
    fn reads_a_null_encrypt_entry_as_no_encryption() {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>")
            .stream(4, "", b"(text) Tj")
            .build("/Root 1 0 R /Encrypt 9 0 R");
        let loaded = load(&data, None).unwrap();
        assert!(!loaded.encrypted);
        assert!(!loaded.repaired);
        assert_eq!(loaded.pages.len(), 1);
        assert!(!loaded.document.trailer.has(b"Encrypt"));
    }

    #[test]
    fn held_object_streams_share_the_decoded_byte_budget() {
        let mut document = Document::with_version("1.5");
        let mut size = 0;
        for (id, value) in [(1, "(First)"), (2, "(Second)")] {
            let (first, content) = object_stream_data(&[(id, value)]);
            size += content.len();
            let stream = Stream::new(
                dictionary! {
                    "Type" => Object::Name(HELD_OBJECT_STREAM.to_vec()),
                    "N" => 1,
                    "First" => first as i64,
                },
                content,
            );
            document.objects.insert((id + 2, 0), Object::Stream(stream));
        }

        let mut accepted = document.clone();
        expand_held_object_streams(&mut accepted, size).unwrap();
        assert_eq!(accepted.objects[&(1, 0)].as_str().unwrap(), b"First");
        assert_eq!(accepted.objects[&(2, 0)].as_str().unwrap(), b"Second");

        let result = expand_held_object_streams(&mut document, size - 1);
        assert!(matches!(
            result,
            Err(lopdf::Error::Decompress(
                DecompressError::MemoryLimitExceeded { .. }
            ))
        ));
    }

    #[test]
    fn limits_decompressed_object_streams() {
        // 257 MiB of white space after the members of an object stream.
        let (first, members) = object_stream_data(&[(3, "<< /Type /Page /Parent 2 0 R >>")]);
        let compressed = zlib_spaces(&members, 257 << 20);

        // A file that is not encrypted: lopdf applies the limit.
        let dict = format!("/Type /ObjStm /N 1 /First {first} /Filter /FlateDecode");
        let data = PdfBuilder::new("1.5")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .stream(5, &dict, &compressed)
            .build_xref_stream(6, "/Root 1 0 R", &[(3, 5, 0)]);
        let error = load(&data, None).err().unwrap();
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert!(error.message().contains("256 MiB"), "{error}");
        drop(data);

        // An encrypted file: the object streams are expanded after
        // decryption.
        let document = sample_document();
        let state = state(&document, Scheme::R4Rc4, "user", "owner", true);
        let mut container = Object::Stream(Stream::new(
            dictionary! {
                "Type" => "ObjStm",
                "N" => 1,
                "First" => first as i64,
                "Filter" => "FlateDecode",
            },
            compressed,
        ));
        encrypt_object(&state, (5, 0), &mut container).unwrap();
        let mut out = Vec::new();
        lopdf::Writer::write_object(&mut out, &container).unwrap();
        let mut out_encrypt = Vec::new();
        lopdf::Writer::write_object(
            &mut out_encrypt,
            &Object::Dictionary(state.encode().unwrap()),
        )
        .unwrap();
        let data = PdfBuilder::new("1.5")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object_bytes(5, 0, out)
            .object_bytes(7, 0, out_encrypt)
            .build_xref_stream(
                6,
                &format!(
                    "/Root 1 0 R /Encrypt 7 0 R /ID [{} {}]",
                    hex(FILE_ID),
                    hex(FILE_ID)
                ),
                &[(3, 5, 0)],
            );
        let error = load(&data, Some(&text("user"))).err().unwrap();
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert!(error.message().contains("256 MiB"), "{error}");
    }

    #[test]
    fn encodes_pdf_doc_encoding() {
        assert_eq!(
            pdf_doc_encode("Aé€\u{2022}\u{02D8}\n"),
            Some(vec![0x41, 0xE9, 0xA0, 0x80, 0x18, 0x0A])
        );
        assert_eq!(pdf_doc_encode("\u{80}"), None);
        assert_eq!(pdf_doc_encode("\u{AD}"), None);
        assert_eq!(pdf_doc_encode("\u{1}"), None);
        assert_eq!(pdf_doc_encode("한"), None);
        assert_eq!(latin1_encode("\u{80}é"), Some(vec![0x80, 0xE9]));
        assert_eq!(latin1_encode("€"), None);
    }

    #[test]
    fn lists_password_candidates() {
        let candidates =
            |password: &str, revision| password_candidates(Some(&text(password)), revision);
        assert_eq!(candidates("abc", 4), vec![b"abc".to_vec()]);
        assert_eq!(candidates("é", 3), vec![vec![0xE9], vec![0xC3, 0xA9]]);
        assert_eq!(candidates("\u{80}", 2), vec![vec![0xC2, 0x80], vec![0x80]]);
        assert_eq!(
            candidates("\u{2168}", 6),
            vec![b"IX".to_vec(), "\u{2168}".as_bytes().to_vec()]
        );
        assert_eq!(candidates(&"x".repeat(300), 6), vec![vec![b'x'; 127]]);
        assert_eq!(password_candidates(None, 6), vec![Vec::<u8>::new()]);
        assert_eq!(
            password_candidates(Some(&Password::Bytes(vec![0; 300])), 4),
            vec![vec![0; 300]]
        );
    }

    #[test]
    fn hides_passwords_in_debug_output() {
        assert_eq!(format!("{:?}", text("secret")), "Text(\"***\")");
        assert_eq!(format!("{:?}", Password::Bytes(vec![1])), "Bytes(***)");
    }
}
