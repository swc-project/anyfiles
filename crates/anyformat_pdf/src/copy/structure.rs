//! The structure tree of the base document (§5 "Document-level data of the
//! base document" in the design).
//!
//! Only the base document keeps its structure tree; the pages of the other
//! inputs are not tagged (see `copy_page`). The engine reads the structure
//! tree of each source once ([`StructTree::read`]) and builds the output
//! tree for the base scope ([`Copier::structure`]):
//!
//! - A content item of a structure element is a marked-content sequence (an
//!   MCID or an `/MCR`) or an object reference (`/OBJR`). Its page is its
//!   own `/Pg`, or else the `/Pg` of its element or of the nearest ancestor
//!   that has one. A content item is removed when its page, or the
//!   annotation of an `/OBJR`, is not in the output.
//! - A structure element is removed when it had kids and none stays, or
//!   when it had no kids and its `/Pg` is a page that is not in the output.
//!   So the parents of removed elements that keep nothing are removed too.
//!   An element that stays loses its `/Pg` when that page is not in the
//!   output.
//! - The remaining elements, `/Pg` entries, and object references point at
//!   the first occurrence of a page and at the annotations of the first
//!   occurrence.
//! - `/ParentTree` loses the entries of the removed pages and of their
//!   annotations; the entries of removed elements in the arrays of the
//!   remaining pages become null, so the MCIDs keep their positions. The
//!   keys are not renumbered, and `/ParentTreeNextKey` stays.
//! - `/IDTree` loses the names of removed elements.
//! - The later occurrences of a page are not in the structure tree: they
//!   have no `/StructParents`, and their annotations no `/StructParent`.
//!
//! The walk reads each element once, without recursion. An element that is
//! a kid of one of its descendants (a cycle) does not decide whether that
//! descendant stays.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::analysis::annotations;
use super::trees::{name_tree, number_tree};
use super::{Copier, remove_key};
use crate::error::Result;
use crate::tree::{get, resolve};

/// A kid of a structure element.
#[derive(Clone, Copy, Debug)]
enum Kid {
    /// An element, by its index in [`StructTree::elements`].
    Element(usize),
    /// A content item: its page and the object of an `/OBJR`.
    Content {
        page: Option<ObjectId>,
        object: Option<ObjectId>,
    },
    /// An element that is being read: a cycle.
    Cycle,
    /// Another object, for example a direct element dictionary.
    Other,
    /// Null, or a reference to a missing object.
    Null,
}

/// A structure element of a source.
struct Element<'a> {
    id: ObjectId,
    dict: &'a Dictionary,
    /// The kids, in the order of `/K`.
    kids: Vec<Kid>,
    /// The page of `/Pg`.
    page: Option<ObjectId>,
}

/// The structure tree of a source.
pub(crate) struct StructTree<'a> {
    /// The id of the structure tree root, or `None` for a direct
    /// dictionary.
    root_id: Option<ObjectId>,
    root: &'a Dictionary,
    /// The kids of the root.
    kids: Vec<Kid>,
    elements: Vec<Element<'a>>,
    /// The indices of the elements, each after its kids.
    post_order: Vec<usize>,
}

/// An element that the walk of the structure tree is reading.
struct Frame<'a> {
    /// The index of the element, or `None` for the root.
    element: Option<usize>,
    /// The items of its `/K`.
    items: Vec<&'a Object>,
    /// The page that its content items inherit.
    inherited: Option<ObjectId>,
    /// The position of the next item to read.
    position: usize,
}

/// The items of a `/K` entry: an array, or one item.
fn k_items<'a>(doc: &'a Document, dict: &'a Dictionary) -> Vec<&'a Object> {
    match dict.get(b"K") {
        Ok(k) => match resolve(doc, k).1 {
            Object::Array(items) => items.iter().collect(),
            _ => vec![k],
        },
        Err(_) => Vec::new(),
    }
}

