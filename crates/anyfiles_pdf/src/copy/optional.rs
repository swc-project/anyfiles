//! Optional content (§5 "Optional content" in the design).
//!
//! The engine reads the `/OCProperties` of each source once
//! ([`OptionalContent::read`]). After it has copied the pages and the
//! objects that they use, it builds the output `/OCProperties`
//! ([`Copier::optional_content`]):
//!
//! - The groups of a source that is not the base document are the groups
//!   of its `/OCGs` that the copied objects use: the page resources, the
//!   `/OC` of annotations and XObjects, and the membership dictionaries
//!   (`/OCMD`, its `/OCGs` and `/VE`). A group whose children in `/Order`
//!   have a used group stays too, so that `/Order` keeps its nesting. The
//!   base document keeps all of its groups, also the groups that no page
//!   uses any more.
//! - `/OCGs` lists the groups of the base document, then the groups of the
//!   other sources in output order.
//! - The default configuration `/D` is the configuration of the first
//!   source with optional content (the base document when it has optional
//!   content), with its arrays limited to the groups that stay. The groups
//!   of the other sources keep their default state: a group whose state
//!   differs from the `/BaseState` of the output goes to `/ON` or `/OFF`.
//!   Their `/Order`, `/RBGroups`, `/Locked`, and `/AS` entries, limited to
//!   their groups that stay, are added after those of the first source.
//! - The alternate configurations (`/Configs`) of the base document stay,
//!   limited to its groups. Those of the other sources are not copied,
//!   because they would set the state of groups from the other sources.
//! - In `/Order`, a label (a string at the start of an array) stays with
//!   its array when the array keeps a group; an array without groups is
//!   removed. Nested arrays deeper than [`MAX_ORDER_DEPTH`] and arrays that
//!   contain themselves are removed. An array that two positions share keeps
//!   its groups at both positions; the walk stops after [`MAX_ORDER_VISITS`]
//!   arrays and items.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::Copier;
use crate::error::Result;
use crate::tree::{get, resolve};

/// The deepest nesting of `/Order` arrays that the engine copies.
const MAX_ORDER_DEPTH: usize = 64;

/// The most arrays and items that [`filter_order`] visits for one `/Order`,
/// so that arrays that many positions share cannot make the walk grow
/// without a limit.
const MAX_ORDER_VISITS: usize = 1 << 16;

/// The state of [`filter_order`].
#[derive(Default)]
struct OrderWalk {
    /// The indirect arrays that the walk is inside of: an array that
    /// contains itself ends there, but a later position can use an array
    /// again after the walk has left it.
    inside: HashSet<ObjectId>,
    visits: usize,
}

/// The optional content of a source.
pub(crate) struct OptionalContent<'a> {
    properties: &'a Dictionary,
    /// The groups of `/OCGs`, in order, without repeats.
    groups: Vec<ObjectId>,
}

impl<'a> OptionalContent<'a> {
    /// Reads the optional content of a document, or `None` when it has
    /// none.
    pub(crate) fn read(doc: &'a Document, catalog: Option<&'a Dictionary>) -> Option<Self> {
        let Some(Object::Dictionary(properties)) = get(doc, catalog?, b"OCProperties") else {
            return None;
        };
        let mut seen = HashSet::new();
        let groups = match get(doc, properties, b"OCGs") {
            Some(Object::Array(items)) => items
                .iter()
                .filter_map(|item| match item {
                    Object::Reference(id) if is_group(doc, *id) => Some(*id),
                    _ => None,
                })
                .filter(|id| seen.insert(*id))
                .collect(),
            _ => Vec::new(),
        };
        Some(Self { properties, groups })
    }
}

/// true for a dictionary whose `/Type`, when it has one, is `/OCG`.
fn is_group(doc: &Document, id: ObjectId) -> bool {
    doc.get_dictionary(id)
        .is_ok_and(|dict| match dict.get(b"Type") {
            Ok(Object::Name(name)) => name == b"OCG",
            _ => true,
        })
}

