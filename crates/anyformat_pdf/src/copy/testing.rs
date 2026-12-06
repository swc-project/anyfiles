//! Helpers for the tests of the copy engine.

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::load::load;
use crate::merge::{CopyOptions, MergeOptions, Part, merge_pdfs, select_pages};
use crate::selection::SelectionItem;

/// `select_pages` with page indices and the default options.
pub(crate) fn select(data: &[u8], pages: &[i64]) -> Vec<u8> {
    let pages: Vec<_> = pages.iter().map(|&i| SelectionItem::Index(i)).collect();
    select_pages(data, &pages, None, &CopyOptions::default()).unwrap()
}

/// `merge_pdfs` with the default options and `base`.
pub(crate) fn merge(sources: &[&[u8]], parts: &[Part], base: Option<i64>) -> Vec<u8> {
    let options = MergeOptions {
        base,
        ..MergeOptions::default()
    };
    merge_pdfs(sources, parts, &options).unwrap()
}

/// A part with page indices.
pub(crate) fn part(source: usize, pages: &[i64]) -> Part {
    Part {
        source,
        pages: Some(pages.iter().map(|&i| SelectionItem::Index(i)).collect()),
        ..Part::default()
    }
}

/// true when `needle` occurs in `data`.
pub(crate) fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|window| window == needle)
}

/// The output document and its page dictionaries in page order.
pub(crate) struct Output {
    pub(crate) doc: Document,
    pub(crate) pages: Vec<ObjectId>,
}

/// An outline item of an output, as a test reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) title: String,
    /// The output page index of the destination.
    pub(crate) page: Option<usize>,
    pub(crate) count: Option<i64>,
    pub(crate) kids: Vec<Item>,
}

/// An outline item with a title, a page, and no children.
pub(crate) fn item(title: &str, page: Option<usize>) -> Item {
    Item {
        title: title.to_owned(),
        page,
        count: None,
        kids: Vec::new(),
    }
}

impl Item {
    /// The item with `/Count` and children.
    pub(crate) fn with(mut self, count: i64, kids: Vec<Item>) -> Self {
        self.count = Some(count);
        self.kids = kids;
        self
    }
}

impl Output {
    pub(crate) fn new(data: &[u8]) -> Self {
        // The output loads cleanly in lopdf and in our loader.
        Document::load_mem(data).unwrap();
        let loaded = load(data, None).unwrap();
        assert!(!loaded.repaired);
        Self {
            pages: loaded.pages.iter().map(|page| page.id).collect(),
            doc: loaded.document,
        }
    }

    pub(crate) fn page(&self, index: usize) -> &Dictionary {
        self.doc.get_dictionary(self.pages[index]).unwrap()
    }

    pub(crate) fn deref<'a>(&'a self, object: &'a Object) -> &'a Object {
        self.doc.dereference(object).unwrap().1
    }

    pub(crate) fn entry(&self, index: usize, key: &[u8]) -> Option<&Object> {
        self.page(index)
            .get(key)
            .ok()
            .map(|object| self.deref(object))
    }

    pub(crate) fn content(&self, index: usize) -> Vec<u8> {
        match self.entry(index, b"Contents") {
            Some(Object::Stream(stream)) => stream.content.clone(),
            other => panic!("no content stream: {other:?}"),
        }
    }

    pub(crate) fn catalog(&self) -> &Dictionary {
        self.doc.catalog().unwrap()
    }

    /// The entry `key` of the catalog, resolved.
    pub(crate) fn catalog_entry(&self, key: &[u8]) -> Option<&Object> {
        self.catalog()
            .get(key)
            .ok()
            .map(|object| self.deref(object))
    }

    /// The output page index of a reference to a page.
    pub(crate) fn page_index(&self, object: &Object) -> Option<usize> {
        let id = object.as_reference().ok()?;
        self.pages.iter().position(|&page| page == id)
    }

    /// The destination of a name of the flat `/Dests` name tree.
    pub(crate) fn named(&self, name: &[u8]) -> Option<&Object> {
        let names = self.catalog_entry(b"Names")?.as_dict().ok()?;
        let tree = self.deref(names.get(b"Dests").ok()?).as_dict().ok()?;
        let items = tree.get(b"Names").ok()?.as_array().ok()?;
        items
            .chunks(2)
            .find(|pair| pair[0].as_str().ok() == Some(name))
            .map(|pair| self.deref(&pair[1]))
    }

    /// The outline of the output. Checks the links of the items and the
    /// `/Count` of the root.
    pub(crate) fn outline(&self) -> Vec<Item> {
        let Some(root) = self.catalog().get(b"Outlines").ok() else {
            return Vec::new();
        };
        let root_id = root.as_reference().unwrap();
        let root = self.deref(root).as_dict().unwrap();
        let (items, visible) = self.items(root_id, root);
        assert_eq!(root.get(b"Count").unwrap().as_i64().unwrap(), visible);
        items
    }

    /// The children of the item `parent` and the number of its visible
    /// descendants when it is open.
    fn items(&self, parent: ObjectId, dict: &Dictionary) -> (Vec<Item>, i64) {
        let mut items = Vec::new();
        let mut visible = 0;
        let Ok(first) = dict.get(b"First") else {
            assert!(!dict.has(b"Last"));
            return (items, 0);
        };
        let mut current = Some(first.as_reference().unwrap());
        let mut prev = None;
        while let Some(id) = current {
            let item = self.doc.get_dictionary(id).unwrap();
            assert_eq!(item.get(b"Parent").unwrap().as_reference().unwrap(), parent);
            assert_eq!(
                item.get(b"Prev").ok().map(|p| p.as_reference().unwrap()),
                prev
            );
            let title = item.get(b"Title").unwrap().as_str().unwrap();
            let title = match title {
                [0xFE, 0xFF, rest @ ..] => String::from_utf16(
                    &rest
                        .chunks(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect::<Vec<_>>(),
                )
                .unwrap(),
                _ => String::from_utf8_lossy(title).into_owned(),
            };
            let dest = item
                .get(b"Dest")
                .ok()
                .map(|dest| self.deref(dest))
                .or_else(|| {
                    let action = self.deref(item.get(b"A").ok()?).as_dict().ok()?;
                    action.get(b"D").ok().map(|dest| self.deref(dest))
                });
            let page = dest
                .and_then(|dest| match dest {
                    Object::String(name, _) => self.named(name),
                    dest => Some(dest),
                })
                .and_then(|dest| dest.as_array().ok())
                .and_then(|dest| self.page_index(dest.first()?));
            let (kids, count) = self.items(id, item);
            let own = item.get(b"Count").ok().map(|c| c.as_i64().unwrap());
            if !kids.is_empty() {
                assert_eq!(own.unwrap().abs(), count);
            }
            visible += 1 + if own.unwrap_or(0) > 0 { count } else { 0 };
            items.push(Item {
                title,
                page,
                count: own,
                kids,
            });
            prev = Some(id);
            current = item.get(b"Next").ok().map(|n| n.as_reference().unwrap());
        }
        assert_eq!(
            dict.get(b"Last").unwrap().as_reference().unwrap(),
            prev.unwrap()
        );
        (items, visible)
    }
}
