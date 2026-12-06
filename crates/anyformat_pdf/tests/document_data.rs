//! Tests of the document-level data of copied pages (outlines, page labels,
//! article threads, optional content, and the structure tree) through the
//! public API, with the scenarios of §6 of the design.

use anyformat_pdf::{
    CopyOptions, MergeOptions, PageRange, Part, SelectionItem, SplitOptions, WriteOptions,
    merge_pdfs, read_pdf_info, remove_pages, select_pages, split_pdf,
};
use lopdf::xref::XrefType;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

/// A document with `count` pages and its document-level data. Page `i`
/// shows `(<label>-<i>) Tj` and has the outline item `<label>-<i>`, the page
/// label `<label>:<i + 1>`, a bead of the thread `<label>`, and a tagged
/// paragraph. Page 0 uses the optional content group `<label>`.
fn document(label: &str, count: usize) -> Document {
    let mut doc = Document::with_version("1.4");
    let root = doc.new_object_id();
    let outlines = doc.new_object_id();
    let thread = doc.new_object_id();
    let tree = doc.new_object_id();
    let group = doc.add_object(dictionary! {
        "Type" => "OCG",
        "Name" => Object::string_literal(label),
    });
    let ids: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let items: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let beads: Vec<ObjectId> = (0..count).map(|_| doc.new_object_id()).collect();
    let mut elements = Vec::new();
    let mut parents = Vec::new();
    for (i, &id) in ids.iter().enumerate() {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("({label}-{i}) Tj").into_bytes(),
        ));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => root,
            "Contents" => content,
            "B" => vec![beads[i].into()],
            "StructParents" => i as i64,
        };
        if i == 0 {
            page.set(
                "Resources",
                dictionary! { "Properties" => dictionary! { "L" => group } },
            );
        }
        doc.objects.insert(id, Object::Dictionary(page));
        let mut item = dictionary! {
            "Title" => Object::string_literal(format!("{label}-{i}")),
            "Parent" => outlines,
            "Dest" => vec![id.into(), "Fit".into()],
        };
        if i > 0 {
            item.set("Prev", items[i - 1]);
        }
        if i + 1 < count {
            item.set("Next", items[i + 1]);
        }
        doc.objects.insert(items[i], Object::Dictionary(item));
        let mut bead = dictionary! {
            "Type" => "Bead",
            "N" => beads[(i + 1) % count],
            "V" => beads[(i + count - 1) % count],
            "P" => id,
            "R" => vec![0.into(), 0.into(), 1.into(), 1.into()],
        };
        if i == 0 {
            bead.set("T", thread);
        }
        doc.objects.insert(beads[i], Object::Dictionary(bead));
        let element = doc.add_object(dictionary! {
            "Type" => "StructElem",
            "S" => "P",
            "P" => tree,
            "Pg" => id,
            "K" => 0,
        });
        elements.push(Object::Reference(element));
        parents.push(Object::Integer(i as i64));
        parents.push(Object::Array(vec![element.into()]));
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
    doc.objects.insert(
        outlines,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => items[0],
            "Last" => items[count - 1],
            "Count" => count as i64,
        }),
    );
    doc.objects.insert(
        thread,
        Object::Dictionary(dictionary! {
            "Type" => "Thread",
            "F" => beads[0],
            "I" => dictionary! { "Title" => Object::string_literal(label) },
        }),
    );
    doc.objects.insert(
        tree,
        Object::Dictionary(dictionary! {
            "Type" => "StructTreeRoot",
            "K" => elements,
            "ParentTree" => dictionary! { "Nums" => parents },
            "ParentTreeNextKey" => count as i64,
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "Outlines" => outlines,
        "PageLabels" => dictionary! {
            "Nums" => vec![
                0.into(),
                dictionary! {
                    "S" => "D",
                    "P" => Object::string_literal(format!("{label}:")),
                }
                .into(),
            ],
        },
        "Threads" => vec![thread.into()],
        "OCProperties" => dictionary! {
            "OCGs" => vec![group.into()],
            "D" => dictionary! { "Order" => vec![group.into()] },
        },
        "StructTreeRoot" => tree,
        "MarkInfo" => dictionary! { "Marked" => true },
    });
    doc.trailer.set("Root", catalog);
    doc
}

/// A document with `count` pages and no document-level data.
fn plain(label: &str, count: usize) -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let root = doc.new_object_id();
    let mut kids = Vec::new();
    for i in 0..count {
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("({label}-{i}) Tj").into_bytes(),
        ));
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => root,
            "Contents" => content,
        });
        kids.push(Object::Reference(page));
    }
    doc.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => count as i64,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
    doc.trailer.set("Root", catalog);
    save(doc)
}

