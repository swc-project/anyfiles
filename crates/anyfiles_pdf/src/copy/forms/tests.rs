use lopdf::{Document, Object, ObjectId};

use super::super::testing::{Output, merge, part, select};
use crate::merge::{CopyOptions, FormFields, MergeOptions, Part, merge_pdfs};
use crate::test_pdf::PdfBuilder;

/// A terminal field of an output: its full name, its value, and the
/// output page index of each of its widgets.
#[derive(Debug, PartialEq)]
pub(crate) struct Terminal {
    pub(crate) name: String,
    pub(crate) value: Option<Object>,
    pub(crate) pages: Vec<usize>,
}

pub(crate) fn terminal(name: &str, value: Option<Object>, pages: &[usize]) -> Terminal {
    Terminal {
        name: name.to_owned(),
        value,
        pages: pages.to_vec(),
    }
}

/// The output page index of a widget. Checks that the page lists the
/// widget and that its `/P` is the page.
fn widget_page(output: &Output, widget: ObjectId) -> usize {
    let page = (0..output.pages.len())
        .find(|&index| {
            output.entry(index, b"Annots").is_some_and(|annots| {
                annots
                    .as_array()
                    .unwrap()
                    .contains(&Object::Reference(widget))
            })
        })
        .unwrap_or_else(|| panic!("the widget {widget:?} is on no page"));
    let dict = output.doc.get_dictionary(widget).unwrap();
    if let Ok(p) = dict.get(b"P") {
        assert_eq!(p, &Object::Reference(output.pages[page]));
    }
    page
}

/// The terminal fields of the output form, in the order of the tree.
/// Checks that each kid has its parent as `/Parent`.
pub(crate) fn terminals(output: &Output) -> Vec<Terminal> {
    let doc = &output.doc;
    let Some(form) = output.catalog_entry(b"AcroForm") else {
        return Vec::new();
    };
    let fields = form.as_dict().unwrap().get(b"Fields").unwrap();
    let mut out = Vec::new();
    let mut stack: Vec<(ObjectId, Option<ObjectId>, String)> = output
        .deref(fields)
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|field| (field.as_reference().unwrap(), None, String::new()))
        .collect();
    while let Some((id, parent, prefix)) = stack.pop() {
        let dict = doc.get_dictionary(id).unwrap();
        assert_eq!(
            dict.get(b"Parent").ok().map(|p| p.as_reference().unwrap()),
            parent
        );
        let title = dict
            .get(b"T")
            .ok()
            .map(|t| lopdf::decode_text_string(t).unwrap());
        let name = match (prefix.is_empty(), title) {
            (_, None) => prefix.clone(),
            (true, Some(title)) => title,
            (false, Some(title)) => format!("{prefix}.{title}"),
        };
        let kids: Vec<ObjectId> = dict
            .get(b"Kids")
            .map(|kids| {
                output
                    .deref(kids)
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|kid| kid.as_reference().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        let is_widget = |id: ObjectId| {
            let dict = doc.get_dictionary(id).unwrap();
            dict.get(b"Subtype").ok() == Some(&Object::Name(b"Widget".to_vec()))
        };
        let mut widgets = Vec::new();
        if is_widget(id) {
            widgets.push(widget_page(output, id));
        }
        let mut fields = Vec::new();
        for &kid in &kids {
            let kid_dict = doc.get_dictionary(kid).unwrap();
            if is_widget(kid) && !kid_dict.has(b"T") {
                assert_eq!(kid_dict.get(b"Parent").unwrap(), &Object::Reference(id));
                widgets.push(widget_page(output, kid));
            } else {
                fields.push((kid, Some(id), name.clone()));
            }
        }
        if fields.is_empty() {
            let value = dict.get(b"V").ok().map(|v| output.deref(v).clone());
            out.push(Terminal {
                name,
                value,
                pages: widgets,
            });
        }
        stack.extend(fields.into_iter().rev());
    }
    out
}

/// The output `/AcroForm`.
pub(crate) fn acroform(output: &Output) -> &lopdf::Dictionary {
    output
        .catalog_entry(b"AcroForm")
        .unwrap()
        .as_dict()
        .unwrap()
}

pub(crate) fn text(value: &str) -> Option<Object> {
    Some(Object::string_literal(value))
}

pub(crate) fn name(value: &str) -> Option<Object> {
    Some(Object::Name(value.as_bytes().to_vec()))
}

/// A form with two pages. Page 0 has the text field `name`, which is
/// its own widget, and the first widget of the check box `check`. Page
/// 1 has the second widget of `check`, and the field `group.a`. The
/// field `hidden` has no widget. `group.a` has an action that shows
/// page 0.
pub(crate) fn form() -> Vec<u8> {
    form_named("(name)", "(group)", "(a)")
}

/// [`form`] with other strings for the names `name`, `group`, and `a`.
fn form_named(name: &str, group: &str, a: &str) -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << \
             /Fields [10 0 R 11 0 R 14 0 R 16 0 R] /SigFlags 3 >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 12 0 R] >>")
        .object(4, "<< /Type /Page /Parent 2 0 R /Annots [13 0 R 15 0 R] >>")
        .object(
            10,
            &format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T {name} /V (Ann) /P 3 0 R \
                 /Rect [0 0 10 10] >>"
            ),
        )
        .object(
            11,
            "<< /FT /Btn /T (check) /V /Yes /Kids [12 0 R 13 0 R] >>",
        )
        .object(
            12,
            "<< /Type /Annot /Subtype /Widget /Parent 11 0 R /P 3 0 R /AS /Yes >>",
        )
        .object(
            13,
            "<< /Type /Annot /Subtype /Widget /Parent 11 0 R /P 4 0 R /AS /Off >>",
        )
        .object(14, &format!("<< /T {group} /Kids [15 0 R] >>"))
        .object(
            15,
            &format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T {a} /V (x) /Parent 14 0 R \
                 /P 4 0 R /AA << /U << /S /GoTo /D [3 0 R /Fit] >> >> >>"
            ),
        )
        .object(16, "<< /FT /Tx /T (hidden) /V (h) >>")
        .build("/Root 1 0 R")
}