/// The page of a `/Pg` entry.
fn page_of(dict: &Dictionary) -> Option<ObjectId> {
    dict.get(b"Pg").ok()?.as_reference().ok()
}

impl<'a> StructTree<'a> {
    /// Reads the structure tree of a document. `skip` holds the objects
    /// that are never structure elements: the catalog, the pages, and the
    /// page-tree nodes.
    pub(crate) fn read(
        doc: &'a Document,
        catalog: Option<&'a Dictionary>,
        skip: impl Fn(ObjectId) -> bool,
    ) -> Option<Self> {
        let raw = catalog?.get(b"StructTreeRoot").ok()?;
        let (root_id, Object::Dictionary(root)) = resolve(doc, raw) else {
            return None;
        };
        let mut tree = Self {
            root_id,
            root,
            kids: Vec::new(),
            elements: Vec::new(),
            post_order: Vec::new(),
        };
        // The index of each element that the walk has met, and whether it
        // is done.
        let mut index: HashMap<ObjectId, (usize, bool)> = HashMap::new();
        if let Some(id) = root_id {
            index.insert(id, (usize::MAX, false));
        }
        let mut stack = vec![Frame {
            element: None,
            items: k_items(doc, root),
            inherited: None,
            position: 0,
        }];
        while let Some(Frame {
            element,
            items,
            inherited,
            position,
        }) = stack.last_mut()
        {
            let Some(&item) = items.get(*position) else {
                if let Some(element) = *element {
                    tree.post_order.push(element);
                    if let Some(state) = index.get_mut(&tree.elements[element].id) {
                        state.1 = true;
                    }
                }
                stack.pop();
                continue;
            };
            *position += 1;
            let inherited = *inherited;
            let element = *element;
            let (id, resolved) = resolve(doc, item);
            let mut push = None;
            let kid = match resolved {
                Object::Integer(_) => Kid::Content {
                    page: inherited,
                    object: None,
                },
                Object::Dictionary(dict) => {
                    let kind = match dict.get(b"Type") {
                        Ok(Object::Name(name)) => name.as_slice(),
                        _ => b"",
                    };
                    match (kind, id) {
                        (b"MCR", _) => Kid::Content {
                            page: page_of(dict).or(inherited),
                            object: None,
                        },
                        (b"OBJR", _) => Kid::Content {
                            page: page_of(dict).or(inherited),
                            object: dict.get(b"Obj").ok().and_then(|o| o.as_reference().ok()),
                        },
                        (_, Some(id)) if skip(id) => Kid::Other,
                        (_, Some(id)) => match index.get(&id) {
                            Some(&(found, true)) => Kid::Element(found),
                            Some(&(_, false)) => Kid::Cycle,
                            None => {
                                let found = tree.elements.len();
                                let page = page_of(dict);
                                tree.elements.push(Element {
                                    id,
                                    dict,
                                    kids: Vec::new(),
                                    page,
                                });
                                index.insert(id, (found, false));
                                push = Some((Some(found), k_items(doc, dict), page.or(inherited)));
                                Kid::Element(found)
                            }
                        },
                        (_, None) => Kid::Other,
                    }
                }
                Object::Null => Kid::Null,
                _ => Kid::Other,
            };
            match element {
                Some(element) => tree.elements[element].kids.push(kid),
                None => tree.kids.push(kid),
            }
            if let Some((element, items, inherited)) = push {
                stack.push(Frame {
                    element,
                    items,
                    inherited,
                    position: 0,
                });
            }
        }
        Some(tree)
    }
}

