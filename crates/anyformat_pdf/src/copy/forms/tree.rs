//! The field tree of a source (§5 "Field trees" in the design).
//!
//! The engine reads the field tree of each source once
//! ([`FieldTree::read`]):
//!
//! - The walk starts at the fields of `/AcroForm /Fields`, in order, and
//!   follows `/Kids` depth first, without recursion. Each node is read once:
//!   a `/Kids` item that the walk has already met is skipped, so a `/Kids`
//!   chain that meets a node a second time stops there, and a node that two
//!   fields list belongs to the first. A `/Fields` item that the walk has
//!   already met as a kid is not a top-level field again.
//! - A node is an indirect dictionary that is not a page, a `/Pages` node,
//!   the catalog, or an annotation of a page other than a widget. Direct
//!   dictionaries in `/Fields` or `/Kids` are not fields: a field is an
//!   indirect object, and nothing can refer to a direct one.
//! - Then the walk climbs from each widget annotation of the pages, in page
//!   order, that it has not met: it follows `/Parent` up to a node that it
//!   has met, and adds the widget, and the nodes on the way, to the `/Kids`
//!   of that node (so a widget whose `/Parent` does not list it in `/Kids`
//!   is added to those `/Kids`). When the climb ends at a node without a
//!   `/Parent`, or at a node that it meets a second time (a cycle), that
//!   node is a top-level field, after the fields of `/Fields`, when the
//!   widget or a node on the way has `/T` or `/FT`, as a viewer shows such
//!   a widget as a field. A widget without both is not a field.
//! - A node is a widget when it is an annotation of a page. A widget
//!   dictionary that is not on a page is a field without widgets.
//!
//! Each kid has a larger index than its parent in [`FieldTree::nodes`].
//! The calculation order (`/CO`) keeps the items that are nodes, each once.
//!
//! The reader also finds the flat radio-button groups of the source
//! ([`FieldTree::groups`]), as LaTeX hyperref writes them: top-level fields
//! that are their own widget, without `/Parent` and kids, with `/FT /Btn`
//! and the Radio flag (bit 16 of `/Ff`), two or more with the same `/T`.
//! The engine joins each group into one field in the sources that are not
//! the base document (see `forms`). The group field has `/T`, and each
//! field entry of the first widget in page order that has it, and each
//! field trigger of `/AA` (K, F, V, C) of the first widget in page order
//! that has it. Its `/V` is the `/AS` of the first widget in page order
//! whose `/AS` is not `/Off`, or `/Off` when no widget is on.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::{FIELD_KEYS, FIELD_TRIGGERS};
use crate::copy::analysis::annotations;
use crate::tree::{PageRef, get, resolve};

/// The Radio flag of `/Ff`: bit 16.
const RADIO: i64 = 1 << 15;

/// A flat radio-button group of a source.
pub(crate) struct Group {
    /// The members, top-level nodes, in page order.
    pub(crate) members: Vec<usize>,
    /// The dictionary of the field that the members become kids of.
    pub(crate) dict: Dictionary,
}

/// A node of a field tree: a field, a widget, or both.
pub(crate) struct Node<'a> {
    /// The id of the node.
    pub(crate) id: ObjectId,
    pub(crate) dict: &'a Dictionary,
    /// The index of the parent, or `None` for a top-level field.
    pub(crate) parent: Option<usize>,
    /// The indices of the kids, in order.
    pub(crate) kids: Vec<usize>,
    /// true when the node is an annotation of a page.
    pub(crate) widget: bool,
    /// true when the node or one of its descendants is a widget.
    pub(crate) has_widget: bool,
    /// The index of the top-level field above the node (or the node).
    pub(crate) root: usize,
}

impl Node<'_> {
    /// The partial name of the node: its `/T` string.
    pub(crate) fn title(&self, doc: &Document) -> Option<Vec<u8>> {
        match get(doc, self.dict, b"T") {
            Some(Object::String(title, _)) => Some(title.clone()),
            _ => None,
        }
    }

    /// true when the node is a field: a node that is not a widget, a
    /// top-level node, a node with a name or with kids. The other nodes are
    /// the widgets of their parent.
    pub(crate) fn is_field(&self) -> bool {
        !self.widget || self.parent.is_none() || self.dict.has(b"T") || !self.kids.is_empty()
    }
}

