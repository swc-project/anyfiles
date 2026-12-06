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

mod resources;
mod tree;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId, StringFormat};

use self::resources::Defaults;
pub(crate) use self::resources::rename_da;
pub(crate) use self::tree::FieldTree;
use super::names::suffixed;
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

/// A node of the field tree of an instance: a node of the source, or a
/// flat radio-button group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum NodeRef {
    Node(usize),
    Group(usize),
}

/// The fields of one scope, or of one later occurrence of a page.
struct Instance {
    scope: usize,
    /// true when the flat radio-button groups of the source are joined.
    grouped: bool,
    /// The copy of each widget of the instance: the node and the output id.
    widgets: HashMap<usize, ObjectId>,
    /// The nodes that the instance keeps.
    kept: HashSet<usize>,
    /// The names of the top-level fields that the instance keeps, as
    /// [`name_key`] gives them.
    names: HashSet<Vec<u8>>,
    /// The new names of the top-level fields of the instance, by the
    /// [`name_key`] of the old name.
    renames: HashMap<Vec<u8>, Vec<u8>>,
    /// The top-level fields of the instance that are in the output.
    handled: HashSet<NodeRef>,
    /// The output field of each node.
    out: HashMap<NodeRef, usize>,
}

/// A kid of an output field.
#[derive(Clone, Copy, Debug)]
enum OutKid {
    /// Another output field.
    Field(usize),
    /// The copy of a widget, and whether it loses its field entries.
    Widget(ObjectId, bool),
}

/// The shape of an output field, for `'join'`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Its kids are widgets, or it is its own widget, or it has no kids.
    Terminal,
    /// Its kids are fields.
    Parent,
    /// Both.
    Mixed,
}

/// A field of the output.
struct OutField {
    instance: usize,
    /// The node of the source.
    node: NodeRef,
    /// The new partial name of a renamed top-level field.
    title: Option<Vec<u8>>,
    parent: Option<usize>,
    kids: Vec<OutKid>,
    /// The number of fields and of widgets in `kids`.
    counts: (usize, usize),
    /// The copy of the widget of a field that is its own widget.
    widget: Option<ObjectId>,
    /// true when `'join'` splits the field from its own widget.
    split: bool,
    /// The field that this field joins.
    joined: Option<usize>,
    /// The id of the field in the output.
    id: ObjectId,
}

/// The output form while the engine builds it.
struct Form<'s, 'a> {
    mode: FormFields,
    trees: Vec<&'s FieldTree<'a>>,
    docs: Vec<&'a lopdf::Document>,
    instances: Vec<Instance>,
    fields: Vec<OutField>,
    /// The top-level fields of the output, in order.
    top: Vec<usize>,
    /// Each top-level name in the output, as [`name_key`] gives it: the
    /// instance and the field that have it first.
    used: HashMap<Vec<u8>, (usize, usize)>,
    /// The next suffix to try for each renamed name (by its [`name_key`]),
    /// so that many copies of one field do not try the same suffixes
    /// again.
    next: HashMap<Vec<u8>, usize>,
}

impl Form<'_, '_> {
    /// Adds an instance of `scope` with its widgets, and returns its index.
    /// `base` is true for the scope of the base document, and `main` for
    /// the main instance of a scope.
    fn add_instance(
        &mut self,
        scope: usize,
        widgets: HashMap<usize, ObjectId>,
        base: bool,
        main: bool,
    ) -> usize {
        let tree = self.trees[scope];
        let doc = self.docs[scope];
        let mut seeds: Vec<usize> = widgets.keys().copied().collect();
        if base && main {
            // The fields without widgets stay, once, in the base document.
            seeds.extend((0..tree.nodes.len()).filter(|&node| !tree.nodes[node].has_widget));
        }
        // The seeds and their ancestors. The work is linear in the number
        // of nodes that the instance keeps.
        let mut kept = HashSet::new();
        for seed in seeds {
            let mut node = Some(seed);
            while let Some(index) = node {
                if !kept.insert(index) {
                    break;
                }
                node = tree.nodes[index].parent;
            }
        }
        let names = kept
            .iter()
            .filter(|&&node| tree.nodes[node].parent.is_none())
            .filter_map(|&node| tree.nodes[node].title(doc))
            .map(|title| name_key(&title))
            .collect();
        self.instances.push(Instance {
            scope,
            grouped: !base && !tree.groups.is_empty(),
            widgets,
            kept,
            names,
            renames: HashMap::new(),
            handled: HashSet::new(),
            out: HashMap::new(),
        });
        self.instances.len() - 1
    }

