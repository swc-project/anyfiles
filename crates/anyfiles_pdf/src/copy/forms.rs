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
//! - **Flat radio-button groups.** In the scopes that are not the base
//!   document, the members of each flat radio-button group of the source
//!   (see `tree`) become widgets of one new field before the fields are
//!   added to the output: they lose their field entries and get the group
//!   field as `/Parent`. The field tree of the base document does not
//!   change.
//! - **Order.** The top-level fields of the base document come first, in
//!   the order of the base `/Fields`. Then the top-level fields of the
//!   other instances follow in output page order: a field comes at the
//!   first page of the output with one of its widgets, in the order of the
//!   page's `/Annots`.
//! - **Name conflicts.** A top-level field of an instance whose name a
//!   field of another instance already has in the output conflicts. The
//!   fields of one instance never conflict with each other. Names are
//!   compared as text (see [`name_key`]), so a name in PDFDocEncoding and
//!   the same name in UTF-16BE are one name.
//! - **`'rename'`.** The `/T` of the later top-level field gets the suffix
//!   `_2`, or the next free number. All top-level fields with one name in
//!   one instance get the same new name, so a flat radio-button group stays
//!   one group.
//! - **`'join'`.** The later field joins the first field with the name,
//!   which keeps its value and its entries. When both are terminal fields
//!   (fields whose kids are widgets, or that are their own widget), the
//!   widgets of the later field become kids of the first field; a widget
//!   that was its own field loses its field entries. When the first field
//!   is its own widget, it is split first: a new field object takes the
//!   field entries, and the widget becomes its first kid, also in a base
//!   document. When both are parent fields, each kid of the later field
//!   joins the kid of the first field with the same name, or becomes a new
//!   kid of the first field. When the shapes differ (a terminal field
//!   against a parent field, at any level), the fields cannot be one field,
//!   and the later field is renamed as with `'rename'`.
//! - **Output objects.** The engine writes each field that is not a widget
//!   itself, with new `/Parent` and `/Kids`. The main instance of a scope
//!   registers its fields in the scope ([`Scope::objects`]), so that other
//!   references to them map to the new objects; the fields that leave the
//!   tree are in [`Scope::removed`]. The widgets are annotations of the
//!   pages: `copy_page` applies a [`WidgetEdit`] to each widget copy, which
//!   sets its `/Parent` (and `/T`, for a renamed field that is its own
//!   widget), and removes the field entries of a widget that joins another
//!   field. A field that joins another field is not written; the main
//!   instance maps its id to the field that it joins.
//! - **Defaults.** The output form gets `/DA`, `/Q`, `/DR`, and
//!   `/NeedAppearances` from the forms of the sources, the copied top-level
//!   fields get the `/DA` and `/Q` of their source where it differs, and
//!   `/DA` strings change with renamed fonts (see `resources`).
//! - **Calculation order.** The output `/CO` has, for each instance in
//!   output order (the base document first, then the order of the first
//!   top-level field of each instance in `/Fields`), the fields of the
//!   source `/CO` that the instance has, in the order of the source `/CO`.
//!   A field that leaves the output, or that joins another field, is not in
//!   `/CO`; a member of a flat radio-button group stands for its group. The
//!   output has no `/CO` when it is empty.
//! - **XFA forms.** The `/XFA` of a source stays only when the output has
//!   the same fields as the source: each page of the source is in the
//!   output once, in one scope, the scope keeps every field of the source
//!   and joins no flat radio-button group, and the output has no other
//!   fields (so nothing is renamed, joined, or split). Otherwise `/XFA`
//!   would describe fields that are not in the output, and it is removed;
//!   viewers then show the AcroForm. When two sources without fields (two
//!   dynamic XFA forms) would keep it, it is removed too.
//! - **The form.** The output `/AcroForm` is a copy of the base form (its
//!   settings, for example `/SigFlags`), or a new dictionary, with the new
//!   `/Fields` and defaults. The output has no `/AcroForm` when it has no
//!   fields and the base document has no form.
//!
//! [`Scope::objects`]: super::Scope::objects
//! [`Scope::removed`]: super::Scope::removed

mod model;
mod resources;
mod tree;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId, StringFormat};