/// The field tree of a source.
#[derive(Default)]
pub(crate) struct FieldTree<'a> {
    /// The `/AcroForm` dictionary of the source and its id.
    pub(crate) form: Option<(Option<ObjectId>, &'a Dictionary)>,
    /// The nodes, each after its parent.
    pub(crate) nodes: Vec<Node<'a>>,
    /// The top-level fields, in order.
    pub(crate) roots: Vec<usize>,
    /// The index of each node.
    pub(crate) index: HashMap<ObjectId, usize>,
    /// The flat radio-button groups, in the page order of their first
    /// member.
    pub(crate) groups: Vec<Group>,
    /// The group of each member.
    pub(crate) group_of: HashMap<usize, usize>,
    /// The position of each node in the calculation order (`/AcroForm
    /// /CO`). A node that occurs more than once has its first position.
    pub(crate) order: HashMap<usize, usize>,
}

impl<'a> FieldTree<'a> {
    /// Reads the field tree of a document. `annots` holds the annotations
    /// of the pages, and `skip` the objects that are never fields: the
    /// catalog, the pages, and the page-tree nodes.
    pub(crate) fn read(
        doc: &'a Document,
        catalog: Option<&'a Dictionary>,
        pages: &[PageRef],
        annots: &HashSet<ObjectId>,
        skip: impl Fn(ObjectId) -> bool,
    ) -> Self {
        let form = catalog
            .and_then(|catalog| catalog.get(b"AcroForm").ok())
            .and_then(|form| match resolve(doc, form) {
                (id, Object::Dictionary(dict)) => Some((id, dict)),
                _ => None,
            });
        // The position of each widget in page order.
        let mut order: HashMap<ObjectId, usize> = HashMap::new();
        for page in pages {
            for (id, _) in annotations(doc, page.id) {
                if let Some(id) = id {
                    let next = order.len();
                    order.entry(id).or_insert(next);
                }
            }
        }
        let mut reader = Reader {
            doc,
            annots,
            skip: &skip,
            tree: FieldTree {
                form,
                ..FieldTree::default()
            },
            dead: HashMap::new(),
        };
        if let Some((_, form)) = form
            && let Some(Object::Array(fields)) = get(doc, form, b"Fields")
        {
            for item in fields {
                if let Some((id, dict)) = reader.node(item)
                    && !reader.tree.index.contains_key(&id)
                {
                    reader.add(id, dict, None);
                }
            }
        }
        for page in pages {
            for (id, _) in annotations(doc, page.id) {
                if let Some(id) = id
                    && annots.contains(&id)
                    && !reader.tree.index.contains_key(&id)
                    && reader.node(&Object::Reference(id)).is_some()
                {
                    reader.climb(id);
                }
            }
        }
        let mut tree = reader.tree;
        for index in (0..tree.nodes.len()).rev() {
            let node = &mut tree.nodes[index];
            node.has_widget |= node.widget;
            if node.has_widget
                && let Some(parent) = node.parent
            {
                tree.nodes[parent].has_widget = true;
            }
        }
        for index in 0..tree.nodes.len() {
            tree.nodes[index].root = match tree.nodes[index].parent {
                Some(parent) => tree.nodes[parent].root,
                None => index,
            };
        }
        tree.find_groups(doc, &order);
        if let Some((_, form)) = form
            && let Some(Object::Array(items)) = get(doc, form, b"CO")
        {
            for (position, item) in items.iter().enumerate() {
                if let Object::Reference(id) = item
                    && let Some(&node) = tree.index.get(id)
                {
                    tree.order.entry(node).or_insert(position);
                }
            }
        }
        tree
    }

    /// Finds the flat radio-button groups. `order` is the page order of
    /// the widgets.
    fn find_groups(&mut self, doc: &Document, order: &HashMap<ObjectId, usize>) {
        let mut members: Vec<(usize, usize)> = self
            .roots
            .iter()
            .filter(|&&root| is_flat_radio(doc, &self.nodes[root]))
            .map(|&root| {
                (
                    order
                        .get(&self.nodes[root].id)
                        .copied()
                        .unwrap_or(usize::MAX),
                    root,
                )
            })
            .collect();
        members.sort_unstable();
        let mut by_name: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (_, root) in members {
            let Some(title) = self.nodes[root].title(doc) else {
                continue;
            };
            let group = *by_name.entry(super::name_key(&title)).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[group].push(root);
        }
        for members in groups.into_iter().filter(|members| members.len() > 1) {
            let dicts: Vec<&Dictionary> = members.iter().map(|&m| self.nodes[m].dict).collect();
            let index = self.groups.len();
            for &member in &members {
                self.group_of.insert(member, index);
            }
            self.groups.push(Group {
                dict: group_dict(doc, &dicts),
                members,
            });
        }
    }
}

