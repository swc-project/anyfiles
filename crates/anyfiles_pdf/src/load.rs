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

fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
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
    // `obj` is a token: white space or a delimiter must end it.
    (keyword == b"obj" && after.is_none_or(|b| is_white_space(b) || is_delimiter(b)))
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
mod tests;
