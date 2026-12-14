use lopdf::{Stream, dictionary};

use super::*;
use crate::ErrorKind;
use crate::test_pdf::PdfBuilder;

/// Parses a file whose objects are `objects` and whose catalog is
/// object 1.
fn document(objects: &[(u32, &str)]) -> Document {
    let mut builder = PdfBuilder::new("1.7");
    for &(number, body) in objects {
        builder = builder.object(number, body);
    }
    Document::load_mem(&builder.build("/Root 1 0 R")).unwrap()
}

/// The object numbers of the pages, and `repaired`.
fn pages(objects: &[(u32, &str)]) -> (Vec<u32>, bool) {
    let tree = walk(&mut document(objects)).unwrap();
    (
        tree.pages.iter().map(|page| page.id.0).collect(),
        tree.repaired,
    )
}

const CATALOG: (u32, &str) = (1, "<< /Type /Catalog /Pages 2 0 R >>");

#[test]
fn walks_a_tree_in_order() {
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 >>"),
            (
                3,
                "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 /Parent 2 0 R >>"
            ),
            (4, "<< /Type /Page /Parent 3 0 R >>"),
            (5, "<< /Type /Page /Parent 3 0 R >>"),
            (6, "<< /Type /Page /Parent 2 0 R >>"),
        ]),
        (vec![4, 5, 6], false)
    );
}

#[test]
fn ignores_count() {
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 7 >>"),
            (3, "<< /Type /Page >>"),
            (4, "<< /Type /Page >>"),
        ]),
        (vec![3, 4], false)
    );
}

#[test]
fn records_inherited_entries() {
    let mut document = document(&[
        CATALOG,
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /MediaBox [0 0 100 100] /Rotate 90 \
             /CropBox [0 0 50 50] /Resources << >> /ArtBox null >>",
        ),
        (
            3,
            "<< /Type /Pages /Kids [4 0 R] /CropBox 9 0 R /BleedBox [1 1 2 2] \
             /TrimBox 8 0 R /ArtBox [0 0 1 1] >>",
        ),
        (4, "<< /Type /Page /MediaBox [0 0 10 10] >>"),
        (5, "<< /Type /Page >>"),
        (9, "[0 0 20 20]"),
    ]);
    let tree = walk(&mut document).unwrap();
    let [deep, shallow] = tree.pages.as_slice() else {
        panic!("{:?}", tree.pages);
    };
    let node = |page: &PageRef, entry| page.inherited.node(entry).map(|id| id.0);
    assert_eq!(node(deep, Inheritable::MediaBox), Some(2));
    assert_eq!(node(deep, Inheritable::CropBox), Some(3));
    assert_eq!(node(deep, Inheritable::BleedBox), Some(3));
    // A reference to a missing object is null, and null is missing.
    assert_eq!(node(deep, Inheritable::TrimBox), None);
    assert_eq!(node(deep, Inheritable::ArtBox), Some(3));
    assert_eq!(node(deep, Inheritable::Rotate), Some(2));
    assert_eq!(node(deep, Inheritable::Resources), Some(2));
    assert_eq!(node(shallow, Inheritable::CropBox), Some(2));
    assert_eq!(node(shallow, Inheritable::ArtBox), None);

    // The page's own value wins; the inherited value is as the file has
    // it.
    let number = |object: &Object| object.as_array().unwrap()[2].as_i64().unwrap();
    assert_eq!(
        number(deep.get(&document, Inheritable::MediaBox).unwrap()),
        10
    );
    assert_eq!(
        number(deep.get(&document, Inheritable::CropBox).unwrap()),
        20
    );
    assert_eq!(
        deep.inherited_value(&document, Inheritable::CropBox),
        Some(&Object::Reference((9, 0)))
    );
    assert_eq!(
        number(
            deep.inherited_value(&document, Inheritable::MediaBox)
                .unwrap()
        ),
        100
    );
    assert_eq!(deep.get(&document, Inheritable::TrimBox), None);
    assert_eq!(shallow.get(&document, Inheritable::ArtBox), None);
}

#[test]
fn walks_a_shared_node_once_for_each_parent() {
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 6 0 R 3 0 R] >>"),
            (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] >>"),
            (4, "<< /Type /Page >>"),
            (5, "<< /Type /Page >>"),
            (6, "<< /Type /Page >>"),
        ]),
        (vec![4, 5, 6, 4, 5], false)
    );
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] >>"),
            (3, "<< /Type /Page >>"),
        ]),
        (vec![3, 3], false)
    );
}

