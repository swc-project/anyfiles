//! Tests of `read_pdf_info` through the public API.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyformat_pdf::{ErrorKind, PageBox, Password, Rect, read_pdf_info};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, Object, Permissions, dictionary};

/// A document with two pages, the second rotated, encrypted with AES-256
/// when `user` is given.
fn document(user: Option<&str>) -> Vec<u8> {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let first = document.add_object(dictionary! { "Type" => "Page", "Parent" => pages });
    let second = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "Rotate" => 90,
        "TrimBox" => vec![10.into(), 10.into(), 590.into(), 830.into()],
    });
    document.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![first.into(), second.into()],
            "Count" => 2,
            "MediaBox" => vec![0.into(), 0.into(), 600.into(), 840.into()],
        }),
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    document.trailer.set("Root", catalog);
    let id = Object::string_literal(b"0123456789abcdef".to_vec());
    document.trailer.set("ID", vec![id.clone(), id]);
    if let Some(user) = user {
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let state = EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            file_encryption_key: &[3; 32],
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: Permissions::all(),
        })
        .unwrap();
        document.encrypt(&state).unwrap();
    }
    let mut out = Vec::new();
    document.save_to(&mut out).unwrap();
    out
}

#[test]
fn reads_pages() {
    let info = read_pdf_info(&document(None), None).unwrap();
    assert!(!info.encrypted);
    assert!(!info.repaired);
    assert_eq!(info.pages.len(), 2);
    let [first, second] = info.pages.as_slice() else {
        unreachable!()
    };
    let media = Rect {
        x: 0.0,
        y: 0.0,
        width: 600.0,
        height: 840.0,
    };
    assert_eq!(first.media_box, media);
    assert_eq!(first.trim_box, media);
    assert_eq!(first.defined_boxes, [PageBox::Media]);
    assert_eq!(
        (first.width, first.height, first.rotation),
        (600.0, 840.0, 0)
    );
    assert_eq!(
        (second.width, second.height, second.rotation),
        (840.0, 600.0, 90)
    );
    assert_eq!(second.defined_boxes, [PageBox::Media, PageBox::Trim]);
    assert_eq!(second.trim_box.width, 580.0);
}

#[test]
fn reads_encrypted_files() {
    let data = document(Some("user"));
    let error = read_pdf_info(&data, None).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);
    assert_eq!(error.code(), "ERR_PDF_PASSWORD");
    let wrong = Password::Text("wrong".to_owned());
    assert_eq!(
        read_pdf_info(&data, Some(&wrong)).unwrap_err().kind(),
        &ErrorKind::Password
    );
    for password in [
        Password::Text("user".to_owned()),
        Password::Bytes(b"owner".to_vec()),
    ] {
        let info = read_pdf_info(&data, Some(&password)).unwrap();
        assert!(info.encrypted);
        assert!(!info.repaired);
        assert_eq!(info.pages.len(), 2);
    }

    // A file that only restricts permissions opens without a password.
    let info = read_pdf_info(&document(Some("")), None).unwrap();
    assert!(info.encrypted);
    assert_eq!(info.pages.len(), 2);
}
