//! The walk of the page tree.
//!
//! The rules are those of "Damaged files and errors" in the design:
//!
//! - A dictionary with a non-null `/Kids` is a `/Pages` node, and its kids
//!   are the items of `/Kids` (none when `/Kids` is not an array). A
//!   dictionary without `/Kids` whose `/Type` is `/Pages` is a node with no
//!   kids. Any other dictionary is a page.
//! - The walk starts at the catalog `/Pages`, after it follows `/Parent` up
//!   through `/Pages` nodes that it has not seen.
//! - A kid that is not a dictionary, or that is a node on the path from the
//!   root (a cycle), is skipped.
//! - A node or page with two parents is walked once for each parent.
//! - The walk fails when the tree is deeper than [`MAX_DEPTH`], or has more
//!   than [`MAX_PAGES`] pages or [`MAX_NODES`] node visits.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::{Error, Result};

/// The most levels of the page tree; the root is level 1.
pub(crate) const MAX_DEPTH: usize = 1024;

/// The most pages of a document. A page that occurs more than once counts
/// each time.
pub(crate) const MAX_PAGES: usize = 1 << 20;

/// The most visits of `/Pages` nodes. A node with more than one parent
/// counts once for each visit.
pub(crate) const MAX_NODES: usize = 1 << 20;

/// The most `/Kids` items that the walk reads. Each valid item is a page or
/// a node visit, so a document within the other limits reads at most 2^21
/// valid items; this limit bounds the work for invalid items of a node that
/// is visited many times.
const MAX_KID_ITEMS: usize = 1 << 22;

/// The entries that a page inherits from the `/Pages` nodes above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Inheritable {
    /// `/MediaBox`.
    MediaBox,
    /// `/CropBox`.
    CropBox,
    /// `/BleedBox`.
    BleedBox,
    /// `/TrimBox`.
    TrimBox,
    /// `/ArtBox`.
    ArtBox,
    /// `/Rotate`.
    Rotate,
    /// `/Resources`.
    Resources,
}

impl Inheritable {
    /// Every inheritable entry.
    pub(crate) const ALL: [Self; 7] = [
        Self::MediaBox,
        Self::CropBox,
        Self::BleedBox,
        Self::TrimBox,
        Self::ArtBox,
        Self::Rotate,
        Self::Resources,
    ];

    /// The key of the entry.
    pub(crate) fn key(self) -> &'static [u8] {
        match self {
            Self::MediaBox => b"MediaBox",
            Self::CropBox => b"CropBox",
            Self::BleedBox => b"BleedBox",
            Self::TrimBox => b"TrimBox",
            Self::ArtBox => b"ArtBox",
            Self::Rotate => b"Rotate",
            Self::Resources => b"Resources",
        }
    }
}

/// For each inheritable entry, the nearest `/Pages` node above a page, on
/// the path of the walk, that defines it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inherited([Option<ObjectId>; 7]);

impl Inherited {
    /// The nearest `/Pages` node above the page that defines `entry`.
    pub(crate) fn node(&self, entry: Inheritable) -> Option<ObjectId> {
        self.0[entry as usize]
    }

    /// The inherited entries below `node`: the entries of `node` and,
    /// for the others, those of `self`.
    fn below(self, document: &Document, node: ObjectId) -> Self {
        let mut inherited = self;
        if let Ok(dictionary) = document.get_dictionary(node) {
            for entry in Inheritable::ALL {
                if get(document, dictionary, entry.key()).is_some() {
                    inherited.0[entry as usize] = Some(node);
                }
            }
        }
        inherited
    }
}

/// A page that the walk found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageRef {
    /// The page dictionary. The walk makes a page that `/Kids` holds as a
    /// direct dictionary an indirect object, so each page has an id.
    pub(crate) id: ObjectId,
    /// The nodes above the page that define its inherited entries.
    pub(crate) inherited: Inherited,
}