impl Copier<'_, '_> {
    /// Builds the structure tree of the base document and returns the id
    /// of its root, or `None` when the output has none. Call it before the
    /// pages and the outline are copied: it registers the removed elements
    /// in the scope.
    pub(super) fn structure(&mut self) -> Result<Option<ObjectId>> {
        let Some(scope) = self.base else {
            return Ok(None);
        };
        let source = self.source(scope);
        let Some(tree) = &source.structure else {
            return Ok(None);
        };
        let mut removed = vec![false; tree.elements.len()];
        for &index in &tree.post_order {
            let element = &tree.elements[index];
            let (mut kept, mut gone) = (0, 0);
            for kid in &element.kids {
                match self.kid_removed(scope, kid, &removed) {
                    Some(true) => gone += 1,
                    Some(false) => kept += 1,
                    None => {}
                }
            }
            removed[index] = kept == 0
                && (gone > 0
                    || (element.kids.is_empty() && self.page_removed(scope, element.page)));
        }

        // The ids of the elements.
        let root = self.alloc()?;
        if let Some(id) = tree.root_id {
            self.scopes[scope].objects.insert(id, root);
        }
        let mut ids = Vec::with_capacity(tree.elements.len());
        for (index, element) in tree.elements.iter().enumerate() {
            if removed[index] {
                self.scopes[scope].removed.insert(element.id);
                ids.push(None);
            } else {
                let id = self.alloc()?;
                self.scopes[scope].objects.insert(element.id, id);
                ids.push(Some(id));
            }
        }

        // The elements that stay, with the kids that stay.
        for (index, element) in tree.elements.iter().enumerate() {
            let Some(id) = ids[index] else {
                continue;
            };
            let mut dict = element.dict.clone();
            self.set_kids(scope, &mut dict, &element.kids, &removed);
            let mut object = Object::Dictionary(dict);
            self.transform(&mut object, scope, None)?;
            if let Object::Dictionary(dict) = &mut object {
                for key in [b"Pg".as_slice(), b"P"] {
                    if matches!(dict.get(key), Ok(Object::Null)) {
                        remove_key(dict, key);
                    }
                }
                drop_null_kids(dict);
            }
            self.out.objects.insert(id, object);
        }

        // The root.
        let mut dict = tree.root.clone();
        self.set_kids(scope, &mut dict, &tree.kids, &removed);
        remove_key(&mut dict, b"ParentTree");
        remove_key(&mut dict, b"IDTree");
        let mut object = Object::Dictionary(dict);
        self.transform(&mut object, scope, None)?;
        let Object::Dictionary(mut dict) = object else {
            return Ok(None);
        };
        drop_null_kids(&mut dict);
        if let Some(parents) = self.parent_tree(scope, tree)? {
            dict.set("ParentTree", parents);
        }
        if let Some(ids) = self.id_tree(scope, tree)? {
            dict.set("IDTree", ids);
        }
        self.out.objects.insert(root, Object::Dictionary(dict));
        Ok(Some(root))
    }

    /// true when `page` is a page of the source that is not in the output.
    fn page_removed(&self, scope: usize, page: Option<ObjectId>) -> bool {
        page.is_some_and(|page| {
            self.source(scope).page_ids.contains(&page)
                && !self.scopes[scope].pages.contains_key(&page)
        })
    }

    /// Whether a kid is removed: `None` for a kid that does not decide
    /// whether its element stays (a cycle, or null).
    fn kid_removed(&self, scope: usize, kid: &Kid, removed: &[bool]) -> Option<bool> {
        match *kid {
            Kid::Element(index) => Some(removed[index]),
            Kid::Content { page, object } => {
                let object_removed = object.is_some_and(|object| {
                    self.source(scope).annots.contains(&object)
                        && !self.scopes[scope].annots.contains_key(&object)
                });
                Some(self.page_removed(scope, page) || object_removed)
            }
            Kid::Other => Some(false),
            Kid::Cycle | Kid::Null => None,
        }
    }

