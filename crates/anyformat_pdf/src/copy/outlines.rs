//! Outlines (§5 "Outlines" in the design).
//!
//! The engine reads the outline of each source once ([`Outline::read`]) and
//! builds the output outline for each output ([`Copier::outline`]):
//!
//! - The effective `outlines` value of a part is its own value, or else the
//!   option (`PartPlan::outlines`). The items of a scope are copied once,
//!   at the first part of the scope whose value is true. For the scope of
//!   the base document, only the value of `inputs[base]` counts, and the
//!   items go to the position of `inputs[base]`.
//! - A part with `outline` gets a new item with that title, which points at
//!   the first copied page of the part, and the copied items of its scope
//!   become its children. A part that copies no pages gets an item without a
//!   destination when items of its scope go under it, and no item
//!   otherwise. A new item is closed.
//! - An item whose destination or GoTo action points at a page of the scope
//!   that is not in the output is removed, unless one of its descendants is
//!   kept; then it stays without its destination. Items with another
//!   action, or with no destination, stay. Destinations point at the first
//!   occurrence of a page, and named destinations use their new names, as
//!   for links.
//! - The engine writes the outline items again: `/Parent`, `/First`,
//!   `/Last`, `/Next`, `/Prev`, and `/Count` are new. `/Count` keeps the sign
//!   of the source item (open or closed), and its magnitude is computed
//!   again. The other entries (`/Title`, `/C`, `/F`, the actions) stay.
//!   `/SE` stays only in the scope of the base document, whose structure
//!   tree the output keeps, and only when its structure element stays.
//! - A `/First` or `/Next` chain that meets an item a second time stops
//!   there, so a damaged outline never loops.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};

use super::actions::Status;
use super::{Copier, Occurrence, Plan, remove_key};
use crate::error::Result;
use crate::load::pdf_doc_encode;
use crate::tree::{get, resolve};

/// An outline item of a source.
pub(crate) struct OutlineItem<'a> {
    /// The id of the item, or `None` for a direct dictionary.
    id: Option<ObjectId>,
    dict: &'a Dictionary,
    /// The indices of the children in [`Outline::items`], in order. Each is
    /// larger than the index of the item.
    kids: Vec<usize>,
    /// true when the item is open: its `/Count` is positive.
    open: bool,
}

/// The outline of a source.
#[derive(Default)]
pub(crate) struct Outline<'a> {
    items: Vec<OutlineItem<'a>>,
    /// The indices of the top-level items, in order.
    top: Vec<usize>,
}

/// The entries of an outline item that the engine writes again.
const LINKS: [&[u8]; 6] = [b"Parent", b"First", b"Last", b"Next", b"Prev", b"Count"];

impl<'a> Outline<'a> {
    /// Reads the outline of a document. `skip` holds the objects that are
    /// never outline items: the catalog, the pages, and the page-tree nodes.
    pub(crate) fn read(
        doc: &'a Document,
        catalog: Option<&'a Dictionary>,
        skip: impl Fn(ObjectId) -> bool,
    ) -> Self {
        let mut outline = Self::default();
        let Some(Object::Dictionary(root)) = catalog.and_then(|c| get(doc, c, b"Outlines")) else {
            return outline;
        };
        let mut seen: HashSet<ObjectId> = HashSet::new();
        if let Some(Ok(id)) = catalog.map(|c| c.get(b"Outlines").and_then(Object::as_reference)) {
            seen.insert(id);
        }
        // The chains to read: the index of the parent item, and the first
        // item of the chain.
        let mut chains: Vec<(Option<usize>, &Object)> = Vec::new();
        chains.extend(root.get(b"First").ok().map(|first| (None, first)));
        while let Some((parent, first)) = chains.pop() {
            let mut next = Some(first);
            while let Some(object) = next {
                let (id, Object::Dictionary(dict)) = resolve(doc, object) else {
                    break;
                };
                if id.is_some_and(|id| skip(id) || !seen.insert(id)) {
                    break;
                }
                let index = outline.items.len();
                let open = get(doc, dict, b"Count").is_some_and(|count| {
                    matches!(count, Object::Integer(n) if *n > 0)
                        || matches!(count, Object::Real(n) if *n > 0.0)
                });
                outline.items.push(OutlineItem {
                    id,
                    dict,
                    kids: Vec::new(),
                    open,
                });
                match parent.and_then(|parent| outline.items.get_mut(parent)) {
                    Some(parent) => parent.kids.push(index),
                    None => outline.top.push(index),
                }
                if let Ok(first) = dict.get(b"First") {
                    chains.push((Some(index), first));
                }
                next = dict.get(b"Next").ok();
            }
        }
        outline
    }
}

