use lopdf::Document;

use super::testing::{Output, contains, merge, part, select};
use super::*;
use crate::merge::Part;
use crate::test_pdf::PdfBuilder;

/// Three pages below one node that defines the media box, the rotation
/// 90, and the resources. Page 0 has `/StructParents`, page 1 a crop
/// box, and page 2 `/Rotate 0`. Each page has its own content stream,
/// `(page-N) Tj`. The catalog has a language, viewer preferences with
/// `/PrintPageRange`, and an entry that refers to page 2.
fn three_pages() -> Vec<u8> {
    PdfBuilder::new("1.6")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /Lang (en) /Custom 5 0 R \
             /ViewerPreferences << /PrintPageRange [1 1] /DisplayDocTitle true >> >>",
        )
        .object(
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 \
             /MediaBox [0 0 100 200] /Rotate 90 /Resources 9 0 R >>",
        )
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /StructParents 0 >>",
        )
        .object(
            4,
            "<< /Type /Page /Parent 2 0 R /Contents 7 0 R /CropBox [10 10 90 190] >>",
        )
        .object(
            5,
            "<< /Type /Page /Parent 2 0 R /Contents 8 0 R /Rotate 0 >>",
        )
        .stream(6, "", b"(page-0) Tj")
        .stream(7, "", b"(page-1) Tj")
        .stream(8, "", b"(page-2) Tj")
        .object(9, "<< /ProcSet [/PDF] >>")
        .object(10, "<< /Title (Doc) >>")
        .build("/Root 1 0 R /Info 10 0 R")
}

#[test]
fn selects_reorders_and_repeats_pages() {
    let data = three_pages();
    let out = select(&data, &[2, 0, 2]);
    let output = Output::new(&out);
    assert_eq!(output.pages.len(), 3);
    assert_eq!(output.content(0), b"(page-2) Tj");
    assert_eq!(output.content(1), b"(page-0) Tj");
    assert_eq!(output.content(2), b"(page-2) Tj");
    // Each occurrence is its own page object, and the occurrences share
    // the content stream.
    assert_ne!(output.pages[0], output.pages[2]);
    assert_eq!(
        output.page(0).get(b"Contents").unwrap(),
        output.page(2).get(b"Contents").unwrap()
    );
    // A page that is not in the output is not written, and neither is
    // its content, which no other page uses.
    assert!(!contains(&out, b"(page-1) Tj"));
    assert!(!contains(&out, b"CropBox"));
    let root = output
        .catalog()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let root = output.doc.get_dictionary(root).unwrap();
    assert_eq!(root.get(b"Count").unwrap(), &Object::Integer(3));
}

#[test]
fn writes_inherited_entries_on_each_page() {
    let data = three_pages();
    let out = select(&data, &[0, 1, 2]);
    let output = Output::new(&out);
    for index in 0..3 {
        assert_eq!(
            output.entry(index, b"MediaBox").unwrap(),
            &Object::Array(vec![0.into(), 0.into(), 100.into(), 200.into()])
        );
        assert!(matches!(
            output.entry(index, b"Resources"),
            Some(Object::Dictionary(_))
        ));
    }
    assert_eq!(output.entry(0, b"Rotate"), Some(&Object::Integer(90)));
    assert_eq!(output.entry(2, b"Rotate"), Some(&Object::Integer(0)));
    // The pages read as the source pages.
    let input = crate::read_pdf_info(&data, None).unwrap();
    let copy = crate::read_pdf_info(&out, None).unwrap();
    assert_eq!(input.pages, copy.pages);
    // The resources are shared, and the old nodes are gone.
    assert_eq!(
        output.page(0).get(b"Resources").unwrap(),
        output.page(1).get(b"Resources").unwrap()
    );
    for &page in &output.pages {
        let parent = output.doc.get_dictionary(page).unwrap().get(b"Parent");
        let parent = parent.unwrap().as_reference().unwrap();
        let parent = output.doc.get_dictionary(parent).unwrap();
        assert!(parent.get(b"Rotate").is_err());
    }
}

