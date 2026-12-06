//! Tests of `merge_pdfs`, `select_pages`, `remove_pages`, and `split_pdf`
//! through the public API, with the scenarios of §6 of the design.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyformat_pdf::{
    CopyOptions, ErrorKind, MergeOptions, PageRange, Part, Password, RotateMode, SelectionItem,
    SplitBy, SplitOptions, WriteOptions, merge_pdfs, parse_page_ranges, read_pdf_info,
    remove_pages, select_pages, split_pdf,
};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::xref::XrefType;
use lopdf::{
    Document, EncryptionState, EncryptionVersion, Object, ObjectId, Permissions, Stream,
    StringFormat, dictionary,
};

/// A document with `count` pages. Page `i` shows `(<label>-<i>) Tj`, with a
/// content stream of its own, and has a link to the next page (the last
/// page to the first). The document has an information dictionary with the
/// title `label`, a language, the file identifier `<label>-id`, and an
/// open action that shows its last page.
fn document(label: &str, count: usize) -> Document {
    let mut doc = Document::with_version("1.6");
    let root = doc.new_object_id();
    let ids: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    for (i, &id) in ids.iter().enumerate() {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("({label}-{i}) Tj").into_bytes(),
        ));
        let next = ids[(i + 1) % count];
        let link = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Link",
            "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
            "Dest" => vec![next.into(), "Fit".into()],
        });
        doc.objects.insert(
            id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => root,
                "Contents" => content,
                "Annots" => vec![link.into()],
            }),
        );
    }
    doc.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => ids.iter().map(|&id| id.into()).collect::<Vec<Object>>(),
            "Count" => count as i64,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let mut catalog = dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "Lang" => Object::string_literal(label),
    };
    if let Some(&last) = ids.last() {
        catalog.set("OpenAction", vec![last.into(), "Fit".into()]);
    }
    let catalog = doc.add_object(catalog);
    let info = doc.add_object(dictionary! { "Title" => Object::string_literal(label) });
    doc.trailer.set("Root", catalog);
    doc.trailer.set("Info", info);
    let id = Object::String(format!("{label}-id").into_bytes(), StringFormat::Literal);
    doc.trailer.set("ID", vec![id.clone(), id]);
    doc
}