    /// The top-level fields of the tree of an instance.
    fn roots(&self, instance: usize) -> Vec<NodeRef> {
        let state = &self.instances[instance];
        let tree = self.trees[state.scope];
        let mut groups = HashSet::new();
        tree.roots
            .iter()
            .filter_map(|&root| match tree.group_of.get(&root) {
                Some(&group) if state.grouped => {
                    groups.insert(group).then_some(NodeRef::Group(group))
                }
                _ => Some(NodeRef::Node(root)),
            })
            .collect()
    }

    /// The top-level field above the source node `node` in an instance.
    fn root_of(&self, instance: usize, node: usize) -> NodeRef {
        let state = &self.instances[instance];
        let tree = self.trees[state.scope];
        let root = tree.nodes[node].root;
        match tree.group_of.get(&root) {
            Some(&group) if state.grouped => NodeRef::Group(group),
            _ => NodeRef::Node(root),
        }
    }

    /// The kids of a node in the tree of an instance.
    fn kids(&self, instance: usize, node: NodeRef) -> &[usize] {
        let tree = self.trees[self.instances[instance].scope];
        match node {
            NodeRef::Node(node) => &tree.nodes[node].kids,
            NodeRef::Group(group) => &tree.groups[group].members,
        }
    }

    /// true when an instance keeps a node.
    fn kept(&self, instance: usize, node: NodeRef) -> bool {
        let state = &self.instances[instance];
        match node {
            NodeRef::Node(node) => state.kept.contains(&node),
            NodeRef::Group(_) => self
                .kids(instance, node)
                .iter()
                .any(|member| state.kept.contains(member)),
        }
    }

    /// true when a node is a field in the tree of an instance, and not a
    /// widget of its parent.
    fn is_field(&self, instance: usize, node: NodeRef) -> bool {
        let state = &self.instances[instance];
        let tree = self.trees[state.scope];
        match node {
            NodeRef::Node(node) if state.grouped && tree.group_of.contains_key(&node) => false,
            NodeRef::Node(node) => tree.nodes[node].is_field(),
            NodeRef::Group(_) => true,
        }
    }

    /// The source dictionary of a node in the tree of an instance.
    fn dict(&self, instance: usize, node: NodeRef) -> &Dictionary {
        let tree = self.trees[self.instances[instance].scope];
        match node {
            NodeRef::Node(node) => tree.nodes[node].dict,
            NodeRef::Group(group) => &tree.groups[group].dict,
        }
    }

    /// The partial name of a node in the tree of an instance.
    fn node_title(&self, instance: usize, node: NodeRef) -> Option<Vec<u8>> {
        let doc = self.docs[self.instances[instance].scope];
        match crate::tree::get(doc, self.dict(instance, node), b"T") {
            Some(Object::String(title, _)) => Some(title.clone()),
            _ => None,
        }
    }