#[test]
fn copies_the_fields_of_copied_pages() {
    let data = form();
    // Without a base document: the fields of page 0, without the
    // widget of page 1.
    let out = merge(&[&data], &[part(0, &[0])], None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0]),
        ]
    );
    assert!(!acroform(&output).has(b"SigFlags"));

    // The base document keeps its field without widgets, and its form
    // settings; `group` loses its only kid and leaves.
    let out = select(&data, &[0]);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0]),
            terminal("hidden", text("h"), &[]),
        ]
    );
    assert_eq!(
        acroform(&output).get(b"SigFlags").unwrap(),
        &Object::Integer(3)
    );

    // All pages, in another order.
    let out = select(&data, &[1, 0]);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[1]),
            terminal("check", name("Yes"), &[1, 0]),
            terminal("group.a", text("x"), &[0]),
            terminal("hidden", text("h"), &[]),
        ]
    );
    // The action of `group.a` shows the page 0 of the source.
    let annots = output.entry(0, b"Annots").unwrap().as_array().unwrap();
    let widget = output.deref(&annots[1]).as_dict().unwrap();
    let actions = widget.get(b"AA").unwrap().as_dict().unwrap();
    let action = actions.get(b"U").unwrap().as_dict().unwrap();
    let dest = action.get(b"D").unwrap().as_array().unwrap();
    assert_eq!(dest[0], Object::Reference(output.pages[1]));

    // Without page 0, the action goes.
    let out = select(&data, &[1]);
    let output = Output::new(&out);
    let annots = output.entry(0, b"Annots").unwrap().as_array().unwrap();
    let widget = output.deref(&annots[1]).as_dict().unwrap();
    assert!(!widget.has(b"AA"));
}

#[test]
fn renames_the_fields_of_other_inputs() {
    let data = form();
    let other = form();
    let out = merge(
        &[&data, &other],
        &[part(0, &[0, 1]), part(1, &[1, 0])],
        None,
    );
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0, 1]),
            terminal("group.a", text("x"), &[1]),
            terminal("check_2", name("Yes"), &[3, 2]),
            terminal("group_2.a", text("x"), &[2]),
            terminal("name_2", text("Ann"), &[3]),
        ]
    );
    // `/Fields` is in page order too.
    let fields = acroform(&output)
        .get(b"Fields")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(fields.len(), 6);

    // A separate part is another copy too.
    let parts = [
        part(0, &[0]),
        Part {
            separate: true,
            ..part(0, &[0])
        },
    ];
    let out = merge(&[&data], &parts, Some(0));
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0]),
            terminal("hidden", text("h"), &[]),
            terminal("name_2", text("Ann"), &[1]),
            terminal("check_2", name("Yes"), &[1]),
        ]
    );
}

#[test]
fn compares_field_names_as_text() {
    let utf16 = |name: &str| {
        let hex: String = name.bytes().map(|b| format!("00{b:02X}")).collect();
        format!("<FEFF{hex}>")
    };
    let data = form();
    let other = form_named(&utf16("name"), &utf16("group"), &utf16("a"));
    let parts = [part(0, &[0, 1]), part(1, &[0, 1])];
    let out = merge(&[&data, &other], &parts, None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0, 1]),
            terminal("group.a", text("x"), &[1]),
            terminal("name_2", text("Ann"), &[2]),
            terminal("check_2", name("Yes"), &[2, 3]),
            terminal("group_2.a", text("x"), &[3]),
        ]
    );
    // The new name keeps the encoding of the old name.
    let fields = acroform(&output)
        .get(b"Fields")
        .unwrap()
        .as_array()
        .unwrap();
    let title = output
        .deref(&fields[3])
        .as_dict()
        .unwrap()
        .get(b"T")
        .unwrap();
    let mut expected = vec![0xFE, 0xFF];
    expected.extend("name_2".bytes().flat_map(|b| [0, b]));
    assert_eq!(title.as_str().unwrap(), expected);

    // `'join'` joins the fields, and the kids of `group` by name.
    let out = join(&[&data, &other], &parts, None);
    assert_eq!(
        terminals(&Output::new(&out)),
        [
            terminal("name", text("Ann"), &[0, 2]),
            terminal("check", name("Yes"), &[0, 1, 2, 3]),
            terminal("group.a", text("x"), &[1, 3]),
        ]
    );
}

#[test]
fn maps_indirect_actions_to_the_written_fields() {
    // The widget of `check` resets the field `hidden`, which has no
    // widget, with an indirect action that refers to nothing else.
    let data = PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R] >>")
        .object(
            10,
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (check) /P 3 0 R /A 20 0 R >>",
        )
        .object(11, "<< /FT /Tx /T (hidden) /V (h) >>")
        .object(20, "<< /S /ResetForm /Fields [11 0 R] >>")
        .build("/Root 1 0 R");
    let out = merge(&[&data], &[part(0, &[0])], Some(0));
    let output = Output::new(&out);
    let fields = acroform(&output)
        .get(b"Fields")
        .unwrap()
        .as_array()
        .unwrap();
    let hidden = fields
        .iter()
        .find(|field| {
            output
                .deref(field)
                .as_dict()
                .unwrap()
                .get(b"T")
                .unwrap()
                .as_str()
                .unwrap()
                == b"hidden"
        })
        .unwrap();
    let check = field(&output, "check");
    let action = output.deref(check.get(b"A").unwrap()).as_dict().unwrap();
    let targets = action.get(b"Fields").unwrap().as_array().unwrap();
    assert_eq!(targets, std::slice::from_ref(hidden));
}