#[test]
fn rotates_the_pages_of_a_part() {
    let data = three_pages();
    let rotations = |rotate: i64, rotate_mode: RotateMode| -> Vec<u16> {
        let parts = [Part {
            rotate,
            rotate_mode,
            ..part(0, &[0, 1, 2])
        }];
        let out = merge(&[&data], &parts, None);
        let info = crate::read_pdf_info(&out, None).unwrap();
        info.pages.iter().map(|page| page.rotation).collect()
    };
    assert_eq!(rotations(0, RotateMode::Add), [90, 90, 0]);
    assert_eq!(rotations(90, RotateMode::Add), [180, 180, 90]);
    assert_eq!(rotations(-450, RotateMode::Add), [0, 0, 270]);
    assert_eq!(rotations(0, RotateMode::Set), [0, 0, 0]);
    assert_eq!(rotations(270, RotateMode::Set), [270, 270, 270]);
}

#[test]
fn keeps_the_base_document_data() {
    let data = three_pages();
    let out = select(&data, &[0, 1]);
    let output = Output::new(&out);
    let catalog = output.catalog();
    assert_eq!(catalog.get(b"Lang").unwrap().as_str().unwrap(), b"en");
    let info = output.doc.trailer.get(b"Info").unwrap();
    let info = output.deref(info).as_dict().unwrap();
    assert_eq!(info.get(b"Title").unwrap().as_str().unwrap(), b"Doc");
    // The pages changed, so `/PrintPageRange` is gone.
    let preferences = catalog.get(b"ViewerPreferences").unwrap();
    let preferences = output.deref(preferences).as_dict().unwrap();
    assert!(!preferences.has(b"PrintPageRange"));
    assert!(preferences.has(b"DisplayDocTitle"));
    // The reference to page 2, which is not in the output, is null.
    assert_eq!(catalog.get(b"Custom").unwrap(), &Object::Null);
    assert!(!contains(&out, b"(page-2) Tj"));
    // The page from the base document keeps `/StructParents`.
    assert!(output.page(0).has(b"StructParents"));

    // All pages in order: `/PrintPageRange` stays, and `/Custom` refers
    // to the page.
    let out = select(&data, &[0, 1, 2]);
    let output = Output::new(&out);
    let catalog = output.catalog();
    let preferences = catalog.get(b"ViewerPreferences").unwrap();
    assert!(
        output
            .deref(preferences)
            .as_dict()
            .unwrap()
            .has(b"PrintPageRange")
    );
    assert_eq!(
        catalog.get(b"Custom").unwrap(),
        &Object::Reference(output.pages[2])
    );
}

#[test]
fn makes_a_new_document_without_base() {
    let data = three_pages();
    let out = merge(&[&data], &[part(0, &[1, 0])], None);
    let output = Output::new(&out);
    assert!(output.doc.trailer.get(b"Info").is_err());
    let keys: Vec<_> = output
        .catalog()
        .iter()
        .map(|(key, _)| key.clone())
        .collect();
    assert_eq!(keys, [b"Type".to_vec(), b"Pages".to_vec()]);
    assert_eq!(output.content(0), b"(page-1) Tj");
    // The page does not come from a base document.
    assert!(!output.page(1).has(b"StructParents"));
    assert!(!contains(&out, b"(page-2) Tj"));
}

/// One page with a text annotation and its pop-up, a reply to the text
/// annotation, and a direct square annotation.
fn annotated() -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Annots [4 0 R 5 0 R 6 0 R \
             << /Subtype /Square /P 3 0 R >>] >>",
        )
        .object(
            4,
            "<< /Type /Annot /Subtype /Text /P 3 0 R /Popup 5 0 R /StructParent 1 >>",
        )
        .object(
            5,
            "<< /Type /Annot /Subtype /Popup /P 3 0 R /Parent 4 0 R >>",
        )
        .object(6, "<< /Type /Annot /Subtype /Text /P 3 0 R /IRT 4 0 R >>")
        .build("/Root 1 0 R")
}