fn save(mut doc: Document) -> Vec<u8> {
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn pdf(label: &str, count: usize) -> Vec<u8> {
    save(document(label, count))
}

/// What a test reads from an output.
struct Output {
    doc: Document,
    pages: Vec<ObjectId>,
}

impl Output {
    fn new(data: &[u8]) -> Self {
        let info = read_pdf_info(data, None).unwrap();
        assert!(!info.repaired);
        let doc = Document::load_mem(data).unwrap();
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        assert_eq!(pages.len(), info.pages.len());
        Self { doc, pages }
    }

    fn catalog(&self) -> &Dictionary {
        self.doc.catalog().unwrap()
    }

    fn deref<'a>(&'a self, object: &'a Object) -> &'a Object {
        self.doc.dereference(object).unwrap().1
    }

    fn catalog_dict(&self, key: &[u8]) -> Option<&Dictionary> {
        let object = self.catalog().get(key).ok()?;
        Some(self.deref(object).as_dict().unwrap())
    }

    fn page_index(&self, object: &Object) -> Option<usize> {
        let id = object.as_reference().ok()?;
        self.pages.iter().position(|&page| page == id)
    }

    /// The text of each page.
    fn texts(&self) -> Vec<String> {
        self.pages
            .iter()
            .map(|&id| {
                let content = String::from_utf8(self.doc.get_page_content(id)).unwrap();
                content
                    .trim()
                    .trim_start_matches('(')
                    .trim_end_matches(") Tj")
                    .to_owned()
            })
            .collect()
    }

    /// The top-level outline items: the title and the page index, and the
    /// titles of the children.
    fn outline(&self) -> Vec<(String, Option<usize>, Vec<String>)> {
        let Some(root) = self.catalog_dict(b"Outlines") else {
            return Vec::new();
        };
        self.chain(root)
            .into_iter()
            .map(|item| {
                let children = self
                    .chain(item)
                    .into_iter()
                    .map(|kid| self.title(kid))
                    .collect();
                (self.title(item), self.dest(item), children)
            })
            .collect()
    }

    fn chain<'a>(&'a self, parent: &'a Dictionary) -> Vec<&'a Dictionary> {
        let mut items = Vec::new();
        let mut current = parent.get(b"First").ok();
        while let Some(item) = current {
            let item = self.deref(item).as_dict().unwrap();
            items.push(item);
            current = item.get(b"Next").ok();
        }
        items
    }

    fn title(&self, item: &Dictionary) -> String {
        String::from_utf8_lossy(item.get(b"Title").unwrap().as_str().unwrap()).into_owned()
    }

    fn dest(&self, item: &Dictionary) -> Option<usize> {
        let dest = item.get(b"Dest").ok()?.as_array().unwrap();
        self.page_index(&dest[0])
    }

    /// The page labels: the start page, the style, and the prefix of each
    /// range, and its start value.
    fn labels(&self) -> Option<Vec<(i64, String, i64)>> {
        let labels = self.catalog_dict(b"PageLabels")?;
        let nums = labels.get(b"Nums").unwrap().as_array().unwrap();
        Some(
            nums.chunks(2)
                .map(|pair| {
                    let range = pair[1].as_dict().unwrap();
                    let prefix = range
                        .get(b"P")
                        .map(|p| String::from_utf8_lossy(p.as_str().unwrap()).into_owned())
                        .unwrap_or_default();
                    let start = range.get(b"St").map_or(1, |st| st.as_i64().unwrap());
                    (pair[0].as_i64().unwrap(), prefix, start)
                })
                .collect(),
        )
    }

    /// The title of each thread and the page index of each of its beads.
    fn threads(&self) -> Vec<(String, Vec<usize>)> {
        let Ok(threads) = self.catalog().get(b"Threads") else {
            return Vec::new();
        };
        threads
            .as_array()
            .unwrap()
            .iter()
            .map(|thread| {
                let thread = self.deref(thread).as_dict().unwrap();
                let info = self.deref(thread.get(b"I").unwrap()).as_dict().unwrap();
                let title = String::from_utf8_lossy(info.get(b"Title").unwrap().as_str().unwrap());
                let first = thread.get(b"F").unwrap().as_reference().unwrap();
                let mut pages = Vec::new();
                let mut current = first;
                loop {
                    let bead = self.doc.get_dictionary(current).unwrap();
                    pages.push(self.page_index(bead.get(b"P").unwrap()).unwrap());
                    current = bead.get(b"N").unwrap().as_reference().unwrap();
                    if current == first {
                        break;
                    }
                }
                (title.into_owned(), pages)
            })
            .collect()
    }

    /// The names of the optional content groups.
    fn groups(&self) -> Vec<String> {
        let Some(properties) = self.catalog_dict(b"OCProperties") else {
            return Vec::new();
        };
        properties
            .get(b"OCGs")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|group| {
                let group = self.deref(group).as_dict().unwrap();
                String::from_utf8_lossy(group.get(b"Name").unwrap().as_str().unwrap()).into_owned()
            })
            .collect()
    }

    /// The page index of each structure element of the root.
    fn tagged(&self) -> Option<Vec<usize>> {
        let root = self.catalog_dict(b"StructTreeRoot")?;
        let kids = root.get(b"K").unwrap().as_array().unwrap();
        Some(
            kids.iter()
                .map(|kid| {
                    let kid = self.deref(kid).as_dict().unwrap();
                    self.page_index(kid.get(b"Pg").unwrap()).unwrap()
                })
                .collect(),
        )
    }
}

