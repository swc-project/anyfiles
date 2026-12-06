//! Interactive form fields (§5 "Form fields", "Field trees", and "Field
//! name conflicts" in the design).
//!
//! The engine reads the field tree of each source once (see `tree`), and
//! builds the output form before the pages are copied ([`Copier::forms`]):
//!
//! - **Instances.** The fields of a copy scope whose widgets are on the
//!   first occurrences of pages form the *main instance* of the scope. Each
//!   second or later occurrence of a page in a scope forms an instance of
//!   its own, with copies of the fields of its widgets. An instance keeps
//!   the fields of its widgets and their ancestors; the main instance of
//!   the base document also keeps the fields that had no widget in the
//!   input. So a widget on a page that is not in the output leaves the
//!   `/Kids` of its field, and a field that loses all of its widgets, or a
//!   parent field that loses all of its kids, leaves the tree. Values and
//!   appearances do not change.
//! - **Order.** The top-level fields of the base document come first, in
//!   the order of the base `/Fields`. Then the top-level fields of the
//!   other instances follow in output page order: a field comes at the
//!   first page of the output with one of its widgets, in the order of the
//!   page's `/Annots`.
//! - **Name conflicts.** A top-level field of an instance whose name a
//!   field of another instance already has in the output is renamed: its
//!   `/T` gets the suffix `_2`, or the next free number. All top-level
//!   fields with one name in one instance get the same new name, and the
//!   fields of one instance never conflict with each other.
//! - **Output objects.** The engine writes each field that is not a widget
//!   itself, with new `/Parent` and `/Kids`. The main instance of a scope
//!   registers its fields in the scope ([`Scope::objects`]), so that other
//!   references to them map to the new objects; the fields that leave the
//!   tree are in [`Scope::removed`]. The widgets are annotations of the
//!   pages: `copy_page` applies a [`WidgetEdit`] to each widget copy, which
//!   sets its `/Parent` (and `/T`, for a renamed field that is its own
//!   widget).
//! - **The form.** The output `/AcroForm` is a copy of the base form (its
//!   settings, for example `/SigFlags`), or a new dictionary, with the new
//!   `/Fields`. The output has no `/AcroForm` when it has no fields and the
//!   base document has no form.
//!
//! [`Scope::objects`]: super::Scope::objects
//! [`Scope::removed`]: super::Scope::removed

mod tree;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId, StringFormat};

pub(crate) use self::tree::FieldTree;
use super::names::suffixed;
use super::{Copier, Occurrence, remove_key};
use crate::error::Result;

/// What the form step changes on the copy of a widget annotation (see
/// `copy_page`).
#[derive(Debug, Default)]
pub(super) struct WidgetEdit {
    /// The parent field, or `None` for a top-level field.
    pub(super) parent: Option<ObjectId>,
    /// The new partial name of a renamed field.
    pub(super) title: Option<Vec<u8>>,
    /// The kids of a widget that is also a field with kids.
    pub(super) kids: Option<Vec<ObjectId>>,
}

impl WidgetEdit {
    /// Applies the edit to the copy of a widget, after its references are
    /// mapped.
    pub(super) fn apply(self, annot: &mut Dictionary) {
        match self.parent {
            Some(parent) => annot.set("Parent", parent),
            None => {
                remove_key(annot, b"Parent");
            }
        }
        if let Some(title) = self.title {
            annot.set("T", Object::String(title, StringFormat::Literal));
        }
        if let Some(kids) = self.kids {
            let kids = kids.into_iter().map(Object::Reference).collect();
            annot.set("Kids", Object::Array(kids));
        }
    }
}

/// The fields of one scope, or of one later occurrence of a page.
struct Instance {
    scope: usize,
    /// The copy of each widget of the instance: the node and the output id.
    widgets: HashMap<usize, ObjectId>,
    /// The nodes that the instance keeps.
    kept: Vec<bool>,
    /// The names of the top-level fields that the instance keeps.
    names: HashSet<Vec<u8>>,
    /// The new names of the top-level fields of the instance.
    renames: HashMap<Vec<u8>, Vec<u8>>,
    /// The top-level fields of the instance that are in the output.
    handled: HashSet<usize>,
    /// The output field of each node.
    out: HashMap<usize, usize>,
}