#[test]
fn copies_annotations_for_each_occurrence() {
    let data = annotated();
    let out = select(&data, &[0, 0]);
    let output = Output::new(&out);
    let annots = |index: usize| -> Vec<ObjectId> {
        output
            .entry(index, b"Annots")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_reference().unwrap())
            .collect()
    };
    let (first, second) = (annots(0), annots(1));
    assert_eq!(first.len(), 4);
    assert_eq!(second.len(), 4);
    for (index, ids) in [first, second].iter().enumerate() {
        let get = |i: usize| output.doc.get_dictionary(ids[i]).unwrap();
        let page = Object::Reference(output.pages[index]);
        for i in 0..4 {
            assert_eq!(get(i).get(b"P").unwrap(), &page);
        }
        assert_eq!(get(0).get(b"Popup").unwrap(), &Object::Reference(ids[1]));
        assert_eq!(get(1).get(b"Parent").unwrap(), &Object::Reference(ids[0]));
        assert_eq!(get(2).get(b"IRT").unwrap(), &Object::Reference(ids[0]));
        // The page comes from the base document; only its first
        // occurrence is in the structure tree.
        assert_eq!(get(0).has(b"StructParent"), index == 0);
    }
    let all: std::collections::HashSet<_> = annots(0).into_iter().chain(annots(1)).collect();
    assert_eq!(all.len(), 8);

    // Without a base document, `/StructParent` goes.
    let out = merge(&[&data], &[part(0, &[0])], None);
    let output = Output::new(&out);
    let annots = output.entry(0, b"Annots").unwrap().as_array().unwrap();
    let text = output.deref(&annots[0]).as_dict().unwrap();
    assert!(!text.has(b"StructParent"));
}

#[test]
fn shares_streams_between_scopes_of_one_source() {
    let data = three_pages();
    let parts = [
        Part {
            separate: true,
            ..part(0, &[0])
        },
        Part {
            separate: true,
            ..part(0, &[0])
        },
        part(0, &[0]),
    ];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    assert_eq!(output.pages.len(), 3);
    let contents = |index: usize| output.page(index).get(b"Contents").unwrap().clone();
    assert_eq!(contents(0), contents(1));
    assert_eq!(contents(0), contents(2));
}

#[test]
fn builds_a_balanced_page_tree() {
    let data = three_pages();
    let pages: Vec<i64> = (0..100).map(|i| i % 3).collect();
    let out = select(&data, &pages);
    let output = Output::new(&out);
    assert_eq!(output.pages.len(), 100);
    let info = crate::read_pdf_info(&out, None).unwrap();
    assert_eq!(info.pages.len(), 100);
    let root = output
        .catalog()
        .get(b"Pages")
        .unwrap()
        .as_reference()
        .unwrap();
    let root = output.doc.get_dictionary(root).unwrap();
    assert_eq!(root.get(b"Count").unwrap(), &Object::Integer(100));
    let kids = root.get(b"Kids").unwrap().as_array().unwrap();
    assert_eq!(kids.len(), 4);
    let mut total = 0;
    for kid in kids {
        let kid = output.deref(kid).as_dict().unwrap();
        let count = kid.get(b"Count").unwrap().as_i64().unwrap();
        assert_eq!(
            kid.get(b"Kids").unwrap().as_array().unwrap().len() as i64,
            count
        );
        total += count;
    }
    assert_eq!(total, 100);
    // lopdf follows the tree too.
    assert_eq!(Document::load_mem(&out).unwrap().get_pages().len(), 100);
}

