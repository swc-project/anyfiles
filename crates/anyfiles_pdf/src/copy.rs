//! The page copy engine of [`merge_pdfs`](crate::merge_pdfs),
//! [`select_pages`](crate::select_pages),
//! [`remove_pages`](crate::remove_pages), and
//! [`split_pdf`](crate::split_pdf).
//!
//! The rules are those of §5 "What the output contains" and "Document-level
//! data of the base document" in the design.
//!
//! # Architecture
//!
//! The engine builds a new `lopdf::Document` from one or more loaded
//! sources ([`Source`]) and a [`Plan`]: the parts, each with its source, its
//! pages in output order, and its rotation, and the part of the base
//! document. The writer then writes only the objects that the new catalog
//! reaches.
//!
//! - **Copy scopes.** The parts of a source that are not `separate` share
//!   one scope; each `separate` part has its own. A scope maps each page of
//!   its source to the first occurrence of that page in the scope, and holds
//!   the copies of the objects that depend on pages (see
//!   [`Source::dependent`]): links, actions, the structure tree, and so on.
//!   The other objects (content streams, resources, fonts, images) are
//!   copied once for each source and shared by all of its scopes.
//! - **Occurrences.** Each page in the output is a new page object (see
//!   [`Occurrence`]), also the first occurrence of a page and the pages of
//!   the base document. Its annotations are copied for each occurrence; the
//!   annotations that refer to each other on the page (`/Popup`, the
//!   `/Parent` of a pop-up, `/IRT`) refer to the copies of the same
//!   occurrence. A reference to an annotation from elsewhere, for example
//!   from a form field or the structure tree, refers to the copy on the
//!   first occurrence of its page.
//! - **References to pages.** A reference to a page of the source becomes a
//!   reference to the first occurrence of that page in the scope. A
//!   reference to a page that is not in the output, to an annotation of such
//!   a page, or to a `/Pages` node of the source becomes null. So a page that
//!   is not in the output is never written. The rules of the link
//!   annotations, destinations, and actions remove the entries that point
//!   at such pages before this happens (see `actions`).
//! - **Named destinations.** The names of each scope that point at pages in
//!   the scope are copied; a name that is already in the output gets a
//!   suffix, and the scope's links and actions use the new name (see
//!   `names`).
//! - **The base document.** With a base document, the output catalog is a
//!   copy of the base catalog in the scope of `inputs[base]`, so it keeps
//!   all of its document-level data. Without one, the output catalog is new.
//! - **Rebuilt document-level data.** The engine builds some structures of
//!   the catalog again for each output ([`DocumentData`]): it removes their
//!   entries from the copy of the base catalog, and sets the new ones
//!   afterwards (`set_document_data`). A rule that writes an object itself
//!   registers its id in the scope ([`Scope::objects`]), so that the other
//!   references to it map to the new object; an object that a rule removes
//!   is in [`Scope::removed`], and references to it become null. So the
//!   structures are built before the pages are copied: the form first, then
//!   the structure tree (the outline needs its removed elements). Only the
//!   optional content is built after the copy, because it needs to know
//!   which objects the copied pages use.
//! - **Outlines.** The outline items of each scope are copied once, at
//!   their part, without the items of pages that are not in the output, and
//!   each part with `outline` gets an item (see `outlines`).
//! - **Page labels.** Each copied page keeps the label of its source, and
//!   a page from a source without labels gets its page number (see
//!   `labels`).
//! - **Article threads.** The threads of each scope keep the beads of the
//!   pages in the output, linked again (see `threads`).
//! - **Optional content.** After the pages and the objects that they use
//!   are copied, the groups that they use (and all groups of the base
//!   document) go to the output `/OCProperties` (see `optional`).
//! - **The structure tree.** The base document keeps its structure tree,
//!   without the elements of pages that are not in the output (see
//!   `structure`). The other pages, and the later occurrences of a page,
//!   are not tagged.
//! - **Form fields.** The form is built first, before the other
//!   structures, because it writes the field objects itself (see `forms`).
//!   The engine reads the field tree of each source once, and repairs it on
//!   the way (widgets missing from `/Kids`, cycles, widgets outside
//!   `/Fields`). The fields whose widgets are on pages in the output are
//!   copied, with only those widgets; the main *instance* of each scope has
//!   the widgets of the first occurrences of its pages, and each later
//!   occurrence of a page is an instance with its own copies of the fields
//!   of its widgets. The sources that are not the base document join their
//!   flat radio-button groups into one field. The base fields come first,
//!   then the fields of the other instances in output page order, and a
//!   top-level field whose name another instance already has is renamed or
//!   joined, as the `formFields` option ([`Plan::form_fields`]) says. The
//!   form step registers the fields that it writes in [`Scope::objects`]
//!   and the fields that leave in [`Scope::removed`], and leaves a
//!   [`WidgetEdit`] for each widget copy, which `copy_page` applies: the new
//!   `/Parent`, a new `/T`, or the removal of the field entries of a widget
//!   that joins another field. The output `/AcroForm` keeps the settings of
//!   the base form, and gets new `/Fields`, `/CO`, `/DA`, `/Q`, `/DR`, and
//!   `/NeedAppearances`; the `/DA` strings of a source whose fonts are
//!   renamed in `/DR` change with them. `/XFA` stays only when the fields of
//!   its source do not change.

mod actions;
mod analysis;
mod forms;
mod labels;
mod names;
mod optional;
mod outlines;
mod structure;
#[cfg(test)]
mod testing;
mod threads;
mod trees;

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId};

use self::actions::Targets;
pub(crate) use self::analysis::Source;
use self::forms::WidgetEdit;
use self::names::{Namespace, suffixed};
use crate::error::{Error, Result};
use crate::info::read_rotation;
use crate::merge::FormFields;
use crate::rotate::{RotateMode, rotated};
use crate::tree::{Inheritable, PageRef, get};
use crate::write::{
    BaseLayout, PdfVersion, WriteOptions, document_version, resolve_write_params, write_document,
};

/// The pages that one part copies.
#[derive(Clone, Debug)]
pub(crate) struct PartPlan {
    /// The index of the source in the sources of the engine.
    pub(crate) source: usize,
    /// The page indices of the source, in output order, with repeats.
    pub(crate) pages: Vec<usize>,
    /// The angle of the copied pages, a multiple of 90.
    pub(crate) rotate: i64,
    /// How `rotate` changes the rotation of the copied pages.
    pub(crate) rotate_mode: RotateMode,
    /// The part is a separate copy of its source, with its own scope.
    pub(crate) separate: bool,
    /// The title of the outline item of the part.
    pub(crate) outline: Option<String>,
    /// The `outlines` value of the part: its own value, or else the option.
    pub(crate) outlines: bool,
}

/// What one output contains.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan<'p> {
    /// The parts, in output order.
    pub(crate) parts: &'p [PartPlan],
    /// The part of the base document.
    pub(crate) base: Option<usize>,
    /// Keep the page labels.
    pub(crate) page_labels: bool,
    /// What to do with form fields whose names conflict.
    pub(crate) form_fields: FormFields,
}