    /// Adds the top-level field `root` of an instance to the output, once.
    fn handle(&mut self, instance: usize, root: NodeRef) {
        if !self.instances[instance].handled.insert(root) {
            return;
        }
        let field = self.add_fields(instance, root);
        self.top.push(field);
        let Some(title) = self.node_title(instance, root) else {
            return;
        };
        let name = name_key(&title);
        if let Some(new) = self.instances[instance].renames.get(&name) {
            self.fields[field].title = Some(new.clone());
            return;
        }
        match self.used.get(&name) {
            None => {
                self.used.insert(name, (instance, field));
            }
            Some(&(owner, _)) if owner == instance => {}
            Some(&(_, first)) if self.mode == FormFields::Join && self.joinable(first, field) => {
                self.join(first, field);
            }
            Some(_) => {
                let state = &mut self.instances[instance];
                let start = self.next.get(&name).copied().unwrap_or(2);
                let (n, new) = (start..)
                    .map(|n| (n, suffixed(&title, n)))
                    .find(|(_, new)| {
                        let key = name_key(new);
                        !self.used.contains_key(&key) && !state.names.contains(&key)
                    })
                    .unwrap_or_default();
                self.next.insert(name.clone(), n + 1);
                state.renames.insert(name, new.clone());
                self.used.insert(name_key(&new), (instance, field));
                self.fields[field].title = Some(new);
            }
        }
    }

    /// The partial name of an output field.
    fn title(&self, field: usize) -> Option<Vec<u8>> {
        let field = &self.fields[field];
        field
            .title
            .clone()
            .or_else(|| self.node_title(field.instance, field.node))
    }

    /// The kid of an output field with the partial name `name`, compared
    /// as text.
    fn kid_named(&self, field: usize, name: &[u8]) -> Option<usize> {
        let name = name_key(name);
        self.fields[field].kids.iter().find_map(|&kid| match kid {
            OutKid::Field(kid)
                if self.title(kid).map(|title| name_key(&title)) == Some(name.clone()) =>
            {
                Some(kid)
            }
            _ => None,
        })
    }

    /// Adds a kid to an output field.
    fn push_kid(&mut self, field: usize, kid: OutKid) {
        let field = &mut self.fields[field];
        match kid {
            OutKid::Field(_) => field.counts.0 += 1,
            OutKid::Widget(..) => field.counts.1 += 1,
        }
        field.kids.push(kid);
    }

    fn shape(&self, field: usize) -> Shape {
        let field = &self.fields[field];
        let fields = field.counts.0 > 0;
        let widgets = field.widget.is_some() || field.counts.1 > 0;
        match (fields, widgets) {
            (false, _) => Shape::Terminal,
            (true, false) => Shape::Parent,
            (true, true) => Shape::Mixed,
        }
    }

    /// true when the field `later` can join the field `first`: the fields
    /// and their kids with the same names have the same shapes.
    fn joinable(&self, first: usize, later: usize) -> bool {
        let mut stack = vec![(first, later)];
        while let Some((first, later)) = stack.pop() {
            let shape = self.shape(later);
            if shape != self.shape(first) || shape == Shape::Mixed {
                return false;
            }
            for &kid in &self.fields[later].kids {
                if let OutKid::Field(kid) = kid
                    && let Some(name) = self.title(kid)
                    && let Some(match_) = self.kid_named(first, &name)
                {
                    stack.push((match_, kid));
                }
            }
        }
        true
    }

    /// Joins the field `later` to the field `first` (see [`joinable`]).
    ///
    /// [`joinable`]: Self::joinable
    fn join(&mut self, first: usize, later: usize) {
        let mut stack = vec![(first, later)];
        while let Some((first, later)) = stack.pop() {
            self.fields[later].joined = Some(first);
            if self.shape(later) == Shape::Terminal {
                let target = &mut self.fields[first];
                if let Some(widget) = target.widget
                    && !target.split
                {
                    // The first field becomes a parent of its own widget.
                    target.split = true;
                    target.kids.insert(0, OutKid::Widget(widget, true));
                    target.counts.1 += 1;
                }
                let mut widgets: Vec<OutKid> = self.fields[later]
                    .widget
                    .map(|widget| OutKid::Widget(widget, true))
                    .into_iter()
                    .collect();
                widgets.extend(self.fields[later].kids.iter().copied());
                for widget in widgets {
                    self.push_kid(first, widget);
                }
                continue;
            }
            let kids = self.fields[later].kids.clone();
            for kid in kids {
                let OutKid::Field(kid) = kid else {
                    continue;
                };
                match self
                    .title(kid)
                    .and_then(|name| self.kid_named(first, &name))
                {
                    Some(match_) => stack.push((match_, kid)),
                    None => {
                        self.fields[kid].parent = Some(first);
                        self.push_kid(first, OutKid::Field(kid));
                    }
                }
            }
        }
    }