/// The arrays of a configuration dictionary that refer to groups.
const ARRAYS: [&[u8]; 6] = [b"ON", b"OFF", b"Order", b"RBGroups", b"Locked", b"AS"];

/// The groups of one source in the output.
struct Kept<'a> {
    scope: usize,
    content: &'a OptionalContent<'a>,
    /// The groups that stay.
    groups: HashSet<ObjectId>,
    /// The filtered `/Order` of the default configuration.
    order: Option<Vec<Object>>,
}

impl Copier<'_, '_> {
    /// Builds the output `/OCProperties`, or `None` when no source with
    /// optional content keeps a group. Call it after the pages and the
    /// objects that they use are copied, and copy the objects of the queue
    /// afterwards.
    pub(super) fn optional_content(&mut self) -> Result<Option<Dictionary>> {
        let mut seen_sources = HashSet::new();
        let mut kept = Vec::new();
        for scope in self.scope_order() {
            let source_index = self.scopes[scope].source;
            if !seen_sources.insert(source_index) {
                continue;
            }
            let source = self.source(scope);
            let Some(content) = &source.optional else {
                continue;
            };
            let doc = source.doc;
            let all: HashSet<ObjectId> = content.groups.iter().copied().collect();
            let mut groups: HashSet<ObjectId> = if self.base == Some(scope) {
                all.clone()
            } else {
                content
                    .groups
                    .iter()
                    .copied()
                    .filter(|&group| self.is_copied(source_index, group))
                    .collect()
            };
            let d = default_config(doc, content.properties);
            let order = d.and_then(|d| d.get(b"Order").ok()).map(|order| {
                filter_order(doc, order, &groups, &all, 0, &mut OrderWalk::default()).0
            });
            // The parents of used groups in `/Order`.
            if let Some(order) = &order {
                collect_groups(order, &mut groups);
            }
            if groups.is_empty() && self.base != Some(scope) {
                continue;
            }
            kept.push(Kept {
                scope,
                content,
                groups,
                order,
            });
        }
        let Some(first) = kept.first() else {
            return Ok(None);
        };

        // The default configuration of the first source.
        let first_doc = self.source(first.scope).doc;
        let mut d = match default_config(first_doc, first.content.properties) {
            Some(d) => filter_config(first_doc, d, &first.groups, first.order.clone()),
            None => Dictionary::new(),
        };
        let mut d_object = Object::Dictionary(std::mem::take(&mut d));
        self.transform(&mut d_object, first.scope, None)?;
        let Object::Dictionary(mut d) = d_object else {
            return Ok(None);
        };
        let base_off = matches!(d.get(b"BaseState"), Ok(Object::Name(name)) if name == b"OFF");

        let mut ocgs = Vec::new();
        for (position, part) in kept.iter().enumerate() {
            let doc = self.source(part.scope).doc;
            let ordered: Vec<Object> = part
                .content
                .groups
                .iter()
                .filter(|group| part.groups.contains(group))
                .map(|&group| Object::Reference(group))
                .collect();
            let mut list = Object::Array(ordered.clone());
            self.transform(&mut list, part.scope, None)?;
            if let Object::Array(list) = list {
                ocgs.extend(list);
            }
            if position == 0 {
                continue;
            }
            // The other sources: their states, and their arrays.
            let config = default_config(doc, part.content.properties);
            let mut added = Dictionary::new();
            let states = config.map(|config| States::read(doc, config));
            let (on, off): (Vec<Object>, Vec<Object>) =
                ordered
                    .into_iter()
                    .partition(|group| match (group.as_reference(), &states) {
                        (Ok(id), Some(states)) => states.is_on(id),
                        _ => true,
                    });
            if base_off {
                added.set("ON", Object::Array(on));
            } else {
                added.set("OFF", Object::Array(off));
            }
            if let Some(config) = config {
                let filtered = filter_config(doc, config, &part.groups, part.order.clone());
                for key in [b"Order".as_slice(), b"RBGroups", b"Locked", b"AS"] {
                    if let Ok(value) = filtered.get(key) {
                        added.set(key, value.clone());
                    }
                }
            }
            let mut added_object = Object::Dictionary(added);
            self.transform(&mut added_object, part.scope, None)?;
            let Object::Dictionary(added) = added_object else {
                continue;
            };
            for (key, value) in added {
                let Object::Array(items) = value else {
                    continue;
                };
                if items.is_empty() {
                    continue;
                }
                match d.get_mut(&key) {
                    Ok(Object::Array(existing)) => existing.extend(items),
                    _ => d.set(key, Object::Array(items)),
                }
            }
        }

        let mut properties = Dictionary::new();
        properties.set("OCGs", Object::Array(ocgs));
        properties.set("D", d);
        // The alternate configurations of the base document.
        if let Some(base) = kept.iter().find(|part| self.base == Some(part.scope)) {
            let doc = self.source(base.scope).doc;
            if let Some(Object::Array(configs)) = get(doc, base.content.properties, b"Configs") {
                let all: HashSet<ObjectId> = base.content.groups.iter().copied().collect();
                let configs: Vec<Object> = configs
                    .iter()
                    .filter_map(|config| match resolve(doc, config).1 {
                        Object::Dictionary(config) => {
                            Some(Object::Dictionary(filter_config(doc, config, &all, None)))
                        }
                        _ => None,
                    })
                    .collect();
                if !configs.is_empty() {
                    let mut configs = Object::Array(configs);
                    self.transform(&mut configs, base.scope, None)?;
                    properties.set("Configs", configs);
                }
            }
        }
        Ok(Some(properties))
    }