/// An item of the output outline.
struct Item {
    id: ObjectId,
    /// The entries of the item other than [`LINKS`], in their output form.
    dict: Dictionary,
    open: bool,
    /// The indices of the children in [`Builder::items`].
    kids: Vec<usize>,
}

/// The output outline.
#[derive(Default)]
struct Builder {
    items: Vec<Item>,
    top: Vec<usize>,
}

impl Builder {
    fn push(&mut self, id: ObjectId, dict: Dictionary, open: bool, kids: Vec<usize>) -> usize {
        self.items.push(Item {
            id,
            dict,
            open,
            kids,
        });
        self.items.len() - 1
    }
}

impl<'s, 'a> Copier<'s, 'a> {
    /// Builds the output outline and returns the id of its root, or `None`
    /// when the output has no outline items.
    pub(super) fn outline(
        &mut self,
        plan: Plan<'_>,
        scope_of_part: &[usize],
        occurrences: &[Occurrence<'a>],
    ) -> Result<Option<ObjectId>> {
        let mut builder = Builder::default();
        let mut placed = HashSet::new();
        for (index, (part, &scope)) in plan.parts.iter().zip(scope_of_part).enumerate() {
            let here = if Some(scope) == self.base {
                plan.base == Some(index) && part.outlines
            } else {
                part.outlines && !placed.contains(&scope)
            };
            let items = if here {
                placed.insert(scope);
                self.copy_outline(scope, &mut builder)?
            } else {
                Vec::new()
            };
            let Some(title) = &part.outline else {
                builder.top.extend(items);
                continue;
            };
            let first = occurrences
                .iter()
                .find(|occurrence| occurrence.part == index)
                .map(|occurrence| occurrence.id);
            if first.is_none() && items.is_empty() {
                continue;
            }
            let mut dict = Dictionary::new();
            dict.set("Title", text_string(title));
            if let Some(page) = first {
                dict.set("Dest", vec![page.into(), "Fit".into()]);
            }
            let id = self.alloc()?;
            let item = builder.push(id, dict, false, items);
            builder.top.push(item);
        }
        if builder.top.is_empty() {
            return Ok(None);
        }
        self.write_outline(builder).map(Some)
    }

    /// Copies the outline items of a scope that stay to `builder`, and
    /// returns the indices of the top-level ones.
    fn copy_outline(&mut self, scope: usize, builder: &mut Builder) -> Result<Vec<usize>> {
        let source = self.source(scope);
        let outline = &source.outline;
        let targets = self.targets(scope);
        // The children of an item come after it, so a walk from the end
        // decides each item after its children.
        let mut keep = vec![false; outline.items.len()];
        for (index, item) in outline.items.iter().enumerate().rev() {
            let dead = item
                .dict
                .get(b"Dest")
                .is_ok_and(|dest| targets.dest(dest) == Status::Dead)
                || item
                    .dict
                    .get(b"A")
                    .is_ok_and(|action| targets.action(action) == Status::Dead);
            keep[index] = !dead || item.kids.iter().any(|&kid| keep[kid]);
        }

        let from_base = self.base == Some(scope);
        let mut ids = vec![None; outline.items.len()];
        for (index, item) in outline.items.iter().enumerate() {
            match (item.id, keep[index]) {
                (Some(id), true) => {
                    let out = self.alloc()?;
                    self.scopes[scope].objects.insert(id, out);
                    ids[index] = Some(out);
                }
                (None, true) => ids[index] = Some(self.alloc()?),
                (Some(id), false) => {
                    self.scopes[scope].removed.insert(id);
                }
                (None, false) => {}
            }
        }
        let mut positions = vec![0; outline.items.len()];
        for (index, item) in outline.items.iter().enumerate() {
            let Some(id) = ids[index] else {
                continue;
            };
            let mut dict = item.dict.clone();
            for key in LINKS {
                remove_key(&mut dict, key);
            }
            if !from_base {
                // The structure tree of the source is not in the output.
                remove_key(&mut dict, b"SE");
            }
            let mut object = Object::Dictionary(dict);
            self.transform(&mut object, scope, None)?;
            let Object::Dictionary(mut dict) = object else {
                continue;
            };
            if matches!(dict.get(b"SE"), Ok(Object::Null)) {
                remove_key(&mut dict, b"SE");
            }
            positions[index] = builder.push(id, dict, item.open, Vec::new());
        }
        for (index, item) in outline.items.iter().enumerate() {
            if !keep[index] {
                continue;
            }
            let kids = item
                .kids
                .iter()
                .filter(|&&kid| keep[kid])
                .map(|&kid| positions[kid])
                .collect();
            builder.items[positions[index]].kids = kids;
        }
        Ok(outline
            .top
            .iter()
            .filter(|&&item| keep[item])
            .map(|&item| positions[item])
            .collect())
    }

    /// Writes the items of `builder` and the outline root, and returns the
    /// id of the root.
    fn write_outline(&mut self, builder: Builder) -> Result<ObjectId> {
        let root = self.alloc()?;
        let Builder { mut items, top } = builder;
        // The items in pre-order, then the number of visible descendants of
        // each open item, computed from the end.
        let mut order = Vec::with_capacity(items.len());
        let mut stack: Vec<usize> = top.iter().rev().copied().collect();
        while let Some(index) = stack.pop() {
            order.push(index);
            stack.extend(items[index].kids.iter().rev());
        }
        let mut counts = vec![0_i64; items.len()];
        for &index in order.iter().rev() {
            counts[index] = items[index]
                .kids
                .iter()
                .map(|&kid| visible(&items[kid], counts[kid]))
                .sum();
        }
        let ids: Vec<ObjectId> = items.iter().map(|item| item.id).collect();
        let link = |kids: &[usize], parent: ObjectId, items: &mut [Item]| {
            for (position, &kid) in kids.iter().enumerate() {
                let dict = &mut items[kid].dict;
                dict.set("Parent", parent);
                if let Some(&prev) = position.checked_sub(1).and_then(|p| kids.get(p)) {
                    dict.set("Prev", ids[prev]);
                }
                if let Some(&next) = kids.get(position + 1) {
                    dict.set("Next", ids[next]);
                }
            }
        };
        link(&top, root, &mut items);
        for index in 0..items.len() {
            let kids = std::mem::take(&mut items[index].kids);
            link(&kids, ids[index], &mut items);
            if let (Some(&first), Some(&last)) = (kids.first(), kids.last()) {
                let count = if items[index].open {
                    counts[index]
                } else {
                    -counts[index]
                };
                let dict = &mut items[index].dict;
                dict.set("First", ids[first]);
                dict.set("Last", ids[last]);
                dict.set("Count", Object::Integer(count));
            }
        }
        let mut dict = Dictionary::new();
        dict.set("Type", "Outlines");
        if let (Some(&first), Some(&last)) = (top.first(), top.last()) {
            dict.set("First", ids[first]);
            dict.set("Last", ids[last]);
        }
        let count: i64 = top
            .iter()
            .map(|&item| visible(&items[item], counts[item]))
            .sum();
        dict.set("Count", Object::Integer(count));
        self.out.objects.insert(root, Object::Dictionary(dict));
        for item in items {
            self.out
                .objects
                .insert(item.id, Object::Dictionary(item.dict));
        }
        Ok(root)
    }
}

/// The number of items that an item adds to the visible items of its
/// parent: itself, and its visible descendants when it is open.
fn visible(item: &Item, count: i64) -> i64 {
    1 + if item.open { count } else { 0 }
}

/// A text string: PDFDocEncoding when `text` has only characters of it,
/// and otherwise UTF-16BE with a byte order mark.
pub(crate) fn text_string(text: &str) -> Object {
    let bytes = match pdf_doc_encode(text) {
        // A string that starts with a byte order mark reads as UTF-16BE or
        // UTF-8.
        Some(bytes) if !bytes.starts_with(&[0xFE, 0xFF]) && !bytes.starts_with(&[0xEF, 0xBB]) => {
            bytes
        }
        _ => [0xFE, 0xFF]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
            .collect(),
    };
    Object::String(bytes, StringFormat::Literal)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Item, Output, item, merge, part, select};
    use super::*;
    use crate::merge::{CopyOptions, MergeOptions, Part, merge_pdfs};
    use crate::test_pdf::PdfBuilder;