/// The `/Count` of each `/Pages` node and the catalog `/Pages` after
/// [`PageNodes::correct`].
fn corrected(objects: &[(u32, &str)]) -> (Vec<(u32, i64)>, u32) {
    let mut document = document(objects);
    let tree = walk(&mut document).unwrap();
    tree.nodes.correct(&mut document);
    let counts = tree
        .nodes
        .counts
        .iter()
        .map(|&(id, _)| {
            let node = document.get_dictionary(id).unwrap();
            (id.0, node.get(b"Count").unwrap().as_i64().unwrap())
        })
        .collect();
    let catalog = document.catalog().unwrap();
    (
        counts,
        catalog.get(b"Pages").unwrap().as_reference().unwrap().0,
    )
}

#[test]
fn corrects_counts() {
    // Wrong, missing, and indirect counts, and a node with no kids.
    assert_eq!(
        corrected(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 6 0 R 7 0 R] /Count 1 >>"),
            (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 9 0 R >>"),
            (4, "<< /Type /Page >>"),
            (5, "<< /Type /Page >>"),
            (6, "<< /Type /Page >>"),
            (7, "<< /Type /Pages /Kids [] >>"),
            (9, "7"),
        ]),
        (vec![(3, 2), (7, 0), (2, 3)], 2)
    );
    // A shared node counts its own pages; its parent counts each visit.
    assert_eq!(
        corrected(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>"),
            (3, "<< /Type /Pages /Kids [4 0 R] /Count 1 >>"),
            (4, "<< /Type /Page >>"),
        ]),
        (vec![(3, 1), (2, 2)], 2)
    );
}

#[test]
fn corrects_the_root() {
    // The catalog points at a page of the tree: the walk climbs to the
    // top node.
    let objects = [
        (1, "<< /Type /Catalog /Pages 5 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] >>"),
        (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Parent 2 0 R >>"),
        (4, "<< /Type /Page /Parent 3 0 R >>"),
        (5, "<< /Type /Page /Parent 3 0 R >>"),
        (6, "<< /Type /Page /Parent 2 0 R >>"),
    ];
    assert_eq!(corrected(&objects), (vec![(3, 2), (2, 3)], 2));
    // A root that is a page stays.
    assert_eq!(corrected(&[CATALOG, (2, "<< /Type /Page >>")]), (vec![], 2));
    // No page tree: nothing changes.
    let mut document = document(&[(1, "<< /Type /Catalog >>")]);
    let tree = walk(&mut document).unwrap();
    tree.nodes.correct(&mut document);
    assert!(!document.catalog().unwrap().has(b"Pages"));
}

#[test]
fn skips_cycles() {
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 2 0 R] >>"),
            (3, "<< /Type /Pages /Kids [4 0 R 3 0 R 2 0 R 5 0 R] >>"),
            (4, "<< /Type /Page >>"),
            (5, "<< /Type /Page >>"),
        ]),
        (vec![4, 5], true)
    );
}

#[test]
fn skips_invalid_kids() {
    for kid in ["null", "99 0 R", "7", "(text)", "6 0 R", "[3 0 R]"] {
        assert_eq!(
            pages(&[
                CATALOG,
                (2, &format!("<< /Type /Pages /Kids [3 0 R {kid} 4 0 R] >>")),
                (3, "<< /Type /Page >>"),
                (4, "<< /Type /Page >>"),
                (6, "<< /Length 0 >> stream\n\nendstream"),
            ]),
            (vec![3, 4], true),
            "{kid}"
        );
    }
}

