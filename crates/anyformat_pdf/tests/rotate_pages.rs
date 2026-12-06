//! Tests of `rotate_pages` through the public API.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyformat_pdf::{
    ErrorKind, PageAngles, Password, RotateMode, SelectionItem, WriteOptions, read_pdf_info,
    rotate_pages,
};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::xref::XrefType;
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, Object, ObjectId, Permissions,
    Stream, StringFormat, dictionary,
};

const FILE_ID: &[u8] = b"0123456789abcdef";

/// A document with three pages and document-level data: an outline, named
/// destinations, page labels, a form with `/XFA`, a structure tree, XMP
/// metadata, viewer preferences, an open action, and an information
/// dictionary. Page 0 inherits `/Rotate 90` from its `/Pages` node, page 1
/// has `/Rotate 270.0`, and page 2 has none.
fn sample() -> Document {
    let mut document = Document::with_version("1.6");
    let root = document.new_object_id();
    let node = document.new_object_id();
    let content = document.add_object(Stream::new(dictionary! {}, b"0 0 m 9 9 l S".to_vec()));
    let first = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => node,
        "Contents" => content,
        "StructParents" => 0,
    });
    let second = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => node,
        "Rotate" => 270.0,
        "Contents" => content,
    });
    let field = document.new_object_id();
    let third = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => root,
        "Annots" => vec![field.into()],
    });
    document.objects.insert(
        field,
        Object::Dictionary(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Widget",
            "FT" => "Tx",
            "T" => Object::string_literal("name"),
            "V" => Object::string_literal("value"),
            "Rect" => vec![0.into(), 0.into(), 50.into(), 20.into()],
            "P" => third,
        }),
    );
    document.objects.insert(
        node,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Parent" => root,
            "Kids" => vec![first.into(), second.into()],
            "Count" => 2,
            "Rotate" => 90,
        }),
    );
    document.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![node.into(), third.into()],
            "Count" => 3,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );

    let outlines = document.new_object_id();
    let item = document.add_object(dictionary! {
        "Title" => Object::string_literal("Chapter"),
        "Parent" => outlines,
        "Dest" => vec![second.into(), "Fit".into()],
    });
    document.objects.insert(
        outlines,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => item,
            "Last" => item,
            "Count" => 1,
        }),
    );
    let dests = document.add_object(dictionary! {
        "Names" => vec![
            Object::string_literal("end"),
            vec![third.into(), "Fit".into()].into(),
        ],
    });
    let xfa = document.add_object(Stream::new(dictionary! {}, b"<xdp:xdp/>".to_vec()));
    let metadata = document.add_object(Stream::new(
        dictionary! { "Type" => "Metadata", "Subtype" => "XML" },
        b"<x:xmpmeta/>".to_vec(),
    ));
    let element = document.add_object(dictionary! {
        "Type" => "StructElem",
        "S" => "P",
        "Pg" => first,
        "K" => 0,
    });
    let tree_root = document.add_object(dictionary! {
        "Type" => "StructTreeRoot",
        "K" => element,
        "ParentTree" => dictionary! { "Nums" => vec![0.into(), vec![element.into()].into()] },
    });
    let catalog = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "Outlines" => outlines,
        "Names" => dictionary! { "Dests" => dests },
        "PageLabels" => dictionary! {
            "Nums" => vec![0.into(), dictionary! { "S" => "r" }.into()],
        },
        "AcroForm" => dictionary! { "Fields" => vec![field.into()], "XFA" => xfa },
        "StructTreeRoot" => tree_root,
        "MarkInfo" => dictionary! { "Marked" => true },
        "Metadata" => metadata,
        "Lang" => Object::string_literal("en"),
        "ViewerPreferences" => dictionary! { "DisplayDocTitle" => true },
        "PageMode" => "UseOutlines",
        "OpenAction" => vec![third.into(), "Fit".into()],
    });
    let info = document.add_object(dictionary! {
        "Title" => Object::string_literal("Title"),
        "Author" => Object::string_literal("Author"),
    });
    document.trailer.set("Root", catalog);
    document.trailer.set("Info", info);
    let id = Object::String(FILE_ID.to_vec(), StringFormat::Hexadecimal);
    document.trailer.set("ID", vec![id.clone(), id]);
    document
}

/// Writes `document` with a classic cross-reference table.
fn save(document: &mut Document) -> Vec<u8> {
    document.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    document.save_to(&mut out).unwrap();
    out
}

/// The sample, encrypted with AES-256 and the user password "user".
fn encrypted_sample() -> Vec<u8> {
    let mut document = sample();
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &[5; 32],
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "owner",
        user_password: "user",
        permissions: Permissions::all(),
    })
    .unwrap();
    document.encrypt(&state).unwrap();
    save(&mut document)
}

fn rotate(data: &[u8], angles: &PageAngles, mode: RotateMode) -> Vec<u8> {
    rotate_pages(data, angles, mode, None, &WriteOptions::default()).unwrap()
}