/// Three pages. Page 0 has a link to page 1, a link with a GoTo action
/// to page 2, a widget with a GoTo action to page 2, a URI link, a
/// remote GoTo link, and a page action to page 2. Page 1 has a link to
/// page 0. The open action shows page 2.
fn linked() -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /OpenAction [5 0 R /Fit] >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Contents 20 0 R \
             /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] \
             /AA << /O << /S /GoTo /D [5 0 R /Fit] >> >> >>",
        )
        .object(4, "<< /Type /Page /Parent 2 0 R /Annots [15 0 R] >>")
        .object(5, "<< /Type /Page /Parent 2 0 R /Contents 21 0 R >>")
        .object(10, "<< /Subtype /Link /Dest [4 0 R /XYZ 0 0 0] >>")
        .object(11, "<< /Subtype /Link /A << /S /GoTo /D [5 0 R /Fit] >> >>")
        .object(
            12,
            "<< /Subtype /Widget /FT /Btn /T (b) /A << /S /GoTo /D [5 0 R /Fit] >> >>",
        )
        .object(
            13,
            "<< /Subtype /Link /A << /S /URI /URI (https://example.com) >> >>",
        )
        .object(
            14,
            "<< /Subtype /Link /A << /S /GoToR /F (other.pdf) /D [0 /Fit] >> >>",
        )
        .object(15, "<< /Subtype /Link /Dest [3 0 R /Fit] >>")
        .stream(20, "", b"(page-0) Tj")
        .stream(21, "", b"(page-2) Tj")
        .build("/Root 1 0 R")
}

/// The annotation dictionaries of a page of the output.
fn annotation_dicts(output: &Output, index: usize) -> Vec<Dictionary> {
    output
        .entry(index, b"Annots")
        .map(|annots| annots.as_array().unwrap().clone())
        .unwrap_or_default()
        .iter()
        .map(|annot| output.deref(annot).as_dict().unwrap().clone())
        .collect()
}

fn subtype(dict: &Dictionary) -> &[u8] {
    dict.get(b"Subtype").unwrap().as_name().unwrap()
}

#[test]
fn maps_links_and_destinations() {
    let data = linked();
    let out = select(&data, &[0, 1, 0]);
    let output = Output::new(&out);
    assert!(!contains(&out, b"(page-2) Tj"));
    // The open action and the page action showed page 2.
    assert!(!output.catalog().has(b"OpenAction"));
    assert!(!output.page(0).has(b"AA"));
    for index in [0, 2] {
        let annots = annotation_dicts(&output, index);
        let subtypes: Vec<_> = annots.iter().map(subtype).collect();
        assert_eq!(subtypes, [b"Link".as_slice(), b"Widget", b"Link", b"Link"]);
        // The link points at page 1 of the output.
        let dest = annots[0].get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0], Object::Reference(output.pages[1]));
        // The widget stays without its action.
        assert!(!annots[1].has(b"A"));
        assert!(annots[1].has(b"T"));
        // URI and remote GoTo actions do not change.
        let uri = output
            .deref(annots[2].get(b"A").unwrap())
            .as_dict()
            .unwrap();
        assert_eq!(uri.get(b"S").unwrap().as_name().unwrap(), b"URI");
        let remote = output
            .deref(annots[3].get(b"A").unwrap())
            .as_dict()
            .unwrap();
        assert_eq!(
            remote.get(b"D").unwrap(),
            &Object::Array(vec![0.into(), "Fit".into()])
        );
    }
    // The link of page 1 points at the first occurrence of page 0.
    let annots = annotation_dicts(&output, 1);
    let dest = annots[0].get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(dest[0], Object::Reference(output.pages[0]));

    // All pages: everything stays.
    let out = select(&data, &[0, 1, 2]);
    let output = Output::new(&out);
    let open = output
        .catalog()
        .get(b"OpenAction")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(open[0], Object::Reference(output.pages[2]));
    assert_eq!(annotation_dicts(&output, 0).len(), 5);
    assert!(output.page(0).has(b"AA"));
}