/// A kid of an output field.
#[derive(Clone, Copy, Debug)]
enum OutKid {
    /// Another output field.
    Field(usize),
    /// The copy of a widget.
    Widget(ObjectId),
}

/// A field of the output.
struct OutField {
    instance: usize,
    /// The node of the source.
    node: usize,
    /// The new partial name of a renamed top-level field.
    title: Option<Vec<u8>>,
    parent: Option<usize>,
    kids: Vec<OutKid>,
    /// The copy of the widget of a field that is its own widget.
    widget: Option<ObjectId>,
    /// The id of the field in the output.
    id: ObjectId,
}

/// The output form while the engine builds it.
struct Form<'s, 'a> {
    trees: Vec<&'s FieldTree<'a>>,
    docs: Vec<&'a lopdf::Document>,
    instances: Vec<Instance>,
    fields: Vec<OutField>,
    /// The top-level fields of the output, in order.
    top: Vec<usize>,
    /// Each top-level name in the output: the instance and the field that
    /// have it first.
    used: HashMap<Vec<u8>, (usize, usize)>,
}

impl Form<'_, '_> {
    /// Adds an instance of `scope` with its widgets, and returns its index.
    fn add_instance(
        &mut self,
        scope: usize,
        widgets: HashMap<usize, ObjectId>,
        widgetless: bool,
    ) -> usize {
        let tree = self.trees[scope];
        let doc = self.docs[scope];
        let mut kept = vec![false; tree.nodes.len()];
        for &node in widgets.keys() {
            kept[node] = true;
        }
        if widgetless {
            for (index, node) in tree.nodes.iter().enumerate() {
                kept[index] |= !node.has_widget;
            }
        }
        // Each kid has a larger index than its parent.
        for index in (0..tree.nodes.len()).rev() {
            if kept[index]
                && let Some(parent) = tree.nodes[index].parent
            {
                kept[parent] = true;
            }
        }
        let names = tree
            .roots
            .iter()
            .filter(|&&root| kept[root])
            .filter_map(|&root| tree.nodes[root].title(doc))
            .collect();
        self.instances.push(Instance {
            scope,
            widgets,
            kept,
            names,
            renames: HashMap::new(),
            handled: HashSet::new(),
            out: HashMap::new(),
        });
        self.instances.len() - 1
    }

    /// Adds the top-level field `root` of an instance to the output, once.
    fn handle(&mut self, instance: usize, root: usize) {
        if !self.instances[instance].handled.insert(root) {
            return;
        }
        let scope = self.instances[instance].scope;
        let field = self.add_fields(instance, root, None);
        self.top.push(field);
        let Some(name) = self.trees[scope].nodes[root].title(self.docs[scope]) else {
            return;
        };
        let state = &mut self.instances[instance];
        if let Some(new) = state.renames.get(&name) {
            self.fields[field].title = Some(new.clone());
            return;
        }
        match self.used.get(&name) {
            None => {
                self.used.insert(name, (instance, field));
            }
            Some(&(owner, _)) if owner == instance => {}
            Some(_) => {
                let new = (2..)
                    .map(|n| suffixed(&name, n))
                    .find(|new| !self.used.contains_key(new) && !state.names.contains(new))
                    .unwrap_or_default();
                state.renames.insert(name, new.clone());
                self.used.insert(new.clone(), (instance, field));
                self.fields[field].title = Some(new);
            }
        }
    }

