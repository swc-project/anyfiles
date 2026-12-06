//! Tests of the interactive form fields of copied pages through the public
//! API (§5 "Form fields", "Calculation order", "Field trees", "Field name
//! conflicts", and "XFA forms" in the design).

use anyformat_pdf::{
    CopyOptions, FormFields, MergeOptions, PageAngles, Part, RotateMode, SelectionItem, SplitBy,
    SplitOptions, WriteOptions, merge_pdfs, remove_pages, rotate_pages, select_pages, split_pdf,
};
use lopdf::xref::XrefType;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

/// Saves a document with a classic cross-reference table.
fn save(mut doc: Document) -> Vec<u8> {
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

/// Adds a page tree with `count` pages to `doc`, and returns the root and
/// the pages.
fn pages(doc: &mut Document, count: usize) -> (ObjectId, Vec<ObjectId>) {
    let root = doc.new_object_id();
    let ids: Vec<ObjectId> = (0..count)
        .map(|i| {
            let content = doc.add_object(Stream::new(
                dictionary! {},
                format!("(p{i}) Tj").into_bytes(),
            ));
            doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => root,
                "Contents" => content,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            })
        })
        .collect();
    doc.objects.insert(
        root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => ids.iter().map(|&id| id.into()).collect::<Vec<Object>>(),
            "Count" => count as i64,
        }),
    );
    (root, ids)
}

/// Adds `annot` to the `/Annots` of `page`.
fn annotate(doc: &mut Document, page: ObjectId, annot: ObjectId) {
    let page = doc.get_dictionary_mut(page).unwrap();
    match page.get_mut(b"Annots") {
        Ok(Object::Array(annots)) => annots.push(annot.into()),
        _ => page.set("Annots", vec![Object::Reference(annot)]),
    }
}

/// A widget annotation on `page` with the entries of `entries`.
fn widget(doc: &mut Document, page: ObjectId, mut entries: Dictionary) -> ObjectId {
    entries.set("Type", "Annot");
    entries.set("Subtype", "Widget");
    entries.set("P", page);
    entries.set("Rect", vec![0.into(), 0.into(), 100.into(), 20.into()]);
    let id = doc.add_object(entries);
    annotate(doc, page, id);
    id
}

/// A filled form with two pages, as a form tool writes it:
///
/// - page 0: the text field `name` (its own widget) and the first widget
///   of the check box `agree`;
/// - page 1: the second widget of `agree`, and `address.city`;
/// - `total` has no widget and calculates; `/CO` is `total`, `name`.
///
/// `/DR` has `/Helv` with the base font `font`, and `/DA` uses it.
fn filled(name: &str, font: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let (root, ids) = pages(&mut doc, 2);
    let helv = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => font,
    });
    let name_field = widget(
        &mut doc,
        ids[0],
        dictionary! {
            "FT" => "Tx",
            "T" => Object::string_literal("name"),
            "V" => Object::string_literal(name),
        },
    );
    let agree = doc.new_object_id();
    let on = widget(
        &mut doc,
        ids[0],
        dictionary! { "Parent" => agree, "AS" => "Yes" },
    );
    let off = widget(
        &mut doc,
        ids[1],
        dictionary! { "Parent" => agree, "AS" => "Yes" },
    );
    doc.objects.insert(
        agree,
        Object::Dictionary(dictionary! {
            "FT" => "Btn",
            "T" => Object::string_literal("agree"),
            "V" => "Yes",
            "Kids" => vec![on.into(), off.into()],
        }),
    );
    let address = doc.new_object_id();
    let city = widget(
        &mut doc,
        ids[1],
        dictionary! {
            "FT" => "Tx",
            "Parent" => address,
            "T" => Object::string_literal("city"),
            "V" => Object::string_literal(format!("{name} city")),
            "DA" => Object::string_literal("/Helv 9 Tf 0 g"),
        },
    );
    doc.objects.insert(
        address,
        Object::Dictionary(dictionary! {
            "T" => Object::string_literal("address"),
            "Kids" => vec![city.into()],
        }),
    );
    let total = doc.add_object(dictionary! {
        "FT" => "Tx",
        "T" => Object::string_literal("total"),
        "AA" => dictionary! {
            "C" => dictionary! { "S" => "JavaScript", "JS" => Object::string_literal("1") },
        },
    });
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "AcroForm" => dictionary! {
            "Fields" => vec![name_field.into(), agree.into(), address.into(), total.into()],
            "CO" => vec![total.into(), name_field.into()],
            "DA" => Object::string_literal("/Helv 0 Tf 0 g"),
            "DR" => dictionary! { "Font" => dictionary! { "Helv" => helv } },
            "SigFlags" => 1,
        },
    });
    doc.trailer.set("Root", catalog);
    save(doc)
}