#[test]
fn copies_the_fields_of_repeated_pages() {
    let data = form();
    let out = select(&data, &[0, 1, 0]);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0, 1]),
            terminal("group.a", text("x"), &[1]),
            terminal("hidden", text("h"), &[]),
            terminal("name_2", text("Ann"), &[2]),
            terminal("check_2", name("Yes"), &[2]),
        ]
    );
    // Another part of the same source is the same copy: its repeated
    // page follows the same rule.
    let out = merge(&[&data], &[part(0, &[0]), part(0, &[0])], None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0]),
            terminal("check", name("Yes"), &[0]),
            terminal("name_2", text("Ann"), &[1]),
            terminal("check_2", name("Yes"), &[1]),
        ]
    );
}

/// One page with the top-level fields `dup` (twice), `dup_2`, and
/// `x`, each its own widget.
fn duplicates() -> Vec<u8> {
    let widget =
        |name: &str| format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /P 3 0 R >>");
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << \
             /Fields [10 0 R 11 0 R 12 0 R 13 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 11 0 R 12 0 R 13 0 R] >>",
        )
        .object(10, &widget("dup"))
        .object(11, &widget("dup"))
        .object(12, &widget("dup_2"))
        .object(13, &widget("x"))
        .build("/Root 1 0 R")
}

#[test]
fn gives_the_fields_of_one_instance_one_new_name() {
    let data = duplicates();
    let names = |out: &[u8]| -> Vec<String> {
        let output = Output::new(out);
        terminals(&output).into_iter().map(|t| t.name).collect()
    };
    // The fields of one source keep their names, also the same ones.
    assert_eq!(names(&select(&data, &[0])), ["dup", "dup", "dup_2", "x"]);
    // A later occurrence: both `dup` fields get `dup_3`, because `dup_2`
    // is in use.
    assert_eq!(
        names(&select(&data, &[0, 0])),
        [
            "dup", "dup", "dup_2", "x", "dup_3", "dup_3", "dup_2_2", "x_2"
        ]
    );
}

#[test]
fn repairs_damaged_field_trees() {
    // Field 10 does not list its widget 12, and the `/Kids` of 11 and
    // the `/Parent` of 13 form cycles.
    let data = PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Annots [12 0 R 14 0 R 15 0 R] >>",
        )
        .object(10, "<< /FT /Tx /T (a) >>")
        .object(11, "<< /FT /Tx /T (b) /Kids [11 0 R 14 0 R] >>")
        .object(
            12,
            "<< /Type /Annot /Subtype /Widget /Parent 10 0 R /P 3 0 R >>",
        )
        .object(13, "<< /FT /Tx /T (c) /Parent 16 0 R >>")
        .object(
            14,
            "<< /Type /Annot /Subtype /Widget /Parent 11 0 R /P 3 0 R >>",
        )
        .object(
            15,
            "<< /Type /Annot /Subtype /Widget /Parent 13 0 R /P 3 0 R >>",
        )
        .object(16, "<< /T (d) /Parent 13 0 R >>")
        .build("/Root 1 0 R");
    let out = select(&data, &[0, 0]);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("a", None, &[0]),
            terminal("b", None, &[0]),
            terminal("c", None, &[0]),
            terminal("a_2", None, &[1]),
            terminal("b_2", None, &[1]),
            terminal("c_2", None, &[1]),
        ]
    );
    // lopdf reads the same tree.
    let doc = Document::load_mem(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
}

/// `merge_pdfs` with `formFields: 'join'`.
pub(crate) fn join(sources: &[&[u8]], parts: &[Part], base: Option<i64>) -> Vec<u8> {
    let options = MergeOptions {
        base,
        copy: CopyOptions {
            form_fields: FormFields::Join,
            ..CopyOptions::default()
        },
    };
    merge_pdfs(sources, parts, &options).unwrap()
}

/// The field dictionary with the full name `name` (dot-separated).
pub(crate) fn field<'o>(output: &'o Output, name: &str) -> &'o lopdf::Dictionary {
    let mut items: &[Object] = acroform(output).get(b"Fields").unwrap().as_array().unwrap();
    let mut found = None;
    for part in name.split('.') {
        let dict = items
            .iter()
            .map(|item| output.deref(item).as_dict().unwrap())
            .find(|dict| dict.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(part.as_bytes()))
            .unwrap_or_else(|| panic!("no field {name}"));
        found = Some(dict);
        items = dict
            .get(b"Kids")
            .map_or(&[][..], |kids| kids.as_array().unwrap().as_slice());
    }
    found.unwrap()
}