impl PageRef {
    /// The value of `entry` for the page: the page's own value, or else the
    /// value of the nearest `/Pages` node above it. References are resolved,
    /// and a null value counts as missing.
    pub(crate) fn get<'a>(&self, document: &'a Document, entry: Inheritable) -> Option<&'a Object> {
        let page = document.get_dictionary(self.id).ok()?;
        get(document, page, entry.key()).or_else(|| {
            let node = document.get_dictionary(self.inherited.node(entry)?).ok()?;
            get(document, node, entry.key())
        })
    }

    /// The value of `entry` that the nearest `/Pages` node above the page
    /// defines, as the file has it: a reference is not resolved. The copy
    /// engine writes it on a copy of a page that does not define `entry`.
    pub(crate) fn inherited_value<'a>(
        &self,
        document: &'a Document,
        entry: Inheritable,
    ) -> Option<&'a Object> {
        let node = document.get_dictionary(self.inherited.node(entry)?).ok()?;
        node.get(entry.key()).ok()
    }
}

/// The result of [`walk`].
#[derive(Debug, Default)]
pub(crate) struct PageTree {
    /// The pages in page order. A page can occur more than once.
    pub(crate) pages: Vec<PageRef>,
    /// true when the walk corrected the page tree.
    pub(crate) repaired: bool,
    /// The root and the `/Pages` nodes that the walk read.
    pub(crate) nodes: PageNodes,
}

/// The `/Pages` nodes that the walk read. An output that keeps the page tree
/// of its input uses them to make the tree agree with the walk.
#[derive(Debug, Default)]
pub(crate) struct PageNodes {
    /// The dictionary where the walk started: the catalog `/Pages`, or the
    /// topmost `/Pages` node above it. `None` when the file has no page
    /// tree.
    root: Option<ObjectId>,
    /// Each `/Pages` node and the number of pages that the walk found below
    /// it on its first visit, in the order in which the visits ended.
    counts: Vec<(ObjectId, usize)>,
}

impl PageNodes {
    /// The root and the `/Pages` nodes that the walk read.
    pub(crate) fn ids(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.root
            .into_iter()
            .chain(self.counts.iter().map(|&(id, _)| id))
    }

    /// Points the catalog `/Pages` at the root of the walk, and sets the
    /// `/Count` of each `/Pages` node to the number of pages that the walk
    /// found below it, so that a reader that uses `/Count` or does not
    /// follow `/Parent` up from the catalog finds the same pages.
    ///
    /// A node that the walk visits more than once has the count of its
    /// first visit. The counts of the visits differ only when a cycle,
    /// which the walk skips, is on some of the paths.
    pub(crate) fn correct(&self, document: &mut Document) {
        if let Some(root) = self.root {
            let catalog = match document.trailer.get(b"Root") {
                Ok(catalog) => resolve(document, catalog).0,
                Err(_) => None,
            };
            if let Some(catalog) = catalog
                && let Ok(catalog) = document.get_dictionary_mut(catalog)
            {
                catalog.set("Pages", Object::Reference(root));
            }
        }
        for &(node, count) in &self.counts {
            if let Ok(node) = document.get_dictionary_mut(node) {
                node.set("Count", Object::Integer(count as i64));
            }
        }
    }
}

static NULL: Object = Object::Null;

/// Follows references. A reference to an object that is not in the document
/// reads as null. Returns the id of the last object of the chain.
pub(crate) fn resolve<'a>(
    document: &'a Document,
    object: &'a Object,
) -> (Option<ObjectId>, &'a Object) {
    document.dereference(object).unwrap_or((None, &NULL))
}

/// The resolved value of `key` in `dictionary`, or `None` when it is
/// missing or null.
pub(crate) fn get<'a>(
    document: &'a Document,
    dictionary: &'a Dictionary,
    key: &[u8],
) -> Option<&'a Object> {
    let value = resolve(document, dictionary.get(key).ok()?).1;
    (!matches!(value, Object::Null)).then_some(value)
}

/// How the walk reads a dictionary.
struct Kind {
    /// true for a `/Pages` node.
    node: bool,
    /// true when `/Type` disagrees with `node`, or `/Kids` is missing or not
    /// an array in a node.
    damaged: bool,
}

