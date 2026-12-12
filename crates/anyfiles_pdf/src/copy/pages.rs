//! Output page objects, annotation planning, catalog construction, and
//! balanced `/Pages` tree emission.

use lopdf::{Dictionary, Object, ObjectId};

use super::{Copier, DocumentData, Occurrence, PartPlan, analysis, forms, remove_key};
use crate::error::Result;
use crate::info::read_rotation;
use crate::rotate::{RotateMode, rotated};
use crate::tree::{Inheritable, get};

/// The number of kids of each `/Pages` node of the output page tree.
const PAGE_TREE_FANOUT: usize = 32;

impl<'s, 'a> Copier<'s, 'a> {
    /// Decides which annotations of a page an occurrence copies, and gives
    /// each its id.
    pub(super) fn plan_annotations(&mut self, occurrence: &mut Occurrence<'a>) -> Result<()> {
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

    /// Writes the page object of an occurrence and its annotations.
    pub(super) fn copy_page(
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
    pub(super) fn new_catalog(&mut self, root: ObjectId) {
        let mut catalog = Dictionary::new();
        catalog.set("Type", "Catalog");
        catalog.set("Pages", root);
        self.out
            .objects
            .insert(self.catalog, Object::Dictionary(catalog));
    }

    /// Writes the catalog of an output with a base document: a copy of the
    /// base catalog, and of its document information dictionary.
    pub(super) fn base_catalog(&mut self, root: ObjectId, unchanged: bool) -> Result<()> {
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
    pub(super) fn set_document_data(&mut self, data: DocumentData) {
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
    pub(super) fn page_tree(&mut self, root: ObjectId, pages: &[ObjectId]) -> Result<()> {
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
}