#[test]
fn joins_fields_with_the_same_name() {
    let data = form();
    let other = form();
    let out = join(
        &[&data, &other],
        &[part(0, &[0, 1]), part(1, &[0, 1])],
        None,
    );
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0, 2]),
            terminal("check", name("Yes"), &[0, 1, 2, 3]),
            terminal("group.a", text("x"), &[1, 3]),
        ]
    );
    assert_eq!(
        acroform(&output)
            .get(b"Fields")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // `name` was its own widget: the field took its field entries, and
    // the widgets keep their widget entries.
    let name_field = field(&output, "name");
    assert!(!name_field.has(b"Subtype"));
    assert!(name_field.has(b"FT"));
    for kid in name_field.get(b"Kids").unwrap().as_array().unwrap() {
        let widget = output.deref(kid).as_dict().unwrap();
        assert!(widget.has(b"Rect"));
        for key in [b"T".as_slice(), b"FT", b"V"] {
            assert!(!widget.has(key));
        }
    }
    // `group.a` was split too. Its action to page 0 of each source is a
    // widget trigger, so it stays on each widget.
    let a = field(&output, "group.a");
    assert!(!a.has(b"AA"));
    let kids = a.get(b"Kids").unwrap().as_array().unwrap();
    let pages: Vec<_> = kids
        .iter()
        .map(|kid| {
            let widget = output.deref(kid).as_dict().unwrap();
            let actions = widget.get(b"AA").unwrap().as_dict().unwrap();
            let action = actions.get(b"U").unwrap().as_dict().unwrap();
            let dest = action.get(b"D").unwrap().as_array().unwrap();
            output.page_index(&dest[0]).unwrap()
        })
        .collect();
    assert_eq!(pages, [0, 2]);

    // A repeated page of a base document: the base field is split too.
    let out = join(&[&data], &[part(0, &[0, 0])], Some(0));
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("name", text("Ann"), &[0, 1]),
            terminal("check", name("Yes"), &[0, 1]),
            terminal("hidden", text("h"), &[]),
        ]
    );
}

/// One page with the text field `group` (its own widget) and the field
/// `other.b` with the trigger `/K` and the widget trigger `/E`.
fn other_shapes() -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 12 0 R] >>")
        .object(
            10,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (group) /V (t) /P 3 0 R >>",
        )
        .object(11, "<< /T (other) /Kids [12 0 R] >>")
        .object(
            12,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (b) /Parent 11 0 R /P 3 0 R \
             /AA << /K << /S /JavaScript /JS (k) >> /E << /S /JavaScript /JS (e) >> >> >>",
        )
        .build("/Root 1 0 R")
}

#[test]
fn renames_fields_that_cannot_join() {
    let data = form();
    let other = other_shapes();
    let out = join(
        &[&data, &other],
        &[part(0, &[1]), part(1, &[0]), part(1, &[0])],
        None,
    );
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("check", name("Yes"), &[0]),
            terminal("group.a", text("x"), &[0]),
            // A text field cannot join a parent field.
            terminal("group_2", text("t"), &[1]),
            // The later occurrence joins `other`, but not `group`.
            terminal("other.b", None, &[1, 2]),
            terminal("group_3", text("t"), &[2]),
        ]
    );
    // The split field takes the field trigger, and the widgets keep
    // the annotation trigger.
    let b = field(&output, "other.b");
    let actions = b.get(b"AA").unwrap().as_dict().unwrap();
    assert_eq!(
        actions.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        [b"K".to_vec()]
    );
    for kid in b.get(b"Kids").unwrap().as_array().unwrap() {
        let widget = output.deref(kid).as_dict().unwrap();
        let actions = widget.get(b"AA").unwrap().as_dict().unwrap();
        let keys: Vec<_> = actions.iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys, [b"E".to_vec()]);
    }
    // `group_2` got the next free name, as with 'rename'.
    let renamed = field(&output, "group_2");
    assert!(renamed.has(b"Subtype"));
}

/// One page with the parent field `group` and one text field for each of
/// `names`, in order. The value of a kid is `tag` and its name.
fn wide_form(names: &[String], tag: &str) -> Vec<u8> {
    let annots: Vec<String> = (0..names.len())
        .map(|n| format!("{} 0 R", 11 + n))
        .collect();
    let annots = annots.join(" ");
    let mut builder = PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            &format!("<< /Type /Page /Parent 2 0 R /Annots [{annots}] >>"),
        )
        .object(10, &format!("<< /T (group) /Kids [{annots}] >>"));
    for (n, name) in names.iter().enumerate() {
        builder = builder.object(
            11 + n as u32,
            &format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V ({tag}-{name}) \
                 /Parent 10 0 R /P 3 0 R >>"
            ),
        );
    }
    builder.build("/Root 1 0 R")
}

#[test]
fn joins_the_kids_of_wide_forms_by_name() {
    // The second form has the kids of the first in the opposite order, and
    // a kid that the first form does not have.
    const WIDTH: usize = 400;
    let names: Vec<String> = (0..WIDTH).map(|n| format!("k{n}")).collect();
    let mut reversed: Vec<String> = names.iter().rev().cloned().collect();
    reversed.push("extra".to_owned());
    let first = wide_form(&names, "first");
    let second = wide_form(&reversed, "second");
    let out = join(&[&first, &second], &[part(0, &[0]), part(1, &[0])], None);
    let output = Output::new(&out);
    let joined = terminals(&output);
    // Every name once, in the order of the first form, then the new kid.
    assert_eq!(joined.len(), WIDTH + 1);
    for (n, terminal) in joined.iter().take(WIDTH).enumerate() {
        assert_eq!(terminal.name, format!("group.k{n}"));
        // The first value stays, and the widgets of both forms are there.
        assert_eq!(terminal.value, text(&format!("first-k{n}")));
        assert_eq!(terminal.pages, [0, 1]);
    }
    assert_eq!(joined[WIDTH].name, "group.extra");
    assert_eq!(joined[WIDTH].value, text("second-extra"));
    assert_eq!(joined[WIDTH].pages, [1]);
    // The default mode keeps the fields apart.
    let out = merge(&[&first, &second], &[part(0, &[0]), part(1, &[0])], None);
    let output = Output::new(&out);
    let names: Vec<String> = terminals(&output)
        .into_iter()
        .map(|terminal| terminal.name)
        .collect();
    assert_eq!(names.len(), 2 * WIDTH + 1);
    assert!(names.iter().any(|name| name == "group_2.k0"));
}