use self::model::{Form, NodeRef, OutKid};
use self::resources::Defaults;
pub(crate) use self::resources::rename_da;
pub(crate) use self::tree::FieldTree;
use super::{Copier, Occurrence, remove_key};
use crate::error::Result;
use crate::merge::FormFields;
use crate::tree::resolve;

/// The entries of a field dictionary that a widget does not have: the
/// entries of all fields, of variable-text fields, of choice fields, of
/// text fields, and of signature fields (ISO 32000-2, 12.7.4). `/T`,
/// `/Parent`, `/Kids`, and `/AA` are handled on their own.
const FIELD_KEYS: [&[u8]; 17] = [
    b"FT", b"Ff", b"V", b"DV", b"DA", b"DR", b"Q", b"DS", b"RV", b"Opt", b"TI", b"I", b"TU", b"TM",
    b"MaxLen", b"Lock", b"SV",
];

/// The key that compares a partial field name (`/T`) as text: the UTF-8
/// bytes of the decoded text string (ISO 32000-2, 7.9.2.2), so that the
/// same name in PDFDocEncoding, UTF-16BE, and UTF-8 is one key. A name that
/// is not a valid text string keeps its bytes after a 0xFF byte, which no
/// UTF-8 text has.
pub(crate) fn name_key(title: &[u8]) -> Vec<u8> {
    match lopdf::decode_text_string(&Object::String(title.to_vec(), StringFormat::Literal)) {
        Ok(text) => text.into_bytes(),
        Err(_) => std::iter::once(0xFF).chain(title.iter().copied()).collect(),
    }
}

/// The triggers of a field's `/AA`: keystroke, format, validate, and
/// calculate. The other triggers belong to the widget annotation.
const FIELD_TRIGGERS: [&[u8]; 4] = [b"K", b"F", b"V", b"C"];

/// Splits a field dictionary that is also a widget (or a widget that joins
/// another field) into its field entries, which the function returns, and
/// its widget entries, which stay in `dict`. `/AA` is resolved in `doc`
/// and split by trigger.
fn split_field_entries(dict: &mut Dictionary, doc: &lopdf::Document) -> Dictionary {
    let mut field = Dictionary::new();
    if let Some(title) = remove_key(dict, b"T") {
        field.set("T", title);
    }
    for key in FIELD_KEYS {
        if let Some(value) = remove_key(dict, key) {
            field.set(key, value);
        }
    }
    if let Ok(actions) = dict.get(b"AA")
        && let Object::Dictionary(actions) = resolve(doc, actions).1
    {
        let mut widget = actions.clone();
        let mut own = Dictionary::new();
        for key in FIELD_TRIGGERS {
            if let Some(action) = remove_key(&mut widget, key) {
                own.set(key, action);
            }
        }
        if !own.is_empty() {
            field.set("AA", own);
            if widget.is_empty() {
                remove_key(dict, b"AA");
            } else {
                dict.set("AA", widget);
            }
        }
    }
    field
}

/// What the form step changes on the copy of a widget annotation (see
/// `copy_page`).
#[derive(Debug, Default)]
pub(super) struct WidgetEdit {
    /// Remove the field entries: the widget is now a kid of another field.
    pub(super) strip: bool,
    /// The parent field, or `None` for a top-level field.
    pub(super) parent: Option<ObjectId>,
    /// The new partial name of a renamed field.
    pub(super) title: Option<Vec<u8>>,
    /// The kids of a widget that is also a field with kids.
    pub(super) kids: Option<Vec<ObjectId>>,
    /// The form defaults of a top-level field.
    pub(super) set: Vec<(&'static [u8], Object)>,
}

impl WidgetEdit {
    /// Applies the first part of the edit to the copy of a widget, before
    /// its references are mapped. `doc` is the source.
    pub(super) fn prepare(&self, annot: &mut Dictionary, doc: &lopdf::Document) {
        if self.strip {
            split_field_entries(annot, doc);
        }
    }

    /// Applies the rest of the edit to the copy of a widget, after its
    /// references are mapped.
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
        for (key, value) in self.set {
            annot.set(key, value);
        }
    }
}