/// A file with two pages and a flat radio-button group `size`, as LaTeX
/// hyperref writes it: one top-level widget for each choice, two on page 0
/// and one on page 1, with the third one on.
fn hyperref() -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let (root, ids) = pages(&mut doc, 2);
    let mut fields = Vec::new();
    for (page, state) in [(0, "Off"), (0, "Off"), (1, "large")] {
        let id = widget(
            &mut doc,
            ids[page],
            dictionary! {
                "FT" => "Btn",
                "Ff" => 49152,
                "T" => Object::string_literal("size"),
                "AS" => state,
                "DA" => Object::string_literal("/ZaDb 0 Tf 0 g"),
            },
        );
        fields.push(Object::Reference(id));
    }
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "AcroForm" => dictionary! { "Fields" => fields },
    });
    doc.trailer.set("Root", catalog);
    save(doc)
}

/// A terminal field of an output: its full name, its value, and the output
/// page index of each widget.
type Terminal = (String, Option<Object>, Vec<usize>);

/// The output document and its pages.
struct Output {
    doc: Document,
    pages: Vec<ObjectId>,
}

impl Output {
    fn new(data: &[u8]) -> Self {
        let doc = Document::load_mem(data).unwrap();
        let pages = doc.get_pages().into_values().collect();
        Self { doc, pages }
    }

    fn deref<'a>(&'a self, object: &'a Object) -> &'a Object {
        self.doc.dereference(object).unwrap().1
    }

    fn form(&self) -> Option<&Dictionary> {
        let catalog = self.doc.catalog().unwrap();
        let form = catalog.get(b"AcroForm").ok()?;
        Some(self.deref(form).as_dict().unwrap())
    }

    /// The output page index of a widget.
    fn page_of(&self, widget: ObjectId) -> usize {
        self.pages
            .iter()
            .position(|&page| {
                let page = self.doc.get_dictionary(page).unwrap();
                page.get(b"Annots").is_ok_and(|annots| {
                    self.deref(annots)
                        .as_array()
                        .unwrap()
                        .contains(&Object::Reference(widget))
                })
            })
            .unwrap()
    }

    /// The terminal fields of the form, in the order of the tree. Checks
    /// the `/Parent` of each node.
    fn terminals(&self) -> Vec<Terminal> {
        let Some(form) = self.form() else {
            return Vec::new();
        };
        let fields = self.deref(form.get(b"Fields").unwrap()).as_array().unwrap();
        let mut stack: Vec<(ObjectId, Option<ObjectId>, String)> = fields
            .iter()
            .rev()
            .map(|field| (field.as_reference().unwrap(), None, String::new()))
            .collect();
        let mut out = Vec::new();
        while let Some((id, parent, prefix)) = stack.pop() {
            let dict = self.doc.get_dictionary(id).unwrap();
            assert_eq!(
                dict.get(b"Parent").ok().map(|p| p.as_reference().unwrap()),
                parent
            );
            let name = match dict.get(b"T") {
                Ok(title) => {
                    let title = String::from_utf8_lossy(title.as_str().unwrap()).into_owned();
                    if prefix.is_empty() {
                        title
                    } else {
                        format!("{prefix}.{title}")
                    }
                }
                Err(_) => prefix,
            };
            let is_widget = |dict: &Dictionary| {
                dict.get(b"Subtype").ok() == Some(&Object::Name(b"Widget".to_vec()))
            };
            let mut widgets = Vec::new();
            if is_widget(dict) {
                widgets.push(self.page_of(id));
            }
            let mut kids = Vec::new();
            if let Ok(items) = dict.get(b"Kids") {
                for kid in self.deref(items).as_array().unwrap() {
                    let kid = kid.as_reference().unwrap();
                    let kid_dict = self.doc.get_dictionary(kid).unwrap();
                    if is_widget(kid_dict) && !kid_dict.has(b"T") {
                        assert_eq!(kid_dict.get(b"Parent").unwrap(), &Object::Reference(id));
                        widgets.push(self.page_of(kid));
                    } else {
                        kids.push((kid, Some(id), name.clone()));
                    }
                }
            }
            if kids.is_empty() {
                let value = dict.get(b"V").ok().map(|v| self.deref(v).clone());
                out.push((name, value, widgets));
            }
            stack.extend(kids.into_iter().rev());
        }
        out
    }

