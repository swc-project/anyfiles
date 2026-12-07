//! What the copy engine reads from a source document before it copies
//! pages: the pages, the page-tree nodes, the annotations of the pages, and
//! the objects whose copy depends on the pages of the output.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::forms::FieldTree;
use super::labels::PageLabels;
use super::names::Names;
use super::optional::OptionalContent;
use super::outlines::Outline;
use super::structure::StructTree;
use super::threads::{Thread, read_threads};
use crate::load::Loaded;
use crate::tree::{PageRef, get, resolve};

/// A loaded source document and what the copy engine knows about it. One
/// `Source` serves every output of a call, for example each file of
/// `split_pdf`.
pub(crate) struct Source<'a> {
    /// The decrypted document.
    pub(crate) doc: &'a Document,
    /// The pages, from the walk of the page tree.
    pub(crate) pages: &'a [PageRef],
    /// The document catalog.
    pub(crate) catalog: Option<ObjectId>,
    /// The page dictionaries that the walk found.
    pub(crate) page_ids: HashSet<ObjectId>,
    /// The `/Pages` nodes that the walk read.
    pub(crate) nodes: HashSet<ObjectId>,
    /// The indirect annotations of the pages.
    pub(crate) annots: HashSet<ObjectId>,
    /// The objects whose copy depends on the pages of the output: the
    /// pages, the nodes, the annotations, the catalog, the form fields
    /// (which the form engine writes for each copy scope), the objects that
    /// hold a destination or a GoTo action, and every object that refers
    /// to one of these, directly or through other objects. The engine
    /// copies them once for each copy scope. It copies the other objects,
    /// for example content streams, fonts, and images, once for each
    /// source.
    pub(crate) dependent: HashSet<ObjectId>,
    /// The named destinations.
    pub(crate) names: Names,
    /// The outline.
    pub(crate) outline: Outline<'a>,
    /// The page labels, or `None` when the document has none.
    pub(crate) labels: Option<PageLabels>,
    /// The article threads.
    pub(crate) threads: Vec<Thread<'a>>,
    /// The optional content, or `None` when the document has none.
    pub(crate) optional: Option<OptionalContent<'a>>,
    /// The structure tree, or `None` when the document has none.
    pub(crate) structure: Option<StructTree<'a>>,
    /// The form fields.
    pub(crate) fields: FieldTree<'a>,
}

impl<'a> Source<'a> {
    /// Reads `loaded`.
    pub(crate) fn new(loaded: &'a Loaded) -> Self {
        let doc = &loaded.document;
        let catalog = doc
            .trailer
            .get(b"Root")
            .ok()
            .and_then(|root| resolve(doc, root).0);
        let page_ids: HashSet<ObjectId> = loaded.pages.iter().map(|page| page.id).collect();
        let nodes: HashSet<ObjectId> = loaded
            .nodes
            .ids()
            .filter(|id| !page_ids.contains(id))
            .collect();
        let annots: HashSet<ObjectId> = page_ids
            .iter()
            .flat_map(|&page| annotations(doc, page))
            .filter_map(|(id, _)| id)
            .filter(|id| !page_ids.contains(id) && !nodes.contains(id) && Some(*id) != catalog)
            .collect();
        let catalog_dict = catalog.and_then(|id| doc.get_dictionary(id).ok());
        let skip = |id| page_ids.contains(&id) || nodes.contains(&id) || Some(id) == catalog;
        // The fields are seeds too: an object that refers to a field, for
        // example an indirect ResetForm action, must refer to the field
        // that the form engine writes in its scope.
        let fields = FieldTree::read(doc, catalog_dict, &loaded.pages, &annots, skip);
        let seeds = page_ids
            .iter()
            .chain(&nodes)
            .chain(&annots)
            .chain(&catalog)
            .copied()
            .chain(fields.nodes.iter().map(|node| node.id))
            .collect();
        let dependent = dependent(doc, seeds);
        let names = Names::read(doc, catalog, &page_ids);
        let outline = Outline::read(doc, catalog_dict, skip);
        let structure = StructTree::read(doc, catalog_dict, skip);
        let labels = PageLabels::read(doc, catalog_dict);
        let threads = read_threads(doc, catalog_dict, |id| page_ids.contains(&id));
        let optional = OptionalContent::read(doc, catalog_dict);
        Self {
            doc,
            pages: &loaded.pages,
            catalog,
            page_ids,
            nodes,
            annots,
            dependent,
            names,
            outline,
            labels,
            threads,
            optional,
            structure,
            fields,
        }
    }
}