    /// Sets the `/K` of a copy of an element (or of the root) to the kids
    /// that stay. The kids are still those of the source.
    fn set_kids(&self, scope: usize, dict: &mut Dictionary, kids: &[Kid], removed: &[bool]) {
        let doc = self.source(scope).doc;
        let Ok(k) = dict.get(b"K") else {
            return;
        };
        let array = matches!(resolve(doc, k).1, Object::Array(_));
        let kept: Vec<Object> = k_items(doc, dict)
            .into_iter()
            .zip(kids)
            .filter(|(_, kid)| match kid {
                Kid::Cycle => true,
                kid => self.kid_removed(scope, kid, removed) == Some(false),
            })
            .map(|(item, _)| item.clone())
            .collect();
        if array {
            dict.set("K", Object::Array(kept));
        } else if kept.is_empty() {
            remove_key(dict, b"K");
        }
    }

    /// The output `/ParentTree`: the entries of the pages and annotations
    /// that stay.
    fn parent_tree(&mut self, scope: usize, tree: &StructTree<'_>) -> Result<Option<Object>> {
        let source = self.source(scope);
        let doc = source.doc;
        let Some(root) = tree.root.get(b"ParentTree").ok() else {
            return Ok(None);
        };
        // The keys of the pages that are not in the output, and of their
        // annotations.
        let mut gone = HashSet::new();
        let mut kept = HashSet::new();
        for page in source.pages {
            let in_output = self.scopes[scope].pages.contains_key(&page.id);
            let keys = if in_output { &mut kept } else { &mut gone };
            if let Ok(dict) = doc.get_dictionary(page.id)
                && let Some(Object::Integer(key)) = get(doc, dict, b"StructParents")
            {
                keys.insert(*key);
            }
            for (id, annot) in annotations(doc, page.id) {
                let in_output = id.is_none_or(|id| self.scopes[scope].annots.contains_key(&id));
                let keys = if in_output && self.scopes[scope].pages.contains_key(&page.id) {
                    &mut kept
                } else {
                    &mut gone
                };
                if let Some(Object::Integer(key)) = get(doc, annot, b"StructParent") {
                    keys.insert(*key);
                }
            }
        }
        let mut nums = Vec::new();
        for (key, value) in number_tree(doc, root) {
            if gone.contains(&key) && !kept.contains(&key) {
                continue;
            }
            // An array of a page is copied as a direct array, so that its
            // elements map in the scope.
            let mut value = match resolve(doc, value).1 {
                array @ Object::Array(_) => array.clone(),
                _ => value.clone(),
            };
            self.transform(&mut value, scope, None)?;
            if matches!(value, Object::Null) {
                continue;
            }
            nums.push(Object::Integer(key));
            nums.push(value);
        }
        let mut dict = Dictionary::new();
        dict.set("Nums", Object::Array(nums));
        Ok(Some(Object::Dictionary(dict)))
    }

    /// The output `/IDTree`: the names of the elements that stay.
    fn id_tree(&mut self, scope: usize, tree: &StructTree<'_>) -> Result<Option<Object>> {
        let doc = self.source(scope).doc;
        let Some(root) = tree.root.get(b"IDTree").ok() else {
            return Ok(None);
        };
        let mut names = Vec::new();
        for (key, value) in name_tree(doc, root) {
            let mut value = value.clone();
            self.transform(&mut value, scope, None)?;
            if matches!(value, Object::Null) {
                continue;
            }
            names.push(Object::String(key.to_vec(), lopdf::StringFormat::Literal));
            names.push(value);
        }
        let mut dict = Dictionary::new();
        dict.set("Names", Object::Array(names));
        Ok(Some(Object::Dictionary(dict)))
    }
}

