//! Named destinations (§5 "Named destinations" in the design).
//!
//! A source has two kinds of names: the keys of the catalog `/Dests`
//! dictionary (name objects, PDF 1.1) and the keys of the `/Dests` name
//! tree of the catalog `/Names` (strings). The output keeps the two kinds
//! apart: the names of each kind go to the same structure in the output, and
//! a conflict is a name that is already in the output structure of its
//! kind.

use std::collections::{HashMap, HashSet};

use lopdf::{Document, Object, ObjectId, StringFormat};

use crate::tree::{get, resolve};

/// The kind of a named destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Namespace {
    /// A key of the catalog `/Dests` dictionary.
    Dests,
    /// A key of the `/Dests` name tree.
    Tree,
}

/// A named destination of a source.
#[derive(Clone, Debug)]
pub(crate) struct NameEntry {
    pub(crate) namespace: Namespace,
    /// The name, as the file has it.
    pub(crate) key: Vec<u8>,
    /// The destination, as the file has it.
    pub(crate) value: Object,
    /// The page that the destination points at.
    pub(crate) target: Option<ObjectId>,
}

/// The named destinations of a source, in the order of the file. A name
/// that occurs twice has its first value.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) entries: Vec<NameEntry>,
    index: HashMap<(Namespace, Vec<u8>), usize>,
}

impl Names {
    /// Reads the named destinations of a document.
    pub(crate) fn read(
        doc: &Document,
        catalog: Option<ObjectId>,
        page_ids: &HashSet<ObjectId>,
    ) -> Self {
        let mut names = Self::default();
        let Some(catalog) = catalog.and_then(|id| doc.get_dictionary(id).ok()) else {
            return names;
        };
        if let Some(Object::Dictionary(dests)) = get(doc, catalog, b"Dests") {
            for (key, value) in dests {
                names.push(doc, page_ids, Namespace::Dests, key.clone(), value);
            }
        }
        let tree = match get(doc, catalog, b"Names") {
            Some(Object::Dictionary(dict)) => dict.get(b"Dests").ok(),
            _ => None,
        };
        let mut seen = HashSet::new();
        let mut stack: Vec<&Object> = tree.into_iter().collect();
        while let Some(node) = stack.pop() {
            let (id, node) = resolve(doc, node);
            if id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            let Object::Dictionary(node) = node else {
                continue;
            };
            if let Some(Object::Array(items)) = get(doc, node, b"Names") {
                for [key, value] in items.as_chunks::<2>().0 {
                    let key = match resolve(doc, key).1 {
                        Object::String(key, _) | Object::Name(key) => key.clone(),
                        _ => continue,
                    };
                    names.push(doc, page_ids, Namespace::Tree, key, value);
                }
            }
            if let Some(Object::Array(kids)) = get(doc, node, b"Kids") {
                stack.extend(kids.iter().rev());
            }
        }
        names
    }

    fn push(
        &mut self,
        doc: &Document,
        page_ids: &HashSet<ObjectId>,
        namespace: Namespace,
        key: Vec<u8>,
        value: &Object,
    ) {
        let index = self.entries.len();
        if let std::collections::hash_map::Entry::Vacant(slot) =
            self.index.entry((namespace, key.clone()))
        {
            slot.insert(index);
            self.entries.push(NameEntry {
                namespace,
                key,
                value: value.clone(),
                target: target(doc, value, page_ids),
            });
        }
    }

    /// The index of the entry that a named destination refers to: a name
    /// object refers to the `/Dests` dictionary, and a string to the name
    /// tree; when that has no such name, the other is used, as viewers do.
    pub(crate) fn lookup(&self, name: &Object) -> Option<usize> {
        let (key, order) = match name {
            Object::Name(key) => (key, [Namespace::Dests, Namespace::Tree]),
            Object::String(key, _) => (key, [Namespace::Tree, Namespace::Dests]),
            _ => return None,
        };
        order
            .into_iter()
            .find_map(|namespace| self.index.get(&(namespace, key.clone())).copied())
    }
}

