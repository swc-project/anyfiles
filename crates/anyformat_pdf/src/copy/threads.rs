//! Article threads (§5 "Article threads" in the design).
//!
//! The engine reads the threads of each source once ([`read_threads`]): the
//! threads of the catalog `/Threads`, and the beads of each thread in the
//! order of its `/N` chain, from its first bead `/F`. A chain that meets a
//! bead a second time stops there, and a bead belongs to the first thread
//! that reaches it.
//!
//! For each copy scope, the base document first and then the other scopes
//! in output order ([`Copier::threads`]):
//!
//! - The beads whose page (`/P`) is in the output stay, and point at the
//!   first occurrence of their page. The other beads are removed.
//! - A thread with a bead that stays is copied, and its beads are linked
//!   again in their original order: `/N` and `/V` form a ring, `/T` is on
//!   the first bead, and the thread's `/F` is the first bead.
//! - A thread without beads is removed.
//! - The `/B` of the first occurrence of a page in the scope keeps the
//!   beads that stay; later occurrences have no `/B` (see `copy_page`).

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::{Copier, remove_key};
use crate::error::Result;
use crate::tree::{get, resolve};

/// A thread of a source.
pub(crate) struct Thread<'a> {
    /// The id of the thread, or `None` for a direct dictionary.
    id: Option<ObjectId>,
    dict: &'a Dictionary,
    beads: Vec<Bead<'a>>,
}

/// A bead of a source.
struct Bead<'a> {
    id: ObjectId,
    dict: &'a Dictionary,
    /// The page of the bead, when it is a page of the source.
    page: Option<ObjectId>,
}

/// Reads the threads of a document. `is_page` tells the pages of the
/// source.
pub(crate) fn read_threads<'a>(
    doc: &'a Document,
    catalog: Option<&'a Dictionary>,
    is_page: impl Fn(ObjectId) -> bool,
) -> Vec<Thread<'a>> {
    let Some(Object::Array(items)) = catalog.and_then(|catalog| get(doc, catalog, b"Threads"))
    else {
        return Vec::new();
    };
    let mut seen_threads = HashSet::new();
    let mut seen_beads = HashSet::new();
    let mut threads = Vec::new();
    for item in items {
        let (id, Object::Dictionary(dict)) = resolve(doc, item) else {
            continue;
        };
        if id.is_some_and(|id| is_page(id) || !seen_threads.insert(id)) {
            continue;
        }
        let mut beads = Vec::new();
        let mut next = dict.get(b"F").ok();
        // Beads are indirect objects.
        while let Some(&Object::Reference(bead)) = next {
            if is_page(bead) || !seen_beads.insert(bead) {
                break;
            }
            let Ok(bead_dict) = doc.get_dictionary(bead) else {
                break;
            };
            let page = match bead_dict.get(b"P") {
                Ok(&Object::Reference(page)) if is_page(page) => Some(page),
                _ => None,
            };
            beads.push(Bead {
                id: bead,
                dict: bead_dict,
                page,
            });
            next = bead_dict.get(b"N").ok();
        }
        threads.push(Thread { id, dict, beads });
    }
    threads
}