/// Removes the null items of an array `/K`, for example the kids that are
/// elements of a cycle that were removed.
fn drop_null_kids(dict: &mut Dictionary) {
    if let Ok(Object::Array(kids)) = dict.get_mut(b"K") {
        kids.retain(|kid| !matches!(kid, Object::Null));
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Output, contains, merge, part, select};
    use super::*;
    use crate::test_pdf::PdfBuilder;

    /// Three tagged pages. The `Document` element has:
    ///
    /// - `P` (52) on page 0 with MCID 0,
    /// - `P` (53) on page 1 with MCID 0 and the link annotation 30,
    /// - `Sect` (54) with a `Span` (56) on page 0 and an `/MCR` on page 2,
    /// - `Figure` (55) on page 2, without kids.
    ///
    /// An outline item refers to the element 53.
    fn tagged(extra: &[(u32, &str)]) -> Vec<u8> {
        let mut builder = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 50 0 R \
                 /MarkInfo << /Marked true >> /Outlines 70 0 R >>",
            )
            .object(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 10 10] >>",
            )
            .object(3, "<< /Type /Page /Parent 2 0 R /StructParents 0 >>")
            .object(
                4,
                "<< /Type /Page /Parent 2 0 R /StructParents 1 /Annots [30 0 R] >>",
            )
            .object(5, "<< /Type /Page /Parent 2 0 R /StructParents 2 >>")
            .object(
                30,
                "<< /Type /Annot /Subtype /Link /P 4 0 R /StructParent 3 /Rect [0 0 1 1] \
                 /A << /S /URI /URI (u) >> >>",
            )
            .object(
                50,
                "<< /Type /StructTreeRoot /K [51 0 R] /ParentTree 60 0 R \
                 /ParentTreeNextKey 4 /RoleMap << /Para /P >> \
                 /IDTree << /Names [(d) 51 0 R (p0) 52 0 R (p1) 53 0 R] >> >>",
            )
            .object(
                51,
                "<< /Type /StructElem /S /Document /P 50 0 R \
                 /K [52 0 R 53 0 R 54 0 R 55 0 R] >>",
            )
            .object(52, "<< /Type /StructElem /S /P /P 51 0 R /Pg 3 0 R /K 0 >>")
            .object(
                53,
                "<< /Type /StructElem /S /P /P 51 0 R /Pg 4 0 R /Alt (gone) \
                 /K [0 << /Type /OBJR /Obj 30 0 R >>] >>",
            )
            .object(
                54,
                "<< /Type /StructElem /S /Sect /P 51 0 R \
                 /K [56 0 R << /Type /MCR /Pg 5 0 R /MCID 0 >>] >>",
            )
            .object(55, "<< /Type /StructElem /S /Figure /P 51 0 R /Pg 5 0 R >>")
            .object(
                56,
                "<< /Type /StructElem /S /Span /P 54 0 R /Pg 3 0 R /K 1 >>",
            )
            .object(
                60,
                "<< /Nums [0 [52 0 R 56 0 R] 1 61 0 R 2 [54 0 R] 3 53 0 R] >>",
            )
            .object(61, "[53 0 R]")
            .object(
                70,
                "<< /Type /Outlines /First 71 0 R /Last 71 0 R /Count 1 >>",
            )
            .object(
                71,
                "<< /Title (x) /Parent 70 0 R /SE 53 0 R /A << /S /URI /URI (u) >> >>",
            );
        for &(number, body) in extra {
            builder = builder.object(number, body);
        }
        builder.build("/Root 1 0 R")
    }

    /// A readable form of the structure tree of an output: each element as
    /// `S@page(kids)`, and content items as `mcid@page`, `mcr@page`, and
    /// `objr@page`.
    fn show(output: &Output) -> String {
        let root = output
            .catalog_entry(b"StructTreeRoot")
            .unwrap()
            .as_dict()
            .unwrap();
        let mut seen = HashSet::new();
        kids(output, root, &mut seen)
    }

    fn page(output: &Output, dict: &Dictionary) -> String {
        dict.get(b"Pg")
            .map(|pg| format!("@{}", output.page_index(pg).unwrap()))
            .unwrap_or_default()
    }

    fn kids(output: &Output, dict: &Dictionary, seen: &mut HashSet<ObjectId>) -> String {
        let Ok(k) = dict.get(b"K") else {
            return String::new();
        };
        let items = match output.deref(k) {
            Object::Array(items) => items.clone(),
            _ => vec![k.clone()],
        };
        let shown: Vec<String> = items
            .iter()
            .map(|item| match output.deref(item) {
                Object::Integer(mcid) => format!("{mcid}{}", page(output, dict)),
                Object::Dictionary(kid) => match kid.get(b"Type") {
                    Ok(Object::Name(name)) if name == b"MCR" => format!("mcr{}", page(output, kid)),
                    Ok(Object::Name(name)) if name == b"OBJR" => {
                        let annot = output.deref(kid.get(b"Obj").unwrap()).as_dict().unwrap();
                        let on = output.page_index(annot.get(b"P").unwrap()).unwrap();
                        format!("objr@{on}")
                    }
                    _ => {
                        let id = item.as_reference().unwrap();
                        let s = String::from_utf8_lossy(kid.get(b"S").unwrap().as_name().unwrap());
                        if !seen.insert(id) {
                            return format!("{s}...");
                        }
                        format!("{s}{}({})", page(output, kid), kids(output, kid, seen))
                    }
                },
                other => panic!("kid {other:?}"),
            })
            .collect();
        shown.join(" ")
    }

    /// The keys of the parent tree, and the number of null items in its
    /// arrays.
    fn parent_tree(output: &Output) -> (Vec<i64>, usize) {
        let root = output
            .catalog_entry(b"StructTreeRoot")
            .unwrap()
            .as_dict()
            .unwrap();
        let tree = output
            .deref(root.get(b"ParentTree").unwrap())
            .as_dict()
            .unwrap();
        let nums = tree.get(b"Nums").unwrap().as_array().unwrap();
        let keys = nums
            .chunks(2)
            .map(|pair| pair[0].as_i64().unwrap())
            .collect();
        let nulls = nums
            .chunks(2)
            .filter_map(|pair| output.deref(&pair[1]).as_array().ok())
            .flatten()
            .filter(|item| matches!(item, Object::Null))
            .count();
        (keys, nulls)
    }

    fn id_tree(output: &Output) -> Vec<Vec<u8>> {
        let root = output
            .catalog_entry(b"StructTreeRoot")
            .unwrap()
            .as_dict()
            .unwrap();
        let tree = output
            .deref(root.get(b"IDTree").unwrap())
            .as_dict()
            .unwrap();
        let names = tree.get(b"Names").unwrap().as_array().unwrap();
        names
            .chunks(2)
            .map(|pair| pair[0].as_str().unwrap().to_vec())
            .collect()
    }

    /// The `/SE` of the first outline item.
    fn has_se(output: &Output) -> bool {
        let root = output
            .catalog_entry(b"Outlines")
            .unwrap()
            .as_dict()
            .unwrap();
        let item = output.deref(root.get(b"First").unwrap()).as_dict().unwrap();
        item.has(b"SE")
    }

    #[test]
    fn keeps_the_structure_tree_of_all_pages() {
        let output = Output::new(&select(&tagged(&[]), &[0, 1, 2]));
        assert_eq!(
            show(&output),
            "Document(P@0(0@0) P@1(0@1 objr@1) Sect(Span@0(1@0) mcr@2) Figure@2())"
        );
        assert_eq!(parent_tree(&output), (vec![0, 1, 2, 3], 0));
        assert_eq!(
            id_tree(&output),
            [b"d".to_vec(), b"p0".to_vec(), b"p1".to_vec()]
        );
        assert!(has_se(&output));
        let root = output
            .catalog_entry(b"StructTreeRoot")
            .unwrap()
            .as_dict()
            .unwrap();
        assert!(root.has(b"RoleMap"));
        assert_eq!(root.get(b"ParentTreeNextKey").unwrap(), &Object::Integer(4));
        assert!(output.catalog().has(b"MarkInfo"));
    }

    #[test]
    fn removes_the_elements_of_removed_pages() {
        let data = tagged(&[]);
        let out = select(&data, &[0, 2]);
        let output = Output::new(&out);
        assert_eq!(
            show(&output),
            "Document(P@0(0@0) Sect(Span@0(1@0) mcr@1) Figure@1())"
        );
        assert_eq!(parent_tree(&output), (vec![0, 2], 0));
        assert_eq!(id_tree(&output), [b"d".to_vec(), b"p0".to_vec()]);
        // The element of the removed page is not written, and the outline
        // item loses its `/SE`.
        assert!(!contains(&out, b"gone"));
        assert!(!has_se(&output));

        // `Sect` keeps the span; `Figure` has no kids, and its page goes.
        let output = Output::new(&select(&data, &[0]));
        assert_eq!(show(&output), "Document(P@0(0@0) Sect(Span@0(1@0)))");
        assert_eq!(parent_tree(&output), (vec![0], 0));

        // Without page 0, the span and the first `P` go.
        let output = Output::new(&select(&data, &[2]));
        assert_eq!(show(&output), "Document(Sect(mcr@0) Figure@0())");
        assert_eq!(parent_tree(&output), (vec![2], 0));
    }

    #[test]
    fn keeps_the_positions_of_removed_elements() {
        // The array of page 0 refers to the element 53 too.
        let data = tagged(&[(
            60,
            "<< /Nums [0 [52 0 R 56 0 R 53 0 R] 1 61 0 R 2 [54 0 R] 3 53 0 R] >>",
        )]);
        let output = Output::new(&select(&data, &[0]));
        assert_eq!(parent_tree(&output), (vec![0], 1));
    }

    #[test]
    fn refers_to_the_first_occurrence() {
        let output = Output::new(&select(&tagged(&[]), &[2, 1, 1]));
        assert_eq!(
            show(&output),
            "Document(P@1(0@1 objr@1) Sect(mcr@0) Figure@0())"
        );
        // The later occurrence is not tagged.
        assert!(output.page(1).has(b"StructParents"));
        assert!(!output.page(2).has(b"StructParents"));
        let annot = |index: usize| {
            let annots = output.entry(index, b"Annots").unwrap().as_array().unwrap();
            output.deref(&annots[0]).as_dict().unwrap().clone()
        };
        assert!(annot(1).has(b"StructParent"));
        assert!(!annot(2).has(b"StructParent"));
    }

    #[test]
    fn tags_only_the_pages_of_the_base_document() {
        let (base, other) = (tagged(&[]), tagged(&[]));
        let out = merge(&[&base, &other], &[part(1, &[1]), part(0, &[1])], Some(1));
        let output = Output::new(&out);
        assert_eq!(show(&output), "Document(P@1(0@1 objr@1))");
        assert!(!output.page(0).has(b"StructParents"));
        assert!(output.page(1).has(b"StructParents"));
        // Without a base document, no structure tree.
        let out = merge(&[&base], &[part(0, &[0, 1, 2])], None);
        let output = Output::new(&out);
        assert!(!output.catalog().has(b"StructTreeRoot"));
    }

    #[test]
    fn reads_damaged_trees() {
        // `Span` has its ancestor `Sect` and itself as kids, and `P` (52)
        // has a missing kid.
        let data = tagged(&[
            (
                56,
                "<< /Type /StructElem /S /Span /P 54 0 R /Pg 3 0 R /K [1 54 0 R 56 0 R] >>",
            ),
            (
                52,
                "<< /Type /StructElem /S /P /P 51 0 R /Pg 3 0 R /K [0 99 0 R] >>",
            ),
        ]);
        let output = Output::new(&select(&data, &[0, 1, 2]));
        assert_eq!(
            show(&output),
            "Document(P@0(0@0) P@1(0@1 objr@1) Sect(Span@0(1@0 Sect... Span...) mcr@2) Figure@2())"
        );
        // Without page 0, the cycle does not keep `Span`.
        let output = Output::new(&select(&data, &[2]));
        assert_eq!(show(&output), "Document(Sect(mcr@0) Figure@0())");
    }
}