    /// The names of the terminal fields.
    fn names(&self) -> Vec<String> {
        self.terminals()
            .into_iter()
            .map(|(name, ..)| name)
            .collect()
    }

    /// The `/T` of each field of `/CO`.
    fn calculation_order(&self) -> Option<Vec<String>> {
        let order = self.form()?.get(b"CO").ok()?;
        let order = self.deref(order).as_array().unwrap();
        Some(
            order
                .iter()
                .map(|item| {
                    let dict = self.deref(item).as_dict().unwrap();
                    String::from_utf8_lossy(dict.get(b"T").unwrap().as_str().unwrap()).into_owned()
                })
                .collect(),
        )
    }
}

fn text(value: &str) -> Option<Object> {
    Some(Object::string_literal(value))
}

fn name(value: &str) -> Option<Object> {
    Some(Object::Name(value.as_bytes().to_vec()))
}

fn terminal(name: &str, value: Option<Object>, pages: &[usize]) -> Terminal {
    (name.to_owned(), value, pages.to_vec())
}

fn index(i: i64) -> SelectionItem {
    SelectionItem::Index(i)
}

fn part(source: usize, pages: &[i64]) -> Part {
    Part {
        source,
        pages: Some(pages.iter().map(|&i| index(i)).collect()),
        ..Part::default()
    }
}

fn merge(sources: &[&[u8]], parts: &[Part], base: Option<i64>, form_fields: FormFields) -> Vec<u8> {
    let options = MergeOptions {
        base,
        copy: CopyOptions {
            form_fields,
            ..CopyOptions::default()
        },
    };
    merge_pdfs(sources, parts, &options).unwrap()
}

fn select(data: &[u8], pages: &[i64]) -> Vec<u8> {
    let pages: Vec<_> = pages.iter().map(|&i| index(i)).collect();
    select_pages(data, &pages, None, &CopyOptions::default()).unwrap()
}

#[test]
fn merges_two_filled_forms() {
    let ann = filled("Ann", "Helvetica");
    let bob = filled("Bob", "Helvetica");
    let parts = [part(0, &[0, 1]), part(1, &[0, 1])];
    let output = Output::new(&merge(&[&ann, &bob], &parts, None, FormFields::Rename));
    // Each copy keeps its values; the later fields are renamed.
    assert_eq!(
        output.terminals(),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("agree", name("Yes"), &[0, 1]),
            terminal("address.city", text("Ann city"), &[1]),
            terminal("name_2", text("Bob"), &[2]),
            terminal("agree_2", name("Yes"), &[2, 3]),
            terminal("address_2.city", text("Bob city"), &[3]),
        ]
    );
    // The fields without widgets are not copied without a base document,
    // so `/CO` has only `name`, once for each copy.
    assert_eq!(
        output.calculation_order(),
        Some(vec!["name".to_owned(), "name_2".to_owned()])
    );
    // The same font is shared, and there is no form setting.
    let form = output.form().unwrap();
    let dr = output.deref(form.get(b"DR").unwrap()).as_dict().unwrap();
    let fonts = output.deref(dr.get(b"Font").unwrap()).as_dict().unwrap();
    assert_eq!(fonts.len(), 1);
    assert!(!form.has(b"SigFlags"));

    // With 'join', the fields of the second file become widgets of the
    // fields of the first, which keep their values.
    let output = Output::new(&merge(&[&ann, &bob], &parts, None, FormFields::Join));
    assert_eq!(
        output.terminals(),
        [
            terminal("name", text("Ann"), &[0, 2]),
            terminal("agree", name("Yes"), &[0, 1, 2, 3]),
            terminal("address.city", text("Ann city"), &[1, 3]),
        ]
    );
    assert_eq!(output.calculation_order(), Some(vec!["name".to_owned()]));
}