#[test]
fn moves_new_kids_into_the_first_field() {
    // `group` of the first source has the kid `a`; the second has `a`
    // and `c`.
    let first = form();
    let second = PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [11 0 R 12 0 R] >>")
        .object(10, "<< /T (group) /Kids [11 0 R 12 0 R] >>")
        .object(
            11,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (c) /V (y) /Parent 10 0 R /P 3 0 R >>",
        )
        .object(
            12,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /V (z) /Parent 10 0 R /P 3 0 R >>",
        )
        .build("/Root 1 0 R");
    let out = join(&[&first, &second], &[part(0, &[1]), part(1, &[0])], Some(0));
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("check", name("Yes"), &[0]),
            terminal("group.a", text("x"), &[0, 1]),
            terminal("group.c", text("y"), &[1]),
            terminal("hidden", text("h"), &[]),
        ]
    );
    assert_eq!(
        acroform(&output)
            .get(b"Fields")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn moves_the_selected_options_of_a_split_choice_field() {
    // A list box that is its own widget. Two options have the export
    // value `v`; `/I` tells which one is selected.
    let data = PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R] >>")
        .object(
            10,
            "<< /Type /Annot /Subtype /Widget /FT /Ch /T (list) \
             /Opt [[(v) (One)] [(v) (Two)]] /V (v) /I [1] /P 3 0 R /Rect [0 0 10 10] >>",
        )
        .build("/Root 1 0 R");
    let out = join(&[&data], &[part(0, &[0, 0])], None);
    let output = Output::new(&out);
    let list = field(&output, "list");
    assert_eq!(
        list.get(b"I").unwrap(),
        &Object::Array(vec![Object::Integer(1)])
    );
    assert!(list.has(b"Opt"));
    let kids = list.get(b"Kids").unwrap().as_array().unwrap();
    assert_eq!(kids.len(), 2);
    for kid in kids {
        let widget = output.deref(kid).as_dict().unwrap();
        for key in [b"I".as_slice(), b"Opt", b"V"] {
            assert!(!widget.has(key));
        }
    }
}

/// Two pages with a flat radio-button group `choice`, as LaTeX
/// hyperref writes it: two widgets on page 0 (off, with the triggers
/// `/K` and `/E` on the first), and one on page 1 (on, `/b`). Each
/// widget is a top-level field with `/T (choice)`.
pub(crate) fn hyperref() -> Vec<u8> {
    hyperref_with("b")
}

/// [`hyperref`] with the state `on` of the widget of page 1.
fn hyperref_with(on: &str) -> Vec<u8> {
    let radio = |state: &str, page: u32, extra: &str| {
        format!(
            "<< /Type /Annot /Subtype /Widget /T (choice) /FT /Btn /Ff 49152 \
             /AS /{state} /DA (/Helv 10 Tf 0 g) /P {page} 0 R /Rect [0 0 10 10] {extra} >>"
        )
    };
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << \
             /Fields [10 0 R 11 0 R 12 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 11 0 R] >>")
        .object(4, "<< /Type /Page /Parent 2 0 R /Annots [12 0 R] >>")
        .object(
            10,
            &radio(
                "Off",
                3,
                "/AA << /K << /S /JavaScript /JS (k) >> /E << /S /JavaScript /JS (e) >> >>",
            ),
        )
        .object(11, &radio("Off", 3, "/TU (Pick)"))
        .object(12, &radio(on, 4, ""))
        .build("/Root 1 0 R")
}

#[test]
fn joins_flat_radio_button_groups() {
    let data = hyperref();
    let out = merge(&[&data], &[part(0, &[0, 1])], None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [terminal("choice", name("b"), &[0, 0, 1])]
    );
    let group = field(&output, "choice");
    assert!(!group.has(b"Subtype"));
    assert_eq!(group.get(b"Ff").unwrap(), &Object::Integer(49152));
    assert_eq!(group.get(b"FT").unwrap(), &Object::Name(b"Btn".to_vec()));
    assert_eq!(group.get(b"TU").unwrap().as_str().unwrap(), b"Pick");
    assert!(group.has(b"DA"));
    let actions = group.get(b"AA").unwrap().as_dict().unwrap();
    assert_eq!(
        actions.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
        [b"K".to_vec()]
    );
    let kids = group.get(b"Kids").unwrap().as_array().unwrap();
    for (index, kid) in kids.iter().enumerate() {
        let widget = output.deref(kid).as_dict().unwrap();
        for key in [b"T".as_slice(), b"FT", b"Ff", b"DA", b"TU"] {
            assert!(!widget.has(key));
        }
        assert!(widget.has(b"AS"));
        assert_eq!(widget.has(b"AA"), index == 0);
    }

    // Without the widget that is on, the value stays.
    let out = merge(&[&data], &[part(0, &[0])], None);
    let output = Output::new(&out);
    assert_eq!(terminals(&output), [terminal("choice", name("b"), &[0, 0])]);

    // A group with no widget on has the value `/Off`.
    let off = hyperref_with("Off");
    let out = merge(&[&off], &[part(0, &[0, 1])], None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [terminal("choice", name("Off"), &[0, 0, 1])]
    );

    // The base document keeps its flat group.
    let out = select(&data, &[0, 1]);
    let output = Output::new(&out);
    let names: Vec<_> = terminals(&output).into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["choice", "choice", "choice"]);
}