    /// true when the object `id` of the source `source_index` is copied to
    /// the output.
    fn is_copied(&self, source_index: usize, id: ObjectId) -> bool {
        self.shared[source_index].contains_key(&id)
            || self
                .scopes
                .iter()
                .any(|scope| scope.source == source_index && scope.objects.contains_key(&id))
    }
}

/// The default configuration `/D` of `/OCProperties`.
fn default_config<'a>(doc: &'a Document, properties: &'a Dictionary) -> Option<&'a Dictionary> {
    match get(doc, properties, b"D") {
        Some(Object::Dictionary(d)) => Some(d),
        _ => None,
    }
}

/// The states that a configuration gives the groups.
struct States {
    on: HashSet<ObjectId>,
    off: HashSet<ObjectId>,
    /// true when `/BaseState` is OFF. ON and Unchanged read as ON.
    base_off: bool,
}

impl States {
    fn read(doc: &Document, config: &Dictionary) -> Self {
        Self {
            on: refs(doc, config.get(b"ON").ok()).collect(),
            off: refs(doc, config.get(b"OFF").ok()).collect(),
            base_off: matches!(
                get(doc, config, b"BaseState"),
                Some(Object::Name(name)) if name == b"OFF"
            ),
        }
    }

    /// true when the group `id` is on.
    fn is_on(&self, id: ObjectId) -> bool {
        if self.off.contains(&id) {
            false
        } else {
            self.on.contains(&id) || !self.base_off
        }
    }
}

/// The references in an array, which can be indirect.
fn refs<'a>(doc: &'a Document, array: Option<&'a Object>) -> impl Iterator<Item = ObjectId> + 'a {
    let items = match array.map(|array| resolve(doc, array).1) {
        Some(Object::Array(items)) => items.as_slice(),
        _ => &[],
    };
    items.iter().filter_map(|item| item.as_reference().ok())
}