#[test]
fn inserts_a_form_into_a_base_document() {
    let ann = filled("Ann", "Helvetica");
    let bob = filled("Bob", "Courier");
    // Bob's first page after page 0 of Ann's document.
    let parts = [part(0, &[0]), part(1, &[0]), part(0, &[1])];
    let output = Output::new(&merge(&[&ann, &bob], &parts, Some(0), FormFields::Rename));
    assert_eq!(
        output.terminals(),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("agree", name("Yes"), &[0, 2]),
            terminal("address.city", text("Ann city"), &[2]),
            terminal("total", None, &[]),
            terminal("name_2", text("Bob"), &[1]),
            terminal("agree_2", name("Yes"), &[1]),
        ]
    );
    // The base form keeps its settings and calculation order; the inserted
    // `name_2` follows.
    let form = output.form().unwrap();
    assert_eq!(form.get(b"SigFlags").unwrap(), &Object::Integer(1));
    assert_eq!(
        output.calculation_order(),
        Some(vec![
            "total".to_owned(),
            "name".to_owned(),
            "name_2".to_owned()
        ])
    );
    // Bob's `/Helv` is another font: it is renamed, and Bob's fields use
    // the new name.
    let dr = output.deref(form.get(b"DR").unwrap()).as_dict().unwrap();
    let fonts = output.deref(dr.get(b"Font").unwrap()).as_dict().unwrap();
    let names: Vec<_> = fonts.iter().map(|(name, _)| name.clone()).collect();
    assert_eq!(names, [b"Helv".to_vec(), b"Helv_2".to_vec()]);
    let fields = output
        .deref(form.get(b"Fields").unwrap())
        .as_array()
        .unwrap();
    let bob_name = output.deref(&fields[4]).as_dict().unwrap();
    assert_eq!(
        bob_name.get(b"DA").unwrap().as_str().unwrap(),
        b"/Helv_2 0 Tf 0 g"
    );
}

#[test]
fn removes_the_fields_of_removed_pages() {
    let ann = filled("Ann", "Helvetica");
    let out = remove_pages(&ann, &[index(1)], None, &WriteOptions::default()).unwrap();
    let output = Output::new(&out);
    assert_eq!(
        output.terminals(),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("agree", name("Yes"), &[0]),
            terminal("total", None, &[]),
        ]
    );
    assert_eq!(
        output.calculation_order(),
        Some(vec!["total".to_owned(), "name".to_owned()])
    );
    // No page that is not in the output is written.
    assert_eq!(Document::load_mem(&out).unwrap().get_pages().len(), 1);
    assert!(!out.windows(6).any(|w| w == b"(p1) T"));
}

#[test]
fn duplicates_pages_with_their_fields() {
    let ann = filled("Ann", "Helvetica");
    let output = Output::new(&select(&ann, &[0, 0]));
    assert_eq!(
        output.terminals(),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("agree", name("Yes"), &[0]),
            terminal("total", None, &[]),
            terminal("name_2", text("Ann"), &[1]),
            terminal("agree_2", name("Yes"), &[1]),
        ]
    );
    assert_eq!(
        output.calculation_order(),
        Some(vec![
            "total".to_owned(),
            "name".to_owned(),
            "name_2".to_owned()
        ])
    );
    // Separate parts are separate copies, also with 'join' off.
    let parts = [
        Part {
            separate: true,
            ..part(0, &[1])
        },
        Part {
            separate: true,
            ..part(0, &[1])
        },
    ];
    let output = Output::new(&merge(&[&ann], &parts, None, FormFields::Rename));
    assert_eq!(
        output.names(),
        ["agree", "address.city", "agree_2", "address_2.city"]
    );
    let output = Output::new(&merge(&[&ann], &parts, None, FormFields::Join));
    assert_eq!(output.names(), ["agree", "address.city"]);
}

#[test]
fn joins_flat_radio_button_groups() {
    let data = hyperref();
    let parts = [part(0, &[0, 1]), part(1, &[0, 1])];
    let other = hyperref();
    let output = Output::new(&merge(&[&data, &other], &parts, None, FormFields::Rename));
    assert_eq!(
        output.terminals(),
        [
            terminal("size", name("large"), &[0, 0, 1]),
            terminal("size_2", name("large"), &[2, 2, 3]),
        ]
    );
    // A split keeps the group of each output.
    let options = SplitOptions {
        by: SplitBy::EachPage,
        ..SplitOptions::default()
    };
    let outputs = split_pdf(&data, None, &options).unwrap();
    let first = Output::new(&outputs[0]);
    assert_eq!(
        first.terminals(),
        [terminal("size", name("large"), &[0, 0])]
    );
    let second = Output::new(&outputs[1]);
    assert_eq!(second.terminals(), [terminal("size", name("large"), &[0])]);
    // `select_pages` keeps the flat group of the base document.
    let output = Output::new(&select(&data, &[0, 1]));
    assert_eq!(output.names(), ["size", "size", "size"]);
}

