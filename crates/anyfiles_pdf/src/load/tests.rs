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
    let content = document.add_object(Stream::new(dictionary! {}, b"BT (Hello) Tj ET".to_vec()));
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
    let data =
        builder.build_with_offsets(
            "/Root 1 0 R",
            |number, offset| {
                if number == 4 { offset + 2 } else { offset }
            },
        );
    let loaded = load(&data, None).unwrap();
    assert!(loaded.repaired);
    assert!(loaded.document.objects.contains_key(&(4, 0)));

    // White space before the object header is not damage.
    let data =
        builder.build_with_offsets(
            "/Root 1 0 R",
            |number, offset| {
                if number == 4 { offset - 1 } else { offset }
            },
        );
    assert!(!load(&data, None).unwrap().repaired);
}

#[test]
fn reconstructs_when_an_entry_points_at_an_invalid_object_keyword() {
    // The entry of object 3 points at text in the content stream that looks
    // like a header, but `obj` is followed by a regular character.
    let builder = PdfBuilder::new("1.7")
        .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>")
        .stream(4, "", b"3 0 obj_ << /Type /Page >>");
    let plain = builder.build("/Root 1 0 R");
    let decoy = plain
        .windows(b"3 0 obj_".len())
        .position(|window| window == b"3 0 obj_")
        .unwrap();
    let data = builder.build_with_offsets(
        "/Root 1 0 R",
        |number, offset| {
            if number == 3 { decoy } else { offset }
        },
    );
    let loaded = load(&data, None).unwrap();
    assert!(loaded.repaired);
    assert!(loaded.document.objects.contains_key(&(3, 0)));
    assert_eq!(loaded.pages.len(), 1);
}

#[test]
fn ends_the_object_keyword_at_a_token_boundary() {
    for valid in [
        "3 0 obj",
        "3 0 obj\n<<",
        "3 0 obj<<",
        "3 0 obj[",
        "3 0 obj%c",
        "3 0 obj/N",
    ] {
        assert_eq!(object_header(valid.as_bytes()), Some((3, 0)), "{valid:?}");
    }
    for invalid in ["3 0 obj_", "3 0 obj-", "3 0 obj.", "3 0 obj1", "3 0 objx"] {
        assert_eq!(object_header(invalid.as_bytes()), None, "{invalid:?}");
    }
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