#[test]
fn decides_nodes_by_kids() {
    // An empty dictionary is a page.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R] >>"),
            (3, "<< >>")
        ]),
        (vec![3], false)
    );
    // `/Kids` makes a node, also with `/Type /Page`.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R] >>"),
            (3, "<< /Type /Page /Kids [4 0 R] >>"),
            (4, "<< /Type /Page >>"),
        ]),
        (vec![4], true)
    );
    // A `/Kids` that is not an array makes a node with no kids.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] >>"),
            (3, "<< /Type /Pages /Kids 5 >>"),
            (4, "<< /Type /Page >>"),
        ]),
        (vec![4], true)
    );
    // `/Type /Pages` without `/Kids` is a node with no kids.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] >>"),
            (3, "<< /Type /Pages >>"),
            (4, "<< /Type /Page >>"),
        ]),
        (vec![4], true)
    );
    // A null `/Kids` is no `/Kids`.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R] >>"),
            (3, "<< /Type /Page /Kids null >>"),
        ]),
        (vec![3], false)
    );
    // Another `/Type` on a page.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids [3 0 R] >>"),
            (3, "<< /Type /Template >>"),
        ]),
        (vec![3], true)
    );
    // `/Kids` in another object.
    assert_eq!(
        pages(&[
            CATALOG,
            (2, "<< /Type /Pages /Kids 5 0 R >>"),
            (3, "<< /Type /Page >>"),
            (5, "[3 0 R 3 0 R]"),
        ]),
        (vec![3, 3], false)
    );
}

#[test]
fn reads_roots_without_kids() {
    assert_eq!(
        pages(&[CATALOG, (2, "<< /Type /Pages /Kids [] /Count 0 >>")]),
        (vec![], false)
    );
    assert_eq!(
        pages(&[CATALOG, (2, "<< /Type /Pages /Count 0 >>")]),
        (vec![], true)
    );
    assert_eq!(pages(&[(1, "<< /Type /Catalog >>")]), (vec![], true));
    assert_eq!(
        pages(&[(1, "<< /Type /Catalog /Pages 2 0 R >>")]),
        (vec![], true)
    );
}

#[test]
fn reads_a_root_that_is_a_page() {
    assert_eq!(
        pages(&[CATALOG, (2, "<< /Type /Page /MediaBox [0 0 1 1] >>")]),
        (vec![2], true)
    );
    // A `/Parent` that is the catalog, null, or missing ends the climb.
    for parent in ["1 0 R", "null", "9 0 R"] {
        assert_eq!(
            pages(&[CATALOG, (2, &format!("<< /Type /Page /Parent {parent} >>"))]),
            (vec![2], true),
            "{parent}"
        );
    }
}

#[test]
fn climbs_parents_from_the_catalog() {
    let objects = [
        (1, "<< /Type /Catalog /Pages 5 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] >>"),
        (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Parent 2 0 R >>"),
        (4, "<< /Type /Page /Parent 3 0 R >>"),
        (5, "<< /Type /Page /Parent 3 0 R >>"),
        (6, "<< /Type /Page /Parent 2 0 R >>"),
    ];
    assert_eq!(pages(&objects), (vec![4, 5, 6], true));
    let mut inner = objects;
    inner[0] = (1, "<< /Type /Catalog /Pages 3 0 R >>");
    assert_eq!(pages(&inner), (vec![4, 5, 6], true));

    // A cycle of `/Parent` entries ends the climb.
    assert_eq!(
        pages(&[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [4 0 R] /Parent 3 0 R >>"),
            (3, "<< /Type /Pages /Kids [5 0 R] /Parent 2 0 R >>"),
            (4, "<< /Type /Page >>"),
            (5, "<< /Type /Page >>"),
        ]),
        (vec![5], true)
    );
}

#[test]
fn makes_direct_dictionaries_indirect() {
    let mut document = document(&[
        (
            1,
            "<< /Type /Catalog /Pages << /Type /Pages /Kids [3 0 R] >> >>",
        ),
        (3, "<< /Type /Pages /Kids 5 0 R >>"),
        (4, "<< /Type /Page >>"),
        (5, "[<< /Type /Page /Rotate 90 >> 4 0 R]"),
    ]);
    let tree = walk(&mut document).unwrap();
    // The direct `/Pages` dictionary of the catalog is a repair.
    assert!(tree.repaired);
    let [first, second] = tree.pages.as_slice() else {
        panic!("{:?}", tree.pages);
    };
    assert_eq!(second.id, (4, 0));
    let page = document.get_dictionary(first.id).unwrap();
    assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
    let kids = document.get_object((5, 0)).unwrap().as_array().unwrap();
    assert_eq!(kids[0], Object::Reference(first.id));
    let catalog = document.get_dictionary((1, 0)).unwrap();
    assert!(matches!(catalog.get(b"Pages"), Ok(Object::Reference(_))));

    // A direct dictionary in a `/Kids` array of a node dictionary.
    let mut document = document_with_direct_kid();
    let tree = walk(&mut document).unwrap();
    let kids = document
        .get_dictionary((2, 0))
        .unwrap()
        .get(b"Kids")
        .unwrap();
    assert_eq!(
        kids.as_array().unwrap()[0],
        Object::Reference(tree.pages[0].id)
    );
}

#[test]
fn reports_a_direct_pages_dictionary_as_repaired() {
    let (ids, repaired) = pages(&[
        (
            1,
            "<< /Type /Catalog /Pages << /Type /Pages /Kids [2 0 R] /Count 1 >> >>",
        ),
        (2, "<< /Type /Page >>"),
    ]);
    assert_eq!(ids, vec![2]);
    assert!(repaired);

    // The same tree with an indirect `/Pages` entry is not repaired.
    let (ids, repaired) = pages(&[
        CATALOG,
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, "<< /Type /Page >>"),
    ]);
    assert_eq!(ids, vec![3]);
    assert!(!repaired);
}