/// Copies the pages of `plan` and writes the output file with `options`.
pub(crate) fn copy_and_write(
    sources: &[Source<'_>],
    plan: Plan<'_>,
    options: &WriteOptions,
) -> Result<Vec<u8>> {
    let document = copy_pages(sources, plan)?;
    let base = plan
        .base
        .and_then(|part| plan.parts.get(part))
        .and_then(|part| sources.get(part.source))
        .map(|source| BaseLayout::of(source.doc));
    let versions: Vec<_> = sources
        .iter()
        .filter_map(|source| document_version(source.doc))
        .collect();
    // Optional content needs PDF 1.5.
    let optional = document
        .catalog()
        .is_ok_and(|catalog| catalog.has(b"OCProperties"));
    let min_version = optional.then_some(PdfVersion::V1_5);
    let params = resolve_write_params(options, base.as_ref(), &versions, min_version)?;
    write_document(&document, &params)
}

/// The number of kids of each `/Pages` node of the output page tree.
const PAGE_TREE_FANOUT: usize = 32;

/// Copies the pages of `plan` to a new document.
pub(crate) fn copy_pages(sources: &[Source<'_>], plan: Plan<'_>) -> Result<Document> {
    let mut copier = Copier::new(sources);

    let mut scope_of_part = Vec::with_capacity(plan.parts.len());
    let mut shared_scopes: HashMap<usize, usize> = HashMap::new();
    for part in plan.parts {
        let scope = if part.separate {
            copier.add_scope(part.source)
        } else {
            *shared_scopes
                .entry(part.source)
                .or_insert_with(|| copier.add_scope(part.source))
        };
        scope_of_part.push(scope);
    }
    copier.base = plan.base.and_then(|part| scope_of_part.get(part).copied());
    copier.catalog = copier.alloc()?;
    let root = copier.alloc()?;

    // The page objects of the output. Every page has its id before any
    // object is copied, so that a reference to a page that comes later in
    // the output can be mapped.
    let mut occurrences = Vec::new();
    for (part_index, (part, &scope)) in plan.parts.iter().zip(&scope_of_part).enumerate() {
        let Some(source) = sources.get(part.source) else {
            continue;
        };
        for &index in &part.pages {
            let Some(&page) = source.pages.get(index) else {
                continue;
            };
            let id = copier.alloc()?;
            copier.scopes[scope].pages.entry(page.id).or_insert(id);
            occurrences.push(Occurrence {
                part: part_index,
                scope,
                index,
                page,
                id,
                annots: Vec::new(),
                removed_annots: false,
                builds: Vec::new(),
                overlay: HashMap::new(),
            });
        }
    }
    for occurrence in &mut occurrences {
        copier.plan_annotations(occurrence)?;
    }
    let names = copier.assign_names();
    let data = DocumentData {
        // The form first: it registers its fields, which other structures
        // can refer to.
        form: copier.forms(&occurrences, plan.form_fields)?,
        // The structure tree first: the outline needs its removed elements.
        structure: copier.structure()?,
        threads: copier.threads()?,
        outline: copier.outline(plan, &scope_of_part, &occurrences)?,
        labels: plan
            .page_labels
            .then(|| copier.page_labels(&occurrences))
            .flatten(),
    };

    let mut page_ids = Vec::with_capacity(occurrences.len());
    for occurrence in &occurrences {
        if let Some(part) = plan.parts.get(occurrence.part) {
            copier.copy_page(occurrence, part, root)?;
            page_ids.push(occurrence.id);
        }
    }

    let (dests, tree) = copier.copy_names(names)?;
    match plan.base {
        Some(base) => {
            let unchanged = occurrences.iter().enumerate().all(|(i, occurrence)| {
                Some(occurrence.scope) == copier.base && occurrence.index == i
            }) && plan
                .parts
                .get(base)
                .and_then(|part| sources.get(part.source))
                .is_some_and(|source| source.pages.len() == occurrences.len());
            copier.base_catalog(root, unchanged)?;
        }
        None => copier.new_catalog(root),
    }
    copier.set_document_data(data);
    copier.set_names(dests, tree);
    copier.page_tree(root, &page_ids)?;
    copier.drain()?;
    // The groups that the copied objects use are known now.
    if let Some(properties) = copier.optional_content()? {
        if let Ok(catalog) = copier.out.get_dictionary_mut(copier.catalog) {
            catalog.set("OCProperties", properties);
        }
        copier.drain()?;
    }
    let catalog = copier.catalog;
    copier.out.trailer.set("Root", catalog);
    Ok(copier.out)
}

/// The document-level data that the engine builds again for each output.
struct DocumentData {
    /// The interactive form.
    form: Option<ObjectId>,
    /// The root of the outline.
    outline: Option<ObjectId>,
    /// The page labels.
    labels: Option<Dictionary>,
    /// The article threads.
    threads: Vec<ObjectId>,
    /// The structure tree root of the base document.
    structure: Option<ObjectId>,
}

/// The two kinds of copies of an object.
#[derive(Clone, Copy, Debug)]
enum Domain {
    /// The copy for each source: the object does not depend on pages.
    Shared(usize),
    /// The copy for each scope.
    Scoped(usize),
}

/// A copy scope.
struct Scope {
    /// The index of the source.
    source: usize,
    /// Each page of the source in the output, and its first occurrence in
    /// the scope.
    pages: HashMap<ObjectId, ObjectId>,
    /// Each annotation on a page in the output, and its copy on the first
    /// occurrence of the page in the scope.
    annots: HashMap<ObjectId, ObjectId>,
    /// The copies of the objects that depend on pages.
    objects: HashMap<ObjectId, ObjectId>,
    /// The named destinations of the source that have a new name in the
    /// output: the index of the entry in [`Source::names`] and the name.
    renames: HashMap<usize, Vec<u8>>,
    /// The objects of the source that the rules of the document-level data
    /// remove in the scope, for example the outline items of pages that are
    /// not in the output. A reference to one becomes null.
    removed: HashSet<ObjectId>,
    /// The beads of the source that stay in the scope.
    beads: HashSet<ObjectId>,
}

/// A named destination of the output.
struct OutputName {
    namespace: Namespace,
    key: Vec<u8>,
    scope: usize,
    /// The index of the entry in [`Source::names`].
    entry: usize,
}

/// One page of the output.
struct Occurrence<'a> {
    /// The index of the part.
    part: usize,
    /// The index of the scope.
    scope: usize,
    /// The page index in the source.
    index: usize,
    /// The page in the source.
    page: PageRef,
    /// The id of the page object in the output.
    id: ObjectId,
    /// The output `/Annots`.
    annots: Vec<ObjectId>,
    /// true when a rule removed an annotation of the page.
    removed_annots: bool,
    /// The annotations to copy: the source id of an indirect annotation,
    /// its dictionary, and the id of its copy.
    builds: Vec<(Option<ObjectId>, &'a Dictionary, ObjectId)>,
    /// The copy of each indirect annotation of the page in this occurrence.
    overlay: HashMap<ObjectId, ObjectId>,
}

/// The state of one copy.
struct Copier<'s, 'a> {
    sources: &'s [Source<'a>],
    /// The output document.
    out: Document,
    /// The shared copies of each source.
    shared: Vec<HashMap<ObjectId, ObjectId>>,
    scopes: Vec<Scope>,
    /// The objects to copy: the source id, the output id, and the domain.
    queue: Vec<(ObjectId, ObjectId, Domain)>,
    /// The id of the output catalog.
    catalog: ObjectId,
    /// The scope of the base document.
    base: Option<usize>,
    /// The edits of the widget copies, by output id (see `forms`).
    widget_edits: HashMap<ObjectId, WidgetEdit>,
    /// The fonts of the form resources of each source that have a new
    /// name in the output (see `forms`).
    font_renames: Vec<HashMap<Vec<u8>, Vec<u8>>>,
}

impl<'s, 'a> Copier<'s, 'a> {
    fn new(sources: &'s [Source<'a>]) -> Self {
        Self {
            sources,
            out: Document::new(),
            shared: sources.iter().map(|_| HashMap::new()).collect(),
            scopes: Vec::new(),
            queue: Vec::new(),
            catalog: (0, 0),
            base: None,
            widget_edits: HashMap::new(),
            font_renames: sources.iter().map(|_| HashMap::new()).collect(),
        }
    }

    fn add_scope(&mut self, source: usize) -> usize {
        self.scopes.push(Scope {
            source,
            pages: HashMap::new(),
            annots: HashMap::new(),
            objects: HashMap::new(),
            renames: HashMap::new(),
            removed: HashSet::new(),
            beads: HashSet::new(),
        });
        self.scopes.len() - 1
    }

    /// A new object id of the output.
    fn alloc(&mut self) -> Result<ObjectId> {
        self.out
            .try_new_object_id()
            .map_err(|_| Error::parse("the output has too many objects"))
    }

    /// The source of a scope.
    fn source(&self, scope: usize) -> &'s Source<'a> {
        let sources = self.sources;
        &sources[self.scopes[scope].source]
    }

    /// The scopes in the order of their document-level data in the output:
    /// the base document first, then the other scopes in output order.
    fn scope_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = self.base.into_iter().collect();
        order.extend((0..self.scopes.len()).filter(|&scope| Some(scope) != self.base));
        order
    }

    /// Decides which annotations of a page an occurrence copies, and gives
    /// each its id.
    fn plan_annotations(&mut self, occurrence: &mut Occurrence<'a>) -> Result<()> {
        let scope = occurrence.scope;
        let source = self.source(scope);
        let first = self.scopes[scope].pages.get(&occurrence.page.id) == Some(&occurrence.id);
        for (id, dict) in analysis::annotations(source.doc, occurrence.page.id) {
            let id = match id {
                Some(id) if !source.annots.contains(&id) => {
                    // A page, a node, or the catalog in `/Annots`.
                    occurrence.removed_annots = true;
                    continue;
                }
                id => id,
            };
            if self.targets(scope).is_dead_link(dict) {
                occurrence.removed_annots = true;
                continue;
            }
            if let Some(&out) = id.and_then(|id| occurrence.overlay.get(&id)) {
                occurrence.annots.push(out);
                continue;
            }
            let out = self.alloc()?;
            if let Some(id) = id {
                occurrence.overlay.insert(id, out);
                if first {
                    self.scopes[scope].annots.entry(id).or_insert(out);
                }
            }
            occurrence.annots.push(out);
            occurrence.builds.push((id, dict, out));
        }
        Ok(())
    }

    /// Decides the named destinations of the output: the names of each
    /// scope that point at pages in the scope, the base document first,
    /// then the other scopes in output order. A name that is already in
    /// the output gets the suffix `_2`, `_3`, and so on.
    fn assign_names(&mut self) -> Vec<OutputName> {
        let mut used: HashSet<(Namespace, Vec<u8>)> = HashSet::new();
        // The next suffix number to try for each name. Every smaller number
        // is in use, so the search gives the same result as a search from
        // `_2`, and the work stays linear in the number of names.
        let mut next: HashMap<(Namespace, Vec<u8>), usize> = HashMap::new();
        let mut names = Vec::new();
        for scope in self.scope_order() {
            let source = self.source(scope);
            for (entry, name) in source.names.entries.iter().enumerate() {
                let copied = name
                    .target
                    .is_some_and(|page| self.scopes[scope].pages.contains_key(&page));
                if !copied {
                    continue;
                }
                let mut key = name.key.clone();
                if used.contains(&(name.namespace, key.clone())) {
                    let n = next.entry((name.namespace, name.key.clone())).or_insert(2);
                    key = suffixed(&name.key, *n);
                    while used.contains(&(name.namespace, key.clone())) {
                        *n += 1;
                        key = suffixed(&name.key, *n);
                    }
                    *n += 1;
                    self.scopes[scope].renames.insert(entry, key.clone());
                }
                used.insert((name.namespace, key.clone()));
                names.push(OutputName {
                    namespace: name.namespace,
                    key,
                    scope,
                    entry,
                });
            }
        }
        names
    }

    /// Copies the destinations of the named destinations of the output, and
    /// returns the output `/Dests` dictionary and the items of the `/Names`
    /// array of the output name tree, both sorted by name.
    fn copy_names(&mut self, mut names: Vec<OutputName>) -> Result<(Dictionary, Vec<Object>)> {
        names.sort_by(|a, b| a.key.cmp(&b.key));
        let mut dests = Dictionary::new();
        let mut tree = Vec::new();
        for name in names {
            let source = self.source(name.scope);
            let Some(entry) = source.names.entries.get(name.entry) else {
                continue;
            };
            let mut value = entry.value.clone();
            self.transform(&mut value, name.scope, None)?;
            match name.namespace {
                Namespace::Dests => dests.set(name.key, value),
                Namespace::Tree => {
                    tree.push(Object::String(name.key, lopdf::StringFormat::Literal));
                    tree.push(value);
                }
            }
        }
        Ok((dests, tree))
    }

    /// Sets the named destinations of the output catalog.
    fn set_names(&mut self, dests: Dictionary, tree: Vec<Object>) {
        let Ok(catalog) = self.out.get_dictionary_mut(self.catalog) else {
            return;
        };
        if !dests.is_empty() {
            catalog.set("Dests", dests);
        }
        if !tree.is_empty() {
            let mut root = Dictionary::new();
            root.set("Names", Object::Array(tree));
            match catalog.get_mut(b"Names") {
                Ok(Object::Dictionary(names)) => names.set("Dests", root),
                _ => {
                    let mut names = Dictionary::new();
                    names.set("Dests", root);
                    catalog.set("Names", names);
                }
            }
        }
        if matches!(catalog.get(b"Names"), Ok(Object::Dictionary(names)) if names.is_empty()) {
            remove_key(catalog, b"Names");
        }
    }

    /// Writes the page object of an occurrence and its annotations.
    fn copy_page(
        &mut self,
        occurrence: &Occurrence<'a>,
        part: &PartPlan,
        root: ObjectId,
    ) -> Result<()> {
        let scope = occurrence.scope;
        let doc = self.source(scope).doc;
        let from_base = self.base == Some(scope);
        let first = self.scopes[scope].pages.get(&occurrence.page.id) == Some(&occurrence.id);

        let mut page = doc
            .get_dictionary(occurrence.page.id)
            .cloned()
            .unwrap_or_default();
        let had_annots = page.has(b"Annots");
        remove_key(&mut page, b"Parent");
        remove_key(&mut page, b"Annots");
        // The inherited entries, as the file has them (see "Page boxes").
        for entry in Inheritable::ALL {
            if get(doc, &page, entry.key()).is_none()
                && let Some(value) = occurrence.page.inherited_value(doc, entry)
            {
                page.set(entry.key(), value.clone());
            }
        }
        if part.rotate != 0 || part.rotate_mode == RotateMode::Set {
            let current = occurrence
                .page
                .get(doc, Inheritable::Rotate)
                .map_or(0, read_rotation);
            page.set(
                "Rotate",
                Object::Integer(rotated(current, part.rotate, part.rotate_mode)),
            );
        }
        // Only the first occurrence of a page of the base document is in
        // the structure tree.
        let tagged = from_base && first;
        if !tagged {
            remove_key(&mut page, b"StructParents");
        }
        // The beads of the threads that stay, on the first occurrence of
        // the page (see `threads`).
        let beads = match get(doc, &page, b"B") {
            Some(Object::Array(beads)) if first => beads
                .iter()
                .filter(|bead| {
                    matches!(bead, Object::Reference(id) if self.scopes[scope].beads.contains(id))
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if beads.is_empty() {
            remove_key(&mut page, b"B");
        } else {
            page.set("B", Object::Array(beads));
        }

        let mut page = Object::Dictionary(page);
        self.transform(&mut page, scope, Some(&occurrence.overlay))?;
        if let Object::Dictionary(page) = &mut page {
            if had_annots && (!occurrence.annots.is_empty() || !occurrence.removed_annots) {
                let annots = occurrence.annots.iter().map(|&id| id.into()).collect();
                page.set("Annots", Object::Array(annots));
            }
            page.set("Parent", root);
        }
        self.out.objects.insert(occurrence.id, page);

        for &(_, dict, out) in &occurrence.builds {
            // The form step decides the field of each widget copy.
            let edit = self.widget_edits.remove(&out);
            let mut annot = dict.clone();
            if let Some(edit) = &edit {
                edit.prepare(&mut annot, doc);
            }
            let source = self.scopes[scope].source;
            forms::rename_da(&mut annot, doc, &self.font_renames[source]);
            let had_page = annot.has(b"P");
            if !tagged {
                remove_key(&mut annot, b"StructParent");
            }
            let popup = matches!(annot.get(b"Subtype"), Ok(Object::Name(name)) if name == b"Popup");
            let mut annot = Object::Dictionary(annot);
            self.transform(&mut annot, scope, Some(&occurrence.overlay))?;
            if let Object::Dictionary(annot) = &mut annot {
                // A relation to an annotation that is not in the output.
                let relations: &[&[u8]] = if popup {
                    &[b"Popup", b"IRT", b"Parent"]
                } else {
                    &[b"Popup", b"IRT"]
                };
                for key in relations {
                    if matches!(annot.get(key), Ok(Object::Null)) {
                        remove_key(annot, key);
                    }
                }
                if had_page {
                    annot.set("P", occurrence.id);
                }
                if let Some(edit) = edit {
                    edit.apply(annot);
                }
            }
            self.out.objects.insert(out, annot);
        }
        Ok(())
    }

    /// Writes the catalog of an output without a base document. It holds
    /// only the data that belongs to the copied pages.
    fn new_catalog(&mut self, root: ObjectId) {
        let mut catalog = Dictionary::new();
        catalog.set("Type", "Catalog");
        catalog.set("Pages", root);
        self.out
            .objects
            .insert(self.catalog, Object::Dictionary(catalog));
    }

    /// Writes the catalog of an output with a base document: a copy of the
    /// base catalog, and of its document information dictionary.
    fn base_catalog(&mut self, root: ObjectId, unchanged: bool) -> Result<()> {
        let Some(scope) = self.base else {
            return Ok(());
        };
        let source = self.source(scope);
        let doc = source.doc;
        let mut catalog = source
            .catalog
            .and_then(|id| doc.get_dictionary(id).ok())
            .cloned()
            .unwrap_or_default();
        remove_key(&mut catalog, b"Pages");
        // The output has its own named destinations.
        remove_key(&mut catalog, b"Dests");
        if let Some(Object::Dictionary(names)) = get(doc, &catalog, b"Names") {
            let mut names = names.clone();
            remove_key(&mut names, b"Dests");
            catalog.set("Names", names);
        }
        // The engine builds these again (see `set_document_data`).
        remove_key(&mut catalog, b"Outlines");
        remove_key(&mut catalog, b"PageLabels");
        remove_key(&mut catalog, b"Threads");
        remove_key(&mut catalog, b"OCProperties");
        remove_key(&mut catalog, b"StructTreeRoot");
        remove_key(&mut catalog, b"AcroForm");
        if !unchanged
            && let Some(Object::Dictionary(preferences)) = get(doc, &catalog, b"ViewerPreferences")
            && preferences.has(b"PrintPageRange")
        {
            // `/PrintPageRange` holds page numbers.
            let mut preferences = preferences.clone();
            remove_key(&mut preferences, b"PrintPageRange");
            catalog.set("ViewerPreferences", preferences);
        }

        let mut catalog = Object::Dictionary(catalog);
        self.transform(&mut catalog, scope, None)?;
        if let Object::Dictionary(catalog) = &mut catalog {
            catalog.set("Pages", root);
        }
        self.out.objects.insert(self.catalog, catalog);

        match doc.trailer.get(b"Info") {
            Ok(Object::Reference(id)) => {
                if let Some(info) = self.map_scoped(scope, *id, None)? {
                    self.out.trailer.set("Info", info);
                }
            }
            Ok(info @ Object::Dictionary(_)) => {
                let mut info = info.clone();
                self.transform(&mut info, scope, None)?;
                let id = self.alloc()?;
                self.out.objects.insert(id, info);
                self.out.trailer.set("Info", id);
            }
            _ => {}
        }
        Ok(())
    }

    /// Sets the document-level data that the engine builds again in the
    /// output catalog.
    fn set_document_data(&mut self, data: DocumentData) {
        let Ok(catalog) = self.out.get_dictionary_mut(self.catalog) else {
            return;
        };
        if let Some(form) = data.form {
            catalog.set("AcroForm", form);
        }
        if let Some(outline) = data.outline {
            catalog.set("Outlines", outline);
        }
        if let Some(labels) = data.labels {
            catalog.set("PageLabels", labels);
        }
        if let Some(structure) = data.structure {
            catalog.set("StructTreeRoot", structure);
        }
        if !data.threads.is_empty() {
            let threads = data.threads.into_iter().map(Object::Reference).collect();
            catalog.set("Threads", Object::Array(threads));
        }
    }

    /// Writes the output page tree: `root` and, for more than
    /// [`PAGE_TREE_FANOUT`] pages, a balanced tree of `/Pages` nodes below
    /// it, with correct `/Count` entries.
    fn page_tree(&mut self, root: ObjectId, pages: &[ObjectId]) -> Result<()> {
        let mut level: Vec<(ObjectId, usize)> = pages.iter().map(|&id| (id, 1)).collect();
        while level.len() > PAGE_TREE_FANOUT {
            let mut next = Vec::with_capacity(level.len().div_ceil(PAGE_TREE_FANOUT));
            for kids in level.chunks(PAGE_TREE_FANOUT) {
                let id = self.alloc()?;
                let count = self.pages_node(id, kids);
                next.push((id, count));
            }
            level = next;
        }
        self.pages_node(root, &level);
        Ok(())
    }

    /// Writes the `/Pages` node `id` with `kids`, and returns its count.
    fn pages_node(&mut self, id: ObjectId, kids: &[(ObjectId, usize)]) -> usize {
        let count = kids.iter().map(|&(_, count)| count).sum::<usize>();
        let mut node = Dictionary::new();
        node.set("Type", "Pages");
        node.set(
            "Kids",
            Object::Array(kids.iter().map(|&(kid, _)| kid.into()).collect()),
        );
        node.set("Count", Object::Integer(count as i64));
        self.out.objects.insert(id, Object::Dictionary(node));
        for &(kid, _) in kids {
            if let Ok(kid) = self.out.get_dictionary_mut(kid) {
                kid.set("Parent", id);
            }
        }
        count
    }

    /// Changes `object`, a copy of a source object in `scope`, to its output
    /// form: applies the rules of links, destinations, and actions, and maps
    /// its references. `overlay` maps the annotations of an occurrence.
    fn transform(
        &mut self,
        object: &mut Object,
        scope: usize,
        overlay: Option<&HashMap<ObjectId, ObjectId>>,
    ) -> Result<()> {
        let targets = self.targets(scope);
        let mut stack = vec![&mut *object];
        while let Some(object) = stack.pop() {
            match object {
                Object::Dictionary(dict) => {
                    targets.apply(dict);
                    stack.extend(dict.iter_mut().map(|(_, value)| value));
                }
                Object::Array(items) => stack.extend(items.iter_mut()),
                _ => {}
            }
        }
        self.map_refs(object, Domain::Scoped(scope), overlay)
    }

    /// The pages of a scope, to apply the rules of links and actions.
    fn targets(&self, scope: usize) -> Targets<'_, 'a> {
        let state = &self.scopes[scope];
        Targets {
            source: self.source(scope),
            pages: &state.pages,
            renames: &state.renames,
        }
    }

    /// Maps the references of `object` to the output.
    fn map_refs(
        &mut self,
        object: &mut Object,
        domain: Domain,
        overlay: Option<&HashMap<ObjectId, ObjectId>>,
    ) -> Result<()> {
        let mut stack = vec![object];
        while let Some(object) = stack.pop() {
            match object {
                Object::Reference(id) => {
                    let mapped = match domain {
                        Domain::Shared(source) => self.map_shared(source, *id)?,
                        Domain::Scoped(scope) => self.map_scoped(scope, *id, overlay)?,
                    };
                    *object = mapped.map_or(Object::Null, Object::Reference);
                }
                Object::Array(items) => stack.extend(items.iter_mut()),
                Object::Dictionary(dict) => stack.extend(dict.iter_mut().map(|(_, value)| value)),
                Object::Stream(stream) => {
                    // The writer sets `/Length`.
                    let length = i64::try_from(stream.content.len()).unwrap_or(i64::MAX);
                    stream.dict.set("Length", Object::Integer(length));
                    stack.extend(stream.dict.iter_mut().map(|(_, value)| value));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The output id of the source object `id` in `scope`, or `None` when
    /// the reference becomes null.
    fn map_scoped(
        &mut self,
        scope: usize,
        id: ObjectId,
        overlay: Option<&HashMap<ObjectId, ObjectId>>,
    ) -> Result<Option<ObjectId>> {
        let source_index = self.scopes[scope].source;
        let source = self.source(scope);
        if source.catalog == Some(id) {
            // Only the base document keeps its catalog.
            return Ok((self.base == Some(scope)).then_some(self.catalog));
        }
        if source.page_ids.contains(&id) {
            return Ok(self.scopes[scope].pages.get(&id).copied());
        }
        if source.nodes.contains(&id) {
            return Ok(None);
        }
        if source.annots.contains(&id) {
            return Ok(overlay
                .and_then(|overlay| overlay.get(&id))
                .or_else(|| self.scopes[scope].annots.get(&id))
                .copied());
        }
        if !source.doc.objects.contains_key(&id) || self.scopes[scope].removed.contains(&id) {
            return Ok(None);
        }
        // The objects of the scope, also the objects that the rules of the
        // document-level data write themselves.
        if let Some(&out) = self.scopes[scope].objects.get(&id) {
            return Ok(Some(out));
        }
        if !source.dependent.contains(&id) {
            return self.map_shared(source_index, id);
        }
        let out = self.alloc()?;
        self.scopes[scope].objects.insert(id, out);
        self.queue.push((id, out, Domain::Scoped(scope)));
        Ok(Some(out))
    }

    /// The output id of the source object `id` that does not depend on
    /// pages, or `None` when the reference becomes null.
    fn map_shared(&mut self, source_index: usize, id: ObjectId) -> Result<Option<ObjectId>> {
        let sources = self.sources;
        let source = &sources[source_index];
        if !source.doc.objects.contains_key(&id) || source.dependent.contains(&id) {
            return Ok(None);
        }
        if let Some(&out) = self.shared[source_index].get(&id) {
            return Ok(Some(out));
        }
        let out = self.alloc()?;
        self.shared[source_index].insert(id, out);
        self.queue.push((id, out, Domain::Shared(source_index)));
        Ok(Some(out))
    }

    /// Copies the objects of the queue, and the objects that they refer to.
    fn drain(&mut self) -> Result<()> {
        let sources = self.sources;
        while let Some((id, out, domain)) = self.queue.pop() {
            let source_index = match domain {
                Domain::Shared(source) => source,
                Domain::Scoped(scope) => self.scopes[scope].source,
            };
            let mut object = sources[source_index]
                .doc
                .objects
                .get(&id)
                .cloned()
                .unwrap_or(Object::Null);
            match domain {
                Domain::Shared(_) => self.map_refs(&mut object, domain, None)?,
                Domain::Scoped(scope) => self.transform(&mut object, scope, None)?,
            }
            self.out.objects.insert(out, object);
        }
        Ok(())
    }
}

/// Removes `key` from `dict`, and keeps the order of the other entries.
pub(crate) fn remove_key(dict: &mut Dictionary, key: &[u8]) -> Option<Object> {
    dict.as_hashmap_mut().shift_remove(key)
}

#[cfg(test)]
mod tests {
    use lopdf::Document;

    use super::testing::{Output, contains, merge, part, select};
    use super::*;
    use crate::merge::Part;
    use crate::test_pdf::PdfBuilder;

    /// Three pages below one node that defines the media box, the rotation
    /// 90, and the resources. Page 0 has `/StructParents`, page 1 a crop
    /// box, and page 2 `/Rotate 0`. Each page has its own content stream,
    /// `(page-N) Tj`. The catalog has a language, viewer preferences with
    /// `/PrintPageRange`, and an entry that refers to page 2.
    fn three_pages() -> Vec<u8> {
        PdfBuilder::new("1.6")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Lang (en) /Custom 5 0 R \
                 /ViewerPreferences << /PrintPageRange [1 1] /DisplayDocTitle true >> >>",
            )
            .object(
                2,
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 \
                 /MediaBox [0 0 100 200] /Rotate 90 /Resources 9 0 R >>",
            )
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /StructParents 0 >>",
            )
            .object(
                4,
                "<< /Type /Page /Parent 2 0 R /Contents 7 0 R /CropBox [10 10 90 190] >>",
            )
            .object(
                5,
                "<< /Type /Page /Parent 2 0 R /Contents 8 0 R /Rotate 0 >>",
            )
            .stream(6, "", b"(page-0) Tj")
            .stream(7, "", b"(page-1) Tj")
            .stream(8, "", b"(page-2) Tj")
            .object(9, "<< /ProcSet [/PDF] >>")
            .object(10, "<< /Title (Doc) >>")
            .build("/Root 1 0 R /Info 10 0 R")
    }

    #[test]
    fn selects_reorders_and_repeats_pages() {
        let data = three_pages();
        let out = select(&data, &[2, 0, 2]);
        let output = Output::new(&out);
        assert_eq!(output.pages.len(), 3);
        assert_eq!(output.content(0), b"(page-2) Tj");
        assert_eq!(output.content(1), b"(page-0) Tj");
        assert_eq!(output.content(2), b"(page-2) Tj");
        // Each occurrence is its own page object, and the occurrences share
        // the content stream.
        assert_ne!(output.pages[0], output.pages[2]);
        assert_eq!(
            output.page(0).get(b"Contents").unwrap(),
            output.page(2).get(b"Contents").unwrap()
        );
        // A page that is not in the output is not written, and neither is
        // its content, which no other page uses.
        assert!(!contains(&out, b"(page-1) Tj"));
        assert!(!contains(&out, b"CropBox"));
        let root = output
            .catalog()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let root = output.doc.get_dictionary(root).unwrap();
        assert_eq!(root.get(b"Count").unwrap(), &Object::Integer(3));
    }

    #[test]
    fn writes_inherited_entries_on_each_page() {
        let data = three_pages();
        let out = select(&data, &[0, 1, 2]);
        let output = Output::new(&out);
        for index in 0..3 {
            assert_eq!(
                output.entry(index, b"MediaBox").unwrap(),
                &Object::Array(vec![0.into(), 0.into(), 100.into(), 200.into()])
            );
            assert!(matches!(
                output.entry(index, b"Resources"),
                Some(Object::Dictionary(_))
            ));
        }
        assert_eq!(output.entry(0, b"Rotate"), Some(&Object::Integer(90)));
        assert_eq!(output.entry(2, b"Rotate"), Some(&Object::Integer(0)));
        // The pages read as the source pages.
        let input = crate::read_pdf_info(&data, None).unwrap();
        let copy = crate::read_pdf_info(&out, None).unwrap();
        assert_eq!(input.pages, copy.pages);
        // The resources are shared, and the old nodes are gone.
        assert_eq!(
            output.page(0).get(b"Resources").unwrap(),
            output.page(1).get(b"Resources").unwrap()
        );
        for &page in &output.pages {
            let parent = output.doc.get_dictionary(page).unwrap().get(b"Parent");
            let parent = parent.unwrap().as_reference().unwrap();
            let parent = output.doc.get_dictionary(parent).unwrap();
            assert!(parent.get(b"Rotate").is_err());
        }
    }

    #[test]
    fn rotates_the_pages_of_a_part() {
        let data = three_pages();
        let rotations = |rotate: i64, rotate_mode: RotateMode| -> Vec<u16> {
            let parts = [Part {
                rotate,
                rotate_mode,
                ..part(0, &[0, 1, 2])
            }];
            let out = merge(&[&data], &parts, None);
            let info = crate::read_pdf_info(&out, None).unwrap();
            info.pages.iter().map(|page| page.rotation).collect()
        };
        assert_eq!(rotations(0, RotateMode::Add), [90, 90, 0]);
        assert_eq!(rotations(90, RotateMode::Add), [180, 180, 90]);
        assert_eq!(rotations(-450, RotateMode::Add), [0, 0, 270]);
        assert_eq!(rotations(0, RotateMode::Set), [0, 0, 0]);
        assert_eq!(rotations(270, RotateMode::Set), [270, 270, 270]);
    }

    #[test]
    fn keeps_the_base_document_data() {
        let data = three_pages();
        let out = select(&data, &[0, 1]);
        let output = Output::new(&out);
        let catalog = output.catalog();
        assert_eq!(catalog.get(b"Lang").unwrap().as_str().unwrap(), b"en");
        let info = output.doc.trailer.get(b"Info").unwrap();
        let info = output.deref(info).as_dict().unwrap();
        assert_eq!(info.get(b"Title").unwrap().as_str().unwrap(), b"Doc");
        // The pages changed, so `/PrintPageRange` is gone.
        let preferences = catalog.get(b"ViewerPreferences").unwrap();
        let preferences = output.deref(preferences).as_dict().unwrap();
        assert!(!preferences.has(b"PrintPageRange"));
        assert!(preferences.has(b"DisplayDocTitle"));
        // The reference to page 2, which is not in the output, is null.
        assert_eq!(catalog.get(b"Custom").unwrap(), &Object::Null);
        assert!(!contains(&out, b"(page-2) Tj"));
        // The page from the base document keeps `/StructParents`.
        assert!(output.page(0).has(b"StructParents"));

        // All pages in order: `/PrintPageRange` stays, and `/Custom` refers
        // to the page.
        let out = select(&data, &[0, 1, 2]);
        let output = Output::new(&out);
        let catalog = output.catalog();
        let preferences = catalog.get(b"ViewerPreferences").unwrap();
        assert!(
            output
                .deref(preferences)
                .as_dict()
                .unwrap()
                .has(b"PrintPageRange")
        );
        assert_eq!(
            catalog.get(b"Custom").unwrap(),
            &Object::Reference(output.pages[2])
        );
    }

    #[test]
    fn makes_a_new_document_without_base() {
        let data = three_pages();
        let out = merge(&[&data], &[part(0, &[1, 0])], None);
        let output = Output::new(&out);
        assert!(output.doc.trailer.get(b"Info").is_err());
        let keys: Vec<_> = output
            .catalog()
            .iter()
            .map(|(key, _)| key.clone())
            .collect();
        assert_eq!(keys, [b"Type".to_vec(), b"Pages".to_vec()]);
        assert_eq!(output.content(0), b"(page-1) Tj");
        // The page does not come from a base document.
        assert!(!output.page(1).has(b"StructParents"));
        assert!(!contains(&out, b"(page-2) Tj"));
    }

    /// One page with a text annotation and its pop-up, a reply to the text
    /// annotation, and a direct square annotation.
    fn annotated() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Annots [4 0 R 5 0 R 6 0 R \
                 << /Subtype /Square /P 3 0 R >>] >>",
            )
            .object(
                4,
                "<< /Type /Annot /Subtype /Text /P 3 0 R /Popup 5 0 R /StructParent 1 >>",
            )
            .object(
                5,
                "<< /Type /Annot /Subtype /Popup /P 3 0 R /Parent 4 0 R >>",
            )
            .object(6, "<< /Type /Annot /Subtype /Text /P 3 0 R /IRT 4 0 R >>")
            .build("/Root 1 0 R")
    }

    #[test]
    fn copies_annotations_for_each_occurrence() {
        let data = annotated();
        let out = select(&data, &[0, 0]);
        let output = Output::new(&out);
        let annots = |index: usize| -> Vec<ObjectId> {
            output
                .entry(index, b"Annots")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|item| item.as_reference().unwrap())
                .collect()
        };
        let (first, second) = (annots(0), annots(1));
        assert_eq!(first.len(), 4);
        assert_eq!(second.len(), 4);
        for (index, ids) in [first, second].iter().enumerate() {
            let get = |i: usize| output.doc.get_dictionary(ids[i]).unwrap();
            let page = Object::Reference(output.pages[index]);
            for i in 0..4 {
                assert_eq!(get(i).get(b"P").unwrap(), &page);
            }
            assert_eq!(get(0).get(b"Popup").unwrap(), &Object::Reference(ids[1]));
            assert_eq!(get(1).get(b"Parent").unwrap(), &Object::Reference(ids[0]));
            assert_eq!(get(2).get(b"IRT").unwrap(), &Object::Reference(ids[0]));
            // The page comes from the base document; only its first
            // occurrence is in the structure tree.
            assert_eq!(get(0).has(b"StructParent"), index == 0);
        }
        let all: std::collections::HashSet<_> = annots(0).into_iter().chain(annots(1)).collect();
        assert_eq!(all.len(), 8);

        // Without a base document, `/StructParent` goes.
        let out = merge(&[&data], &[part(0, &[0])], None);
        let output = Output::new(&out);
        let annots = output.entry(0, b"Annots").unwrap().as_array().unwrap();
        let text = output.deref(&annots[0]).as_dict().unwrap();
        assert!(!text.has(b"StructParent"));
    }

    #[test]
    fn shares_streams_between_scopes_of_one_source() {
        let data = three_pages();
        let parts = [
            Part {
                separate: true,
                ..part(0, &[0])
            },
            Part {
                separate: true,
                ..part(0, &[0])
            },
            part(0, &[0]),
        ];
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        assert_eq!(output.pages.len(), 3);
        let contents = |index: usize| output.page(index).get(b"Contents").unwrap().clone();
        assert_eq!(contents(0), contents(1));
        assert_eq!(contents(0), contents(2));
    }

    #[test]
    fn builds_a_balanced_page_tree() {
        let data = three_pages();
        let pages: Vec<i64> = (0..100).map(|i| i % 3).collect();
        let out = select(&data, &pages);
        let output = Output::new(&out);
        assert_eq!(output.pages.len(), 100);
        let info = crate::read_pdf_info(&out, None).unwrap();
        assert_eq!(info.pages.len(), 100);
        let root = output
            .catalog()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let root = output.doc.get_dictionary(root).unwrap();
        assert_eq!(root.get(b"Count").unwrap(), &Object::Integer(100));
        let kids = root.get(b"Kids").unwrap().as_array().unwrap();
        assert_eq!(kids.len(), 4);
        let mut total = 0;
        for kid in kids {
            let kid = output.deref(kid).as_dict().unwrap();
            let count = kid.get(b"Count").unwrap().as_i64().unwrap();
            assert_eq!(
                kid.get(b"Kids").unwrap().as_array().unwrap().len() as i64,
                count
            );
            total += count;
        }
        assert_eq!(total, 100);
        // lopdf follows the tree too.
        assert_eq!(Document::load_mem(&out).unwrap().get_pages().len(), 100);
    }

    /// Three pages. Page 0 has a link to page 1, a link with a GoTo action
    /// to page 2, a widget with a GoTo action to page 2, a URI link, a
    /// remote GoTo link, and a page action to page 2. Page 1 has a link to
    /// page 0. The open action shows page 2.
    fn linked() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /OpenAction [5 0 R /Fit] >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>")
            .object(
                3,
                "<< /Type /Page /Parent 2 0 R /Contents 20 0 R \
                 /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] \
                 /AA << /O << /S /GoTo /D [5 0 R /Fit] >> >> >>",
            )
            .object(4, "<< /Type /Page /Parent 2 0 R /Annots [15 0 R] >>")
            .object(5, "<< /Type /Page /Parent 2 0 R /Contents 21 0 R >>")
            .object(10, "<< /Subtype /Link /Dest [4 0 R /XYZ 0 0 0] >>")
            .object(11, "<< /Subtype /Link /A << /S /GoTo /D [5 0 R /Fit] >> >>")
            .object(
                12,
                "<< /Subtype /Widget /FT /Btn /T (b) /A << /S /GoTo /D [5 0 R /Fit] >> >>",
            )
            .object(
                13,
                "<< /Subtype /Link /A << /S /URI /URI (https://example.com) >> >>",
            )
            .object(
                14,
                "<< /Subtype /Link /A << /S /GoToR /F (other.pdf) /D [0 /Fit] >> >>",
            )
            .object(15, "<< /Subtype /Link /Dest [3 0 R /Fit] >>")
            .stream(20, "", b"(page-0) Tj")
            .stream(21, "", b"(page-2) Tj")
            .build("/Root 1 0 R")
    }

    /// The annotation dictionaries of a page of the output.
    fn annotation_dicts(output: &Output, index: usize) -> Vec<Dictionary> {
        output
            .entry(index, b"Annots")
            .map(|annots| annots.as_array().unwrap().clone())
            .unwrap_or_default()
            .iter()
            .map(|annot| output.deref(annot).as_dict().unwrap().clone())
            .collect()
    }

    fn subtype(dict: &Dictionary) -> &[u8] {
        dict.get(b"Subtype").unwrap().as_name().unwrap()
    }

    #[test]
    fn maps_links_and_destinations() {
        let data = linked();
        let out = select(&data, &[0, 1, 0]);
        let output = Output::new(&out);
        assert!(!contains(&out, b"(page-2) Tj"));
        // The open action and the page action showed page 2.
        assert!(!output.catalog().has(b"OpenAction"));
        assert!(!output.page(0).has(b"AA"));
        for index in [0, 2] {
            let annots = annotation_dicts(&output, index);
            let subtypes: Vec<_> = annots.iter().map(subtype).collect();
            assert_eq!(subtypes, [b"Link".as_slice(), b"Widget", b"Link", b"Link"]);
            // The link points at page 1 of the output.
            let dest = annots[0].get(b"Dest").unwrap().as_array().unwrap();
            assert_eq!(dest[0], Object::Reference(output.pages[1]));
            // The widget stays without its action.
            assert!(!annots[1].has(b"A"));
            assert!(annots[1].has(b"T"));
            // URI and remote GoTo actions do not change.
            let uri = output
                .deref(annots[2].get(b"A").unwrap())
                .as_dict()
                .unwrap();
            assert_eq!(uri.get(b"S").unwrap().as_name().unwrap(), b"URI");
            let remote = output
                .deref(annots[3].get(b"A").unwrap())
                .as_dict()
                .unwrap();
            assert_eq!(
                remote.get(b"D").unwrap(),
                &Object::Array(vec![0.into(), "Fit".into()])
            );
        }
        // The link of page 1 points at the first occurrence of page 0.
        let annots = annotation_dicts(&output, 1);
        let dest = annots[0].get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0], Object::Reference(output.pages[0]));

        // All pages: everything stays.
        let out = select(&data, &[0, 1, 2]);
        let output = Output::new(&out);
        let open = output
            .catalog()
            .get(b"OpenAction")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(open[0], Object::Reference(output.pages[2]));
        assert_eq!(annotation_dicts(&output, 0).len(), 5);
        assert!(output.page(0).has(b"AA"));
    }

    #[test]
    fn maps_links_in_each_scope() {
        let data = linked();
        // The first part is separate and has no page 1, so its link to page
        // 1 goes. The second part has its own pages.
        let parts = [
            Part {
                separate: true,
                ..part(0, &[0])
            },
            part(0, &[0, 1]),
        ];
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        let first = annotation_dicts(&output, 0);
        assert_eq!(first.len(), 3);
        assert_eq!(subtype(&first[0]), b"Widget");
        let second = annotation_dicts(&output, 1);
        assert_eq!(second.len(), 4);
        let dest = second[0].get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0], Object::Reference(output.pages[2]));
        let back = annotation_dicts(&output, 2);
        let dest = back[0].get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0], Object::Reference(output.pages[1]));

        // Without `separate`, the parts share one scope: the link of the
        // first part points at page 1 of the second part.
        let parts = [part(0, &[0]), part(0, &[1])];
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        let first = annotation_dicts(&output, 0);
        assert_eq!(first.len(), 4);
        let dest = first[0].get(b"Dest").unwrap().as_array().unwrap();
        assert_eq!(dest[0], Object::Reference(output.pages[1]));
    }

    /// Two pages with named destinations: `/intro` (in `/Dests`) points at
    /// page 0, `(chap)` (in the name tree) at page 1, and `(\376\377...)`, a
    /// UTF-16 name, at page 0. Page 0 has a link to `(chap)`, and a widget
    /// with a GoTo action to `/intro`.
    fn named() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages 2 0 R /Dests << /intro [3 0 R /Fit] >> \
                 /Names << /Dests 6 0 R /JavaScript 7 0 R >> >>",
            )
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /Annots [5 0 R 8 0 R] >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .object(5, "<< /Subtype /Link /Dest (chap) >>")
            .object(
                6,
                "<< /Names [(chap) [4 0 R /Fit] <FEFF0041> [3 0 R /Fit]] >>",
            )
            .object(7, "<< /Names [(js) << /S /JavaScript /JS (1) >>] >>")
            .object(
                8,
                "<< /Subtype /Widget /T (w) /A << /S /GoTo /D /intro >> >>",
            )
            .build("/Root 1 0 R")
    }

    /// The named destinations of an output: the keys of `/Dests`, and the
    /// keys and the first item of the destination of the name tree.
    type OutputNames = (Vec<Vec<u8>>, Vec<(Vec<u8>, Object)>);

    fn names(output: &Output) -> OutputNames {
        let catalog = output.catalog();
        let dests = catalog
            .get(b"Dests")
            .map(|dests| {
                output
                    .deref(dests)
                    .as_dict()
                    .unwrap()
                    .iter()
                    .map(|(key, _)| key.clone())
                    .collect()
            })
            .unwrap_or_default();
        let tree = catalog
            .get(b"Names")
            .ok()
            .and_then(|names| output.deref(names).as_dict().unwrap().get(b"Dests").ok())
            .map(|tree| {
                let tree = output.deref(tree).as_dict().unwrap();
                let items = tree.get(b"Names").unwrap().as_array().unwrap();
                items
                    .chunks(2)
                    .map(|pair| {
                        let dest = output.deref(&pair[1]).as_array().unwrap();
                        (pair[0].as_str().unwrap().to_vec(), dest[0].clone())
                    })
                    .collect()
            })
            .unwrap_or_default();
        (dests, tree)
    }

    #[test]
    fn copies_named_destinations() {
        let data = named();
        let out = select(&data, &[1, 0]);
        let output = Output::new(&out);
        let (dests, tree) = names(&output);
        assert_eq!(dests, [b"intro".to_vec()]);
        let page = |index: usize| Object::Reference(output.pages[index]);
        assert_eq!(
            tree,
            [
                (b"chap".to_vec(), page(0)),
                (vec![0xFE, 0xFF, 0, b'A'], page(1)),
            ]
        );
        // The other name trees of the base document stay.
        let catalog_names = output.deref(output.catalog().get(b"Names").unwrap());
        assert!(catalog_names.as_dict().unwrap().has(b"JavaScript"));
        let annots = annotation_dicts(&output, 1);
        assert_eq!(annots.len(), 2);

        // Without page 1, `(chap)` is not copied, and the link to it goes.
        let out = select(&data, &[0]);
        let output = Output::new(&out);
        let (dests, tree) = names(&output);
        assert_eq!(dests, [b"intro".to_vec()]);
        assert_eq!(
            tree,
            [(
                vec![0xFE, 0xFF, 0, b'A'],
                Object::Reference(output.pages[0])
            )]
        );
        let annots = annotation_dicts(&output, 0);
        assert_eq!(annots.len(), 1);
        assert_eq!(subtype(&annots[0]), b"Widget");
        assert!(annots[0].has(b"A"));

        // Without page 0, the widget loses its action to `/intro`.
        let parts = [part(0, &[1]), part(0, &[])];
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        let (dests, tree) = names(&output);
        assert!(dests.is_empty());
        assert_eq!(
            tree,
            [(b"chap".to_vec(), Object::Reference(output.pages[0]))]
        );
    }

    #[test]
    fn renames_conflicting_names() {
        let data = named();
        let parts = [
            part(0, &[0, 1]),
            Part {
                separate: true,
                ..part(0, &[1, 0])
            },
        ];
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        assert!(!output.catalog().has(b"OpenAction"));
        let (dests, tree) = names(&output);
        assert_eq!(dests, [b"intro".to_vec(), b"intro_2".to_vec()]);
        let page = |index: usize| Object::Reference(output.pages[index]);
        assert_eq!(
            tree,
            [
                (b"chap".to_vec(), page(1)),
                (b"chap_2".to_vec(), page(2)),
                (vec![0xFE, 0xFF, 0, b'A'], page(0)),
                (vec![0xFE, 0xFF, 0, b'A', 0, b'_', 0, b'2'], page(3)),
            ]
        );
        // The links and actions of the separate part use the new names.
        let first = annotation_dicts(&output, 0);
        assert_eq!(first[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap");
        let second = annotation_dicts(&output, 3);
        assert_eq!(second[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap_2");
        let action = output
            .deref(second[1].get(b"A").unwrap())
            .as_dict()
            .unwrap();
        assert_eq!(action.get(b"D").unwrap().as_name().unwrap(), b"intro_2");

        // Another source with the same names: the later source renames.
        let other = named();
        let parts = [part(1, &[0, 1]), part(0, &[0, 1])];
        let out = merge(&[&data, &other], &parts, Some(1));
        let output = Output::new(&out);
        let (dests, _) = names(&output);
        assert_eq!(dests, [b"intro".to_vec(), b"intro_2".to_vec()]);
        // The base document (part 1, source 0) keeps its names.
        let base = annotation_dicts(&output, 2);
        assert_eq!(base[0].get(b"Dest").unwrap().as_str().unwrap(), b"chap");
        let inserted = annotation_dicts(&output, 0);
        assert_eq!(
            inserted[0].get(b"Dest").unwrap().as_str().unwrap(),
            b"chap_2"
        );
    }

    #[test]
    fn renames_the_names_of_many_separate_parts() {
        let data = named();
        let parts: Vec<Part> = (0..300)
            .map(|_| Part {
                separate: true,
                ..part(0, &[0])
            })
            .collect();
        let out = merge(&[&data], &parts, None);
        let output = Output::new(&out);
        let (dests, _) = names(&output);
        let mut expected = vec![b"intro".to_vec()];
        expected.extend((2..=300).map(|n| format!("intro_{n}").into_bytes()));
        expected.sort();
        assert_eq!(dests, expected);
    }

    #[test]
    fn is_deterministic() {
        let data = three_pages();
        let other = annotated();
        let parts = [part(0, &[2, 0]), part(1, &[0]), part(0, &[1])];
        let first = merge(&[&data, &other], &parts, Some(0));
        assert_eq!(merge(&[&data, &other], &parts, Some(0)), first);
        assert_eq!(merge(&[&data, &other], &parts, Some(-1)), first);
        let without = merge(&[&data, &other], &parts, None);
        assert_ne!(without, first);
        assert_eq!(merge(&[&data, &other], &parts, None), without);
    }
}
