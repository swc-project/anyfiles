//! The rules of links, destinations, and actions (§5 "Links and
//! destinations" in the design).
//!
//! A destination points at a page. In a copy scope, the page is either in
//! the output (the destination is *live*, and the engine maps it to the
//! first occurrence of the page) or not (the destination is *dead*). A
//! destination that does not point at a page of the source is neither:
//! the engine copies it as it is.
//!
//! - A link annotation whose destination, or whose GoTo action, is dead is
//!   removed ([`Targets::is_dead_link`]).
//! - In every other dictionary, an `/A` GoTo action, a `/Dest`, an
//!   `/OpenAction`, or an entry of `/AA` that is dead is removed: the
//!   entry, not the dictionary ([`Targets::apply`]).
//! - A dead GoTo action in a `/Next` chain is removed from the chain; the
//!   actions after it take its place.
//!
//! A named destination is live when the name is copied, which is when it
//! points at a page in the output, and dead when the name is not copied. A
//! renamed destination name is changed to its new name in every `/Dest`
//! and GoTo action of the scope.
//!
//! Remote GoTo (GoToR), URI, and the other actions do not change.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Object, ObjectId};

use super::analysis::{Source, is_goto};
use super::names::renamed_object;
use super::remove_key;
use crate::tree::resolve;

/// Whether a destination points at a page in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    /// It points at a page in the output.
    Live,
    /// It points at a page of the source that is not in the output.
    Dead,
    /// It does not point at a page of the source.
    Unknown,
}

/// The pages of one copy scope, to decide the status of destinations.
pub(super) struct Targets<'x, 'a> {
    /// The source of the scope.
    pub(super) source: &'x Source<'a>,
    /// The pages of the source in the output, and their first occurrence.
    pub(super) pages: &'x HashMap<ObjectId, ObjectId>,
    /// The new names of the named destinations of the scope: the index of
    /// the entry in [`Source::names`], and its name in the output.
    pub(super) renames: &'x HashMap<usize, Vec<u8>>,
}

impl Targets<'_, '_> {
    /// The status of a destination: an array whose first item is a page, a
    /// dictionary with `/D`, or a named destination.
    pub(super) fn dest(&self, dest: &Object) -> Status {
        let doc = self.source.doc;
        let mut dest = resolve(doc, dest).1;
        if let Object::Dictionary(dict) = dest {
            // The value of a named destination can be a dictionary.
            dest = match dict.get(b"D") {
                Ok(inner) => resolve(doc, inner).1,
                Err(_) => return Status::Unknown,
            };
        }
        match dest {
            Object::Array(items) => match items.first() {
                Some(Object::Reference(page)) => self.page(*page),
                _ => Status::Unknown,
            },
            Object::Name(_) | Object::String(..) => match self.source.names.lookup(dest) {
                Some(entry) => {
                    let target = self.source.names.entries.get(entry).and_then(|e| e.target);
                    match target {
                        Some(page) if self.pages.contains_key(&page) => Status::Live,
                        // A name that is not copied.
                        _ => Status::Dead,
                    }
                }
                None => Status::Unknown,
            },
            _ => Status::Unknown,
        }
    }

    /// The new name of a named destination, or `None` when it keeps its
    /// name.
    fn renamed(&self, dest: &Object) -> Option<Object> {
        let dest = resolve(self.source.doc, dest).1;
        let entry = self.source.names.lookup(dest)?;
        let key = self.renames.get(&entry)?;
        Some(renamed_object(dest, key.clone()))
    }

    /// The status of a page of the source.
    fn page(&self, page: ObjectId) -> Status {
        if self.pages.contains_key(&page) {
            Status::Live
        } else if self.source.page_ids.contains(&page) {
            Status::Dead
        } else {
            Status::Unknown
        }
    }

    /// The status of an action: the status of its destination for a GoTo
    /// action, and [`Status::Unknown`] for any other action.
    pub(super) fn action(&self, action: &Object) -> Status {
        match resolve(self.source.doc, action).1 {
            Object::Dictionary(dict) => self.action_dict(dict),
            _ => Status::Unknown,
        }
    }

    fn action_dict(&self, dict: &Dictionary) -> Status {
        match dict.get(b"D") {
            Ok(dest) if is_goto(dict) => self.dest(dest),
            _ => Status::Unknown,
        }
    }

    /// true for a link annotation whose destination or GoTo action points
    /// at a page that is not in the output.
    pub(super) fn is_dead_link(&self, annot: &Dictionary) -> bool {
        let link = matches!(annot.get(b"Subtype"), Ok(Object::Name(name)) if name == b"Link");
        link && (annot
            .get(b"Dest")
            .is_ok_and(|dest| self.dest(dest) == Status::Dead)
            || annot
                .get(b"A")
                .is_ok_and(|action| self.action(action) == Status::Dead))
    }

