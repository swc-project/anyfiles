//! The in-memory form model used while building an output `/AcroForm`.
//!
//! Collects form instances (one main instance per copy scope, plus one per
//! repeated page occurrence), resolves top-level field name conflicts via
//! renaming or joining, and computes the output calculation order (`/CO`).

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::super::names::suffixed;
use super::name_key;
use super::tree::FieldTree;
use crate::merge::FormFields;

/// A node of the field tree of an instance: a node of the source, or a
/// flat radio-button group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum NodeRef {
    Node(usize),
    Group(usize),
}

/// The fields of one scope, or of one later occurrence of a page.
pub(super) struct Instance {
    pub(super) scope: usize,
    /// true when the flat radio-button groups of the source are joined.
    pub(super) grouped: bool,
    /// The copy of each widget of the instance: the node and the output id.
    widgets: HashMap<usize, ObjectId>,
    /// The nodes that the instance keeps.
    pub(super) kept: HashSet<usize>,
    /// The names of the top-level fields that the instance keeps, as
    /// [`name_key`] gives them.
    names: HashSet<Vec<u8>>,
    /// The new names of the top-level fields of the instance, by the
    /// [`name_key`] of the old name.
    renames: HashMap<Vec<u8>, Vec<u8>>,
    /// The top-level fields of the instance that are in the output.
    handled: HashSet<NodeRef>,
    /// The output field of each node.
    pub(super) out: HashMap<NodeRef, usize>,
}

/// A kid of an output field.
#[derive(Clone, Copy, Debug)]
pub(super) enum OutKid {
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
pub(super) struct OutField {
    pub(super) instance: usize,
    /// The node of the source.
    pub(super) node: NodeRef,
    /// The new partial name of a renamed top-level field.
    pub(super) title: Option<Vec<u8>>,
    pub(super) parent: Option<usize>,
    pub(super) kids: Vec<OutKid>,
    /// The number of fields and of widgets in `kids`.
    counts: (usize, usize),
    /// The first kid field with each name, by the [`name_key`] of the name,
    /// so that a lookup by name does not scan `kids`.
    kid_names: HashMap<Vec<u8>, usize>,
    /// The copy of the widget of a field that is its own widget.
    pub(super) widget: Option<ObjectId>,
    /// true when `'join'` splits the field from its own widget.
    pub(super) split: bool,
    /// The field that this field joins.
    pub(super) joined: Option<usize>,
    /// The id of the field in the output.
    pub(super) id: ObjectId,
}

/// The output form while the engine builds it.
pub(super) struct Form<'s, 'a> {
    mode: FormFields,
    pub(super) trees: Vec<&'s FieldTree<'a>>,
    pub(super) docs: Vec<&'a Document>,
    pub(super) instances: Vec<Instance>,
    pub(super) fields: Vec<OutField>,
    /// The top-level fields of the output, in order.
    pub(super) top: Vec<usize>,
    /// Each top-level name in the output, as [`name_key`] gives it: the
    /// instance and the field that have it first.
    used: HashMap<Vec<u8>, (usize, usize)>,
    /// The next suffix to try for each renamed name (by its [`name_key`]),
    /// so that many copies of one field do not try the same suffixes
    /// again.
    next: HashMap<Vec<u8>, usize>,
}

impl<'s, 'a> Form<'s, 'a> {
    /// Creates a new empty form builder for the given scope trees and
    /// documents.
    pub(super) fn new(
        mode: FormFields,
        trees: Vec<&'s FieldTree<'a>>,
        docs: Vec<&'a Document>,
    ) -> Self {
        Self {
            mode,
            trees,
            docs,
            instances: Vec::new(),
            fields: Vec::new(),
            top: Vec::new(),
            used: HashMap::new(),
            next: HashMap::new(),
        }
    }

    /// Adds an instance of `scope` with its widgets, and returns its index.
    /// `base` is true for the scope of the base document, and `main` for
    /// the main instance of a scope.
    pub(super) fn add_instance(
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
    pub(super) fn roots(&self, instance: usize) -> Vec<NodeRef> {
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
    pub(super) fn root_of(&self, instance: usize, node: usize) -> NodeRef {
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
    pub(super) fn kept(&self, instance: usize, node: NodeRef) -> bool {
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
    pub(super) fn dict(&self, instance: usize, node: NodeRef) -> &Dictionary {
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
    pub(super) fn handle(&mut self, instance: usize, root: NodeRef) {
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

    /// The first kid of an output field with the partial name `name`,
    /// compared as text.
    fn kid_named(&self, field: usize, name: &[u8]) -> Option<usize> {
        self.fields[field].kid_names.get(&name_key(name)).copied()
    }

    /// Adds a kid to an output field.
    fn push_kid(&mut self, field: usize, kid: OutKid) {
        // The title of a kid field does not change after it is a kid: only
        // the titles of top-level fields are set, and they have no parent.
        let key = match kid {
            OutKid::Field(kid) => self.title(kid).map(|title| name_key(&title)),
            OutKid::Widget(..) => None,
        };
        let field = &mut self.fields[field];
        match kid {
            OutKid::Field(kid) => {
                field.counts.0 += 1;
                if let Some(key) = key {
                    field.kid_names.entry(key).or_insert(kid);
                }
            }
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
    pub(super) fn calculation_order(&self) -> Vec<ObjectId> {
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
    pub(super) fn target(&self, mut field: usize) -> usize {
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
                    kid_names: HashMap::new(),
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