    /// Adds the output fields of the kept nodes of `root` and below, and
    /// returns the index of the field of `root`.
    fn add_fields(&mut self, instance: usize, root: usize, parent: Option<usize>) -> usize {
        let state = &self.instances[instance];
        let tree = self.trees[state.scope];
        let first = self.fields.len();
        let mut stack = vec![(root, parent)];
        while let Some((node, parent)) = stack.pop() {
            let state = &self.instances[instance];
            let source = &tree.nodes[node];
            let widget = state.widgets.get(&node).copied();
            if source.is_field() {
                let index = self.fields.len();
                self.fields.push(OutField {
                    instance,
                    node,
                    title: None,
                    parent,
                    kids: Vec::new(),
                    widget,
                    id: (0, 0),
                });
                if let Some(parent) = parent {
                    self.fields[parent].kids.push(OutKid::Field(index));
                }
                stack.extend(
                    source
                        .kids
                        .iter()
                        .rev()
                        .filter(|&&kid| state.kept[kid])
                        .map(|&kid| (kid, Some(index))),
                );
                self.instances[instance].out.insert(node, index);
            } else if let (Some(parent), Some(widget)) = (parent, widget) {
                self.fields[parent].kids.push(OutKid::Widget(widget));
            }
        }
        first
    }
}

impl<'s, 'a> Copier<'s, 'a> {
    /// Builds the output form, and returns the id of the output
    /// `/AcroForm`, or `None` when the output has none. Call it after the
    /// annotations of the occurrences are planned and before the pages are
    /// copied: it registers the fields in the scopes, and the edits of the
    /// widget copies.
    pub(super) fn forms(&mut self, occurrences: &[Occurrence<'a>]) -> Result<Option<ObjectId>> {
        let scope_count = self.scopes.len();
        let mut form = Form {
            trees: (0..scope_count)
                .map(|scope| &self.source(scope).fields)
                .collect(),
            docs: (0..scope_count)
                .map(|scope| self.source(scope).doc)
                .collect(),
            instances: Vec::new(),
            fields: Vec::new(),
            top: Vec::new(),
            used: HashMap::new(),
        };
        // The main instance of each scope: the widgets of the first
        // occurrences of its pages.
        let mut main = Vec::with_capacity(scope_count);
        for scope in 0..scope_count {
            let tree = form.trees[scope];
            let annots = &self.scopes[scope].annots;
            let widgets = tree
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| node.widget)
                .filter_map(|(index, node)| Some((index, *annots.get(&node.id)?)))
                .collect();
            main.push(form.add_instance(scope, widgets, Some(scope) == self.base));
        }
        // Each later occurrence of a page with widgets.
        let mut instance_of = Vec::with_capacity(occurrences.len());
        for occurrence in occurrences {
            let scope = occurrence.scope;
            if self.scopes[scope].pages.get(&occurrence.page.id) == Some(&occurrence.id) {
                instance_of.push(Some(main[scope]));
                continue;
            }
            let tree = form.trees[scope];
            let widgets: HashMap<usize, ObjectId> = occurrence
                .builds
                .iter()
                .filter_map(|&(id, _, out)| {
                    let node = *tree.index.get(&id?)?;
                    tree.nodes[node].widget.then_some((node, out))
                })
                .collect();
            instance_of
                .push((!widgets.is_empty()).then(|| form.add_instance(scope, widgets, false)));
        }

        // The fields of the base document first, then the others in page
        // order.
        if let Some(base) = self.base {
            let instance = main[base];
            for &root in &form.trees[base].roots {
                if form.instances[instance].kept[root] {
                    form.handle(instance, root);
                }
            }
        }
        for (occurrence, instance) in occurrences.iter().zip(&instance_of) {
            let Some(instance) = *instance else {
                continue;
            };
            let tree = form.trees[occurrence.scope];
            for &(id, _, _) in &occurrence.builds {
                let Some(&node) = id.and_then(|id| tree.index.get(&id)) else {
                    continue;
                };
                if tree.nodes[node].widget && form.instances[instance].kept[node] {
                    form.handle(instance, tree.nodes[node].root);
                }
            }
        }

        self.write_fields(&mut form, &main)?;
        self.write_form(&form)
    }