/// Writes `doc` with a classic cross-reference table.
fn save(mut doc: Document) -> Vec<u8> {
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn pdf(label: &str, count: usize) -> Vec<u8> {
    save(document(label, count))
}

/// `pdf(label, count)`, encrypted with AES-256 and the user password
/// `user`.
fn encrypted(label: &str, count: usize, user: &str) -> Vec<u8> {
    let mut doc = document(label, count);
    let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
    let state = EncryptionState::try_from(EncryptionVersion::V5 {
        encrypt_metadata: true,
        crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
        file_encryption_key: &[7; 32],
        stream_filter: b"StdCF".to_vec(),
        string_filter: b"StdCF".to_vec(),
        owner_password: "owner",
        user_password: user,
        permissions: Permissions::all(),
    })
    .unwrap();
    doc.encrypt(&state).unwrap();
    save(doc)
}

/// What a test reads from an output.
struct Output {
    doc: Document,
    /// The text of each page, for example `a-0`.
    pages: Vec<String>,
    page_ids: Vec<ObjectId>,
}

impl Output {
    fn new(data: &[u8]) -> Self {
        let info = read_pdf_info(data, None).unwrap();
        assert!(!info.encrypted);
        assert!(!info.repaired);
        let doc = Document::load_mem(data).unwrap();
        let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        assert_eq!(page_ids.len(), info.pages.len());
        let pages = page_ids
            .iter()
            .map(|&id| {
                let content = doc.get_page_content(id);
                let text = String::from_utf8(content).unwrap();
                text.trim()
                    .trim_start_matches('(')
                    .trim_end_matches(") Tj")
                    .to_owned()
            })
            .collect();
        Self {
            doc,
            pages,
            page_ids,
        }
    }

    fn catalog(&self) -> &lopdf::Dictionary {
        self.doc.catalog().unwrap()
    }

    /// The title of the information dictionary.
    fn title(&self) -> Option<Vec<u8>> {
        let info = self.doc.trailer.get(b"Info").ok()?.as_reference().ok()?;
        let info = self.doc.get_dictionary(info).ok()?;
        Some(info.get(b"Title").ok()?.as_str().ok()?.to_vec())
    }

    fn lang(&self) -> Option<Vec<u8>> {
        Some(self.catalog().get(b"Lang").ok()?.as_str().ok()?.to_vec())
    }

    /// The output page index that the link of each page points at, or
    /// `None` for a page without a link.
    fn links(&self) -> Vec<Option<usize>> {
        self.page_ids
            .iter()
            .map(|&id| {
                let annots = self.doc.get_page_annotations(id).ok()?;
                let link = annots.first()?;
                let dest = link.get(b"Dest").ok()?.as_array().ok()?;
                let target = dest.first()?.as_reference().ok()?;
                self.page_ids.iter().position(|&page| page == target)
            })
            .collect()
    }

    /// The output page index that the open action shows.
    fn open_action(&self) -> Option<usize> {
        let dest = self.catalog().get(b"OpenAction").ok()?.as_array().ok()?;
        let target = dest.first()?.as_reference().ok()?;
        self.page_ids.iter().position(|&page| page == target)
    }

    /// The title and the output page index of each top-level outline item.
    fn outline(&self) -> Vec<(String, Option<usize>)> {
        let Ok(root) = self.catalog().get(b"Outlines") else {
            return Vec::new();
        };
        let root = self
            .doc
            .get_dictionary(root.as_reference().unwrap())
            .unwrap();
        let mut items = Vec::new();
        let mut current = root.get(b"First").ok();
        while let Some(item) = current {
            let item = self
                .doc
                .get_dictionary(item.as_reference().unwrap())
                .unwrap();
            let title = item.get(b"Title").unwrap().as_str().unwrap();
            let page = item
                .get(b"Dest")
                .ok()
                .and_then(|dest| dest.as_array().ok()?.first()?.as_reference().ok())
                .and_then(|target| self.page_ids.iter().position(|&page| page == target));
            items.push((String::from_utf8_lossy(title).into_owned(), page));
            current = item.get(b"Next").ok();
        }
        items
    }

    fn first_id(&self) -> Vec<u8> {
        let id = self.doc.trailer.get(b"ID").unwrap().as_array().unwrap();
        id[0].as_str().unwrap().to_vec()
    }
}

fn index(i: i64) -> SelectionItem {
    SelectionItem::Index(i)
}

fn range(start: Option<i64>, end: Option<i64>) -> SelectionItem {
    SelectionItem::Range(PageRange {
        start,
        end,
        step: None,
    })
}

fn all() -> Vec<SelectionItem> {
    vec![range(None, None)]
}

fn part(source: usize, pages: Vec<SelectionItem>) -> Part {
    Part {
        source,
        pages: Some(pages),
        ..Part::default()
    }
}

fn whole(source: usize) -> Part {
    Part {
        source,
        ..Part::default()
    }
}

fn merge(sources: &[&[u8]], parts: &[Part], base: Option<i64>) -> Vec<u8> {
    let options = MergeOptions {
        base,
        ..MergeOptions::default()
    };
    merge_pdfs(sources, parts, &options).unwrap()
}

fn select(data: &[u8], pages: &[SelectionItem]) -> Vec<u8> {
    select_pages(data, pages, None, &CopyOptions::default()).unwrap()
}

fn contains(data: &[u8], needle: &str) -> bool {
    data.windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[test]
fn merges_files() {
    let (a, b) = (pdf("a", 2), pdf("b", 3));
    let out = merge(&[&a, &b], &[whole(0), whole(1)], None);
    let output = Output::new(&out);
    assert_eq!(output.pages, ["a-0", "a-1", "b-0", "b-1", "b-2"]);
    // Each link points at the page that it pointed at in its file.
    assert_eq!(
        output.links(),
        [Some(1), Some(0), Some(3), Some(4), Some(2)]
    );
    // A new document: no information dictionary, no language, and no open
    // action.
    assert_eq!(output.title(), None);
    assert_eq!(output.lang(), None);
    assert_eq!(output.open_action(), None);
    // Object streams, and the highest input version.
    assert_eq!(output.doc.version, "1.6");
    assert!(matches!(
        output.doc.reference_table.cross_reference_type,
        XrefType::CrossReferenceStream
    ));
}

#[test]
fn extracts_pages_and_keeps_the_document_data() {
    let data = pdf("d", 6);
    let out = select(&data, &[range(Some(0), Some(3)), index(-1)]);
    let output = Output::new(&out);
    assert_eq!(output.pages, ["d-0", "d-1", "d-2", "d-5"]);
    assert_eq!(output.title().as_deref(), Some(b"d".as_slice()));
    assert_eq!(output.lang().as_deref(), Some(b"d".as_slice()));
    assert_eq!(output.open_action(), Some(3));
    assert_eq!(output.first_id(), b"d-id");
    // The link of page 2 pointed at page 3, which is not in the output.
    assert_eq!(output.links(), [Some(1), Some(2), None, Some(0)]);
    for removed in ["(d-3) Tj", "(d-4) Tj"] {
        assert!(!contains(&out, removed));
    }
    // The base layout: a classic cross-reference table.
    assert!(matches!(
        output.doc.reference_table.cross_reference_type,
        XrefType::CrossReferenceTable
    ));

    let text = select(&data, &parse_page_ranges("1-3", None).unwrap());
    assert_eq!(Output::new(&text).pages, ["d-0", "d-1", "d-2"]);
}

#[test]
fn inserts_a_file_and_keeps_the_document_data() {
    let (doc, insert) = (pdf("doc", 4), pdf("ins", 2));
    let parts = [
        part(0, vec![range(None, Some(2))]),
        whole(1),
        part(0, vec![range(Some(2), None)]),
    ];
    let out = merge(&[&doc, &insert], &parts, Some(0));
    let output = Output::new(&out);
    assert_eq!(
        output.pages,
        ["doc-0", "doc-1", "ins-0", "ins-1", "doc-2", "doc-3"]
    );
    assert_eq!(output.title().as_deref(), Some(b"doc".as_slice()));
    assert_eq!(output.first_id(), b"doc-id");
    // The two parts of `doc` share one scope: the link of doc-1 points at
    // doc-2, after the inserted pages.
    assert_eq!(
        output.links(),
        [Some(1), Some(4), Some(3), Some(2), Some(5), Some(0)]
    );
    assert_eq!(output.open_action(), Some(5));
}

#[test]
fn adds_a_cover_page() {
    let (cover, doc) = (pdf("cover", 1), pdf("doc", 2));
    let out = merge(&[&cover, &doc], &[whole(0), whole(1)], Some(1));
    let output = Output::new(&out);
    assert_eq!(output.pages, ["cover-0", "doc-0", "doc-1"]);
    assert_eq!(output.title().as_deref(), Some(b"doc".as_slice()));
    assert_eq!(output.first_id(), b"doc-id");
    assert_eq!(output.links(), [Some(0), Some(2), Some(1)]);
    assert_eq!(output.open_action(), Some(2));
}

#[test]
fn splits_into_one_file_for_each_page() {
    let data = pdf("s", 3);
    let files = split_pdf(&data, None, &SplitOptions::default()).unwrap();
    assert_eq!(files.len(), 3);
    for (i, file) in files.iter().enumerate() {
        let output = Output::new(file);
        assert_eq!(output.pages, [format!("s-{i}")]);
        // The link to the next page goes.
        assert_eq!(output.links(), [None]);
        assert_eq!(output.title(), None);
    }

    let options = SplitOptions {
        by: SplitBy::Ranges(vec![vec![index(2), index(0)], vec![index(1)]]),
        document_data: true,
        ..SplitOptions::default()
    };
    let files = split_pdf(&data, None, &options).unwrap();
    let output = Output::new(&files[0]);
    assert_eq!(output.pages, ["s-2", "s-0"]);
    assert_eq!(output.links(), [Some(1), None]);
    assert_eq!(output.title().as_deref(), Some(b"s".as_slice()));
    assert_eq!(output.open_action(), Some(0));
    let output = Output::new(&files[1]);
    assert_eq!(output.open_action(), None);
}

#[test]
fn applies_a_page_range_that_a_person_typed() {
    let data = pdf("t", 20);
    let page_count = read_pdf_info(&data, None).unwrap().pages.len();
    let pages = parse_page_ranges("1-10, x3-4, 15-z", Some(page_count)).unwrap();
    let output = Output::new(&select(&data, &pages));
    let expected: Vec<String> = [0, 1, 4, 5, 6, 7, 8, 9, 14, 15, 16, 17, 18, 19]
        .iter()
        .map(|i| format!("t-{i}"))
        .collect();
    assert_eq!(output.pages, expected);
    let odd = Output::new(&select(&data, &parse_page_ranges("1-z:odd", None).unwrap()));
    assert_eq!(odd.pages.len(), 10);
    assert_eq!(odd.pages[1], "t-2");
}

#[test]
fn removes_the_last_page() {
    let data = pdf("r", 3);
    let out = remove_pages(&data, &[index(-1)], None, &WriteOptions::default()).unwrap();
    let output = Output::new(&out);
    assert_eq!(output.pages, ["r-0", "r-1"]);
    assert_eq!(output.links(), [Some(1), None]);
    // The open action showed the removed page.
    assert_eq!(output.open_action(), None);
    assert!(output.catalog().get(b"OpenAction").is_err());
    assert!(!contains(&out, "(r-2) Tj"));
    assert_eq!(output.title().as_deref(), Some(b"r".as_slice()));
}

#[test]
fn collates_front_and_back_scans() {
    let (front, back) = (pdf("f", 3), pdf("b", 3));
    let n = read_pdf_info(&front, None).unwrap().pages.len() as i64;
    let parts: Vec<Part> = (0..n)
        .flat_map(|i| [part(0, vec![index(i)]), part(1, vec![index(n - 1 - i)])])
        .collect();
    let output = Output::new(&merge(&[&front, &back], &parts, None));
    assert_eq!(output.pages, ["f-0", "b-2", "f-1", "b-1", "f-2", "b-0"]);
    // f-0 links to f-1, b-2 to b-0, b-0 to b-1.
    assert_eq!(output.links()[0], Some(2));
    assert_eq!(output.links()[1], Some(5));
    assert_eq!(output.links()[5], Some(3));
}

#[test]
fn merges_with_an_outline_title_for_each_file() {
    let (a, b) = (pdf("a", 1), pdf("b", 1));
    let parts = [
        Part {
            outline: Some("A".to_owned()),
            ..whole(0)
        },
        Part {
            outline: Some("B".to_owned()),
            ..whole(1)
        },
    ];
    let output = Output::new(&merge(&[&a, &b], &parts, None));
    assert_eq!(output.pages, ["a-0", "b-0"]);
    assert_eq!(
        output.outline(),
        [("A".to_owned(), Some(0)), ("B".to_owned(), Some(1))]
    );
}

#[test]
fn asks_for_a_password_only_when_the_file_needs_one() {
    let data = encrypted("e", 3, "secret");
    let error = read_pdf_info(&data, None).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);
    let error = remove_pages(&data, &[index(0)], None, &WriteOptions::default()).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);
    let password = Password::Text("secret".to_owned());
    let out = remove_pages(
        &data,
        &[index(0)],
        Some(&password),
        &WriteOptions::default(),
    )
    .unwrap();
    let output = Output::new(&out);
    assert_eq!(output.pages, ["e-1", "e-2"]);
    assert_eq!(output.title().as_deref(), Some(b"e".as_slice()));
}