    /// Applies the rules to one dictionary of a copy: removes the entries
    /// whose destination or GoTo action is dead, and the dead GoTo actions
    /// of a `/Next` chain, and renames named destinations.
    pub(super) fn apply(&self, dict: &mut Dictionary) {
        if dict
            .get(b"A")
            .is_ok_and(|action| self.action(action) == Status::Dead)
        {
            remove_key(dict, b"A");
        }
        if dict
            .get(b"Dest")
            .is_ok_and(|dest| self.dest(dest) == Status::Dead)
        {
            remove_key(dict, b"Dest");
        }
        if dict
            .get(b"OpenAction")
            .is_ok_and(|action| self.open_action(action) == Status::Dead)
        {
            remove_key(dict, b"OpenAction");
        }
        if let Ok(actions) = dict.get(b"AA")
            && let Some(actions) = self.additional_actions(actions)
        {
            match actions {
                Some(actions) => dict.set("AA", actions),
                None => {
                    remove_key(dict, b"AA");
                }
            }
        }
        if let Ok(next) = dict.get(b"Next")
            && let Some(mut next) = self.next(next)
        {
            match next.len() {
                0 => {
                    remove_key(dict, b"Next");
                }
                1 => dict.set("Next", next.remove(0)),
                _ => dict.set("Next", Object::Array(next)),
            }
        }
        let key: &[u8] = if is_goto(dict) { b"D" } else { b"Dest" };
        if let Some(renamed) = dict.get(key).ok().and_then(|dest| self.renamed(dest)) {
            dict.set(key, renamed);
        }
    }

    /// The status of an `/OpenAction`: a destination or an action.
    fn open_action(&self, action: &Object) -> Status {
        match resolve(self.source.doc, action).1 {
            Object::Dictionary(dict) => self.action_dict(dict),
            Object::Array(_) => self.dest(action),
            _ => Status::Unknown,
        }
    }

    /// The `/AA` dictionary without its dead actions: `None` when no
    /// action is dead, and `Some(None)` when no action stays.
    fn additional_actions(&self, actions: &Object) -> Option<Option<Dictionary>> {
        let Object::Dictionary(actions) = resolve(self.source.doc, actions).1 else {
            return None;
        };
        let dead: Vec<&[u8]> = actions
            .iter()
            .filter(|(_, action)| self.action(action) == Status::Dead)
            .map(|(key, _)| key.as_slice())
            .collect();
        if dead.is_empty() {
            return None;
        }
        let mut actions = actions.clone();
        for key in dead {
            remove_key(&mut actions, key);
        }
        Some((!actions.is_empty()).then_some(actions))
    }

    /// The actions of a `/Next` entry without the dead GoTo actions: each
    /// dead action is replaced by the actions of its own `/Next`, once for
    /// each place that refers to it. `None` when no action is dead.
    ///
    /// A chain that comes back to an array or action that it is inside of
    /// stops there. The walk stops after [`MAX_NEXT_VISITS`] objects, live
    /// actions included, so that shared arrays cannot make the work or the
    /// output grow without a limit.
    fn next(&self, next: &Object) -> Option<Vec<Object>> {
        enum Step<'a> {
            Visit(&'a Object),
            // The walk has left the object, so a later sibling can use it.
            Leave(ObjectId),
        }

        let doc = self.source.doc;
        let mut changed = false;
        // The first object is the `/Next` entry itself.
        let mut visits = 1usize;
        // The arrays and actions that the walk is inside of.
        let mut inside = HashSet::new();
        let mut live = Vec::new();
        let mut stack = vec![Step::Visit(next)];
        while let Some(step) = stack.pop() {
            let object = match step {
                Step::Leave(id) => {
                    inside.remove(&id);
                    continue;
                }
                Step::Visit(object) => object,
            };
            let (id, resolved) = resolve(doc, object);
            let expand = match resolved {
                Object::Array(items) => Some(items.iter().rev().collect::<Vec<_>>()),
                Object::Dictionary(dict) if self.action_dict(dict) == Status::Dead => {
                    changed = true;
                    Some(dict.get(b"Next").into_iter().collect())
                }
                _ => None,
            };
            let Some(items) = expand else {
                live.push(object.clone());
                continue;
            };
            if id.is_some_and(|id| inside.contains(&id)) {
                changed = true;
                continue;
            }
            // Each object that the walk will reach uses the budget, also a
            // live action that it only keeps, so that a wide array that many
            // places share cannot make the walk copy its items without a limit.
            visits += items.len();
            if visits > MAX_NEXT_VISITS {
                changed = true;
                continue;
            }
            if let Some(id) = id {
                inside.insert(id);
                stack.push(Step::Leave(id));
            }
            stack.extend(items.into_iter().map(Step::Visit));
        }
        changed.then_some(live)
    }
}