#[test]
fn maps_links_in_each_scope() {
    let data = linked();
    // The first part is separate and has no page 1, so its link to page
    // 1 goes. The second part has its own pages.
    let parts = [
        Part {
            separate: true,
            ..part(0, &[0])
        },
        part(0, &[0, 1]),
    ];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    let first = annotation_dicts(&output, 0);
    assert_eq!(first.len(), 3);
    assert_eq!(subtype(&first[0]), b"Widget");
    let second = annotation_dicts(&output, 1);
    assert_eq!(second.len(), 4);
    let dest = second[0].get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(dest[0], Object::Reference(output.pages[2]));
    let back = annotation_dicts(&output, 2);
    let dest = back[0].get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(dest[0], Object::Reference(output.pages[1]));

    // Without `separate`, the parts share one scope: the link of the
    // first part points at page 1 of the second part.
    let parts = [part(0, &[0]), part(0, &[1])];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    let first = annotation_dicts(&output, 0);
    assert_eq!(first.len(), 4);
    let dest = first[0].get(b"Dest").unwrap().as_array().unwrap();
    assert_eq!(dest[0], Object::Reference(output.pages[1]));
}

/// Two pages with named destinations: `/intro` (in `/Dests`) points at
/// page 0, `(chap)` (in the name tree) at page 1, and `(\376\377...)`, a
/// UTF-16 name, at page 0. Page 0 has a link to `(chap)`, and a widget
/// with a GoTo action to `/intro`.
fn named() -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /Dests << /intro [3 0 R /Fit] >> \
             /Names << /Dests 6 0 R /JavaScript 7 0 R >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [5 0 R 8 0 R] >>")
        .object(4, "<< /Type /Page /Parent 2 0 R >>")
        .object(5, "<< /Subtype /Link /Dest (chap) >>")
        .object(
            6,
            "<< /Names [(chap) [4 0 R /Fit] <FEFF0041> [3 0 R /Fit]] >>",
        )
        .object(7, "<< /Names [(js) << /S /JavaScript /JS (1) >>] >>")
        .object(
            8,
            "<< /Subtype /Widget /T (w) /A << /S /GoTo /D /intro >> >>",
        )
        .build("/Root 1 0 R")
}

/// The named destinations of an output: the keys of `/Dests`, and the
/// keys and the first item of the destination of the name tree.
type OutputNames = (Vec<Vec<u8>>, Vec<(Vec<u8>, Object)>);

fn names(output: &Output) -> OutputNames {
    let catalog = output.catalog();
    let dests = catalog
        .get(b"Dests")
        .map(|dests| {
            output
                .deref(dests)
                .as_dict()
                .unwrap()
                .iter()
                .map(|(key, _)| key.clone())
                .collect()
        })
        .unwrap_or_default();
    let tree = catalog
        .get(b"Names")
        .ok()
        .and_then(|names| output.deref(names).as_dict().unwrap().get(b"Dests").ok())
        .map(|tree| {
            let tree = output.deref(tree).as_dict().unwrap();
            let items = tree.get(b"Names").unwrap().as_array().unwrap();
            items
                .chunks(2)
                .map(|pair| {
                    let dest = output.deref(&pair[1]).as_array().unwrap();
                    (pair[0].as_str().unwrap().to_vec(), dest[0].clone())
                })
                .collect()
        })
        .unwrap_or_default();
    (dests, tree)
}

