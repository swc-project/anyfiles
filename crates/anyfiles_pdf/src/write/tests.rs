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
        let error =
            resolve_write_params(&options(Some(true), Some(text)), None, &[], None).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert!(error.message().contains(text), "{}", error.message());
    }
    let params = resolve_write_params(&options(Some(true), Some("1.5")), None, &[], None).unwrap();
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
    let params = resolve_write_params(&WriteOptions::default(), Some(&layout), &[], None).unwrap();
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