fn rotations(data: &[u8], password: Option<&Password>) -> Vec<u16> {
    read_pdf_info(data, password)
        .unwrap()
        .pages
        .iter()
        .map(|page| page.rotation)
        .collect()
}

/// The page dictionaries of `document` in page order.
fn page_ids(document: &Document) -> Vec<ObjectId> {
    document.get_pages().into_values().collect()
}

/// Asserts that `a` in `a_doc` and `b` in `b_doc` are the same graph of
/// objects: references are followed, and the object numbers do not matter.
/// The `/Length` of streams is not compared.
fn assert_same(a_doc: &Document, a: &Object, b_doc: &Document, b: &Object) {
    let mut seen = HashSet::new();
    let mut stack = vec![(a.clone(), b.clone(), String::new())];
    while let Some((a, b, path)) = stack.pop() {
        let (a, b) = match (a, b) {
            (Object::Reference(a), Object::Reference(b)) => {
                if !seen.insert((a, b)) {
                    continue;
                }
                (
                    a_doc.get_object(a).cloned().unwrap_or(Object::Null),
                    b_doc.get_object(b).cloned().unwrap_or(Object::Null),
                )
            }
            pair => pair,
        };
        match (&a, &b) {
            (Object::Dictionary(a), Object::Dictionary(b)) => {
                push_dictionaries(&mut stack, a, b, &path, &[]);
            }
            (Object::Stream(a), Object::Stream(b)) => {
                assert_eq!(a.content, b.content, "{path}");
                push_dictionaries(&mut stack, &a.dict, &b.dict, &path, &[b"Length"]);
            }
            (Object::Array(a), Object::Array(b)) => {
                assert_eq!(a.len(), b.len(), "{path}");
                for (i, (a, b)) in a.iter().zip(b).enumerate() {
                    stack.push((a.clone(), b.clone(), format!("{path}[{i}]")));
                }
            }
            (Object::String(a, _), Object::String(b, _)) => assert_eq!(a, b, "{path}"),
            (a, b) => assert_eq!(a, b, "{path}"),
        }
    }
}

fn push_dictionaries(
    stack: &mut Vec<(Object, Object, String)>,
    a: &Dictionary,
    b: &Dictionary,
    path: &str,
    skip: &[&[u8]],
) {
    let keys = |d: &Dictionary| {
        d.iter()
            .map(|(k, _)| k.clone())
            .filter(|k| !skip.contains(&k.as_slice()))
            .collect::<Vec<_>>()
    };
    let (mut a_keys, mut b_keys) = (keys(a), keys(b));
    a_keys.sort();
    b_keys.sort();
    assert_eq!(a_keys, b_keys, "{path}");
    for key in a_keys {
        let name = String::from_utf8_lossy(&key);
        stack.push((
            a.get(&key).unwrap().clone(),
            b.get(&key).unwrap().clone(),
            format!("{path}/{name}"),
        ));
    }
}

/// Asserts that `output` is `expected` (with the `/Version` of the output
/// in its catalog), from the catalog and the information dictionary.
fn assert_document(expected: &mut Document, output: &[u8]) {
    let output = Document::load_mem(output).unwrap();
    assert!(output.trailer.get(b"Encrypt").is_err());
    let version = output.catalog().unwrap().get(b"Version").unwrap().clone();
    assert_eq!(version, Object::Name(output.version.clone().into_bytes()));
    expected
        .catalog_mut()
        .unwrap()
        .set("Version", version.clone());
    for key in [b"Root".as_slice(), b"Info"] {
        assert_same(
            expected,
            expected.trailer.get(key).unwrap(),
            &output,
            output.trailer.get(key).unwrap(),
        );
    }
}

#[test]
fn rotates_pages_and_keeps_the_document_data() {
    let data = save(&mut sample());
    assert_eq!(rotations(&data, None), [90, 270, 0]);
    let output = rotate(
        &data,
        &PageAngles::Uniform {
            angle: 90,
            pages: None,
        },
        RotateMode::Add,
    );
    assert_eq!(rotations(&output, None), [180, 0, 90]);

    let mut expected = sample();
    for (id, rotation) in page_ids(&expected).into_iter().zip([180, 0, 90]) {
        let page = expected.get_dictionary_mut(id).unwrap();
        page.set("Rotate", Object::Integer(rotation));
    }
    assert_document(&mut expected, &output);

    let output = Document::load_mem(&output).unwrap();
    // A classic cross-reference table, as the input has, and its version.
    assert_eq!(output.version, "1.6");
    assert!(matches!(
        output.reference_table.cross_reference_type,
        XrefType::CrossReferenceTable
    ));
    // The first element of `/ID` is kept.
    let id = output.trailer.get(b"ID").unwrap().as_array().unwrap();
    assert_eq!(id[0].as_str().unwrap(), FILE_ID);
    assert_ne!(id[1].as_str().unwrap(), FILE_ID);
}