fn kind(document: &Document, dictionary: &Dictionary) -> Kind {
    let kids = get(document, dictionary, b"Kids");
    let type_name = get(document, dictionary, b"Type");
    let is_type = |name: &[u8]| matches!(type_name, Some(Object::Name(n)) if n == name);
    match kids {
        Some(kids) => Kind {
            node: true,
            damaged: !matches!(kids, Object::Array(_))
                || (type_name.is_some() && !is_type(b"Pages")),
        },
        None if is_type(b"Pages") => Kind {
            node: true,
            damaged: true,
        },
        None => Kind {
            node: false,
            damaged: type_name.is_some() && !is_type(b"Page"),
        },
    }
}

/// Walks the page tree of `document`.
///
/// The walk can change the document: a page tree root or a kid that is a
/// direct dictionary becomes an indirect object.
pub(crate) fn walk(document: &mut Document) -> Result<PageTree> {
    let mut tree = PageTree::default();
    let catalog = document
        .trailer
        .get(b"Root")
        .ok()
        .map(|root| resolve(document, root))
        .and_then(|(id, catalog)| Some((id?, catalog.as_dict().ok()?)));
    let Some((catalog_id, catalog)) = catalog else {
        return Err(Error::parse(
            "the PDF file cannot be read: it has no document catalog",
        ));
    };

    let root = match catalog.get(b"Pages").ok() {
        Some(Object::Dictionary(root)) => {
            let root = Object::Dictionary(root.clone());
            let id = add_object(document, root)?;
            document
                .get_dictionary_mut(catalog_id)
                .map_err(|_| Error::parse("the PDF file cannot be read"))?
                .set("Pages", Object::Reference(id));
            // The catalog must refer to the page tree root indirectly.
            tree.repaired = true;
            Some(id)
        }
        Some(pages) => match resolve(document, pages) {
            (Some(id), Object::Dictionary(_)) => Some(id),
            _ => None,
        },
        None => None,
    };
    let Some(root) = root else {
        // No page tree: a document with no pages.
        tree.repaired = true;
        return Ok(tree);
    };

    let top = climb(document, root, &mut tree.repaired);
    tree.nodes.root = Some(top);
    let top_dictionary = document
        .get_dictionary(top)
        .map_err(|_| Error::parse("the PDF file cannot be read"))?;
    let top_kind = kind(document, top_dictionary);
    if !top_kind.node {
        // A root that is a page is a one-page document.
        tree.repaired = true;
        tree.pages.push(PageRef {
            id: top,
            inherited: Inherited::default(),
        });
        return Ok(tree);
    }
    tree.repaired |= top_kind.damaged;
    walk_from(document, top, &mut tree)?;
    Ok(tree)
}

/// Follows `/Parent` from `root` through `/Pages` nodes that it has not
/// seen, and returns the topmost dictionary.
fn climb(document: &Document, root: ObjectId, repaired: &mut bool) -> ObjectId {
    let mut seen = HashSet::from([root]);
    let mut top = root;
    loop {
        let Ok(dictionary) = document.get_dictionary(top) else {
            return top;
        };
        let parent = match dictionary.get(b"Parent") {
            Ok(parent) => match resolve(document, parent) {
                (Some(id), Object::Dictionary(parent)) => Some((id, parent)),
                _ => None,
            },
            Err(_) => None,
        };
        match parent {
            Some((id, parent)) if !seen.contains(&id) && kind(document, parent).node => {
                seen.insert(id);
                top = id;
                *repaired = true;
            }
            _ => return top,
        }
    }
}

/// A `/Pages` node on the path of the walk.
struct Frame {
    id: ObjectId,
    /// The index of the next item of `/Kids`.
    next: usize,
    /// The number of pages that the walk had found when it entered the node.
    start: usize,
    /// The entries that the kids inherit.
    inherited: Inherited,
}