#[test]
fn keeps_the_document_data_of_a_file_whose_pages_all_move() {
    let (data, other) = (pdf("d", 4), pdf("o", 1));
    let parts = [part(0, vec![]), whole(1), part(0, vec![index(3), index(1)])];
    let out = merge(&[&data, &other], &parts, Some(0));
    let output = Output::new(&out);
    assert_eq!(output.pages, ["o-0", "d-3", "d-1"]);
    assert_eq!(output.title().as_deref(), Some(b"d".as_slice()));
    assert_eq!(output.lang().as_deref(), Some(b"d".as_slice()));
    assert_eq!(output.open_action(), Some(1));
    // d-3 linked to d-0, and d-1 to d-2: neither is in the output.
    assert_eq!(output.links(), [Some(0), None, None]);
}

#[test]
fn removes_the_password_of_a_file() {
    let data = encrypted("p", 2, "pw");
    let password = Password::Text("pw".to_owned());
    let out = select_pages(&data, &all(), Some(&password), &CopyOptions::default()).unwrap();
    let output = Output::new(&out);
    assert!(output.doc.trailer.get(b"Encrypt").is_err());
    assert_eq!(output.pages, ["p-0", "p-1"]);
    assert_eq!(output.title().as_deref(), Some(b"p".as_slice()));
    assert_eq!(output.links(), [Some(1), Some(0)]);
    // A wrong password.
    let wrong = Password::Text("no".to_owned());
    let error = select_pages(&data, &all(), Some(&wrong), &CopyOptions::default()).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);
}