#[test]
fn keeps_the_pages_that_do_not_rotate() {
    let data = save(&mut sample());
    let output = rotate(&data, &PageAngles::Map(vec![(-1, -90)]), RotateMode::Set);
    assert_eq!(rotations(&output, None), [90, 270, 270]);
    // Pages 0 and 1 keep their dictionaries: page 0 still inherits its
    // rotation, and page 1 keeps its real value.
    let mut expected = sample();
    let third = page_ids(&expected)[2];
    expected
        .get_dictionary_mut(third)
        .unwrap()
        .set("Rotate", Object::Integer(270));
    assert_document(&mut expected, &output);
}

#[test]
fn rotates_with_each_kind_of_angles() {
    let data = save(&mut sample());
    let cases = [
        (
            PageAngles::Uniform {
                angle: -180,
                pages: Some(vec![SelectionItem::Index(1), SelectionItem::Index(-2)]),
            },
            RotateMode::Add,
            [90, 90, 0],
        ),
        (
            PageAngles::Map(vec![(2, 90), (0, 0)]),
            RotateMode::Set,
            [0, 270, 90],
        ),
        (
            PageAngles::List(vec![Some(270), None, Some(-270), None]),
            RotateMode::Add,
            [0, 270, 90],
        ),
    ];
    for (angles, mode, expected) in cases {
        assert_eq!(rotations(&rotate(&data, &angles, mode), None), expected);
    }
}

#[test]
fn is_deterministic() {
    let data = save(&mut sample());
    let angles = PageAngles::Map(vec![(0, 90), (2, 180)]);
    let first = rotate(&data, &angles, RotateMode::Add);
    let second = rotate(&data, &angles, RotateMode::Add);
    assert_eq!(first, second);
    // The same document with other object numbers gives the same bytes.
    let mut renumbered = sample();
    renumbered.renumber_objects_with(100);
    assert_eq!(
        rotate(&save(&mut renumbered), &angles, RotateMode::Add),
        first
    );
}

#[test]
fn applies_the_write_options() {
    let data = save(&mut sample());
    let angles = PageAngles::List(vec![Some(90)]);
    let write = |object_streams, version: Option<&str>| {
        let options = WriteOptions {
            object_streams,
            version: version.map(str::to_owned),
        };
        let output = rotate_pages(&data, &angles, RotateMode::Add, None, &options).unwrap();
        assert_eq!(rotations(&output, None), [180, 270, 0]);
        Document::load_mem(&output).unwrap()
    };
    let output = write(Some(true), None);
    assert_eq!(output.version, "1.6");
    assert!(matches!(
        output.reference_table.cross_reference_type,
        XrefType::CrossReferenceStream
    ));
    let output = write(None, Some("2.0"));
    assert_eq!(output.version, "2.0");
    assert_eq!(
        output.catalog().unwrap().get(b"Version").unwrap(),
        &Object::Name(b"2.0".to_vec())
    );
    // An input with object streams keeps them by default.
    let mut modern = Vec::new();
    sample().save_modern(&mut modern).unwrap();
    assert!(
        Document::load_mem(&modern)
            .unwrap()
            .objects
            .values()
            .any(|object| object.type_name().ok() == Some(b"ObjStm".as_slice()))
    );
    let output = rotate(&modern, &angles, RotateMode::Add);
    let output = Document::load_mem(&output).unwrap();
    assert!(matches!(
        output.reference_table.cross_reference_type,
        XrefType::CrossReferenceStream
    ));

    let options = WriteOptions {
        object_streams: Some(true),
        version: Some("1.3".to_owned()),
    };
    let error = rotate_pages(&data, &angles, RotateMode::Add, None, &options).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
}

#[test]
fn decrypts_encrypted_files() {
    let data = encrypted_sample();
    let angles = PageAngles::Uniform {
        angle: 90,
        pages: Some(vec![SelectionItem::Index(2)]),
    };
    let error = rotate_pages(
        &data,
        &angles,
        RotateMode::Add,
        None,
        &WriteOptions::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);

    let password = Password::Text("user".to_owned());
    let output = rotate_pages(
        &data,
        &angles,
        RotateMode::Add,
        Some(&password),
        &WriteOptions::default(),
    )
    .unwrap();
    let info = read_pdf_info(&output, None).unwrap();
    assert!(!info.encrypted);
    assert_eq!(rotations(&output, None), [90, 270, 90]);

    // The strings and streams are decrypted.
    let mut expected = sample();
    let third = page_ids(&expected)[2];
    expected
        .get_dictionary_mut(third)
        .unwrap()
        .set("Rotate", Object::Integer(90));
    assert_document(&mut expected, &output);
    let output = Document::load_mem(&output).unwrap();
    let id = output.trailer.get(b"ID").unwrap().as_array().unwrap();
    assert_eq!(id[0].as_str().unwrap(), FILE_ID);
}