impl<'s, 'a> Copier<'s, 'a> {
    /// Builds the output form, and returns the id of the output
    /// `/AcroForm`, or `None` when the output has none. Call it after the
    /// annotations of the occurrences are planned and before the pages are
    /// copied: it registers the fields in the scopes, and the edits of the
    /// widget copies.
    pub(super) fn forms(
        &mut self,
        occurrences: &[Occurrence<'a>],
        mode: FormFields,
    ) -> Result<Option<ObjectId>> {
        let scope_count = self.scopes.len();
        let mut form = Form::new(
            mode,
            (0..scope_count)
                .map(|scope| &self.source(scope).fields)
                .collect(),
            (0..scope_count)
                .map(|scope| self.source(scope).doc)
                .collect(),
        );
        // The main instance of each scope: the widgets of the first
        // occurrences of its pages.
        let mut main = Vec::with_capacity(scope_count);
        for scope in 0..scope_count {
            let tree = form.trees[scope];
            let widgets = self.scopes[scope]
                .annots
                .iter()
                .filter_map(|(id, &out)| {
                    let node = *tree.index.get(id)?;
                    tree.nodes[node].widget.then_some((node, out))
                })
                .collect();
            main.push(form.add_instance(scope, widgets, Some(scope) == self.base, true));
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
            instance_of.push(
                (!widgets.is_empty())
                    .then(|| form.add_instance(scope, widgets, Some(scope) == self.base, false)),
            );
        }

        // The fields of the base document first, then the others in page
        // order.
        if let Some(base) = self.base {
            let instance = main[base];
            for root in form.roots(instance) {
                if form.kept(instance, root) {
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
                if tree.nodes[node].widget && form.instances[instance].kept.contains(&node) {
                    form.handle(instance, form.root_of(instance, node));
                }
            }
        }

        let defaults = self.form_defaults(&form)?;
        self.write_fields(&mut form, &main, &defaults)?;
        let order = form.calculation_order();
        let xfa = self.xfa(&form, occurrences, &main)?;
        self.write_form(&form, defaults, order, xfa)
    }

    /// The `/XFA` of the output, or `None` when it has none (see the module
    /// documentation).
    fn xfa(
        &mut self,
        form: &Form<'s, 'a>,
        occurrences: &[Occurrence<'a>],
        main: &[usize],
    ) -> Result<Option<Object>> {
        let mut scopes_of_source = vec![0usize; self.sources.len()];
        for scope in &self.scopes {
            scopes_of_source[scope.source] += 1;
        }
        let with_fields: HashSet<usize> = form.fields.iter().map(|field| field.instance).collect();
        // The scopes whose source has `/XFA` and whose fields stay as they
        // are, apart from the page count.
        let mut candidates: HashMap<usize, (&Object, Vec<usize>)> = HashMap::new();
        for scope in 0..self.scopes.len() {
            let source = self.source(scope);
            let Some(xfa) = source
                .fields
                .form
                .and_then(|(_, dict)| dict.get(b"XFA").ok())
                .filter(|xfa| !matches!(xfa, Object::Null))
            else {
                continue;
            };
            let state = &form.instances[main[scope]];
            let same_fields = state.kept.len() == source.fields.nodes.len()
                && !state.grouped
                && with_fields.iter().all(|&instance| instance == main[scope]);
            if scopes_of_source[self.scopes[scope].source] == 1 && same_fields {
                candidates.insert(scope, (xfa, vec![0; source.pages.len()]));
            }
        }
        if candidates.is_empty() {
            return Ok(None);
        }
        for occurrence in occurrences {
            if let Some((_, copies)) = candidates.get_mut(&occurrence.scope)
                && let Some(count) = copies.get_mut(occurrence.index)
            {
                *count += 1;
            }
        }
        let mut kept = candidates
            .into_iter()
            .filter(|(_, (_, copies))| copies.iter().all(|&count| count == 1));
        let (Some((scope, (xfa, _))), None) = (kept.next(), kept.next()) else {
            // No form, or two forms that cannot both describe the output.
            return Ok(None);
        };
        let mut xfa = xfa.clone();
        self.transform(&mut xfa, scope, None)?;
        Ok(Some(xfa))
    }

    /// Gives each output field its id, registers the fields of the main
    /// instances in their scopes, and writes the fields and the edits of
    /// the widgets.
    fn write_fields(
        &mut self,
        form: &mut Form<'s, 'a>,
        main: &[usize],
        defaults: &Defaults,
    ) -> Result<()> {
        for index in 0..form.fields.len() {
            let field = &form.fields[index];
            form.fields[index].id = match field.widget {
                _ if field.joined.is_some() => (0, 0),
                Some(widget) if !field.split => widget,
                _ => self.alloc()?,
            };
        }
        for (scope, &instance) in main.iter().enumerate() {
            let tree = form.trees[scope];
            let state = &form.instances[instance];
            for (index, node) in tree.nodes.iter().enumerate() {
                if node.widget {
                    continue;
                }
                match state.out.get(&NodeRef::Node(index)) {
                    Some(&field) => {
                        let id = form.fields[form.target(field)].id;
                        self.scopes[scope].objects.insert(node.id, id);
                    }
                    None => {
                        self.scopes[scope].removed.insert(node.id);
                    }
                }
            }
        }
        for index in 0..form.fields.len() {
            let field = &form.fields[index];
            if field.joined.is_some() {
                continue;
            }
            let id = field.id;
            let parent = field.parent.map(|parent| form.fields[parent].id);
            let mut kids = Vec::with_capacity(field.kids.len());
            for &kid in &field.kids {
                match kid {
                    OutKid::Field(kid) => kids.push(form.fields[kid].id),
                    OutKid::Widget(widget, strip) => {
                        kids.push(widget);
                        self.widget_edits.insert(
                            widget,
                            WidgetEdit {
                                strip,
                                parent: Some(id),
                                ..WidgetEdit::default()
                            },
                        );
                    }
                }
            }
            let title = field.title.clone();
            let scope = form.instances[field.instance].scope;
            let source = self.scopes[scope].source;
            let source_dict = form.dict(field.instance, field.node);
            // The defaults of the source of a top-level field.
            let set: Vec<(&'static [u8], Object)> = match field.parent {
                Some(_) => Vec::new(),
                None => defaults.fields[source]
                    .iter()
                    .filter(|(key, _)| !source_dict.has(key))
                    .cloned()
                    .collect(),
            };
            if field.widget.is_some() && !field.split {
                let edit = WidgetEdit {
                    parent,
                    title,
                    kids: (!kids.is_empty()).then_some(kids),
                    set,
                    ..WidgetEdit::default()
                };
                self.widget_edits.insert(id, edit);
                continue;
            }
            let doc = form.docs[scope];
            let mut dict = source_dict.clone();
            if field.split {
                // The field entries of a field that was its own widget.
                dict = split_field_entries(&mut dict, doc);
            }
            remove_key(&mut dict, b"Parent");
            remove_key(&mut dict, b"Kids");
            rename_da(&mut dict, doc, &self.font_renames[source]);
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
                for (key, value) in set {
                    dict.set(key, value);
                }
            }
            self.out.objects.insert(id, object);
        }
        Ok(())
    }

    /// Writes the output `/AcroForm`, and returns its id.
    fn write_form(
        &mut self,
        form: &Form<'s, 'a>,
        defaults: Defaults,
        order: Vec<ObjectId>,
        xfa: Option<Object>,
    ) -> Result<Option<ObjectId>> {
        let base = self
            .base
            .and_then(|scope| Some((scope, self.source(scope).fields.form?)));
        if base.is_none() && form.top.is_empty() && xfa.is_none() {
            return Ok(None);
        }
        let id = self.alloc()?;
        let mut object = match base {
            Some((scope, (form_id, dict))) => {
                if let Some(form_id) = form_id {
                    self.scopes[scope].objects.insert(form_id, id);
                }
                let mut dict = dict.clone();
                for key in [
                    b"Fields".as_slice(),
                    b"CO",
                    b"DA",
                    b"Q",
                    b"DR",
                    b"NeedAppearances",
                    b"XFA",
                ] {
                    remove_key(&mut dict, key);
                }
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
                .filter(|&&field| form.fields[field].joined.is_none())
                .map(|&field| Object::Reference(form.fields[field].id))
                .collect();
            dict.set("Fields", Object::Array(fields));
            for (key, value) in defaults.entries {
                dict.set(key, value);
            }
            if !order.is_empty() {
                let order = order.into_iter().map(Object::Reference).collect();
                dict.set("CO", Object::Array(order));
            }
            if let Some(xfa) = xfa {
                dict.set("XFA", xfa);
            }
        }
        self.out.objects.insert(id, object);
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests;