#[test]
fn takes_the_password_of_a_source_from_any_part() {
    let (data, plain) = (encrypted("e", 2, "pw"), pdf("x", 1));
    let password = Password::Text("pw".to_owned());
    // The password is on the second part of the source.
    let parts = [
        part(1, vec![index(0)]),
        part(0, vec![index(1)]),
        Part {
            password: Some(password.clone()),
            ..part(0, vec![index(0)])
        },
    ];
    let output = Output::new(&merge(&[&data, &plain], &parts, None));
    assert_eq!(output.pages, ["x-0", "e-1", "e-0"]);
    // Without it, the error has the index of the first part of the source.
    let error = merge_pdfs(&[&data, &plain], &parts[..2], &MergeOptions::default()).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::Password);
    assert_eq!(error.input(), Some(1));
}

#[test]
fn repeats_pages_and_sources() {
    let data = pdf("r", 2);
    // A repeated page is a new page object each time; links point at the
    // first occurrence.
    let out = select(&data, &[index(0), index(1), index(0), index(1)]);
    let output = Output::new(&out);
    assert_eq!(output.pages, ["r-0", "r-1", "r-0", "r-1"]);
    assert_eq!(output.links(), [Some(1), Some(0), Some(1), Some(0)]);
    let mut ids = output.page_ids.clone();
    ids.dedup();
    assert_eq!(ids.len(), 4);

    // Repeated parts of one source share one scope.
    let output = Output::new(&merge(&[&data], &[whole(0), whole(0)], None));
    assert_eq!(output.links(), [Some(1), Some(0), Some(1), Some(0)]);
    // Separate parts point at their own pages.
    let separate = Part {
        separate: true,
        ..whole(0)
    };
    let output = Output::new(&merge(&[&data], &[separate.clone(), separate], None));
    assert_eq!(output.links(), [Some(1), Some(0), Some(3), Some(2)]);
    // The content streams are shared in every case.
    let contents = |output: &Output, index: usize| {
        let page = output.doc.get_dictionary(output.page_ids[index]).unwrap();
        page.get(b"Contents").unwrap().clone()
    };
    assert_eq!(contents(&output, 0), contents(&output, 2));
}