/// true for a top-level radio button that is its own widget, without
/// `/Parent` and kids.
fn is_flat_radio(doc: &Document, node: &Node<'_>) -> bool {
    let dict = node.dict;
    let button = matches!(get(doc, dict, b"FT"), Some(Object::Name(name)) if name == b"Btn");
    let flags = match get(doc, dict, b"Ff") {
        Some(Object::Integer(flags)) => *flags,
        // Truncation is intended: a flag word written as a real.
        Some(Object::Real(flags)) => *flags as i64,
        _ => 0,
    };
    node.widget
        && node.kids.is_empty()
        && get(doc, dict, b"Parent").is_none()
        && button
        && flags & RADIO != 0
}

/// The dictionary of the field of a flat radio-button group with the
/// widgets `members`, in page order.
fn group_dict(doc: &Document, members: &[&Dictionary]) -> Dictionary {
    let mut dict = Dictionary::new();
    if let Some(title) = members.first().and_then(|first| first.get(b"T").ok()) {
        dict.set("T", title.clone());
    }
    for key in FIELD_KEYS {
        if key == b"V" {
            // The value is the state of the widget that is on.
            let on = members
                .iter()
                .find_map(|member| match get(doc, member, b"AS") {
                    Some(Object::Name(state)) if state != b"Off" => Some(state.clone()),
                    _ => None,
                });
            dict.set("V", Object::Name(on.unwrap_or_else(|| b"Off".to_vec())));
            continue;
        }
        if let Some(value) = members.iter().find_map(|member| member.get(key).ok()) {
            dict.set(key, value.clone());
        }
    }
    let mut actions = Dictionary::new();
    for key in FIELD_TRIGGERS {
        let action = members
            .iter()
            .find_map(|member| match get(doc, member, b"AA") {
                Some(Object::Dictionary(actions)) => actions.get(key).ok(),
                _ => None,
            });
        if let Some(action) = action {
            actions.set(key, action.clone());
        }
    }
    if !actions.is_empty() {
        dict.set("AA", actions);
    }
    dict
}

/// The state of [`FieldTree::read`].
struct Reader<'r, 'a> {
    doc: &'a Document,
    annots: &'r HashSet<ObjectId>,
    skip: &'r dyn Fn(ObjectId) -> bool,
    tree: FieldTree<'a>,
    /// The nodes of `/Parent` chains that ended at no field and have no
    /// name or type, and the top of each chain: a climb without a name that
    /// meets one stops there while the top is not in the tree, so that each
    /// chain is walked once.
    dead: HashMap<ObjectId, ObjectId>,
}