#[test]
fn repairs_damaged_field_trees() {
    // `a` lists itself in `/Kids`, `b` and `c` are each other's parent, and
    // the widget of `c` is not in `/Fields` or any `/Kids`.
    let mut doc = Document::with_version("1.7");
    let (root, ids) = pages(&mut doc, 1);
    let a = doc.new_object_id();
    let b = doc.new_object_id();
    let c = doc.new_object_id();
    let wa = widget(&mut doc, ids[0], dictionary! { "Parent" => a });
    widget(&mut doc, ids[0], dictionary! { "Parent" => c });
    doc.objects.insert(
        a,
        Object::Dictionary(dictionary! {
            "FT" => "Tx", "T" => Object::string_literal("a"),
            "Kids" => vec![a.into(), wa.into()],
        }),
    );
    doc.objects.insert(
        b,
        Object::Dictionary(dictionary! {
            "T" => Object::string_literal("b"), "Parent" => c, "Kids" => vec![c.into()],
        }),
    );
    doc.objects.insert(
        c,
        Object::Dictionary(dictionary! {
            "FT" => "Tx", "T" => Object::string_literal("c"), "Parent" => b,
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "AcroForm" => dictionary! { "Fields" => vec![a.into()] },
    });
    doc.trailer.set("Root", catalog);
    let data = save(doc);
    // `c` is met a second time on the `/Parent` chain of its widget, so it
    // is a top-level field, and `b` is not in the form.
    let output = Output::new(&select(&data, &[0, 0]));
    assert_eq!(output.names(), ["a", "c", "a_2", "c_2"]);
}

#[test]
fn keeps_xfa_when_the_fields_stay() {
    let mut doc = Document::with_version("1.7");
    let (root, ids) = pages(&mut doc, 2);
    let field = widget(
        &mut doc,
        ids[1],
        dictionary! { "FT" => "Tx", "T" => Object::string_literal("x") },
    );
    let xfa = doc.add_object(Stream::new(dictionary! {}, b"<xdp:xdp/>".to_vec()));
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root,
        "AcroForm" => dictionary! { "Fields" => vec![field.into()], "XFA" => xfa },
    });
    doc.trailer.set("Root", catalog);
    let data = save(doc);
    let has_xfa = |out: &[u8]| Output::new(out).form().is_some_and(|form| form.has(b"XFA"));

    let angles = PageAngles::Uniform {
        angle: 90,
        pages: None,
    };
    let rotated = rotate_pages(
        &data,
        &angles,
        RotateMode::Add,
        None,
        &WriteOptions::default(),
    );
    assert!(has_xfa(&rotated.unwrap()));
    assert!(has_xfa(&select(&data, &[1, 0])));
    assert!(!has_xfa(&select(&data, &[1])));
    assert!(!has_xfa(&select(&data, &[0, 1, 1])));
    let out = remove_pages(&data, &[index(0)], None, &WriteOptions::default()).unwrap();
    assert!(!has_xfa(&out));
    let ann = filled("Ann", "Helvetica");
    let parts = [part(0, &[0, 1]), part(1, &[0])];
    assert!(!has_xfa(&merge(
        &[&data, &ann],
        &parts,
        Some(0),
        FormFields::Join
    )));
}

#[test]
fn copies_many_occurrences_of_a_page() {
    // The work stays linear: each copy of the page gets the next free
    // suffix without trying the used ones again.
    let ann = filled("Ann", "Helvetica");
    let pages = vec![0; 10_000];
    let output = Output::new(&select(&ann, &pages));
    let form = output.form().unwrap();
    let fields = output
        .deref(form.get(b"Fields").unwrap())
        .as_array()
        .unwrap();
    // `name`, `agree`, and `total` of the base document, then `name_N` and
    // `agree_N` for each later copy.
    assert_eq!(fields.len(), 3 + 2 * 9_999);
    let last = output.deref(fields.last().unwrap()).as_dict().unwrap();
    assert_eq!(last.get(b"T").unwrap().as_str().unwrap(), b"agree_10000");
    assert_eq!(output.calculation_order().unwrap().len(), 2 + 9_999);
}

#[test]
fn is_deterministic() {
    let ann = filled("Ann", "Helvetica");
    let bob = filled("Bob", "Courier");
    let radio = hyperref();
    let parts = [
        part(2, &[1, 0]),
        part(0, &[1, 0, 1]),
        part(1, &[0]),
        part(2, &[0]),
    ];
    for form_fields in [FormFields::Rename, FormFields::Join] {
        for base in [None, Some(1)] {
            let first = merge(&[&ann, &bob, &radio], &parts, base, form_fields);
            let second = merge(&[&ann, &bob, &radio], &parts, base, form_fields);
            assert_eq!(first, second);
            Output::new(&first).terminals();
        }
    }
}
