//! Readers of name trees and number trees (ISO 32000-1, 7.9.6 and 7.9.7).
//!
//! The readers follow `/Kids` without recursion and read each node once, so
//! a damaged tree with a cycle or a shared node ends.

use std::collections::HashSet;

use lopdf::{Document, Object, ObjectId};

use crate::tree::{get, resolve};

/// The entries of the number tree `root`, sorted by key. A key that occurs
/// more than once has its first value in the order of the tree. Keys that
/// are not integers are skipped.
pub(crate) fn number_tree<'a>(doc: &'a Document, root: &'a Object) -> Vec<(i64, &'a Object)> {
    let mut entries = Vec::new();
    walk(doc, root, b"Nums", |key, value| {
        if let Object::Integer(key) = key {
            entries.push((*key, value));
        }
    });
    // A stable sort keeps the first value of each key first.
    entries.sort_by_key(|&(key, _)| key);
    entries.dedup_by_key(|&mut (key, _)| key);
    entries
}

/// The entries of the name tree `root`, in the order of the tree. Keys that
/// are not strings are skipped.
pub(crate) fn name_tree<'a>(doc: &'a Document, root: &'a Object) -> Vec<(&'a [u8], &'a Object)> {
    let mut entries = Vec::new();
    walk(doc, root, b"Names", |key, value| {
        if let Object::String(key, _) = key {
            entries.push((key.as_slice(), value));
        }
    });
    entries
}

/// Calls `entry` with the resolved key and the value of each pair of the
/// `items` arrays of the tree, in the order of the tree.
fn walk<'a>(
    doc: &'a Document,
    root: &'a Object,
    items: &[u8],
    mut entry: impl FnMut(&'a Object, &'a Object),
) {
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        let (id, node) = resolve(doc, node);
        if id.is_some_and(|id| !seen.insert(id)) {
            continue;
        }
        let Object::Dictionary(node) = node else {
            continue;
        };
        if let Some(Object::Array(pairs)) = get(doc, node, items) {
            for [key, value] in pairs.as_chunks::<2>().0 {
                entry(resolve(doc, key).1, value);
            }
        }
        if let Some(Object::Array(kids)) = get(doc, node, b"Kids") {
            stack.extend(kids.iter().rev());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    #[test]
    fn reads_damaged_trees() {
        // Node 10 has a cycle through 11, and keys out of order, twice, and
        // of the wrong type.
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] >>")
            .object(10, "<< /Kids [11 0 R 12 0 R 10 0 R] >>")
            .object(
                11,
                "<< /Kids [10 0 R] /Nums [5 (five) 1 (one) /x (x)] \
                 /Names [(b) 1 (a) 2 /c 3] >>",
            )
            .object(12, "<< /Nums [1 (uno) 3 13 0 R 7] >>")
            .object(13, "(three)")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        let doc = &loaded.document;
        let root = Object::Reference((10, 0));
        let numbers: Vec<(i64, &[u8])> = number_tree(doc, &root)
            .into_iter()
            .map(|(key, value)| (key, resolve(doc, value).1.as_str().unwrap()))
            .collect();
        assert_eq!(
            numbers,
            [(1, b"one".as_slice()), (3, b"three"), (5, b"five")]
        );
        let names: Vec<&[u8]> = name_tree(doc, &root).into_iter().map(|(k, _)| k).collect();
        assert_eq!(names, [b"b".as_slice(), b"a"]);
        assert!(number_tree(doc, &Object::Null).is_empty());
    }
}