/// The page that a destination points at: the first item of the array, or
/// of the `/D` array of a dictionary, when it is a page.
fn target(doc: &Document, value: &Object, page_ids: &HashSet<ObjectId>) -> Option<ObjectId> {
    let mut dest = resolve(doc, value).1;
    if let Object::Dictionary(dict) = dest {
        dest = resolve(doc, dict.get(b"D").ok()?).1;
    }
    match dest {
        Object::Array(items) => match items.first() {
            Some(Object::Reference(id)) if page_ids.contains(id) => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

/// `key` with the suffix `_n`. A UTF-16BE string (with its byte order
/// mark) gets the suffix in UTF-16BE.
pub(crate) fn suffixed(key: &[u8], n: usize) -> Vec<u8> {
    let suffix = format!("_{n}");
    let mut out = key.to_vec();
    if key.starts_with(&[0xFE, 0xFF]) {
        for byte in suffix.bytes() {
            out.extend([0, byte]);
        }
    } else {
        out.extend(suffix.bytes());
    }
    out
}

/// The same kind of object as `original` (a name or a string) with the
/// name `key`.
pub(crate) fn renamed_object(original: &Object, key: Vec<u8>) -> Object {
    match original {
        Object::Name(_) => Object::Name(key),
        Object::String(_, format) => Object::String(key, *format),
        _ => Object::String(key, StringFormat::Literal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    #[test]
    fn reads_both_kinds_of_names() {
        let data = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Dests << /a [3 0 R /Fit] /b 9 0 R >> \
                 /Names << /Dests 5 0 R >> >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .object(5, "<< /Kids [6 0 R 7 0 R 6 0 R] >>")
            .object(
                6,
                "<< /Names [(x) [4 0 R /Fit] (y) << /D [3 0 R /Fit] >>] >>",
            )
            .object(
                7,
                "<< /Names [(x) [3 0 R /Fit] (z) [0 /Fit] (w) 8 0 R] /Kids [5 0 R] >>",
            )
            .object(8, "[4 0 R /XYZ null null null]")
            .object(9, "<< /D [4 0 R /Fit] >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        let page_ids = loaded.pages.iter().map(|page| page.id).collect();
        let names = Names::read(&loaded.document, Some((1, 0)), &page_ids);
        let entries: Vec<_> = names
            .entries
            .iter()
            .map(|entry| (entry.namespace, entry.key.as_slice(), entry.target))
            .collect();
        assert_eq!(
            entries,
            [
                (Namespace::Dests, b"a".as_slice(), Some((3, 0))),
                (Namespace::Dests, b"b", Some((4, 0))),
                (Namespace::Tree, b"x", Some((4, 0))),
                (Namespace::Tree, b"y", Some((3, 0))),
                (Namespace::Tree, b"z", None),
                (Namespace::Tree, b"w", Some((4, 0))),
            ]
        );
        let string = |text: &str| Object::string_literal(text);
        assert_eq!(names.lookup(&Object::Name(b"a".to_vec())), Some(0));
        assert_eq!(names.lookup(&string("a")), Some(0));
        assert_eq!(names.lookup(&string("x")), Some(2));
        assert_eq!(names.lookup(&Object::Name(b"x".to_vec())), Some(2));
        assert_eq!(names.lookup(&string("missing")), None);
        assert_eq!(names.lookup(&Object::Integer(1)), None);
    }

    #[test]
    fn adds_suffixes() {
        assert_eq!(suffixed(b"intro", 2), b"intro_2");
        assert_eq!(suffixed(b"", 13), b"_13");
        assert_eq!(
            suffixed(&[0xFE, 0xFF, 0, b'a'], 3),
            [0xFE, 0xFF, 0, b'a', 0, b'_', 0, b'3']
        );
        assert_eq!(
            renamed_object(&Object::Name(b"a".to_vec()), b"b".to_vec()),
            Object::Name(b"b".to_vec())
        );
        assert_eq!(
            renamed_object(
                &Object::String(b"a".to_vec(), StringFormat::Hexadecimal),
                b"b".to_vec()
            ),
            Object::String(b"b".to_vec(), StringFormat::Hexadecimal)
        );
    }
}