fn document_with_direct_kid() -> Document {
    document(&[CATALOG, (2, "<< /Type /Pages /Kids [<< /Type /Page >>] >>")])
}

/// A document whose page tree `nodes` builds; `nodes` gets the document
/// and returns the id of the root.
fn generated(nodes: impl FnOnce(&mut Document) -> ObjectId) -> Document {
    let mut document = Document::with_version("1.7");
    let root = nodes(&mut document);
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
    document.trailer.set("Root", catalog);
    document
}

/// A chain of `depth` nodes with one page at the end.
fn chain(depth: usize) -> Document {
    generated(|document| {
        let mut child = document.add_object(dictionary! { "Type" => "Page" });
        for _ in 0..depth {
            child = document.add_object(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![child.into()],
            });
        }
        child
    })
}

/// `levels` nodes, each with two references to the node below; the
/// lowest node has `kids` as its kids.
fn doubling(levels: usize, kids: Vec<Object>) -> Document {
    generated(|document| {
        let mut node = document.add_object(dictionary! { "Type" => "Pages", "Kids" => kids });
        for _ in 0..levels {
            node = document.add_object(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![node.into(), node.into()],
            });
        }
        node
    })
}

fn error(mut document: Document) -> Error {
    walk(&mut document).unwrap_err()
}

#[test]
fn limits_the_depth() {
    // 1023 nodes and a page: 1024 levels.
    assert_eq!(walk(&mut chain(1023)).unwrap().pages.len(), 1);
    let error = error(chain(1024));
    assert_eq!(error.kind(), &ErrorKind::Parse);
    assert!(error.message().contains("1024 levels"), "{error}");
}

/// `levels` doubling nodes over a node with 16 pages, and `extra` more
/// pages next to them.
fn many_pages(levels: usize, extra: usize) -> Document {
    generated(|document| {
        let page = document.add_object(dictionary! { "Type" => "Page" });
        let mut node = document.add_object(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page); 16],
        });
        for _ in 0..levels {
            node = document.add_object(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![node.into(), node.into()],
            });
        }
        let mut kids = vec![Object::Reference(node)];
        kids.extend(std::iter::repeat_n(Object::Reference(page), extra));
        document.add_object(dictionary! { "Type" => "Pages", "Kids" => kids })
    })
}

#[test]
fn limits_the_pages() {
    // 16 pages times 2^16: 2^20 pages.
    assert_eq!(walk(&mut many_pages(16, 0)).unwrap().pages.len(), MAX_PAGES);
    let error = error(many_pages(16, 1));
    assert!(error.message().contains("pages"), "{error}");
}

#[test]
fn limits_the_nodes() {
    // 2^21 - 1 node visits and no pages.
    let error = error(doubling(20, vec![]));
    assert!(error.message().contains("/Pages nodes"), "{error}");
}

#[test]
fn limits_invalid_kids() {
    // 2^17 visits of a node with 64 null kids.
    let error = error(doubling(17, vec![Object::Null; 64]));
    assert!(error.message().contains("/Kids"), "{error}");
}

#[test]
fn rejects_a_file_without_a_catalog() {
    let mut document = Document::with_version("1.7");
    assert_eq!(walk(&mut document).unwrap_err().kind(), &ErrorKind::Parse);
    let stream = document.add_object(Stream::new(dictionary! {}, vec![]));
    document.trailer.set("Root", stream);
    assert_eq!(walk(&mut document).unwrap_err().kind(), &ErrorKind::Parse);
}