#[test]
fn rotates_parts() {
    let data = pdf("r", 2);
    let parts = [
        Part {
            rotate: 90,
            ..whole(0)
        },
        Part {
            rotate: -90,
            rotate_mode: RotateMode::Set,
            ..part(0, vec![index(0)])
        },
    ];
    let out = merge(&[&data], &parts, Some(0));
    let info = read_pdf_info(&out, None).unwrap();
    let rotations: Vec<u16> = info.pages.iter().map(|page| page.rotation).collect();
    assert_eq!(rotations, [90, 90, 270]);
}

#[test]
fn is_deterministic() {
    let (a, b) = (pdf("a", 3), pdf("b", 2));
    let parts = [
        part(0, vec![index(2), index(0)]),
        whole(1),
        Part {
            separate: true,
            ..whole(0)
        },
    ];
    for base in [None, Some(0), Some(1)] {
        let first = merge(&[&a, &b], &parts, base);
        assert_eq!(merge(&[&a, &b], &parts, base), first);
    }
    // Other object numbers in the input give the same output.
    let mut renumbered = document("a", 3);
    renumbered.renumber_objects_with(50);
    let renumbered = save(renumbered);
    assert_eq!(
        merge(&[&renumbered, &b], &parts, Some(0)),
        merge(&[&a, &b], &parts, Some(0))
    );
}

#[test]
fn applies_the_write_options() {
    let (a, b) = (pdf("a", 1), pdf("b", 1));
    let write = |object_streams, version: Option<&str>, base| {
        let options = MergeOptions {
            copy: CopyOptions {
                write: WriteOptions {
                    object_streams,
                    version: version.map(str::to_owned),
                },
                ..CopyOptions::default()
            },
            base,
        };
        let out = merge_pdfs(&[&a, &b], &[whole(0), whole(1)], &options).unwrap();
        Document::load_mem(&out).unwrap()
    };
    let output = write(None, Some("1.4"), None);
    assert_eq!(output.version, "1.4");
    assert!(matches!(
        output.reference_table.cross_reference_type,
        XrefType::CrossReferenceTable
    ));
    let output = write(Some(true), None, Some(0));
    assert!(matches!(
        output.reference_table.cross_reference_type,
        XrefType::CrossReferenceStream
    ));
    assert_eq!(
        output.catalog().unwrap().get(b"Version").unwrap(),
        &Object::Name(b"1.6".to_vec())
    );
    let options = MergeOptions {
        copy: CopyOptions {
            write: WriteOptions {
                object_streams: Some(true),
                version: Some("1.3".to_owned()),
            },
            ..CopyOptions::default()
        },
        base: None,
    };
    let error = merge_pdfs(&[&a], &[whole(0)], &options).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
}

#[test]
fn never_writes_removed_pages() {
    let data = pdf("n", 5);
    for pages in [vec![index(0)], vec![index(4), index(2)], vec![index(1)]] {
        let out = select(&data, &pages);
        let output = Output::new(&out);
        let kept: Vec<String> = output.pages.clone();
        for i in 0..5 {
            let label = format!("n-{i}");
            let content = format!("({label}) Tj");
            assert_eq!(contains(&out, &content), kept.contains(&label), "{label}");
        }
        // Every page dictionary in the output is a page of the page tree.
        let pages_in_file = output
            .doc
            .objects
            .values()
            .filter(|object| object.type_name().ok() == Some(b"Page".as_slice()))
            .count();
        assert_eq!(pages_in_file, kept.len());
    }
}