/// A copy of a configuration dictionary whose arrays refer only to the
/// groups in `kept`. `order` is the filtered `/Order` when it is known.
fn filter_config(
    doc: &Document,
    config: &Dictionary,
    kept: &HashSet<ObjectId>,
    order: Option<Vec<Object>>,
) -> Dictionary {
    let mut out = config.clone();
    let keep = |id: ObjectId| kept.contains(&id);
    for key in ARRAYS {
        let Some(value) = get(doc, config, key) else {
            continue;
        };
        let filtered: Vec<Object> = match key {
            b"ON" | b"OFF" | b"Locked" => refs(doc, Some(value))
                .filter(|&id| keep(id))
                .map(Object::Reference)
                .collect(),
            b"Order" => match (&order, config.get(key)) {
                (Some(order), _) => order.clone(),
                (None, Ok(raw)) => {
                    filter_order(doc, raw, kept, kept, 0, &mut OrderWalk::default()).0
                }
                (None, Err(_)) => Vec::new(),
            },
            b"RBGroups" => match value {
                Object::Array(groups) => groups
                    .iter()
                    .map(|group| {
                        refs(doc, Some(group))
                            .filter(|&id| keep(id))
                            .map(Object::Reference)
                            .collect::<Vec<_>>()
                    })
                    .filter(|group| !group.is_empty())
                    .map(Object::Array)
                    .collect(),
                _ => Vec::new(),
            },
            // `/AS`: usage application dictionaries.
            _ => match value {
                Object::Array(items) => items
                    .iter()
                    .filter_map(|item| {
                        let Object::Dictionary(usage) = resolve(doc, item).1 else {
                            return None;
                        };
                        let groups: Vec<Object> = refs(doc, usage.get(b"OCGs").ok())
                            .filter(|&id| keep(id))
                            .map(Object::Reference)
                            .collect();
                        if groups.is_empty() {
                            return None;
                        }
                        let mut usage = usage.clone();
                        usage.set("OCGs", Object::Array(groups));
                        Some(Object::Dictionary(usage))
                    })
                    .collect(),
                _ => Vec::new(),
            },
        };
        out.set(key, Object::Array(filtered));
    }
    out
}

/// Filters an `/Order` array: keeps the groups in `kept`, a group of `all`
/// whose following array of children keeps a group, and the arrays that
/// keep a group, with their labels. Returns the items and whether they
/// have a group.
fn filter_order(
    doc: &Document,
    order: &Object,
    kept: &HashSet<ObjectId>,
    all: &HashSet<ObjectId>,
    depth: usize,
    walk: &mut OrderWalk,
) -> (Vec<Object>, bool) {
    let (id, Object::Array(items)) = resolve(doc, order) else {
        return (Vec::new(), false);
    };
    walk.visits += 1;
    if depth > MAX_ORDER_DEPTH
        || walk.visits > MAX_ORDER_VISITS
        || id.is_some_and(|id| !walk.inside.insert(id))
    {
        return (Vec::new(), false);
    }
    let mut out = Vec::new();
    let mut has_group = false;
    let mut index = 0;
    while let Some(item) = items.get(index) {
        index += 1;
        // Each item uses the budget, so that a wide array that many
        // positions share cannot make the walk copy its items without a limit.
        walk.visits += 1;
        if walk.visits > MAX_ORDER_VISITS {
            break;
        }
        match item {
            Object::Reference(group) if all.contains(group) => {
                // The children of the group follow it in an array.
                let children = items
                    .get(index)
                    .filter(|next| matches!(resolve(doc, next).1, Object::Array(_)));
                let (kids, kids_have_group) = match children {
                    Some(children) => {
                        index += 1;
                        filter_order(doc, children, kept, all, depth + 1, walk)
                    }
                    None => (Vec::new(), false),
                };
                if kept.contains(group) || kids_have_group {
                    out.push(item.clone());
                    has_group = true;
                    if kids_have_group {
                        out.push(Object::Array(kids));
                    }
                }
            }
            Object::String(..) if index == 1 => out.push(item.clone()),
            _ => {
                if let (kids, true) = filter_order(doc, item, kept, all, depth + 1, walk) {
                    out.push(Object::Array(kids));
                    has_group = true;
                }
            }
        }
    }
    if let Some(id) = id {
        walk.inside.remove(&id);
    }
    if !has_group {
        out.clear();
    }
    (out, has_group)
}