/// The annotations of a page, in the order of `/Annots`: the id of each
/// indirect annotation, and its dictionary. Items that are not
/// dictionaries are skipped.
pub(crate) fn annotations(doc: &Document, page: ObjectId) -> Vec<(Option<ObjectId>, &Dictionary)> {
    let Ok(page) = doc.get_dictionary(page) else {
        return Vec::new();
    };
    let Some(Object::Array(items)) = get(doc, page, b"Annots") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Object::Dictionary(dict) => Some((None, dict)),
            Object::Reference(_) => match resolve(doc, item) {
                (Some(id), Object::Dictionary(dict)) => Some((Some(id), dict)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// true for a dictionary that holds a destination: a `/Dest` entry or a
/// GoTo action.
fn holds_destination(dict: &Dictionary) -> bool {
    dict.has(b"Dest") || is_goto(dict)
}

/// true for a GoTo action dictionary.
pub(crate) fn is_goto(dict: &Dictionary) -> bool {
    matches!(dict.get(b"S"), Ok(Object::Name(name)) if name == b"GoTo")
}

/// The seeds and every object that refers to a seed, directly or through
/// other objects. Objects that hold a destination are seeds too.
fn dependent(doc: &Document, mut seeds: Vec<ObjectId>) -> HashSet<ObjectId> {
    let mut referrers: HashMap<ObjectId, Vec<ObjectId>> = HashMap::new();
    let mut refs = Vec::new();
    for (&id, object) in &doc.objects {
        refs.clear();
        if scan(object, &mut refs) {
            seeds.push(id);
        }
        for &target in &refs {
            referrers.entry(target).or_default().push(id);
        }
    }
    let mut dependent = HashSet::new();
    while let Some(id) = seeds.pop() {
        if dependent.insert(id)
            && let Some(list) = referrers.get(&id)
        {
            seeds.extend(list.iter().filter(|id| !dependent.contains(id)));
        }
    }
    dependent
}

/// Collects the references in `object`, without the `/Length` of a stream,
/// which the writer replaces. Returns true when `object` holds a
/// destination.
fn scan(object: &Object, refs: &mut Vec<ObjectId>) -> bool {
    let mut destination = false;
    let mut stack = vec![object];
    while let Some(object) = stack.pop() {
        match object {
            Object::Reference(id) => refs.push(*id),
            Object::Array(items) => stack.extend(items),
            Object::Dictionary(dict) => {
                destination |= holds_destination(dict);
                stack.extend(dict.iter().map(|(_, value)| value));
            }
            Object::Stream(stream) => stack.extend(
                stream
                    .dict
                    .iter()
                    .filter(|(key, _)| key.as_slice() != b"Length")
                    .map(|(_, value)| value),
            ),
            _ => {}
        }
    }
    destination
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    #[test]
    fn finds_the_objects_that_depend_on_pages() {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R /Info 9 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Resources 4 0 R /Contents 5 0 R \
                 /Annots [6 0 R << /Subtype /Square >> 7] >>",
            )
            .object(4, "<< /Font << /F1 8 0 R >> >>")
            .stream(5, "", b"BT ET")
            .object(6, "<< /Subtype /Link /A 10 0 R >>")
            .object(8, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>")
            .object(9, "<< /Title (t) >>")
            .object(10, "<< /S /GoTo /D (name) >>")
            .object(11, "<< /S /URI /URI (u) /Next 10 0 R >>")
            .object(12, "<< /Ref 3 0 R >>")
            .object(13, "<< /Next 11 0 R >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        let source = Source::new(&loaded);
        let ids = |numbers: &[u32]| -> HashSet<ObjectId> {
            numbers.iter().map(|&number| (number, 0)).collect()
        };
        assert_eq!(source.catalog, Some((1, 0)));
        assert_eq!(source.page_ids, ids(&[3]));
        assert_eq!(source.nodes, ids(&[2]));
        assert_eq!(source.annots, ids(&[6]));
        assert_eq!(source.dependent, ids(&[1, 2, 3, 6, 10, 11, 12, 13]));
        let annotations = annotations(source.doc, (3, 0));
        assert_eq!(annotations.len(), 2);
        assert_eq!(annotations[0].0, Some((6, 0)));
        assert_eq!(annotations[1].0, None);
    }
}