    /// The output `/CO`: the ids of the fields of the source `/CO` of each
    /// instance, with the instances in output order.
    fn calculation_order(&self) -> Vec<ObjectId> {
        let mut seen_instances = HashSet::new();
        let mut order = Vec::new();
        for &field in &self.top {
            let instance = self.fields[field].instance;
            if !seen_instances.insert(instance) {
                continue;
            }
            let state = &self.instances[instance];
            let tree = self.trees[state.scope];
            if tree.order.is_empty() {
                continue;
            }
            // The fields of the instance with their positions in the
            // source `/CO`; a group has the first position of its members.
            let mut entries: Vec<(usize, ObjectId)> = state
                .out
                .iter()
                .filter(|&(_, &field)| self.fields[field].joined.is_none())
                .filter_map(|(&node, &field)| {
                    let position = match node {
                        NodeRef::Node(node) => tree.order.get(&node).copied(),
                        NodeRef::Group(group) => tree.groups[group]
                            .members
                            .iter()
                            .filter_map(|member| tree.order.get(member).copied())
                            .min(),
                    }?;
                    Some((position, self.fields[field].id))
                })
                .collect();
            entries.sort_unstable();
            order.extend(entries.into_iter().map(|(_, id)| id));
        }
        order
    }

    /// The field that `field` is in the output: itself, or the field that
    /// it joins.
    fn target(&self, mut field: usize) -> usize {
        while let Some(first) = self.fields[field].joined {
            field = first;
        }
        field
    }

    /// Adds the output fields of the kept nodes of `root` and below, and
    /// returns the index of the field of `root`.
    fn add_fields(&mut self, instance: usize, root: NodeRef) -> usize {
        let first = self.fields.len();
        let mut stack = vec![(root, None)];
        while let Some((node, parent)) = stack.pop() {
            let state = &self.instances[instance];
            let widget = match node {
                NodeRef::Node(node) => state.widgets.get(&node).copied(),
                NodeRef::Group(_) => None,
            };
            if self.is_field(instance, node) {
                let kids: Vec<usize> = self
                    .kids(instance, node)
                    .iter()
                    .filter(|kid| state.kept.contains(kid))
                    .copied()
                    .collect();
                let index = self.fields.len();
                self.fields.push(OutField {
                    instance,
                    node,
                    title: None,
                    parent,
                    kids: Vec::new(),
                    counts: (0, 0),
                    widget,
                    split: false,
                    joined: None,
                    id: (0, 0),
                });
                if let Some(parent) = parent {
                    self.push_kid(parent, OutKid::Field(index));
                }
                stack.extend(
                    kids.into_iter()
                        .rev()
                        .map(|kid| (NodeRef::Node(kid), Some(index))),
                );
                self.instances[instance].out.insert(node, index);
            } else if let (Some(parent), Some(widget)) = (parent, widget) {
                // A member of a flat radio-button group loses its field
                // entries.
                let strip = matches!(self.fields[parent].node, NodeRef::Group(_));
                self.push_kid(parent, OutKid::Widget(widget, strip));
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
    pub(super) fn forms(
        &mut self,
        occurrences: &[Occurrence<'a>],
        mode: FormFields,
    ) -> Result<Option<ObjectId>> {
        let scope_count = self.scopes.len();
        let mut form = Form {
            mode,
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
            next: HashMap::new(),
        };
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
mod tests {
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
                .find(|dict| {
                    dict.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(part.as_bytes())
                })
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
}