#[test]
fn renames_flat_groups_as_one_field() {
    let data = hyperref();
    // A later occurrence of a page of the base document: both widgets
    // get the same new name, so they stay one group.
    let out = select(&data, &[0, 1, 0]);
    let output = Output::new(&out);
    let names: Vec<_> = terminals(&output)
        .into_iter()
        .map(|t| (t.name, t.pages))
        .collect();
    assert_eq!(
        names,
        [
            ("choice".to_owned(), vec![0]),
            ("choice".to_owned(), vec![0]),
            ("choice".to_owned(), vec![1]),
            ("choice_2".to_owned(), vec![2]),
            ("choice_2".to_owned(), vec![2]),
        ]
    );
    // Two separate parts: two groups.
    let parts = [
        Part {
            separate: true,
            ..part(0, &[0, 1])
        },
        Part {
            separate: true,
            ..part(0, &[1])
        },
    ];
    let out = merge(&[&data], &parts, None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [
            terminal("choice", name("b"), &[0, 0, 1]),
            terminal("choice_2", name("b"), &[2]),
        ]
    );
    // With 'join', the second group joins the first.
    let out = join(&[&data], &parts, None);
    let output = Output::new(&out);
    assert_eq!(
        terminals(&output),
        [terminal("choice", name("b"), &[0, 0, 1, 2])]
    );
}

/// One page with the text fields `a` (without `/DA`) and `b` (with
/// `/DA (/Helv 9 Tf 0 g)`). The form has `/DA`, `/Q`, and `/DR` with the
/// font `/Helv` (`font`) and `/ZaDb`; `extra` adds form entries.
pub(crate) fn styled(font: &str, da: &str, extra: &str) -> Vec<u8> {
    PdfBuilder::new("1.7")
        .object(
            1,
            &format!(
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 11 0 R] \
                 /DA ({da}) /DR << /Font << /Helv 20 0 R /ZaDb 21 0 R >> \
                 /Encoding << /PDFDocEncoding 22 0 R >> >> {extra} >> >>"
            ),
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(
            3,
            "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 11 0 R 12 0 R] >>",
        )
        .object(
            10,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /P 3 0 R >>",
        )
        .object(
            11,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (b) /DA (/Helv 9 Tf 0 g) /P 3 0 R >>",
        )
        .object(
            12,
            "<< /Type /Annot /Subtype /FreeText /DA (/Helv 8 Tf) /P 3 0 R >>",
        )
        .object(
            20,
            &format!("<< /Type /Font /Subtype /Type1 /BaseFont /{font} >>"),
        )
        .object(
            21,
            "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats >>",
        )
        .object(22, "<< /Type /Encoding /Differences [24 /breve] >>")
        .build("/Root 1 0 R")
}

/// The names of a category of the output `/DR`, and the `/BaseFont` of
/// each font.
fn resources(output: &Output, category: &[u8]) -> Vec<(String, Option<String>)> {
    let dr = acroform(output).get(b"DR").unwrap().as_dict().unwrap();
    let entries = output.deref(dr.get(category).unwrap()).as_dict().unwrap();
    entries
        .iter()
        .map(|(name, value)| {
            let base = output
                .deref(value)
                .as_dict()
                .unwrap()
                .get(b"BaseFont")
                .ok()
                .map(|font| String::from_utf8_lossy(font.as_name().unwrap()).into_owned());
            (String::from_utf8_lossy(name).into_owned(), base)
        })
        .collect()
}

fn string(dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    dict.get(key)
        .ok()
        .map(|value| String::from_utf8_lossy(value.as_str().unwrap()).into_owned())
}

