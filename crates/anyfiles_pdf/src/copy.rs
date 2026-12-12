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
mod pages;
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
use crate::merge::FormFields;
use crate::rotate::RotateMode;
use crate::tree::PageRef;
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
mod tests;