    /// Gives each output field its id, registers the fields of the main
    /// instances in their scopes, and writes the fields and the edits of
    /// the widgets.
    fn write_fields(&mut self, form: &mut Form<'s, 'a>, main: &[usize]) -> Result<()> {
        for index in 0..form.fields.len() {
            form.fields[index].id = match form.fields[index].widget {
                Some(widget) => widget,
                None => self.alloc()?,
            };
        }
        for (scope, &instance) in main.iter().enumerate() {
            let tree = form.trees[scope];
            let state = &form.instances[instance];
            for (index, node) in tree.nodes.iter().enumerate() {
                if node.widget {
                    continue;
                }
                match state.out.get(&index) {
                    Some(&field) => {
                        self.scopes[scope]
                            .objects
                            .insert(node.id, form.fields[field].id);
                    }
                    None => {
                        self.scopes[scope].removed.insert(node.id);
                    }
                }
            }
        }
        for index in 0..form.fields.len() {
            let field = &form.fields[index];
            let id = field.id;
            let parent = field.parent.map(|parent| form.fields[parent].id);
            let mut kids = Vec::with_capacity(field.kids.len());
            for &kid in &field.kids {
                match kid {
                    OutKid::Field(kid) => kids.push(form.fields[kid].id),
                    OutKid::Widget(widget) => {
                        kids.push(widget);
                        self.widget_edits.insert(
                            widget,
                            WidgetEdit {
                                parent: Some(id),
                                ..WidgetEdit::default()
                            },
                        );
                    }
                }
            }
            let title = field.title.clone();
            if field.widget.is_some() {
                let edit = WidgetEdit {
                    parent,
                    title,
                    kids: (!kids.is_empty()).then_some(kids),
                };
                self.widget_edits.insert(id, edit);
                continue;
            }
            let scope = form.instances[field.instance].scope;
            let mut dict = form.trees[scope].nodes[field.node].dict.clone();
            remove_key(&mut dict, b"Parent");
            remove_key(&mut dict, b"Kids");
            let mut object = Object::Dictionary(dict);
            self.transform(&mut object, scope, None)?;
            if let Object::Dictionary(dict) = &mut object {
                if let Some(parent) = parent {
                    dict.set("Parent", parent);
                }
                if !kids.is_empty() {
                    dict.set(
                        "Kids",
                        Object::Array(kids.into_iter().map(Object::Reference).collect()),
                    );
                }
                if let Some(title) = title {
                    dict.set("T", Object::String(title, StringFormat::Literal));
                }
            }
            self.out.objects.insert(id, object);
        }
        Ok(())
    }

    /// Writes the output `/AcroForm`, and returns its id.
    fn write_form(&mut self, form: &Form<'s, 'a>) -> Result<Option<ObjectId>> {
        let base = self
            .base
            .and_then(|scope| Some((scope, self.source(scope).fields.form?)));
        if base.is_none() && form.top.is_empty() {
            return Ok(None);
        }
        let id = self.alloc()?;
        let mut object = match base {
            Some((scope, (form_id, dict))) => {
                if let Some(form_id) = form_id {
                    self.scopes[scope].objects.insert(form_id, id);
                }
                let mut dict = dict.clone();
                remove_key(&mut dict, b"Fields");
                let mut object = Object::Dictionary(dict);
                self.transform(&mut object, scope, None)?;
                object
            }
            None => Object::Dictionary(Dictionary::new()),
        };
        if let Object::Dictionary(dict) = &mut object {
            let fields = form
                .top
                .iter()
                .map(|&field| Object::Reference(form.fields[field].id))
                .collect();
            dict.set("Fields", Object::Array(fields));
        }
        self.out.objects.insert(id, object);
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use lopdf::{Document, Object, ObjectId};

    use super::super::testing::{Output, merge, part, select};
    use crate::merge::Part;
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
                .map(|t| String::from_utf8_lossy(t.as_str().unwrap()).into_owned());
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
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (Ann) /P 3 0 R \
                 /Rect [0 0 10 10] >>",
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
            .object(14, "<< /T (group) /Kids [15 0 R] >>")
            .object(
                15,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /V (x) /Parent 14 0 R \
                 /P 4 0 R /AA << /U << /S /GoTo /D [3 0 R /Fit] >> >> >>",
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
        let widget = |name: &str| {
            format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /P 3 0 R >>")
        };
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
}