#[test]
fn merges_the_form_defaults() {
    let first = styled("Helvetica", "/Helv 0 Tf 0 g", "/Q 1");
    let second = styled("Courier", "/Helv 10 Tf 0 g", "/NeedAppearances true");
    let out = merge(&[&first, &second], &[part(0, &[0]), part(1, &[0])], None);
    let output = Output::new(&out);
    let form = acroform(&output);
    // The first source gives `/DA` and `/Q`; the second `/NeedAppearances`.
    assert_eq!(string(form, b"DA").as_deref(), Some("/Helv 0 Tf 0 g"));
    assert_eq!(form.get(b"Q").unwrap(), &Object::Integer(1));
    assert_eq!(
        form.get(b"NeedAppearances").unwrap(),
        &Object::Boolean(true)
    );
    // The same `/ZaDb` and encoding are shared, and the other `/Helv`
    // is renamed.
    assert_eq!(
        resources(&output, b"Font"),
        [
            ("Helv".to_owned(), Some("Helvetica".to_owned())),
            ("ZaDb".to_owned(), Some("ZapfDingbats".to_owned())),
            ("Helv_2".to_owned(), Some("Courier".to_owned())),
        ]
    );
    assert_eq!(resources(&output, b"Encoding").len(), 1);
    // The fields of the first source do not change.
    let a = field(&output, "a");
    assert!(!a.has(b"DA") && !a.has(b"Q"));
    assert_eq!(
        string(field(&output, "b"), b"DA").as_deref(),
        Some("/Helv 9 Tf 0 g")
    );
    // The fields of the second source get its defaults, with the new
    // font name, and their own `/DA` uses the new name too.
    let a2 = field(&output, "a_2");
    assert_eq!(string(a2, b"DA").as_deref(), Some("/Helv_2 10 Tf 0 g"));
    assert_eq!(a2.get(b"Q").unwrap(), &Object::Integer(0));
    let b2 = field(&output, "b_2");
    assert_eq!(string(b2, b"DA").as_deref(), Some("/Helv_2 9 Tf 0 g"));
    assert_eq!(b2.get(b"Q").unwrap(), &Object::Integer(0));
    // So does the `/DA` of a free-text annotation.
    let annots = output.entry(1, b"Annots").unwrap().as_array().unwrap();
    let free_text = output.deref(&annots[2]).as_dict().unwrap();
    assert_eq!(string(free_text, b"DA").as_deref(), Some("/Helv_2 8 Tf"));
    let annots = output.entry(0, b"Annots").unwrap().as_array().unwrap();
    let free_text = output.deref(&annots[2]).as_dict().unwrap();
    assert_eq!(string(free_text, b"DA").as_deref(), Some("/Helv 8 Tf"));

    // With a base document, its values stay, and the same resources are
    // not renamed.
    let same = styled(
        "Helvetica",
        "/Helv 0 Tf 0 g",
        "/NeedAppearances false /SigFlags 1",
    );
    let out = merge(&[&same, &first], &[part(0, &[0]), part(1, &[0])], Some(0));
    let output = Output::new(&out);
    let form = acroform(&output);
    assert!(!form.has(b"Q"));
    assert_eq!(
        form.get(b"NeedAppearances").unwrap(),
        &Object::Boolean(false)
    );
    assert_eq!(form.get(b"SigFlags").unwrap(), &Object::Integer(1));
    assert_eq!(resources(&output, b"Font").len(), 2);
    let a2 = field(&output, "a_2");
    assert!(!a2.has(b"DA"));
    assert_eq!(a2.get(b"Q").unwrap(), &Object::Integer(1));
}

#[test]
fn takes_the_defaults_of_the_first_source_with_fields() {
    // A base document without a form: the first source with copied
    // fields gives `/DA`.
    let plain = PdfBuilder::new("1.7")
        .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R >>")
        .build("/Root 1 0 R");
    let styled = styled("Helvetica", "/Helv 0 Tf 0 g", "");
    let out = merge(&[&plain, &styled], &[part(0, &[0]), part(1, &[0])], Some(0));
    let output = Output::new(&out);
    let form = acroform(&output);
    assert_eq!(string(form, b"DA").as_deref(), Some("/Helv 0 Tf 0 g"));
    assert_eq!(resources(&output, b"Font").len(), 2);
    assert!(!field(&output, "a").has(b"DA"));
    // Without copied fields, no form.
    let out = merge(&[&plain, &styled], &[part(0, &[0])], Some(0));
    let output = Output::new(&out);
    assert!(!output.catalog().has(b"AcroForm"));
}

/// Two pages with the text fields `a` and `total` on page 0 and `b` on
/// page 1, each its own widget. The calculation order is `total`, `b`.
pub(crate) fn calculated() -> Vec<u8> {
    let widget = |name: &str, page: u32| {
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /P {page} 0 R >>")
    };
    PdfBuilder::new("1.7")
        .object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << \
             /Fields [10 0 R 11 0 R 12 0 R] /CO [12 0 R 11 0 R 3 0 R] >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R /Annots [10 0 R 12 0 R] >>")
        .object(4, "<< /Type /Page /Parent 2 0 R /Annots [11 0 R] >>")
        .object(10, &widget("a", 3))
        .object(11, &widget("b", 4))
        .object(12, &widget("total", 3))
        .build("/Root 1 0 R")
}

/// The full names of the fields of the output `/CO`.
pub(crate) fn calculation_order(output: &Output) -> Option<Vec<String>> {
    let order = acroform(output).get(b"CO").ok()?.as_array().unwrap();
    Some(
        order
            .iter()
            .map(|item| {
                let dict = output.deref(item).as_dict().unwrap();
                String::from_utf8_lossy(dict.get(b"T").unwrap().as_str().unwrap()).into_owned()
            })
            .collect(),
    )
}