#[test]
fn copies_named_destinations() {
    let data = named();
    let out = select(&data, &[1, 0]);
    let output = Output::new(&out);
    let (dests, tree) = names(&output);
    assert_eq!(dests, [b"intro".to_vec()]);
    let page = |index: usize| Object::Reference(output.pages[index]);
    assert_eq!(
        tree,
        [
            (b"chap".to_vec(), page(0)),
            (vec![0xFE, 0xFF, 0, b'A'], page(1)),
        ]
    );
    // The other name trees of the base document stay.
    let catalog_names = output.deref(output.catalog().get(b"Names").unwrap());
    assert!(catalog_names.as_dict().unwrap().has(b"JavaScript"));
    let annots = annotation_dicts(&output, 1);
    assert_eq!(annots.len(), 2);

    // Without page 1, `(chap)` is not copied, and the link to it goes.
    let out = select(&data, &[0]);
    let output = Output::new(&out);
    let (dests, tree) = names(&output);
    assert_eq!(dests, [b"intro".to_vec()]);
    assert_eq!(
        tree,
        [(
            vec![0xFE, 0xFF, 0, b'A'],
            Object::Reference(output.pages[0])
        )]
    );
    let annots = annotation_dicts(&output, 0);
    assert_eq!(annots.len(), 1);
    assert_eq!(subtype(&annots[0]), b"Widget");
    assert!(annots[0].has(b"A"));

    // Without page 0, the widget loses its action to `/intro`.
    let parts = [part(0, &[1]), part(0, &[])];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    let (dests, tree) = names(&output);
    assert!(dests.is_empty());
    assert_eq!(
        tree,
        [(b"chap".to_vec(), Object::Reference(output.pages[0]))]
    );
}

#[test]
fn renames_conflicting_names() {
    let data = named();
    let parts = [
        part(0, &[0, 1]),
        Part {
            separate: true,
            ..part(0, &[1, 0])
        },
    ];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    assert!(!output.catalog().has(b"OpenAction"));
    let (dests, tree) = names(&output);
    assert_eq!(dests, [b"intro".to_vec(), b"intro_2".to_vec()]);
    let page = |index: usize| Object::Reference(output.pages[index]);
    assert_eq!(
        tree,
        [
            (b"chap".to_vec(), page(1)),
            (b"chap_2".to_vec(), page(2)),
            (vec![0xFE, 0xFF, 0, b'A'], page(0)),
            (vec![0xFE, 0xFF, 0, b'A', 0, b'_', 0, b'2'], page(3)),
        ]
    );
    // The links and actions of the separate part use the new names.
    let first = annotation_dicts(&output, 0);
    assert_eq!(first[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap");
    let second = annotation_dicts(&output, 3);
    assert_eq!(second[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap_2");
    let action = output
        .deref(second[1].get(b"A").unwrap())
        .as_dict()
        .unwrap();
    assert_eq!(action.get(b"D").unwrap().as_name().unwrap(), b"intro_2");

    // Another source with the same names: the later source renames.
    let other = named();
    let parts = [part(1, &[0, 1]), part(0, &[0, 1])];
    let out = merge(&[&data, &other], &parts, Some(1));
    let output = Output::new(&out);
    let (dests, _) = names(&output);
    assert_eq!(dests, [b"intro".to_vec(), b"intro_2".to_vec()]);
    // The base document (part 1, source 0) keeps its names.
    let base = annotation_dicts(&output, 2);
    assert_eq!(base[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap");
    let inserted = annotation_dicts(&output, 0);
    assert_eq!(
        inserted[0].get(b"Dest").unwrap().as_str().unwrap(),
        b"chap_2"
    );
}

#[test]
fn renames_the_names_of_many_separate_parts() {
    let data = named();
    let parts: Vec<Part> = (0..300)
        .map(|_| Part {
            separate: true,
            ..part(0, &[0])
        })
        .collect();
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    let (dests, _) = names(&output);
    let mut expected = vec![b"intro".to_vec()];
    expected.extend((2..=300).map(|n| format!("intro_{n}").into_bytes()));
    expected.sort();
    assert_eq!(dests, expected);
}

#[test]
fn is_deterministic() {
    let data = three_pages();
    let other = annotated();
    let parts = [part(0, &[2, 0]), part(1, &[0]), part(0, &[1])];
    let first = merge(&[&data, &other], &parts, Some(0));
    assert_eq!(merge(&[&data, &other], &parts, Some(0)), first);
    assert_eq!(merge(&[&data, &other], &parts, Some(-1)), first);
    let without = merge(&[&data, &other], &parts, None);
    assert_ne!(without, first);
    assert_eq!(merge(&[&data, &other], &parts, None), without);
}