/// The most objects that [`Targets::next`] reaches for one `/Next` entry.
const MAX_NEXT_VISITS: usize = 1 << 16;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load::load;
    use crate::test_pdf::PdfBuilder;

    /// Two pages, 3 and 4, and some actions.
    fn document() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .object(5, "<< /S /GoTo /D [4 0 R /Fit] >>")
            .object(6, "<< /S /GoTo /D [3 0 R /Fit] /Next 5 0 R >>")
            .object(7, "<< /S /URI /URI (u) >>")
            .object(8, "[5 0 R 7 0 R]")
            .object(9, "<< /S /GoTo /D [4 0 R /Fit] /Next 9 0 R >>")
            .object(10, "[3 0 R /XYZ 0 0 0]")
            .object(11, "<< /S /GoTo /D [4 0 R /Fit] /Next 7 0 R >>")
            .build("/Root 1 0 R")
    }

    fn with_targets(check: impl FnOnce(&Targets<'_, '_>)) {
        let data = document();
        let loaded = load(&data, None).unwrap();
        let source = Source::new(&loaded);
        // Page 3 is in the output, page 4 is not.
        let pages = HashMap::from([((3, 0), (100, 0))]);
        check(&Targets {
            source: &source,
            pages: &pages,
            renames: &HashMap::new(),
        });
    }

    fn dict(text: &str) -> Dictionary {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] >>")
            .object(3, text)
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        loaded.document.get_dictionary((3, 0)).unwrap().clone()
    }

    fn reference(number: u32) -> Object {
        Object::Reference((number, 0))
    }

    #[test]
    fn reads_the_status_of_destinations() {
        with_targets(|targets| {
            let dest = |items: Vec<Object>| targets.dest(&Object::Array(items));
            assert_eq!(dest(vec![reference(3), "Fit".into()]), Status::Live);
            assert_eq!(dest(vec![reference(4), "Fit".into()]), Status::Dead);
            assert_eq!(dest(vec![0.into(), "Fit".into()]), Status::Unknown);
            assert_eq!(dest(vec![reference(7)]), Status::Unknown);
            assert_eq!(dest(vec![]), Status::Unknown);
            assert_eq!(targets.dest(&reference(10)), Status::Live);
            let mut wrapped = Dictionary::new();
            wrapped.set("D", vec![reference(4), "Fit".into()]);
            assert_eq!(targets.dest(&Object::Dictionary(wrapped)), Status::Dead);
            assert_eq!(targets.action(&reference(5)), Status::Dead);
            assert_eq!(targets.action(&reference(6)), Status::Live);
            assert_eq!(targets.action(&reference(7)), Status::Unknown);
            assert_eq!(targets.action(&reference(99)), Status::Unknown);
        });
    }

    #[test]
    fn finds_dead_links() {
        with_targets(|targets| {
            assert!(targets.is_dead_link(&dict("<< /Subtype /Link /Dest [4 0 R /Fit] >>")));
            assert!(targets.is_dead_link(&dict("<< /Subtype /Link /A 5 0 R >>")));
            assert!(!targets.is_dead_link(&dict("<< /Subtype /Link /A 6 0 R >>")));
            assert!(!targets.is_dead_link(&dict("<< /Subtype /Link /A 7 0 R >>")));
            assert!(!targets.is_dead_link(&dict("<< /Subtype /Link /Dest [3 0 R /Fit] >>")));
            assert!(!targets.is_dead_link(&dict("<< /Subtype /Widget /A 5 0 R >>")));
        });
    }

    #[test]
    fn removes_dead_entries() {
        with_targets(|targets| {
            let mut widget = dict(
                "<< /Subtype /Widget /A 5 0 R /Dest [4 0 R /Fit] \
                 /AA << /E 5 0 R /X 6 0 R >> /OpenAction [4 0 R /Fit] >>",
            );
            targets.apply(&mut widget);
            assert!(!widget.has(b"A"));
            assert!(!widget.has(b"Dest"));
            assert!(!widget.has(b"OpenAction"));
            let actions = widget.get(b"AA").unwrap().as_dict().unwrap();
            assert!(!actions.has(b"E"));
            assert_eq!(actions.get(b"X").unwrap(), &reference(6));

            let mut page = dict("<< /AA << /O 5 0 R >> /OpenAction 6 0 R >>");
            targets.apply(&mut page);
            assert!(!page.has(b"AA"));
            assert!(page.has(b"OpenAction"));

            let mut kept = dict("<< /A 6 0 R /Dest (name) /AA 8 0 R >>");
            let before = kept.clone();
            targets.apply(&mut kept);
            assert_eq!(kept, before);
        });
    }

    #[test]
    fn limits_the_work_for_shared_arrays() {
        // Each array in the chain lists the next one twice.
        let mut builder = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /S /GoTo /D [5 0 R /Fit] >>")
            .object(5, "<< /Type /Page /Parent 2 0 R >>");
        for number in 10..60 {
            builder = builder.object(number, &format!("[{} 0 R {} 0 R]", number + 1, number + 1));
        }
        let data = builder.object(60, "[4 0 R]").build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        let source = Source::new(&loaded);
        let pages = HashMap::from([((3, 0), (100, 0))]);
        let targets = Targets {
            source: &source,
            pages: &pages,
            renames: &HashMap::new(),
        };
        let mut action = dict("<< /S /URI /URI (a) /Next 10 0 R >>");
        targets.apply(&mut action);
        assert!(!action.has(b"Next"));
    }

    #[test]
    fn counts_live_actions_against_the_walk_limit() {
        // One wide array of live actions that a longer array lists many times.
        let wide = format!("[{}]", "7 0 R ".repeat(1000));
        let top = format!("[{}]", "10 0 R ".repeat(5000));
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /S /GoTo /D [5 0 R /Fit] >>")
            .object(5, "<< /Type /Page /Parent 2 0 R >>")
            .object(7, "<< /S /URI /URI (u) >>")
            .object(10, &wide)
            .object(11, &top)
            .object(12, "<< /S /URI /URI (a) /Next [4 0 R 11 0 R] >>")
            .build("/Root 1 0 R");
        let loaded = load(&data, None).unwrap();
        let source = Source::new(&loaded);
        let pages = HashMap::from([((3, 0), (100, 0))]);
        let targets = Targets {
            source: &source,
            pages: &pages,
            renames: &HashMap::new(),
        };
        let mut action = loaded.document.get_dictionary((12, 0)).unwrap().clone();
        targets.apply(&mut action);
        let Object::Array(items) = action.get(b"Next").unwrap() else {
            panic!("the live actions stay");
        };
        assert!(items.len() <= MAX_NEXT_VISITS);
    }

    #[test]
    fn removes_dead_actions_from_chains() {
        with_targets(|targets| {
            // The dead action 5 at the end of the chain goes.
            let mut action = dict("<< /S /URI /URI (a) /Next 5 0 R >>");
            targets.apply(&mut action);
            assert!(!action.has(b"Next"));
            // In an array, the live action stays.
            let mut action = dict("<< /S /URI /URI (a) /Next 8 0 R >>");
            targets.apply(&mut action);
            assert_eq!(action.get(b"Next").unwrap(), &reference(7));
            // A dead action is replaced by its own `/Next`, in order.
            let mut action = dict(
                "<< /S /URI /URI (a) /Next [<< /S /GoTo /D [4 0 R /Fit] \
                 /Next [7 0 R 6 0 R] >> 7 0 R] >>",
            );
            targets.apply(&mut action);
            assert_eq!(
                action.get(b"Next").unwrap(),
                &Object::Array(vec![reference(7), reference(6), reference(7)])
            );
            // A cycle of dead actions ends.
            let mut action = dict("<< /S /URI /URI (a) /Next 9 0 R >>");
            targets.apply(&mut action);
            assert!(!action.has(b"Next"));
            // Each occurrence of a dead action keeps its continuation.
            let mut action = dict("<< /S /URI /URI (a) /Next [11 0 R 11 0 R] >>");
            targets.apply(&mut action);
            assert_eq!(
                action.get(b"Next").unwrap(),
                &Object::Array(vec![reference(7), reference(7)])
            );
            // So does each occurrence of a shared array of actions.
            let mut action = dict("<< /S /URI /URI (a) /Next [8 0 R 5 0 R 8 0 R] >>");
            targets.apply(&mut action);
            assert_eq!(
                action.get(b"Next").unwrap(),
                &Object::Array(vec![reference(7), reference(7)])
            );
            // A live chain does not change.
            let mut action = dict("<< /S /URI /URI (a) /Next [6 0 R 7 0 R] >>");
            let before = action.clone();
            targets.apply(&mut action);
            assert_eq!(action, before);
        });
    }
}