fn walk_from(document: &mut Document, top: ObjectId, tree: &mut PageTree) -> Result<()> {
    let mut path = HashSet::from([top]);
    let mut counted = HashSet::new();
    let mut stack = vec![Frame {
        id: top,
        next: 0,
        start: 0,
        inherited: Inherited::default().below(document, top),
    }];
    let mut nodes = 1usize;
    let mut items = 0usize;

    while let Some(frame) = stack.last_mut() {
        let index = frame.next;
        let Some(item) = kid(document, frame.id, index) else {
            if counted.insert(frame.id) {
                let count = tree.pages.len() - frame.start;
                tree.nodes.counts.push((frame.id, count));
            }
            path.remove(&frame.id);
            stack.pop();
            continue;
        };
        frame.next += 1;
        let (parent, inherited) = (frame.id, frame.inherited);
        items += 1;
        if items > MAX_KID_ITEMS {
            return Err(Error::parse(
                "the page tree of the PDF file has too many invalid /Kids items",
            ));
        }

        let id = match item {
            Object::Dictionary(dictionary) => {
                let id = add_object(document, Object::Dictionary(dictionary))?;
                if let Some(slot) = kids_mut(document, parent).and_then(|kids| kids.get_mut(index))
                {
                    *slot = Object::Reference(id);
                }
                id
            }
            Object::Reference(reference) => {
                match resolve(document, &Object::Reference(reference)) {
                    (Some(id), Object::Dictionary(_)) => id,
                    _ => {
                        tree.repaired = true;
                        continue;
                    }
                }
            }
            _ => {
                tree.repaired = true;
                continue;
            }
        };
        if path.contains(&id) {
            // A cycle.
            tree.repaired = true;
            continue;
        }
        if stack.len() >= MAX_DEPTH {
            return Err(Error::parse(format!(
                "the page tree of the PDF file is deeper than {MAX_DEPTH} levels"
            )));
        }
        let Ok(dictionary) = document.get_dictionary(id) else {
            continue;
        };
        let item_kind = kind(document, dictionary);
        tree.repaired |= item_kind.damaged;
        if item_kind.node {
            nodes += 1;
            if nodes > MAX_NODES {
                return Err(Error::parse(format!(
                    "the page tree of the PDF file has more than {MAX_NODES} /Pages nodes"
                )));
            }
            path.insert(id);
            stack.push(Frame {
                id,
                next: 0,
                start: tree.pages.len(),
                inherited: inherited.below(document, id),
            });
        } else {
            if tree.pages.len() >= MAX_PAGES {
                return Err(Error::parse(format!(
                    "the PDF file has more than {MAX_PAGES} pages"
                )));
            }
            tree.pages.push(PageRef { id, inherited });
        }
    }
    Ok(())
}

/// The item `index` of the `/Kids` array of `node`.
fn kid(document: &Document, node: ObjectId, index: usize) -> Option<Object> {
    let dictionary = document.get_dictionary(node).ok()?;
    let kids = get(document, dictionary, b"Kids")?.as_array().ok()?;
    kids.get(index).cloned()
}

/// The `/Kids` array of `node`, where the document holds it.
fn kids_mut(document: &mut Document, node: ObjectId) -> Option<&mut Vec<Object>> {
    let dictionary = document.get_dictionary(node).ok()?;
    let array = match dictionary.get(b"Kids").ok()? {
        kids @ Object::Reference(_) => resolve(document, kids).0,
        _ => None,
    };
    match array {
        Some(id) => document.objects.get_mut(&id)?.as_array_mut().ok(),
        None => document
            .get_dictionary_mut(node)
            .ok()?
            .get_mut(b"Kids")
            .ok()?
            .as_array_mut()
            .ok(),
    }
}

/// Adds `object` to the document with a new id.
fn add_object(document: &mut Document, object: Object) -> Result<ObjectId> {
    let id = document
        .try_new_object_id()
        .map_err(|_| Error::parse("the PDF file has too many objects"))?;
    document.objects.insert(id, object);
    Ok(id)
}

#[cfg(test)]
mod tests;