fn index(i: i64) -> SelectionItem {
    SelectionItem::Index(i)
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

fn top(titles: &[(&str, Option<usize>)]) -> Vec<(String, Option<usize>, Vec<String>)> {
    titles
        .iter()
        .map(|&(title, page)| (title.to_owned(), page, Vec::new()))
        .collect()
}

fn labels(ranges: &[(i64, &str, i64)]) -> Option<Vec<(i64, String, i64)>> {
    Some(
        ranges
            .iter()
            .map(|&(start, prefix, first)| (start, prefix.to_owned(), first))
            .collect(),
    )
}

#[test]
fn inserts_a_file_after_page_2() {
    let (doc, insert) = (pdf("d", 4), pdf("i", 2));
    let parts = [
        Part {
            pages: Some(vec![SelectionItem::Range(PageRange {
                end: Some(2),
                ..PageRange::default()
            })]),
            ..whole(0)
        },
        whole(1),
        Part {
            pages: Some(vec![SelectionItem::Range(PageRange {
                start: Some(2),
                ..PageRange::default()
            })]),
            ..whole(0)
        },
    ];
    let output = Output::new(&merge(&[&doc, &insert], &parts, Some(0)));
    assert_eq!(output.texts(), ["d-0", "d-1", "i-0", "i-1", "d-2", "d-3"]);
    // The items of the inserted file come after all of the base items.
    assert_eq!(
        output.outline(),
        top(&[
            ("d-0", Some(0)),
            ("d-1", Some(1)),
            ("d-2", Some(4)),
            ("d-3", Some(5)),
            ("i-0", Some(2)),
            ("i-1", Some(3)),
        ])
    );
    assert_eq!(
        output.labels(),
        labels(&[(0, "d:", 1), (2, "i:", 1), (4, "d:", 3)])
    );
    assert_eq!(
        output.threads(),
        [
            ("d".to_owned(), vec![0, 1, 4, 5]),
            ("i".to_owned(), vec![2, 3])
        ]
    );
    assert_eq!(output.groups(), ["d", "i"]);
    // Only the pages of the base document are tagged.
    assert_eq!(output.tagged(), Some(vec![0, 1, 4, 5]));
    assert_eq!(output.doc.version, "1.5");
}

#[test]
fn adds_a_cover_page() {
    let (cover, doc) = (plain("c", 1), pdf("d", 2));
    let output = Output::new(&merge(&[&cover, &doc], &[whole(0), whole(1)], Some(1)));
    assert_eq!(output.outline(), top(&[("d-0", Some(1)), ("d-1", Some(2))]));
    // The cover page has its page number as its label.
    assert_eq!(output.labels(), labels(&[(0, "", 1), (1, "d:", 1)]));
    assert_eq!(output.tagged(), Some(vec![1, 2]));
}

#[test]
fn merges_with_a_bookmark_for_each_file() {
    let (a, b, c) = (pdf("a", 2), plain("b", 1), pdf("c", 1));
    let parts: Vec<Part> = ["A", "B", "C"]
        .iter()
        .enumerate()
        .map(|(source, title)| Part {
            outline: Some((*title).to_owned()),
            ..whole(source)
        })
        .collect();
    let output = Output::new(&merge(&[&a, &b, &c], &parts, None));
    assert_eq!(
        output.outline(),
        [
            (
                "A".to_owned(),
                Some(0),
                vec!["a-0".to_owned(), "a-1".to_owned()]
            ),
            ("B".to_owned(), Some(2), vec![]),
            ("C".to_owned(), Some(3), vec!["c-0".to_owned()]),
        ]
    );
    // Labeled and unlabeled files.
    assert_eq!(
        output.labels(),
        labels(&[(0, "a:", 1), (2, "", 3), (3, "c:", 1)])
    );
    // Without a base document, no structure tree.
    assert_eq!(output.tagged(), None);
    assert_eq!(
        output.threads(),
        [("a".to_owned(), vec![0, 1]), ("c".to_owned(), vec![3])]
    );

    // Unlabeled files only: no page labels.
    let (x, y) = (plain("x", 1), plain("y", 2));
    let output = Output::new(&merge(&[&x, &y], &[whole(0), whole(1)], None));
    assert_eq!(output.labels(), None);
    assert!(output.outline().is_empty());
    assert!(output.catalog().get(b"Threads").is_err());
}

#[test]
fn keeps_the_document_data_of_a_file_whose_pages_all_move() {
    let (data, other) = (pdf("d", 4), pdf("o", 1));
    let parts = [part(0, vec![]), whole(1), part(0, vec![index(3), index(1)])];
    let output = Output::new(&merge(&[&data, &other], &parts, Some(0)));
    assert_eq!(output.texts(), ["o-0", "d-3", "d-1"]);
    // The base outline is at the position of `inputs[base]`, before the
    // items of the other file.
    assert_eq!(
        output.outline(),
        top(&[("d-1", Some(2)), ("d-3", Some(1)), ("o-0", Some(0))])
    );
    assert_eq!(
        output.labels(),
        labels(&[(0, "o:", 1), (1, "d:", 4), (2, "d:", 2)])
    );
    // The beads stay in their original order.
    assert_eq!(
        output.threads(),
        [("d".to_owned(), vec![2, 1]), ("o".to_owned(), vec![0])]
    );
    assert_eq!(output.tagged(), Some(vec![2, 1]));
    // The group of the base document stays, although page 0 is gone.
    assert_eq!(output.groups(), ["d", "o"]);
}

#[test]
fn removes_pages_and_their_document_data() {
    let data = pdf("r", 3);
    let out = remove_pages(&data, &[index(1)], None, &WriteOptions::default()).unwrap();
    let output = Output::new(&out);
    assert_eq!(output.outline(), top(&[("r-0", Some(0)), ("r-2", Some(1))]));
    assert_eq!(output.labels(), labels(&[(0, "r:", 1), (1, "r:", 3)]));
    assert_eq!(output.threads(), [("r".to_owned(), vec![0, 1])]);
    assert_eq!(output.tagged(), Some(vec![0, 1]));
}

#[test]
fn splits_with_and_without_the_document_data() {
    let data = pdf("s", 3);
    for document_data in [false, true] {
        let options = SplitOptions {
            document_data,
            ..SplitOptions::default()
        };
        let outputs = split_pdf(&data, None, &options).unwrap();
        let second = Output::new(&outputs[1]);
        assert_eq!(second.outline(), top(&[("s-1", Some(0))]));
        assert_eq!(second.labels(), labels(&[(0, "s:", 2)]));
        assert_eq!(second.threads(), [("s".to_owned(), vec![0])]);
        assert_eq!(second.tagged(), document_data.then(|| vec![0]));
        // The page of the group is not in the second file; only the base
        // document keeps it.
        let groups: Vec<String> = if document_data {
            vec!["s".to_owned()]
        } else {
            Vec::new()
        };
        assert_eq!(second.groups(), groups);
        assert_eq!(Output::new(&outputs[0]).groups(), ["s"]);
    }
}

#[test]
fn turns_off_outlines_and_labels() {
    let data = pdf("t", 2);
    let options = CopyOptions {
        outlines: false,
        page_labels: false,
        ..CopyOptions::default()
    };
    let out = select_pages(&data, &[index(0), index(1)], None, &options).unwrap();
    let output = Output::new(&out);
    assert!(output.outline().is_empty());
    assert_eq!(output.labels(), None);
    // The other data stays.
    assert_eq!(output.threads(), [("t".to_owned(), vec![0, 1])]);
    assert_eq!(output.tagged(), Some(vec![0, 1]));
}

#[test]
fn is_deterministic() {
    let (a, b) = (pdf("a", 3), pdf("b", 2));
    let parts = [
        Part {
            outline: Some("A".to_owned()),
            ..part(0, vec![index(2), index(0), index(2)])
        },
        whole(1),
        Part {
            separate: true,
            ..whole(0)
        },
    ];
    for base in [None, Some(0), Some(1)] {
        let first = merge(&[&a, &b], &parts, base);
        assert_eq!(merge(&[&a, &b], &parts, base), first);
        Output::new(&first);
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