impl<'a> Reader<'_, 'a> {
    /// The node that `item` refers to, or `None` when it is not a node.
    fn node(&self, item: &Object) -> Option<(ObjectId, &'a Dictionary)> {
        let &Object::Reference(id) = item else {
            return None;
        };
        let dict = self.doc.get_dictionary(id).ok()?;
        if (self.skip)(id) {
            return None;
        }
        let widget = matches!(dict.get(b"Subtype"), Ok(Object::Name(name)) if name == b"Widget");
        if self.annots.contains(&id) && !widget {
            return None;
        }
        Some((id, dict))
    }

    /// Adds a node and its parent, and returns its index.
    fn push(&mut self, id: ObjectId, dict: &'a Dictionary, parent: Option<usize>) -> usize {
        let index = self.tree.nodes.len();
        self.tree.nodes.push(Node {
            id,
            dict,
            parent,
            kids: Vec::new(),
            widget: self.annots.contains(&id),
            has_widget: false,
            root: index,
        });
        self.tree.index.insert(id, index);
        match parent {
            Some(parent) => self.tree.nodes[parent].kids.push(index),
            None => self.tree.roots.push(index),
        }
        index
    }

    /// Adds a node below `parent`, and the nodes of its `/Kids` that the
    /// walk has not met, depth first.
    fn add(&mut self, id: ObjectId, dict: &'a Dictionary, parent: Option<usize>) {
        let doc = self.doc;
        let kids = |dict: &'a Dictionary| -> Vec<&'a Object> {
            match get(doc, dict, b"Kids") {
                Some(Object::Array(items)) => items.iter().collect(),
                _ => Vec::new(),
            }
        };
        let first = self.push(id, dict, parent);
        let mut stack = vec![(first, kids(dict), 0)];
        while let Some((node, items, position)) = stack.last_mut() {
            let Some(&item) = items.get(*position) else {
                stack.pop();
                continue;
            };
            *position += 1;
            let node = *node;
            if let Some((kid, kid_dict)) = self.node(item)
                && !self.tree.index.contains_key(&kid)
            {
                let index = self.push(kid, kid_dict, Some(node));
                stack.push((index, kids(kid_dict), 0));
            }
        }
    }

    /// Adds a widget that the walk from `/Fields` did not meet, with the
    /// nodes of its `/Parent` chain.
    fn climb(&mut self, widget: ObjectId) {
        let has_name = |id: ObjectId| {
            self.doc
                .get_dictionary(id)
                .is_ok_and(|dict| dict.has(b"T") || dict.has(b"FT"))
        };
        let mut chain = vec![widget];
        let mut seen = HashSet::from([widget]);
        let mut attach = None;
        // A chain without a name stops at a dead node: the rest of the
        // chain has no name and no field either.
        let mut named = has_name(widget);
        let mut top = None;
        while let Some(&last) = chain.last() {
            let Ok(dict) = self.doc.get_dictionary(last) else {
                break;
            };
            let Some((parent, _)) = dict.get(b"Parent").ok().and_then(|p| self.node(p)) else {
                break;
            };
            if let Some(&index) = self.tree.index.get(&parent) {
                attach = Some(index);
                break;
            }
            if !named
                && let Some(&dead_top) = self.dead.get(&parent)
                && !self.tree.index.contains_key(&dead_top)
            {
                top = Some(dead_top);
                break;
            }
            if !seen.insert(parent) {
                // A cycle: the node met a second time is the top.
                if let Some(position) = chain.iter().position(|&id| id == parent) {
                    chain.truncate(position + 1);
                }
                break;
            }
            named |= has_name(parent);
            chain.push(parent);
        }
        let named = named || chain.iter().any(|&id| has_name(id));
        if attach.is_none() && !named {
            if let Some(top) = top.or_else(|| chain.last().copied()) {
                self.dead.extend(chain.into_iter().map(|id| (id, top)));
            }
            return;
        }
        let mut parent = attach;
        for &id in chain.iter().rev() {
            if let Some(&index) = self.tree.index.get(&id) {
                // The `/Kids` of a node above listed it.
                parent = Some(index);
                continue;
            }
            let Ok(dict) = self.doc.get_dictionary(id) else {
                return;
            };
            let index = self.tree.nodes.len();
            self.add(id, dict, parent);
            parent = Some(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::copy::Source;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    /// The tree as (id number, parent id number, widget) in index order,
    /// and the id numbers of the roots.
    type Shape = (Vec<(u32, Option<u32>, bool)>, Vec<u32>);

    fn shape(data: &[u8]) -> Shape {
        let loaded = load(data, None).unwrap();
        let source = Source::new(&loaded);
        let tree = &source.fields;
        for (index, node) in tree.nodes.iter().enumerate() {
            for &kid in &node.kids {
                assert!(kid > index);
                assert_eq!(tree.nodes[kid].parent, Some(index));
            }
        }
        let nodes = tree
            .nodes
            .iter()
            .map(|node| {
                let parent = node.parent.map(|parent| tree.nodes[parent].id.0);
                (node.id.0, parent, node.widget)
            })
            .collect();
        let roots = tree
            .roots
            .iter()
            .map(|&root| tree.nodes[root].id.0)
            .collect();
        (nodes, roots)
    }

    fn document(fields: &str, annots: &str, objects: &[(u32, &str)]) -> Vec<u8> {
        let mut builder = PdfBuilder::new("1.7")
            .object(
                1,
                &format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] >> >>"),
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                &format!("<< /Type /Page /Parent 2 0 R /Annots [{annots}] >>"),
            );
        for &(number, body) in objects {
            builder = builder.object(number, body);
        }
        builder.build("/Root 1 0 R")
    }

    #[test]
    fn reads_the_fields_and_their_widgets() {
        // Field 10 has the widgets 11 and 12; 13 is a field that is its own
        // widget; 14 has no widget; 15 is a link, not a field.
        let data = document(
            "10 0 R 13 0 R 14 0 R 3 0 R 15 0 R",
            "11 0 R 12 0 R 13 0 R 15 0 R",
            &[
                (10, "<< /FT /Tx /T (a) /Kids [11 0 R 12 0 R] >>"),
                (11, "<< /Subtype /Widget /Parent 10 0 R >>"),
                (12, "<< /Subtype /Widget /Parent 10 0 R >>"),
                (13, "<< /Subtype /Widget /FT /Btn /T (b) >>"),
                (14, "<< /FT /Tx /T (c) >>"),
                (15, "<< /Subtype /Link >>"),
            ],
        );
        let (nodes, roots) = shape(&data);
        assert_eq!(
            nodes,
            [
                (10, None, false),
                (11, Some(10), true),
                (12, Some(10), true),
                (13, None, true),
                (14, None, false),
            ]
        );
        assert_eq!(roots, [10, 13, 14]);
        let loaded = load(&data, None).unwrap();
        let source = Source::new(&loaded);
        let tree = &source.fields;
        assert!(tree.nodes[0].has_widget && tree.nodes[0].is_field());
        assert!(!tree.nodes[1].is_field());
        assert!(tree.nodes[3].is_field());
        assert!(!tree.nodes[4].has_widget);
        assert_eq!(tree.nodes[2].root, 0);
        assert_eq!(tree.nodes[0].title(source.doc), Some(b"a".to_vec()));
    }

    #[test]
    fn adds_widgets_that_the_kids_do_not_list() {
        // Widget 12 names 10 as its parent, but 10 does not list it. Widget
        // 13 and its parent 14 are not in `/Fields`. Widget 16 has no name
        // and no type, and is not a field.
        let data = document(
            "10 0 R",
            "11 0 R 12 0 R 13 0 R 16 0 R",
            &[
                (10, "<< /FT /Tx /T (a) /Kids [11 0 R] >>"),
                (11, "<< /Subtype /Widget /Parent 10 0 R >>"),
                (12, "<< /Subtype /Widget /Parent 10 0 R >>"),
                (13, "<< /Subtype /Widget /Parent 14 0 R >>"),
                (14, "<< /T (orphan) /Kids [15 0 R 13 0 R] >>"),
                (15, "<< /T (kid) >>"),
                (16, "<< /Subtype /Widget >>"),
            ],
        );
        let (nodes, roots) = shape(&data);
        assert_eq!(
            nodes,
            [
                (10, None, false),
                (11, Some(10), true),
                (12, Some(10), true),
                (14, None, false),
                (15, Some(14), false),
                (13, Some(14), true),
            ]
        );
        assert_eq!(roots, [10, 14]);
    }

    #[test]
    fn stops_at_cycles() {
        // `/Kids`: 10 -> 11 -> 10, and 11 is also in `/Fields`. `/Parent`:
        // 20 -> 21 -> 22 -> 21: 21 is met a second time, so it is the top.
        let data = document(
            "10 0 R 11 0 R",
            "12 0 R 20 0 R",
            &[
                (10, "<< /T (a) /Kids [11 0 R 10 0 R] >>"),
                (11, "<< /T (b) /Parent 10 0 R /Kids [10 0 R 12 0 R] >>"),
                (12, "<< /Subtype /Widget /Parent 11 0 R >>"),
                (20, "<< /Subtype /Widget /Parent 21 0 R >>"),
                (21, "<< /T (c) /Parent 22 0 R >>"),
                (22, "<< /T (d) /Parent 21 0 R >>"),
            ],
        );
        let (nodes, roots) = shape(&data);
        assert_eq!(
            nodes,
            [
                (10, None, false),
                (11, Some(10), false),
                (12, Some(11), true),
                (21, None, false),
                (20, Some(21), true),
            ]
        );
        assert_eq!(roots, [10, 21]);

        // Chains without a name are walked once. 40 and 41 share the chain
        // 42 -> 43, which has no name; 44 has a name and the parent 43, so
        // 43 becomes a top-level field, and 41 (later in page order) then
        // joins it through 42. 40 came first and is not a field.
        let data = document(
            "",
            "40 0 R 44 0 R 41 0 R",
            &[
                (40, "<< /Subtype /Widget /Parent 42 0 R >>"),
                (41, "<< /Subtype /Widget /Parent 42 0 R >>"),
                (42, "<< /Parent 43 0 R >>"),
                (43, "<< >>"),
                (44, "<< /Subtype /Widget /T (e) /Parent 43 0 R >>"),
            ],
        );
        let (nodes, roots) = shape(&data);
        assert_eq!(
            nodes,
            [
                (43, None, false),
                (44, Some(43), true),
                (42, Some(43), false),
                (41, Some(42), true),
            ]
        );
        assert_eq!(roots, [43]);

        // A cycle without a name: 30 -> 31 -> 30.
        let data = document(
            "",
            "30 0 R",
            &[
                (30, "<< /Subtype /Widget /Parent 31 0 R >>"),
                (31, "<< /Parent 30 0 R >>"),
            ],
        );
        assert_eq!(shape(&data), (Vec::new(), Vec::new()));
    }
}