impl Copier<'_, '_> {
    /// Copies the threads of each scope that keep a bead, and returns their
    /// ids in the order of the output `/Threads`. Registers the beads that
    /// stay in [`Scope::beads`](super::Scope::beads), so that `copy_page`
    /// can keep them in `/B`.
    pub(super) fn threads(&mut self) -> Result<Vec<ObjectId>> {
        let mut out = Vec::new();
        for scope in self.scope_order() {
            let source = self.source(scope);
            for thread in &source.threads {
                let kept: Vec<(&Bead<'_>, ObjectId)> = thread
                    .beads
                    .iter()
                    .filter_map(|bead| {
                        let page = self.scopes[scope].pages.get(&bead.page?)?;
                        Some((bead, *page))
                    })
                    .collect();
                let kept_ids: HashSet<ObjectId> = kept.iter().map(|(bead, _)| bead.id).collect();
                let state = &mut self.scopes[scope];
                for bead in &thread.beads {
                    if !kept_ids.contains(&bead.id) {
                        state.removed.insert(bead.id);
                    }
                }
                if kept.is_empty() {
                    state.removed.extend(thread.id);
                    continue;
                }
                let thread_id = self.alloc()?;
                if let Some(id) = thread.id {
                    self.scopes[scope].objects.insert(id, thread_id);
                }
                let mut ids = Vec::with_capacity(kept.len());
                for (bead, _) in &kept {
                    let id = self.alloc()?;
                    self.scopes[scope].objects.insert(bead.id, id);
                    self.scopes[scope].beads.insert(bead.id);
                    ids.push(id);
                }

                let mut dict = thread.dict.clone();
                remove_key(&mut dict, b"F");
                let mut object = Object::Dictionary(dict);
                self.transform(&mut object, scope, None)?;
                if let Object::Dictionary(dict) = &mut object {
                    dict.set("F", ids[0]);
                }
                self.out.objects.insert(thread_id, object);

                for (position, &(bead, page)) in kept.iter().enumerate() {
                    let mut dict = bead.dict.clone();
                    for key in [b"T".as_slice(), b"N", b"V", b"P"] {
                        remove_key(&mut dict, key);
                    }
                    let mut object = Object::Dictionary(dict);
                    self.transform(&mut object, scope, None)?;
                    if let Object::Dictionary(dict) = &mut object {
                        if position == 0 {
                            dict.set("T", thread_id);
                        }
                        let next = ids[(position + 1) % ids.len()];
                        let prev = ids[(position + ids.len() - 1) % ids.len()];
                        dict.set("N", next);
                        dict.set("V", prev);
                        dict.set("P", page);
                    }
                    self.out.objects.insert(ids[position], object);
                }
                out.push(thread_id);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Output, merge, part, select};
    use super::*;
    use crate::merge::Part;
    use crate::test_pdf::PdfBuilder;

    /// Three pages and two threads. `One` has the beads 20 (page 0), 21
    /// (page 1), 22 (page 2), and 23 (page 0); `Two` has the bead 24 (page
    /// 2).
    fn threaded() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Threads [10 0 R 11 0 R] >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /B [20 0 R 23 0 R] >>")
            .object(4, "<< /Type /Page /Parent 2 0 R /B [21 0 R] >>")
            .object(5, "<< /Type /Page /Parent 2 0 R /B [22 0 R 24 0 R] >>")
            .object(10, "<< /Type /Thread /F 20 0 R /I << /Title (One) >> >>")
            .object(11, "<< /Type /Thread /F 24 0 R /I << /Title (Two) >> >>")
            .object(
                20,
                "<< /Type /Bead /T 10 0 R /N 21 0 R /V 23 0 R /P 3 0 R /R [0 0 1 1] >>",
            )
            .object(
                21,
                "<< /Type /Bead /N 22 0 R /V 20 0 R /P 4 0 R /R [1 1 2 2] >>",
            )
            .object(
                22,
                "<< /Type /Bead /N 23 0 R /V 21 0 R /P 5 0 R /R [2 2 3 3] >>",
            )
            .object(
                23,
                "<< /Type /Bead /N 20 0 R /V 22 0 R /P 3 0 R /R [3 3 4 4] >>",
            )
            .object(
                24,
                "<< /Type /Bead /T 11 0 R /N 24 0 R /V 24 0 R /P 5 0 R >>",
            )
            .build("/Root 1 0 R")
    }

    /// A thread of an output: its title, and the output page index and the
    /// first number of `/R` of each bead.
    type ThreadView = (String, Vec<(usize, i64)>);

    /// The threads of an output. Checks the links of the beads and that
    /// each bead is in the `/B` of its page.
    fn threads(output: &Output) -> Vec<ThreadView> {
        let Some(threads) = output.catalog_entry(b"Threads") else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        let views = threads
            .as_array()
            .unwrap()
            .iter()
            .map(|thread| {
                let thread_id = thread.as_reference().unwrap();
                let thread = output.doc.get_dictionary(thread_id).unwrap();
                let info = output.deref(thread.get(b"I").unwrap()).as_dict().unwrap();
                let title = String::from_utf8_lossy(info.get(b"Title").unwrap().as_str().unwrap());
                let first = thread.get(b"F").unwrap().as_reference().unwrap();
                let mut beads = Vec::new();
                let mut current = first;
                let mut prev: Option<ObjectId> = None;
                loop {
                    let bead = output.doc.get_dictionary(current).unwrap();
                    assert!(seen.insert(current));
                    if current == first {
                        assert_eq!(bead.get(b"T").unwrap().as_reference().unwrap(), thread_id);
                    } else {
                        assert!(!bead.has(b"T"));
                    }
                    if let Some(prev) = prev {
                        assert_eq!(bead.get(b"V").unwrap().as_reference().unwrap(), prev);
                    }
                    let page = output.page_index(bead.get(b"P").unwrap()).unwrap();
                    let on_page = output.entry(page, b"B").unwrap().as_array().unwrap();
                    assert!(on_page.contains(&Object::Reference(current)));
                    let r = bead
                        .get(b"R")
                        .map_or(-1, |r| r.as_array().unwrap()[0].as_i64().unwrap());
                    beads.push((page, r));
                    prev = Some(current);
                    current = bead.get(b"N").unwrap().as_reference().unwrap();
                    if current == first {
                        let first = output.doc.get_dictionary(first).unwrap();
                        assert_eq!(
                            first.get(b"V").unwrap().as_reference().unwrap(),
                            prev.unwrap()
                        );
                        break;
                    }
                }
                (title.into_owned(), beads)
            })
            .collect();
        // Every bead in a `/B` is in a thread.
        for index in 0..output.pages.len() {
            if let Some(beads) = output.entry(index, b"B") {
                for bead in beads.as_array().unwrap() {
                    assert!(seen.contains(&bead.as_reference().unwrap()));
                }
            }
        }
        views
    }

    fn view(title: &str, beads: &[(usize, i64)]) -> ThreadView {
        (title.to_owned(), beads.to_vec())
    }

    #[test]
    fn copies_the_threads_of_all_pages() {
        let output = Output::new(&select(&threaded(), &[0, 1, 2]));
        assert_eq!(
            threads(&output),
            [
                view("One", &[(0, 0), (1, 1), (2, 2), (0, 3)]),
                view("Two", &[(2, -1)])
            ]
        );
        let beads = output.entry(0, b"B").unwrap().as_array().unwrap();
        assert_eq!(beads.len(), 2);
    }

    #[test]
    fn removes_the_beads_of_removed_pages() {
        let data = threaded();
        let out = select(&data, &[0, 1]);
        let output = Output::new(&out);
        assert_eq!(threads(&output), [view("One", &[(0, 0), (1, 1), (0, 3)])]);
        assert!(!super::super::testing::contains(&out, b"Two"));
        assert!(!super::super::testing::contains(&out, b"[2 2 3 3]"));

        // A repeated page: the beads go to its first occurrence.
        let output = Output::new(&select(&data, &[1, 0, 1, 2]));
        assert_eq!(
            threads(&output),
            [
                view("One", &[(1, 0), (0, 1), (3, 2), (1, 3)]),
                view("Two", &[(3, -1)])
            ]
        );
        assert!(output.entry(2, b"B").is_none());
    }

    #[test]
    fn copies_the_threads_of_each_scope() {
        let (a, b) = (threaded(), threaded());
        // Without a base document, and with a separate part.
        let parts = [
            part(0, &[2]),
            part(1, &[1]),
            Part {
                separate: true,
                ..part(0, &[0])
            },
        ];
        let output = Output::new(&merge(&[&a, &b], &parts, None));
        assert_eq!(
            threads(&output),
            [
                view("One", &[(0, 2)]),
                view("Two", &[(0, -1)]),
                view("One", &[(1, 1)]),
                view("One", &[(2, 0), (2, 3)]),
            ]
        );
        // With a base document, its threads come first.
        let output = Output::new(&merge(&[&a, &b], &parts, Some(1)));
        assert_eq!(threads(&output)[0], view("One", &[(1, 1)]));
        // A page without beads in the output has no `/B`.
        let output = Output::new(&merge(&[&a, &b], &[part(0, &[1])], None));
        assert_eq!(threads(&output), [view("One", &[(0, 1)])]);
    }

    #[test]
    fn reads_damaged_threads() {
        // The chain of `One` goes back to its second bead, `Two` shares a
        // bead with `One`, and `Three` has a bead without a page.
        let data = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Threads [10 0 R 11 0 R 10 0 R 12 0 R 3 0 R] >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /B [20 0 R 21 0 R 22 0 R 99 0 R] >>",
            )
            .object(10, "<< /F 20 0 R /I << /Title (One) >> >>")
            .object(11, "<< /F 21 0 R /I << /Title (Two) >> >>")
            .object(12, "<< /F 22 0 R /I << /Title (Three) >> >>")
            .object(20, "<< /N 21 0 R /P 3 0 R /R [0 0 1 1] >>")
            .object(21, "<< /N 21 0 R /P 3 0 R /R [1 1 2 2] >>")
            .object(22, "<< /N 3 0 R /P 99 0 R >>")
            .build("/Root 1 0 R");
        let output = Output::new(&select(&data, &[0]));
        assert_eq!(threads(&output), [view("One", &[(0, 0), (0, 1)])]);
    }
}
