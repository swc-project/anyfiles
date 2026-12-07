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
mod tests {
    use lopdf::{Stream, dictionary};

    use super::*;
    use crate::ErrorKind;
    use crate::test_pdf::PdfBuilder;

    /// Parses a file whose objects are `objects` and whose catalog is
    /// object 1.
    fn document(objects: &[(u32, &str)]) -> Document {
        let mut builder = PdfBuilder::new("1.7");
        for &(number, body) in objects {
            builder = builder.object(number, body);
        }
        Document::load_mem(&builder.build("/Root 1 0 R")).unwrap()
    }

    /// The object numbers of the pages, and `repaired`.
    fn pages(objects: &[(u32, &str)]) -> (Vec<u32>, bool) {
        let tree = walk(&mut document(objects)).unwrap();
        (
            tree.pages.iter().map(|page| page.id.0).collect(),
            tree.repaired,
        )
    }

    const CATALOG: (u32, &str) = (1, "<< /Type /Catalog /Pages 2 0 R >>");

    #[test]
    fn walks_a_tree_in_order() {
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 >>"),
                (
                    3,
                    "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 /Parent 2 0 R >>"
                ),
                (4, "<< /Type /Page /Parent 3 0 R >>"),
                (5, "<< /Type /Page /Parent 3 0 R >>"),
                (6, "<< /Type /Page /Parent 2 0 R >>"),
            ]),
            (vec![4, 5, 6], false)
        );
    }

    #[test]
    fn ignores_count() {
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 7 >>"),
                (3, "<< /Type /Page >>"),
                (4, "<< /Type /Page >>"),
            ]),
            (vec![3, 4], false)
        );
    }

    #[test]
    fn records_inherited_entries() {
        let mut document = document(&[
            CATALOG,
            (
                2,
                "<< /Type /Pages /Kids [3 0 R 5 0 R] /MediaBox [0 0 100 100] /Rotate 90 \
                 /CropBox [0 0 50 50] /Resources << >> /ArtBox null >>",
            ),
            (
                3,
                "<< /Type /Pages /Kids [4 0 R] /CropBox 9 0 R /BleedBox [1 1 2 2] \
                 /TrimBox 8 0 R /ArtBox [0 0 1 1] >>",
            ),
            (4, "<< /Type /Page /MediaBox [0 0 10 10] >>"),
            (5, "<< /Type /Page >>"),
            (9, "[0 0 20 20]"),
        ]);
        let tree = walk(&mut document).unwrap();
        let [deep, shallow] = tree.pages.as_slice() else {
            panic!("{:?}", tree.pages);
        };
        let node = |page: &PageRef, entry| page.inherited.node(entry).map(|id| id.0);
        assert_eq!(node(deep, Inheritable::MediaBox), Some(2));
        assert_eq!(node(deep, Inheritable::CropBox), Some(3));
        assert_eq!(node(deep, Inheritable::BleedBox), Some(3));
        // A reference to a missing object is null, and null is missing.
        assert_eq!(node(deep, Inheritable::TrimBox), None);
        assert_eq!(node(deep, Inheritable::ArtBox), Some(3));
        assert_eq!(node(deep, Inheritable::Rotate), Some(2));
        assert_eq!(node(deep, Inheritable::Resources), Some(2));
        assert_eq!(node(shallow, Inheritable::CropBox), Some(2));
        assert_eq!(node(shallow, Inheritable::ArtBox), None);

        // The page's own value wins; the inherited value is as the file has
        // it.
        let number = |object: &Object| object.as_array().unwrap()[2].as_i64().unwrap();
        assert_eq!(
            number(deep.get(&document, Inheritable::MediaBox).unwrap()),
            10
        );
        assert_eq!(
            number(deep.get(&document, Inheritable::CropBox).unwrap()),
            20
        );
        assert_eq!(
            deep.inherited_value(&document, Inheritable::CropBox),
            Some(&Object::Reference((9, 0)))
        );
        assert_eq!(
            number(
                deep.inherited_value(&document, Inheritable::MediaBox)
                    .unwrap()
            ),
            100
        );
        assert_eq!(deep.get(&document, Inheritable::TrimBox), None);
        assert_eq!(shallow.get(&document, Inheritable::ArtBox), None);
    }

    #[test]
    fn walks_a_shared_node_once_for_each_parent() {
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 6 0 R 3 0 R] >>"),
                (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] >>"),
                (4, "<< /Type /Page >>"),
                (5, "<< /Type /Page >>"),
                (6, "<< /Type /Page >>"),
            ]),
            (vec![4, 5, 6, 4, 5], false)
        );
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] >>"),
                (3, "<< /Type /Page >>"),
            ]),
            (vec![3, 3], false)
        );
    }

    /// The `/Count` of each `/Pages` node and the catalog `/Pages` after
    /// [`PageNodes::correct`].
    fn corrected(objects: &[(u32, &str)]) -> (Vec<(u32, i64)>, u32) {
        let mut document = document(objects);
        let tree = walk(&mut document).unwrap();
        tree.nodes.correct(&mut document);
        let counts = tree
            .nodes
            .counts
            .iter()
            .map(|&(id, _)| {
                let node = document.get_dictionary(id).unwrap();
                (id.0, node.get(b"Count").unwrap().as_i64().unwrap())
            })
            .collect();
        let catalog = document.catalog().unwrap();
        (
            counts,
            catalog.get(b"Pages").unwrap().as_reference().unwrap().0,
        )
    }

    #[test]
    fn corrects_counts() {
        // Wrong, missing, and indirect counts, and a node with no kids.
        assert_eq!(
            corrected(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 6 0 R 7 0 R] /Count 1 >>"),
                (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 9 0 R >>"),
                (4, "<< /Type /Page >>"),
                (5, "<< /Type /Page >>"),
                (6, "<< /Type /Page >>"),
                (7, "<< /Type /Pages /Kids [] >>"),
                (9, "7"),
            ]),
            (vec![(3, 2), (7, 0), (2, 3)], 2)
        );
        // A shared node counts its own pages; its parent counts each visit.
        assert_eq!(
            corrected(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>"),
                (3, "<< /Type /Pages /Kids [4 0 R] /Count 1 >>"),
                (4, "<< /Type /Page >>"),
            ]),
            (vec![(3, 1), (2, 2)], 2)
        );
    }

    #[test]
    fn corrects_the_root() {
        // The catalog points at a page of the tree: the walk climbs to the
        // top node.
        let objects = [
            (1, "<< /Type /Catalog /Pages 5 0 R >>"),
            (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] >>"),
            (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Parent 2 0 R >>"),
            (4, "<< /Type /Page /Parent 3 0 R >>"),
            (5, "<< /Type /Page /Parent 3 0 R >>"),
            (6, "<< /Type /Page /Parent 2 0 R >>"),
        ];
        assert_eq!(corrected(&objects), (vec![(3, 2), (2, 3)], 2));
        // A root that is a page stays.
        assert_eq!(corrected(&[CATALOG, (2, "<< /Type /Page >>")]), (vec![], 2));
        // No page tree: nothing changes.
        let mut document = document(&[(1, "<< /Type /Catalog >>")]);
        let tree = walk(&mut document).unwrap();
        tree.nodes.correct(&mut document);
        assert!(!document.catalog().unwrap().has(b"Pages"));
    }

    #[test]
    fn skips_cycles() {
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 2 0 R] >>"),
                (3, "<< /Type /Pages /Kids [4 0 R 3 0 R 2 0 R 5 0 R] >>"),
                (4, "<< /Type /Page >>"),
                (5, "<< /Type /Page >>"),
            ]),
            (vec![4, 5], true)
        );
    }

    #[test]
    fn skips_invalid_kids() {
        for kid in ["null", "99 0 R", "7", "(text)", "6 0 R", "[3 0 R]"] {
            assert_eq!(
                pages(&[
                    CATALOG,
                    (2, &format!("<< /Type /Pages /Kids [3 0 R {kid} 4 0 R] >>")),
                    (3, "<< /Type /Page >>"),
                    (4, "<< /Type /Page >>"),
                    (6, "<< /Length 0 >> stream\n\nendstream"),
                ]),
                (vec![3, 4], true),
                "{kid}"
            );
        }
    }

    #[test]
    fn decides_nodes_by_kids() {
        // An empty dictionary is a page.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R] >>"),
                (3, "<< >>")
            ]),
            (vec![3], false)
        );
        // `/Kids` makes a node, also with `/Type /Page`.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R] >>"),
                (3, "<< /Type /Page /Kids [4 0 R] >>"),
                (4, "<< /Type /Page >>"),
            ]),
            (vec![4], true)
        );
        // A `/Kids` that is not an array makes a node with no kids.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] >>"),
                (3, "<< /Type /Pages /Kids 5 >>"),
                (4, "<< /Type /Page >>"),
            ]),
            (vec![4], true)
        );
        // `/Type /Pages` without `/Kids` is a node with no kids.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] >>"),
                (3, "<< /Type /Pages >>"),
                (4, "<< /Type /Page >>"),
            ]),
            (vec![4], true)
        );
        // A null `/Kids` is no `/Kids`.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R] >>"),
                (3, "<< /Type /Page /Kids null >>"),
            ]),
            (vec![3], false)
        );
        // Another `/Type` on a page.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids [3 0 R] >>"),
                (3, "<< /Type /Template >>"),
            ]),
            (vec![3], true)
        );
        // `/Kids` in another object.
        assert_eq!(
            pages(&[
                CATALOG,
                (2, "<< /Type /Pages /Kids 5 0 R >>"),
                (3, "<< /Type /Page >>"),
                (5, "[3 0 R 3 0 R]"),
            ]),
            (vec![3, 3], false)
        );
    }

    #[test]
    fn reads_roots_without_kids() {
        assert_eq!(
            pages(&[CATALOG, (2, "<< /Type /Pages /Kids [] /Count 0 >>")]),
            (vec![], false)
        );
        assert_eq!(
            pages(&[CATALOG, (2, "<< /Type /Pages /Count 0 >>")]),
            (vec![], true)
        );
        assert_eq!(pages(&[(1, "<< /Type /Catalog >>")]), (vec![], true));
        assert_eq!(
            pages(&[(1, "<< /Type /Catalog /Pages 2 0 R >>")]),
            (vec![], true)
        );
    }

    #[test]
    fn reads_a_root_that_is_a_page() {
        assert_eq!(
            pages(&[CATALOG, (2, "<< /Type /Page /MediaBox [0 0 1 1] >>")]),
            (vec![2], true)
        );
        // A `/Parent` that is the catalog, null, or missing ends the climb.
        for parent in ["1 0 R", "null", "9 0 R"] {
            assert_eq!(
                pages(&[CATALOG, (2, &format!("<< /Type /Page /Parent {parent} >>"))]),
                (vec![2], true),
                "{parent}"
            );
        }
    }

    #[test]
    fn climbs_parents_from_the_catalog() {
        let objects = [
            (1, "<< /Type /Catalog /Pages 5 0 R >>"),
            (2, "<< /Type /Pages /Kids [3 0 R 6 0 R] >>"),
            (3, "<< /Type /Pages /Kids [4 0 R 5 0 R] /Parent 2 0 R >>"),
            (4, "<< /Type /Page /Parent 3 0 R >>"),
            (5, "<< /Type /Page /Parent 3 0 R >>"),
            (6, "<< /Type /Page /Parent 2 0 R >>"),
        ];
        assert_eq!(pages(&objects), (vec![4, 5, 6], true));
        let mut inner = objects;
        inner[0] = (1, "<< /Type /Catalog /Pages 3 0 R >>");
        assert_eq!(pages(&inner), (vec![4, 5, 6], true));

        // A cycle of `/Parent` entries ends the climb.
        assert_eq!(
            pages(&[
                (1, "<< /Type /Catalog /Pages 2 0 R >>"),
                (2, "<< /Type /Pages /Kids [4 0 R] /Parent 3 0 R >>"),
                (3, "<< /Type /Pages /Kids [5 0 R] /Parent 2 0 R >>"),
                (4, "<< /Type /Page >>"),
                (5, "<< /Type /Page >>"),
            ]),
            (vec![5], true)
        );
    }

    #[test]
    fn makes_direct_dictionaries_indirect() {
        let mut document = document(&[
            (
                1,
                "<< /Type /Catalog /Pages << /Type /Pages /Kids [3 0 R] >> >>",
            ),
            (3, "<< /Type /Pages /Kids 5 0 R >>"),
            (4, "<< /Type /Page >>"),
            (5, "[<< /Type /Page /Rotate 90 >> 4 0 R]"),
        ]);
        let tree = walk(&mut document).unwrap();
        assert!(!tree.repaired);
        let [first, second] = tree.pages.as_slice() else {
            panic!("{:?}", tree.pages);
        };
        assert_eq!(second.id, (4, 0));
        let page = document.get_dictionary(first.id).unwrap();
        assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), 90);
        let kids = document.get_object((5, 0)).unwrap().as_array().unwrap();
        assert_eq!(kids[0], Object::Reference(first.id));
        let catalog = document.get_dictionary((1, 0)).unwrap();
        assert!(matches!(catalog.get(b"Pages"), Ok(Object::Reference(_))));

        // A direct dictionary in a `/Kids` array of a node dictionary.
        let mut document = document_with_direct_kid();
        let tree = walk(&mut document).unwrap();
        let kids = document
            .get_dictionary((2, 0))
            .unwrap()
            .get(b"Kids")
            .unwrap();
        assert_eq!(
            kids.as_array().unwrap()[0],
            Object::Reference(tree.pages[0].id)
        );
    }

    fn document_with_direct_kid() -> Document {
        document(&[CATALOG, (2, "<< /Type /Pages /Kids [<< /Type /Page >>] >>")])
    }

    /// A document whose page tree `nodes` builds; `nodes` gets the document
    /// and returns the id of the root.
    fn generated(nodes: impl FnOnce(&mut Document) -> ObjectId) -> Document {
        let mut document = Document::with_version("1.7");
        let root = nodes(&mut document);
        let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => root });
        document.trailer.set("Root", catalog);
        document
    }

    /// A chain of `depth` nodes with one page at the end.
    fn chain(depth: usize) -> Document {
        generated(|document| {
            let mut child = document.add_object(dictionary! { "Type" => "Page" });
            for _ in 0..depth {
                child = document.add_object(dictionary! {
                    "Type" => "Pages",
                    "Kids" => vec![child.into()],
                });
            }
            child
        })
    }

    /// `levels` nodes, each with two references to the node below; the
    /// lowest node has `kids` as its kids.
    fn doubling(levels: usize, kids: Vec<Object>) -> Document {
        generated(|document| {
            let mut node = document.add_object(dictionary! { "Type" => "Pages", "Kids" => kids });
            for _ in 0..levels {
                node = document.add_object(dictionary! {
                    "Type" => "Pages",
                    "Kids" => vec![node.into(), node.into()],
                });
            }
            node
        })
    }

    fn error(mut document: Document) -> Error {
        walk(&mut document).unwrap_err()
    }

    #[test]
    fn limits_the_depth() {
        // 1023 nodes and a page: 1024 levels.
        assert_eq!(walk(&mut chain(1023)).unwrap().pages.len(), 1);
        let error = error(chain(1024));
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert!(error.message().contains("1024 levels"), "{error}");
    }

    /// `levels` doubling nodes over a node with 16 pages, and `extra` more
    /// pages next to them.
    fn many_pages(levels: usize, extra: usize) -> Document {
        generated(|document| {
            let page = document.add_object(dictionary! { "Type" => "Page" });
            let mut node = document.add_object(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![Object::Reference(page); 16],
            });
            for _ in 0..levels {
                node = document.add_object(dictionary! {
                    "Type" => "Pages",
                    "Kids" => vec![node.into(), node.into()],
                });
            }
            let mut kids = vec![Object::Reference(node)];
            kids.extend(std::iter::repeat_n(Object::Reference(page), extra));
            document.add_object(dictionary! { "Type" => "Pages", "Kids" => kids })
        })
    }

    #[test]
    fn limits_the_pages() {
        // 16 pages times 2^16: 2^20 pages.
        assert_eq!(walk(&mut many_pages(16, 0)).unwrap().pages.len(), MAX_PAGES);
        let error = error(many_pages(16, 1));
        assert!(error.message().contains("pages"), "{error}");
    }

    #[test]
    fn limits_the_nodes() {
        // 2^21 - 1 node visits and no pages.
        let error = error(doubling(20, vec![]));
        assert!(error.message().contains("/Pages nodes"), "{error}");
    }

    #[test]
    fn limits_invalid_kids() {
        // 2^17 visits of a node with 64 null kids.
        let error = error(doubling(17, vec![Object::Null; 64]));
        assert!(error.message().contains("/Kids"), "{error}");
    }

    #[test]
    fn rejects_a_file_without_a_catalog() {
        let mut document = Document::with_version("1.7");
        assert_eq!(walk(&mut document).unwrap_err().kind(), &ErrorKind::Parse);
        let stream = document.add_object(Stream::new(dictionary! {}, vec![]));
        document.trailer.set("Root", stream);
        assert_eq!(walk(&mut document).unwrap_err().kind(), &ErrorKind::Parse);
    }
}