#[test]
fn copies_the_calculation_order() {
    let data = calculated();
    let names = |names: &[&str]| Some(names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
    // The base document keeps the entries whose fields stay.
    let output = Output::new(&select(&data, &[0]));
    assert_eq!(calculation_order(&output), names(&["total"]));
    let output = Output::new(&select(&data, &[1]));
    assert_eq!(calculation_order(&output), names(&["b"]));
    // A later occurrence adds its own entries.
    let output = Output::new(&select(&data, &[1, 0, 1, 0]));
    assert_eq!(
        calculation_order(&output),
        names(&["total", "b", "b_2", "total_2"])
    );
    // The base document comes first, then the other sources in output
    // order.
    let other = calculated();
    let parts = [part(1, &[0, 1]), part(0, &[0, 1])];
    let output = Output::new(&merge(&[&data, &other], &parts, Some(1)));
    assert_eq!(
        calculation_order(&output),
        names(&["total", "b", "total_2", "b_2"])
    );
    let output = Output::new(&merge(&[&data, &other], &parts, None));
    let first: Vec<_> = terminals(&output).into_iter().map(|t| t.name).collect();
    assert_eq!(first, ["a", "total", "b", "a_2", "total_2", "b_2"]);
    // Joined fields are not in `/CO`.
    let output = Output::new(&join(&[&data, &other], &parts, None));
    assert_eq!(calculation_order(&output), names(&["total", "b"]));
    let output = Output::new(&merge(&[&data], &[part(0, &[1])], None));
    assert_eq!(calculation_order(&output), names(&["b"]));
    // No entry, no `/CO`: the fields of the `/CO` of a base document
    // leave, or a source has none.
    let empty = String::from_utf8(data.clone())
        .unwrap()
        .replace("/CO [12 0 R 11 0 R 3 0 R]", "/CO [11 0 R]             ");
    let output = Output::new(&select(empty.as_bytes(), &[0]));
    assert_eq!(calculation_order(&output), None);
    let output = Output::new(&select(&form(), &[0]));
    assert_eq!(calculation_order(&output), None);
}

/// Two pages with an XFA form: the field `a` on page 0 and `b` on page
/// 1, or no fields (a dynamic form) when `fields` is false.
pub(crate) fn xfa(fields: bool) -> Vec<u8> {
    let (list, first, second) = if fields {
        ("10 0 R 11 0 R", "/Annots [10 0 R]", "/Annots [11 0 R]")
    } else {
        ("", "", "")
    };
    PdfBuilder::new("1.7")
        .object(
            1,
            &format!(
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{list}] \
                 /XFA [(template) 30 0 R] >> >>"
            ),
        )
        .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
        .object(3, &format!("<< /Type /Page /Parent 2 0 R {first} >>"))
        .object(4, &format!("<< /Type /Page /Parent 2 0 R {second} >>"))
        .object(
            10,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /P 3 0 R >>",
        )
        .object(
            11,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (b) /P 4 0 R >>",
        )
        .stream(30, "", b"<template/>")
        .build("/Root 1 0 R")
}

/// true when the output form has `/XFA`, with the stream of [`xfa`].
pub(crate) fn has_xfa(out: &[u8]) -> bool {
    let output = Output::new(out);
    let Some(form) = output.catalog_entry(b"AcroForm") else {
        return false;
    };
    let Ok(xfa) = form.as_dict().unwrap().get(b"XFA") else {
        return false;
    };
    let items = xfa.as_array().unwrap();
    let Object::Stream(stream) = output.deref(&items[1]) else {
        panic!("no XFA stream");
    };
    assert_eq!(stream.content, b"<template/>");
    true
}

#[test]
fn keeps_xfa_only_when_the_fields_stay() {
    let data = xfa(true);
    let plain = PdfBuilder::new("1.7")
        .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
        .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
        .object(3, "<< /Type /Page /Parent 2 0 R >>")
        .build("/Root 1 0 R");
    // All pages, once, in any order.
    assert!(has_xfa(&select(&data, &[0, 1])));
    assert!(has_xfa(&select(&data, &[1, 0])));
    assert!(has_xfa(&merge(
        &[&data],
        &[part(0, &[1]), part(0, &[0])],
        None
    )));
    // With pages of a file without fields, before or after.
    let parts = [part(1, &[0]), part(0, &[0, 1])];
    assert!(has_xfa(&merge(&[&data, &plain], &parts, None)));
    assert!(has_xfa(&merge(&[&data, &plain], &parts, Some(0))));
    assert!(has_xfa(&merge(&[&data, &plain], &parts, Some(1))));
    // A removed page, a repeated page, or a separate copy changes the
    // fields.
    assert!(!has_xfa(&select(&data, &[0])));
    assert!(!has_xfa(&select(&data, &[0, 1, 1])));
    assert!(!has_xfa(&join(&[&data], &[part(0, &[0, 1, 1])], Some(0))));
    let separate = Part {
        separate: true,
        ..part(0, &[0])
    };
    assert!(!has_xfa(&merge(
        &[&data],
        &[part(0, &[0, 1]), separate],
        None
    )));
    // So do the fields of another source.
    let parts = [part(0, &[0, 1]), part(1, &[0])];
    assert!(!has_xfa(&merge(&[&data, &calculated()], &parts, Some(0))));
    // Two dynamic forms without fields cannot both stay. With a form
    // that has fields, its field set decides.
    let dynamic = xfa(false);
    let other = xfa(false);
    let parts = [part(0, &[0, 1]), part(1, &[0, 1])];
    assert!(!has_xfa(&merge(&[&dynamic, &other], &parts, None)));
    assert!(has_xfa(&merge(&[&data, &dynamic], &parts, None)));
    // A dynamic form without fields keeps `/XFA` with all of its pages.
    assert!(has_xfa(&select(&dynamic, &[0, 1])));
    assert!(has_xfa(&merge(&[&dynamic], &[part(0, &[0, 1])], None)));
    assert!(!has_xfa(&select(&dynamic, &[1])));
    // A field without widgets leaves a copy without a base document,
    // so the fields change; the base document keeps it.
    let hidden = String::from_utf8(form())
        .unwrap()
        .replace("/SigFlags 3 >>", "/XFA [(ab)] >>");
    let out = merge(&[hidden.as_bytes()], &[part(0, &[0, 1])], None);
    let output = Output::new(&out);
    assert!(!acroform(&output).has(b"XFA"));
    let out = select(hidden.as_bytes(), &[0, 1]);
    let output = Output::new(&out);
    assert!(acroform(&output).has(b"XFA"));
}

#[test]
fn is_deterministic() {
    let data = form();
    let other = duplicates();
    let parts = [part(1, &[0]), part(0, &[1, 0, 1]), part(1, &[0])];
    let first = merge(&[&data, &other], &parts, None);
    assert_eq!(merge(&[&data, &other], &parts, None), first);
    let with_base = merge(&[&data, &other], &parts, Some(1));
    assert_eq!(merge(&[&data, &other], &parts, Some(1)), with_base);
}