/// Adds the groups that an `/Order` array refers to, at any depth, to
/// `groups`.
fn collect_groups(order: &[Object], groups: &mut HashSet<ObjectId>) {
    let mut stack: Vec<&Object> = order.iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Object::Reference(id) => {
                groups.insert(*id);
            }
            Object::Array(items) => stack.extend(items),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Output, merge, part, select};
    use super::*;
    use crate::merge::{CopyOptions, MergeOptions, merge_pdfs};
    use crate::test_pdf::PdfBuilder;
    use crate::{SelectionItem, WriteOptions, select_pages};

    /// Three pages of PDF 1.4 and five groups. Page 0 uses `G1` in its
    /// resources and `G5` through a membership dictionary of an XObject;
    /// page 1 uses `G2` in an annotation; page 2 uses no group. `G3` is not
    /// used, and `G4` is the parent of `G1` in `/Order`. `d` is the default
    /// configuration.
    fn layered(d: &str) -> Vec<u8> {
        PdfBuilder::new("1.4")
            .object(
                1,
                &format!(
                    "<< /Type /Catalog /Pages 2 0 R /OCProperties << \
                     /OCGs [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] /D {d} \
                     /Configs [<< /Name (Alt) /OFF [10 0 R 12 0 R] >>] >> >>"
                ),
            )
            .object(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 10 10] >>",
            )
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /Properties << /P1 10 0 R >> \
                 /XObject << /X 16 0 R >> >> >>",
            )
            .object(
                4,
                "<< /Type /Page /Parent 2 0 R /Annots [<< /Subtype /Square /OC 11 0 R \
                 /Rect [0 0 1 1] >>] >>",
            )
            .object(5, "<< /Type /Page /Parent 2 0 R >>")
            .object(10, "<< /Type /OCG /Name (G1) >>")
            .object(11, "<< /Type /OCG /Name (G2) >>")
            .object(12, "<< /Type /OCG /Name (G3) >>")
            .object(13, "<< /Type /OCG /Name (G4) >>")
            .object(14, "<< /Type /OCG /Name (G5) >>")
            .object(15, "<< /Type /OCMD /OCGs [14 0 R] >>")
            .stream(
                16,
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /OC 15 0 R",
                b"",
            )
            .build("/Root 1 0 R")
    }

    const D: &str = "<< /BaseState /ON /OFF [11 0 R 12 0 R] \
                     /Order [13 0 R [10 0 R] [(Labeled) 11 0 R 12 0 R] 14 0 R] \
                     /RBGroups [[10 0 R 12 0 R]] /Locked [12 0 R 14 0 R] \
                     /AS [<< /Event /View /Category [/Zoom] /OCGs [10 0 R 12 0 R] >>] >>";

    /// A readable form of an object of the output: groups by their names.
    fn show(output: &Output, object: &Object) -> String {
        match object {
            Object::Reference(_) => {
                let group = output.deref(object).as_dict().unwrap();
                String::from_utf8_lossy(group.get(b"Name").unwrap().as_str().unwrap()).into_owned()
            }
            Object::Array(items) => {
                let items: Vec<String> = items.iter().map(|item| show(output, item)).collect();
                format!("[{}]", items.join(" "))
            }
            Object::String(text, _) => format!("({})", String::from_utf8_lossy(text)),
            Object::Name(name) => format!("/{}", String::from_utf8_lossy(name)),
            Object::Dictionary(dict) => {
                let entries: Vec<String> = dict
                    .iter()
                    .map(|(key, value)| {
                        format!("/{} {}", String::from_utf8_lossy(key), show(output, value))
                    })
                    .collect();
                format!("<<{}>>", entries.join(" "))
            }
            other => format!("{other:?}"),
        }
    }

    /// The `/OCProperties` of an output in the form of [`show`].
    fn properties(data: &[u8]) -> Option<String> {
        let output = Output::new(data);
        let properties = output.catalog_entry(b"OCProperties")?;
        Some(show(&output, properties))
    }

    fn merged(sources: &[&[u8]], parts: &[crate::Part]) -> Option<String> {
        properties(&merge(sources, parts, None))
    }

    #[test]
    fn copies_the_groups_that_pages_use() {
        let data = layered(D);
        assert_eq!(
            merged(&[&data], &[part(0, &[1])]).as_deref(),
            Some(
                "<</OCGs [G2] /D <</BaseState /ON /OFF [G2] /Order [[(Labeled) G2]] \
                 /RBGroups [] /Locked [] /AS []>>>>"
            )
        );
        // `G4` stays as the parent of `G1` in `/Order`.
        assert_eq!(
            merged(&[&data], &[part(0, &[0])]).as_deref(),
            Some(
                "<</OCGs [G1 G4 G5] /D <</BaseState /ON /OFF [] /Order [G4 [G1] G5] \
                 /RBGroups [[G1]] /Locked [G5] \
                 /AS [<</Event /View /Category [/Zoom] /OCGs [G1]>>]>>>>"
            )
        );
        // No group: no optional content.
        assert_eq!(merged(&[&data], &[part(0, &[2])]), None);
    }

    #[test]
    fn keeps_all_groups_of_the_base_document() {
        let data = layered(D);
        assert_eq!(
            properties(&select(&data, &[2])).as_deref(),
            Some(
                "<</OCGs [G1 G2 G3 G4 G5] /D <</BaseState /ON /OFF [G2 G3] \
                 /Order [G4 [G1] [(Labeled) G2 G3] G5] /RBGroups [[G1 G3]] /Locked [G3 G5] \
                 /AS [<</Event /View /Category [/Zoom] /OCGs [G1 G3]>>]>> \
                 /Configs [<</Name (Alt) /OFF [G1 G3]>>]>>"
            )
        );
        // The groups of another source follow, without its configurations.
        let other = layered(D);
        let parts = [part(0, &[2]), part(1, &[1])];
        let out = merge(&[&data, &other], &parts, Some(0));
        let shown = properties(&out).unwrap();
        assert!(
            shown.starts_with("<</OCGs [G1 G2 G3 G4 G5 G2] /D <</BaseState /ON /OFF [G2 G3 G2]")
        );
        assert!(shown.contains("/Order [G4 [G1] [(Labeled) G2 G3] G5 [(Labeled) G2]]"));
        assert!(shown.ends_with("/Configs [<</Name (Alt) /OFF [G1 G3]>>]>>"));
    }

    #[test]
    fn keeps_the_default_state_of_each_source() {
        // The first source turns everything off but `G1`; the second turns
        // everything on but `G2` and `G3`.
        let first = layered("<< /BaseState /OFF /ON [10 0 R] >>");
        let second = layered(D);
        let parts = [part(0, &[0]), part(1, &[0, 1])];
        assert_eq!(
            merged(&[&first, &second], &parts).as_deref(),
            Some(
                "<</OCGs [G1 G5 G1 G2 G4 G5] /D <</BaseState /OFF /ON [G1 G1 G4 G5] \
                 /Order [G4 [G1] [(Labeled) G2] G5] /RBGroups [[G1]] /Locked [G5] \
                 /AS [<</Event /View /Category [/Zoom] /OCGs [G1]>>]>>>>"
            )
        );
    }

    #[test]
    fn raises_the_default_version() {
        let data = layered(D);
        let pages = [SelectionItem::Index(0)];
        let out = select_pages(&data, &pages, None, &CopyOptions::default()).unwrap();
        assert_eq!(lopdf::Document::load_mem(&out).unwrap().version, "1.5");
        // Without optional content, the version stays.
        let options = MergeOptions {
            copy: CopyOptions {
                write: WriteOptions {
                    object_streams: Some(false),
                    version: None,
                },
                ..CopyOptions::default()
            },
            base: None,
        };
        let out = merge_pdfs(&[&data], &[part(0, &[2])], &options).unwrap();
        assert_eq!(lopdf::Document::load_mem(&out).unwrap().version, "1.4");
        // An explicit version is written.
        let options = CopyOptions {
            write: WriteOptions {
                object_streams: None,
                version: Some("1.4".to_owned()),
            },
            ..CopyOptions::default()
        };
        let out = select_pages(&data, &pages, None, &options).unwrap();
        assert_eq!(lopdf::Document::load_mem(&out).unwrap().version, "1.4");
    }

    /// A document whose one page uses the group 10, and whose `/Order` is
    /// object 20; `extra` are more objects.
    fn ordered(extra: &[(u32, String)]) -> Vec<u8> {
        let mut builder = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R] \
                 /D << /Order 20 0 R >> >> >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /Properties << /P 10 0 R >> >> >>",
            )
            .object(10, "<< /Type /OCG /Name (G) >>");
        for (number, body) in extra {
            builder = builder.object(*number, body);
        }
        builder.build("/Root 1 0 R")
    }

    fn order(data: &[u8]) -> String {
        let out = merge(&[data], &[part(0, &[0])], None);
        let output = Output::new(&out);
        let properties = output
            .catalog_entry(b"OCProperties")
            .unwrap()
            .as_dict()
            .unwrap();
        let d = properties.get(b"D").unwrap().as_dict().unwrap();
        show(&output, d.get(b"Order").unwrap())
    }

    #[test]
    fn keeps_every_position_of_a_shared_order_array() {
        let data = ordered(&[
            (20, "[30 0 R 30 0 R [30 0 R]]".to_owned()),
            (30, "[(Label) 10 0 R]".to_owned()),
        ]);
        assert_eq!(order(&data), "[[(Label) G] [(Label) G] [[(Label) G]]]");
        // A group that is followed by a shared array of children.
        let data = ordered(&[
            (20, "[10 0 R 30 0 R 10 0 R 30 0 R]".to_owned()),
            (30, "[10 0 R]".to_owned()),
        ]);
        assert_eq!(order(&data), "[G [G] G [G]]");
    }

    #[test]
    fn limits_the_work_for_shared_order_arrays() {
        // Each array lists the next one twice.
        let mut extra = vec![(20, "[21 0 R 21 0 R]".to_owned())];
        for number in 21..60 {
            extra.push((number, format!("[{} 0 R {} 0 R]", number + 1, number + 1)));
        }
        extra.push((60, "[10 0 R]".to_owned()));
        let data = ordered(&extra);
        let out = merge(&[&data], &[part(0, &[0])], None);
        assert!(Output::new(&out).catalog_entry(b"OCProperties").is_some());
    }

    #[test]
    fn counts_the_items_of_shared_order_arrays() {
        // One wide array of groups that a longer array lists many times.
        let wide = format!("[{}]", "10 0 R ".repeat(1000));
        let top = format!("[{}]", "30 0 R ".repeat(5000));
        let data = ordered(&[(20, top), (30, wide)]);
        let order = order(&data);
        assert!(order.matches('G').count() <= MAX_ORDER_VISITS);
    }

    #[test]
    fn reads_damaged_orders() {
        // `/Order` contains itself, nested too.
        let data = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R 10 0 R 3 0 R] \
                 /D << /Order 20 0 R >> >> >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Resources << /Properties << /P 10 0 R >> >> >>",
            )
            .object(10, "<< /Type /OCG /Name (G) >>")
            .object(20, "[10 0 R 20 0 R [20 0 R 10 0 R]]")
            .build("/Root 1 0 R");
        let out = merge(&[&data], &[part(0, &[0])], None);
        let output = Output::new(&out);
        let properties = output
            .catalog_entry(b"OCProperties")
            .unwrap()
            .as_dict()
            .unwrap();
        let ocgs = properties.get(b"OCGs").unwrap().as_array().unwrap();
        // The page is not a group.
        assert_eq!(ocgs.len(), 1);
        let d = properties.get(b"D").unwrap().as_dict().unwrap();
        assert_eq!(show(&output, d.get(b"Order").unwrap()), "[G [G]]");
        // A base document does not list the page either.
        let out = select(&data, &[0]);
        let output = Output::new(&out);
        let properties = output
            .catalog_entry(b"OCProperties")
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(
            properties.get(b"OCGs").unwrap().as_array().unwrap().len(),
            1
        );
    }
}