    /// Four pages with an outline:
    ///
    /// - `Ch1` (page 0, open): `S1.1` (page 1), `S1.2` (GoTo page 2)
    /// - `Ch2` (page 3, closed): `S2.1` (the named destination `sec`, page 3)
    /// - `Web` (a URI action, and `/SE`)
    fn outlined() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R \
                 /Names << /Dests 20 0 R >> >>",
            )
            .object(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 \
                 /MediaBox [0 0 100 100] >>",
            )
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .object(5, "<< /Type /Page /Parent 2 0 R >>")
            .object(6, "<< /Type /Page /Parent 2 0 R >>")
            .object(
                10,
                "<< /Type /Outlines /First 11 0 R /Last 14 0 R /Count 4 >>",
            )
            .object(
                11,
                "<< /Title (Ch1) /Parent 10 0 R /Next 13 0 R /First 12 0 R \
                 /Last 15 0 R /Count 2 /Dest [3 0 R /Fit] /C [1 0 0] /F 2 >>",
            )
            .object(
                12,
                "<< /Title (S1.1) /Parent 11 0 R /Next 15 0 R /Dest [4 0 R /Fit] >>",
            )
            .object(
                15,
                "<< /Title (S1.2) /Parent 11 0 R /Prev 12 0 R \
                 /A << /S /GoTo /D [5 0 R /Fit] >> >>",
            )
            .object(
                13,
                "<< /Title (Ch2) /Parent 10 0 R /Prev 11 0 R /Next 14 0 R \
                 /First 16 0 R /Last 16 0 R /Count -1 /Dest [6 0 R /Fit] >>",
            )
            .object(16, "<< /Title (S2.1) /Parent 13 0 R /Dest (sec) >>")
            .object(
                14,
                "<< /Title (Web) /Parent 10 0 R /Prev 13 0 R \
                 /A << /S /URI /URI (https://example.com) >> /SE 30 0 R >>",
            )
            .object(20, "<< /Names [(sec) [6 0 R /Fit]] >>")
            .object(30, "<< /S /P /Pg 3 0 R >>")
            .build("/Root 1 0 R")
    }

    /// The outline of `outlined()` when the pages 0 to 3 of the source are
    /// at the output pages `pages`.
    fn full(pages: [usize; 4]) -> Vec<Item> {
        vec![
            item("Ch1", Some(pages[0])).with(
                2,
                vec![item("S1.1", Some(pages[1])), item("S1.2", Some(pages[2]))],
            ),
            item("Ch2", Some(pages[3])).with(-1, vec![item("S2.1", Some(pages[3]))]),
            item("Web", None),
        ]
    }

    fn titled(part: Part, title: &str) -> Part {
        Part {
            outline: Some(title.to_owned()),
            ..part
        }
    }

    fn merge_with(sources: &[&[u8]], parts: &[Part], base: Option<i64>, outlines: bool) -> Vec<u8> {
        let options = MergeOptions {
            base,
            copy: CopyOptions {
                outlines,
                ..CopyOptions::default()
            },
        };
        merge_pdfs(sources, parts, &options).unwrap()
    }

    #[test]
    fn keeps_the_outline_of_all_pages() {
        let output = Output::new(&select(&outlined(), &[0, 1, 2, 3]));
        assert_eq!(output.outline(), full([0, 1, 2, 3]));
        // The other entries of the items stay.
        let root = output
            .catalog_entry(b"Outlines")
            .unwrap()
            .as_dict()
            .unwrap();
        let first = output.deref(root.get(b"First").unwrap()).as_dict().unwrap();
        assert_eq!(first.get(b"F").unwrap(), &Object::Integer(2));
        assert!(first.has(b"C"));
        assert_eq!(root.get(b"Type").unwrap().as_name().unwrap(), b"Outlines");
    }

    #[test]
    fn removes_the_items_of_removed_pages() {
        let data = outlined();
        // `Ch2` and its child point at page 3.
        let output = Output::new(&select(&data, &[0, 2]));
        assert_eq!(
            output.outline(),
            [
                item("Ch1", Some(0)).with(1, vec![item("S1.2", Some(1))]),
                item("Web", None),
            ]
        );
        // `Ch1` stays without a destination for its child.
        let output = Output::new(&select(&data, &[2]));
        assert_eq!(
            output.outline(),
            [
                item("Ch1", None).with(1, vec![item("S1.2", Some(0))]),
                item("Web", None),
            ]
        );
        let root = output
            .catalog_entry(b"Outlines")
            .unwrap()
            .as_dict()
            .unwrap();
        let first = output.deref(root.get(b"First").unwrap()).as_dict().unwrap();
        assert!(!first.has(b"Dest"));
        // The removed items are not written.
        let out = select(&data, &[2]);
        assert!(!super::super::testing::contains(&out, b"S1.1"));
        assert!(!super::super::testing::contains(&out, b"Ch2"));
    }

    #[test]
    fn points_at_the_first_occurrence() {
        let output = Output::new(&select(&outlined(), &[3, 2, 1, 0, 3, 0]));
        assert_eq!(output.outline(), full([3, 2, 1, 0]));
    }

    #[test]
    fn follows_the_outlines_options() {
        let data = outlined();
        let options = CopyOptions {
            outlines: false,
            ..CopyOptions::default()
        };
        let pages = [crate::SelectionItem::Index(0)];
        let out = crate::select_pages(&data, &pages, None, &options).unwrap();
        let output = Output::new(&out);
        assert!(!output.catalog().has(b"Outlines"));

        // A part value overrides the option, also on the base document.
        let parts = [Part {
            outlines: Some(true),
            ..part(0, &[0, 1, 2, 3])
        }];
        let output = Output::new(&merge_with(&[&data], &parts, Some(0), false));
        assert_eq!(output.outline(), full([0, 1, 2, 3]));
        let parts = [Part {
            outlines: Some(false),
            ..part(0, &[0, 1, 2, 3])
        }];
        let output = Output::new(&merge_with(&[&data], &parts, Some(0), true));
        assert!(output.outline().is_empty());

        // The values of the other parts of the base document are ignored.
        let parts = [
            Part {
                outlines: Some(false),
                ..part(0, &[0, 1])
            },
            Part {
                outlines: Some(true),
                ..part(0, &[2, 3])
            },
        ];
        let output = Output::new(&merge(&[&data], &parts, Some(0)));
        assert!(output.outline().is_empty());
        // Only the `outline` items of the parts.
        let parts = [titled(part(0, &[0]), "A")];
        let output = Output::new(&merge_with(&[&data], &parts, Some(0), false));
        assert_eq!(output.outline(), [item("A", Some(0))]);
    }

    #[test]
    fn merges_with_an_item_for_each_file() {
        let (a, b) = (outlined(), outlined());
        let parts = [
            titled(part(0, &[0, 1, 2, 3]), "A"),
            titled(part(1, &[3]), "B \u{263A}"),
        ];
        let output = Output::new(&merge(&[&a, &b], &parts, None));
        assert_eq!(
            output.outline(),
            [
                item("A", Some(0)).with(-5, full([0, 1, 2, 3])),
                item("B \u{263A}", Some(4)).with(
                    -2,
                    vec![
                        item("Ch2", Some(4)).with(-1, vec![item("S2.1", Some(4))]),
                        item("Web", None),
                    ]
                ),
            ]
        );
        // The structure tree of a source that is not the base document is
        // not in the output.
        let root = output
            .catalog_entry(b"Outlines")
            .unwrap()
            .as_dict()
            .unwrap();
        let mut current = root.get(b"First").ok();
        while let Some(id) = current {
            let dict = output.deref(id).as_dict().unwrap();
            assert!(!dict.has(b"SE"));
            current = dict.get(b"Next").ok();
        }
    }

    #[test]
    fn places_the_base_outline_at_its_part() {
        let (doc, insert) = (outlined(), outlined());
        // Insert a file after page 2: the inserted items come after all of
        // the base items.
        let parts = [part(0, &[0, 1]), part(1, &[0]), part(0, &[2, 3])];
        let output = Output::new(&merge(&[&doc, &insert], &parts, Some(0)));
        let mut expected = full([0, 1, 3, 4]);
        expected.extend([item("Ch1", Some(2)).with(0, Vec::new()), item("Web", None)]);
        expected[3].count = None;
        assert_eq!(output.outline(), expected);
        // The base outline keeps `/SE`.
        let root = output
            .catalog_entry(b"Outlines")
            .unwrap()
            .as_dict()
            .unwrap();
        let web = output.deref(root.get(b"First").unwrap()).as_dict().unwrap();
        let web = output.deref(web.get(b"Next").unwrap()).as_dict().unwrap();
        let web = output.deref(web.get(b"Next").unwrap()).as_dict().unwrap();
        assert!(web.has(b"SE"));

        // A cover page before the base document: its items come first.
        let parts = [part(1, &[1]), part(0, &[0, 1, 2, 3])];
        let output = Output::new(&merge(&[&doc, &insert], &parts, Some(1)));
        let mut expected = vec![
            item("Ch1", None).with(1, vec![item("S1.1", Some(0))]),
            item("Web", None),
        ];
        expected.extend(full([1, 2, 3, 4]));
        assert_eq!(output.outline(), expected);

        // Under the `outline` item of the base part.
        let parts = [part(1, &[1]), titled(part(0, &[0, 1, 2, 3]), "Doc")];
        let output = Output::new(&merge(&[&doc, &insert], &parts, Some(1)));
        let outline = output.outline();
        assert_eq!(outline.len(), 3);
        assert_eq!(
            outline[2],
            item("Doc", Some(1)).with(-5, full([1, 2, 3, 4]))
        );
    }

    #[test]
    fn titles_a_part_without_pages() {
        // Keep the document data of a file whose pages all move: the base
        // part copies no pages.
        let (data, other) = (outlined(), outlined());
        let parts = [
            titled(part(0, &[]), "Base"),
            titled(part(1, &[0]), "Other"),
            part(0, &[3, 1]),
        ];
        let output = Output::new(&merge(&[&data, &other], &parts, Some(0)));
        assert_eq!(
            output.outline(),
            [
                item("Base", None).with(
                    -4,
                    vec![
                        item("Ch1", None).with(1, vec![item("S1.1", Some(2))]),
                        item("Ch2", Some(1)).with(-1, vec![item("S2.1", Some(1))]),
                        item("Web", None),
                    ]
                ),
                item("Other", Some(0)).with(
                    -2,
                    vec![item("Ch1", Some(0)).with(0, Vec::new()), item("Web", None)]
                ),
            ]
            .map(|mut item| {
                for kid in &mut item.kids {
                    if kid.kids.is_empty() {
                        kid.count = None;
                    }
                }
                item
            })
        );
        // Without items of its scope, a part without pages has no item.
        let parts = [titled(part(0, &[]), "Base"), titled(part(1, &[0]), "Other")];
        let output = Output::new(&merge_with(&[&data, &other], &parts, Some(0), false));
        assert_eq!(output.outline(), [item("Other", Some(0))]);
    }

    #[test]
    fn copies_the_items_of_a_source_once() {
        let data = outlined();
        // Parts of one source share one copy, at the first part whose
        // `outlines` is true.
        let parts = [
            Part {
                outlines: Some(false),
                ..titled(part(0, &[3]), "X")
            },
            titled(part(0, &[0, 1, 2]), "Y"),
            titled(part(0, &[3]), "Z"),
        ];
        let output = Output::new(&merge(&[&data], &parts, None));
        assert_eq!(
            output.outline(),
            [
                item("X", Some(0)),
                item("Y", Some(1)).with(-5, full([1, 2, 3, 0])),
                item("Z", Some(4)),
            ]
        );
        // Separate parts have their own copies.
        let separate = |pages: &[i64]| Part {
            separate: true,
            ..part(0, pages)
        };
        let parts = [separate(&[0, 1, 2, 3]), separate(&[0, 1, 2, 3])];
        let output = Output::new(&merge(&[&data], &parts, None));
        let mut expected = full([0, 1, 2, 3]);
        expected.extend(full([4, 5, 6, 7]));
        assert_eq!(output.outline(), expected);
    }

    #[test]
    fn splits_the_outline() {
        let data = outlined();
        let options = crate::SplitOptions::default();
        let outputs = crate::split_pdf(&data, None, &options).unwrap();
        let outlines: Vec<_> = outputs
            .iter()
            .map(|out| Output::new(out).outline())
            .collect();
        assert_eq!(
            outlines[1],
            [
                item("Ch1", None).with(1, vec![item("S1.1", Some(0))]),
                item("Web", None)
            ]
        );
        assert_eq!(
            outlines[3],
            [
                item("Ch2", Some(0)).with(-1, vec![item("S2.1", Some(0))]),
                item("Web", None)
            ]
        );
        // With the document data too.
        let options = crate::SplitOptions {
            document_data: true,
            ..options
        };
        let outputs = crate::split_pdf(&data, None, &options).unwrap();
        assert_eq!(Output::new(&outputs[1]).outline(), outlines[1]);
    }

    #[test]
    fn stops_at_cycles() {
        // `/Next` of the second item goes back to the first, and `/First`
        // of a child goes back to its parent.
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(10, "<< /Type /Outlines /First 11 0 R /Count 2 >>")
            .object(
                11,
                "<< /Title (A) /Next 12 0 R /First 13 0 R /Count 1 /Dest [3 0 R /Fit] >>",
            )
            .object(12, "<< /Title (B) /Next 11 0 R /First 10 0 R >>")
            .object(
                13,
                "<< /Title (C) /First 11 0 R /Next 13 0 R /Dest [3 0 R /Fit] >>",
            )
            .build("/Root 1 0 R");
        let output = Output::new(&select(&data, &[0]));
        assert_eq!(
            output.outline(),
            [
                item("A", Some(0)).with(1, vec![item("C", Some(0))]),
                item("B", None),
            ]
        );
    }

    #[test]
    fn encodes_titles() {
        assert_eq!(
            text_string("Caf\u{e9}"),
            Object::String(b"Caf\xe9".to_vec(), StringFormat::Literal)
        );
        assert_eq!(
            text_string("\u{263A}"),
            Object::String(vec![0xFE, 0xFF, 0x26, 0x3A], StringFormat::Literal)
        );
        assert_eq!(
            text_string("\u{fe}\u{ff}"),
            Object::String(vec![0xFE, 0xFF, 0, 0xFE, 0, 0xFF], StringFormat::Literal)
        );
    }
}
