//! Lossless, namespace-aware XML element tree (DOM) for OOXML parts.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use crate::ooxml::error::{Error, Result};
use crate::ooxml::ns::{self, Dialect, MC, XML};
use crate::ooxml::xml::reader::{
    NsDecl, QName, XmlAttribute, XmlDecl, XmlEvent, XmlReader, XmlReaderOptions,
};
use crate::ooxml::xml::writer::XmlWriter;

/// A lossless XML document preserving declaration, prolog/epilog nodes,
/// element hierarchy, attributes, namespaces, comments, and processing instructions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlDocument {
    /// Original XML declaration, if present.
    pub decl: Option<XmlDecl>,
    /// Comments and processing instructions preceding the root element.
    pub prolog: Vec<XmlNode>,
    /// Root element of the document.
    pub root: XmlElement,
    /// Comments and processing instructions following the root element.
    pub epilog: Vec<XmlNode>,
}

impl XmlDocument {
    /// Creates a new document with a standard UTF-8 standalone XML declaration.
    pub fn new(root: XmlElement) -> Self {
        Self {
            decl: Some(XmlDecl {
                version: "1.0".to_owned(),
                encoding: Some("UTF-8".to_owned()),
                standalone: Some(true),
            }),
            prolog: Vec::new(),
            root,
            epilog: Vec::new(),
        }
    }

    /// Parses an XML document from any `Read` source.
    pub fn parse<R: Read>(reader: R, max_depth: usize) -> Result<Self> {
        let mut xml = XmlReader::new(
            reader,
            XmlReaderOptions {
                max_depth,
                fragment: false,
            },
        )?;
        let mut decl = None;
        let mut prolog = Vec::new();
        let mut epilog = Vec::new();
        let mut root: Option<XmlElement> = None;
        let mut stack: Vec<XmlElement> = Vec::new();

        loop {
            match xml.next_event()? {
                XmlEvent::XmlDecl(d) => decl = Some(d),
                XmlEvent::StartElement(se) => {
                    stack.push(XmlElement {
                        name: se.name,
                        ns_decls: se.ns_decls,
                        attributes: se.attributes,
                        children: Vec::new(),
                    });
                }
                XmlEvent::EndElement(_) => {
                    let elem = stack
                        .pop()
                        .ok_or_else(|| Error::xml("unbalanced XML element stack"))?;
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::Element(elem));
                    } else {
                        root = Some(elem);
                    }
                }
                XmlEvent::Text(t) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::Text(t));
                    }
                }
                XmlEvent::CData(c) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::CData(c));
                    }
                }
                XmlEvent::Comment(c) => {
                    let node = XmlNode::Comment(c);
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_none() {
                        prolog.push(node);
                    } else {
                        epilog.push(node);
                    }
                }
                XmlEvent::ProcessingInstruction { target, data } => {
                    let node = XmlNode::ProcessingInstruction { target, data };
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_none() {
                        prolog.push(node);
                    } else {
                        epilog.push(node);
                    }
                }
                XmlEvent::Eof => break,
            }
        }

        let root = root.ok_or_else(|| Error::xml("XML document has no root element"))?;
        Ok(Self {
            decl,
            prolog,
            root,
            epilog,
        })
    }

    /// Parses an XML document from a byte slice using default nesting limits.
    pub fn parse_slice(bytes: &[u8]) -> Result<Self> {
        Self::parse(bytes, 256)
    }

    /// Detects whether this document uses Strict or Transitional OOXML namespaces.
    pub fn dialect(&self) -> Dialect {
        if let Some(uri) = self.root.name.namespace.as_deref()
            && let Some(d) = ns::dialect_of_uri(uri)
        {
            return d;
        }
        for decl in &self.root.ns_decls {
            if let Some(d) = ns::dialect_of_uri(&decl.uri) {
                return d;
            }
        }
        Dialect::Transitional
    }

    /// Writes the document as UTF-8 XML to `writer`.
    pub fn write_to<W: Write>(&self, writer: W) -> Result<()> {
        let mut w = XmlWriter::new(writer);
        if let Some(decl) = &self.decl {
            w.write_xml_decl(decl.standalone)?;
        }
        for node in &self.prolog {
            write_node(&mut w, node)?;
        }
        write_element(&mut w, &self.root)?;
        for node in &self.epilog {
            write_node(&mut w, node)?;
        }
        Ok(())
    }

    /// Serializes the document into UTF-8 bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out)?;
        Ok(out)
    }

    /// Serializes the document into a UTF-8 `String`.
    pub fn to_xml_string(&self) -> Result<String> {
        let bytes = self.to_bytes()?;
        String::from_utf8(bytes).map_err(|e| Error::xml(format!("UTF-8 serialization error: {e}")))
    }
}

/// A single XML element node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlElement {
    /// Resolved qualified name of the element.
    pub name: QName,
    /// Namespace declarations explicitly written on this element.
    pub ns_decls: Vec<NsDecl>,
    /// Non-namespace attributes in document order.
    pub attributes: Vec<XmlAttribute>,
    /// Ordered child nodes.
    pub children: Vec<XmlNode>,
}

impl XmlElement {
    /// Creates an empty element with the given qualified name.
    pub fn new(name: QName) -> Self {
        Self {
            name,
            ns_decls: Vec::new(),
            attributes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Parses a single namespace-well-formed XML element fragment using `inherited_ns`
    /// as the surrounding in-scope namespace bindings.
    pub fn parse_fragment(
        xml: &str,
        inherited_ns: &[(Option<String>, String)],
        max_depth: usize,
    ) -> Result<Self> {
        let mut reader = XmlReader::new(
            xml.as_bytes(),
            XmlReaderOptions {
                max_depth,
                fragment: true,
            },
        )?;
        reader.seed_namespaces(inherited_ns);

        let mut stack: Vec<XmlElement> = Vec::new();
        let mut result: Option<XmlElement> = None;

        loop {
            match reader.next_event()? {
                XmlEvent::StartElement(se) => {
                    if stack.is_empty() && result.is_some() {
                        return Err(Error::xml(
                            "XML fragment must contain exactly one root element",
                        ));
                    }
                    stack.push(XmlElement {
                        name: se.name,
                        ns_decls: se.ns_decls,
                        attributes: se.attributes,
                        children: Vec::new(),
                    });
                }
                XmlEvent::EndElement(_) => {
                    let elem = stack
                        .pop()
                        .ok_or_else(|| Error::xml("unbalanced XML fragment"))?;
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::Element(elem));
                    } else {
                        result = Some(elem);
                    }
                }
                XmlEvent::Text(t) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::Text(t));
                    } else if t
                        .bytes()
                        .any(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
                    {
                        return Err(Error::xml(
                            "XML fragment must not contain non-whitespace text outside its element",
                        ));
                    }
                }
                XmlEvent::CData(c) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::CData(c));
                    } else {
                        return Err(Error::xml("CDATA is not allowed outside fragment element"));
                    }
                }
                XmlEvent::Comment(c) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(XmlNode::Comment(c));
                    }
                }
                XmlEvent::ProcessingInstruction { target, data } => {
                    if let Some(parent) = stack.last_mut() {
                        parent
                            .children
                            .push(XmlNode::ProcessingInstruction { target, data });
                    }
                }
                XmlEvent::XmlDecl(_) => {
                    return Err(Error::xml(
                        "XML declaration is not allowed in an element fragment",
                    ));
                }
                XmlEvent::Eof => break,
            }
        }

        result.ok_or_else(|| Error::xml("XML fragment does not contain an element"))
    }

    /// Returns the value of an unprefixed attribute with local name `local`.
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name.namespace.is_none() && a.name.local == local)
            .map(|a| a.value.as_str())
    }

    /// Returns the value of a namespaced attribute matching `(expected_ns, local)`,
    /// matching both Strict and Transitional OOXML URIs.
    pub fn attr_ns(&self, expected_ns: &str, local: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name.matches(Some(expected_ns), local))
            .map(|a| a.value.as_str())
    }

    /// Sets or replaces an attribute matching `(name.namespace, name.local)`.
    pub fn set_attr(&mut self, name: QName, value: impl Into<String>) {
        let value = value.into();
        if let Some(existing) = self
            .attributes
            .iter_mut()
            .find(|a| a.name.matches(name.namespace.as_deref(), &name.local))
        {
            existing.value = value;
        } else {
            self.attributes.push(XmlAttribute { name, value });
        }
    }

    /// Removes an attribute matching `(namespace, local)` and returns its previous value.
    pub fn remove_attr(&mut self, namespace: Option<&str>, local: &str) -> Option<String> {
        let pos = self
            .attributes
            .iter()
            .position(|a| a.name.matches(namespace, local))?;
        Some(self.attributes.remove(pos).value)
    }

    /// Ensures this element declares `prefix -> uri` if it does not already declare that prefix.
    pub fn ensure_ns_decl(&mut self, prefix: Option<&str>, uri: &str) {
        if prefix == Some("xml") || prefix == Some("xmlns") {
            return;
        }
        if let Some(existing) = self
            .ns_decls
            .iter_mut()
            .find(|d| d.prefix.as_deref() == prefix)
        {
            existing.uri = uri.to_owned();
        } else {
            self.ns_decls.push(NsDecl {
                prefix: prefix.map(str::to_owned),
                uri: uri.to_owned(),
            });
        }
    }

    /// Returns the concatenated text and CDATA content of this element and all descendants.
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        for child in &self.children {
            match child {
                XmlNode::Text(t) | XmlNode::CData(t) => out.push_str(t),
                XmlNode::Element(el) => el.collect_text(out),
                XmlNode::Comment(_) | XmlNode::ProcessingInstruction { .. } => {}
            }
        }
    }

    /// Returns the concatenated direct text and CDATA children of this element.
    pub fn direct_text(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            if let XmlNode::Text(t) | XmlNode::CData(t) = child {
                out.push_str(t);
            }
        }
        out
    }

    /// Replaces all children of this element with a single text node (or clears if empty).
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.children.clear();
        if !text.is_empty() {
            self.children.push(XmlNode::Text(text));
        }
    }

    /// Iterates over all direct child elements.
    pub fn child_elements(&self) -> impl Iterator<Item = &XmlElement> {
        self.children.iter().filter_map(|n| match n {
            XmlNode::Element(el) => Some(el),
            _ => None,
        })
    }

    /// Mutably iterates over all direct child elements.
    pub fn child_elements_mut(&mut self) -> impl Iterator<Item = &mut XmlElement> {
        self.children.iter_mut().filter_map(|n| match n {
            XmlNode::Element(el) => Some(el),
            _ => None,
        })
    }

    /// Finds the first direct child element matching `(namespace, local)`.
    pub fn child(&self, namespace: Option<&str>, local: &str) -> Option<&XmlElement> {
        self.child_elements()
            .find(|el| el.name.matches(namespace, local))
    }

    /// Mutably finds the first direct child element matching `(namespace, local)`.
    pub fn child_mut(&mut self, namespace: Option<&str>, local: &str) -> Option<&mut XmlElement> {
        self.child_elements_mut()
            .find(|el| el.name.matches(namespace, local))
    }

    /// Finds all direct child elements matching `(namespace, local)`.
    pub fn children_named<'a>(
        &'a self,
        namespace: Option<&'a str>,
        local: &'a str,
    ) -> impl Iterator<Item = &'a XmlElement> {
        self.child_elements()
            .filter(move |el| el.name.matches(namespace, local))
    }

    /// Inserts `elem` as a child at the position dictated by `schema_order` (a sequence of
    /// local element names in schema sequence order).
    ///
    /// If `elem.name.local` appears in `schema_order`, it is inserted immediately before the
    /// first existing child element whose local name appears later in `schema_order`.
    /// Otherwise it is appended at the end.
    pub fn insert_child_ordered(&mut self, elem: XmlElement, schema_order: &[&str]) {
        let Some(target_rank) = schema_order.iter().position(|&n| n == elem.name.local) else {
            self.children.push(XmlNode::Element(elem));
            return;
        };

        let insert_idx = self.children.iter().position(|node| {
            if let XmlNode::Element(child) = node
                && let Some(rank) = schema_order.iter().position(|&n| n == child.name.local)
            {
                rank > target_rank
            } else {
                false
            }
        });

        match insert_idx {
            Some(idx) => self.children.insert(idx, XmlNode::Element(elem)),
            None => self.children.push(XmlNode::Element(elem)),
        }
    }

    /// Computes effective in-scope namespace bindings on this element by overlaying
    /// `self.ns_decls` onto `inherited_ns`.
    pub fn effective_namespaces(
        &self,
        inherited_ns: &[(Option<String>, String)],
    ) -> Vec<(Option<String>, String)> {
        let mut active = self.effective_namespaces_with_undeclared(inherited_ns);
        active.retain(|(p, u)| !(p.is_none() && u.is_empty()));
        active
    }

    /// Like [`Self::effective_namespaces`], but keeps an explicit `xmlns=""` binding so that
    /// callers can tell an undeclared default namespace from one that was never declared.
    pub(crate) fn effective_namespaces_with_undeclared(
        &self,
        inherited_ns: &[(Option<String>, String)],
    ) -> Vec<(Option<String>, String)> {
        let mut active = inherited_ns.to_vec();
        for decl in &self.ns_decls {
            if let Some(slot) = active.iter_mut().find(|(p, _)| p == &decl.prefix) {
                slot.1 = decl.uri.clone();
            } else {
                active.push((decl.prefix.clone(), decl.uri.clone()));
            }
        }
        active
    }

    /// Serializes this element as a self-contained XML string, injecting any inherited
    /// namespace declarations needed by this element or its descendants.
    pub fn to_self_contained_xml(
        &self,
        inherited_ns: &[(Option<String>, String)],
    ) -> Result<String> {
        let mut needed: BTreeMap<Option<String>, String> = BTreeMap::new();
        let mut scope = inherited_ns.to_vec();
        collect_needed_inherited_ns(self, &mut scope, &mut needed);

        // Remove declarations already written on `self`.
        for decl in &self.ns_decls {
            needed.remove(&decl.prefix);
        }

        let mut clone = self.clone();
        for (prefix, uri) in needed {
            clone.ns_decls.insert(0, NsDecl { prefix, uri });
        }

        // An unprefixed element without a namespace sits under an explicit `xmlns=""` in its
        // source. Keep that undeclaration so the fragment stays in no namespace when it is
        // parsed under a different default namespace.
        if self.name.namespace.is_none()
            && self.name.prefix.is_none()
            && !self.ns_decls.iter().any(|d| d.prefix.is_none())
            && inherited_ns
                .iter()
                .rev()
                .find(|(p, _)| p.is_none())
                .is_some_and(|(_, u)| u.is_empty())
        {
            clone.ns_decls.insert(
                0,
                NsDecl {
                    prefix: None,
                    uri: String::new(),
                },
            );
        }

        let mut buf = Vec::new();
        let mut writer = XmlWriter::new(&mut buf);
        write_element(&mut writer, &clone)?;
        String::from_utf8(buf).map_err(|e| Error::xml(format!("UTF-8 serialization error: {e}")))
    }

    /// Resolves direct child elements with ECMA-376 Part 3 Markup Compatibility (`mc:AlternateContent`).
    ///
    /// For each `mc:AlternateContent` child, selects the first `mc:Choice` whose `Requires`
    /// namespace prefixes all resolve to URIs contained in `supported_namespaces` (compared
    /// canonically across Strict/Transitional), or falls back to `mc:Fallback` if present.
    pub fn resolve_mce_children<'a>(
        &'a self,
        inherited_ns: &[(Option<String>, String)],
        supported_namespaces: &[&str],
    ) -> Vec<&'a XmlElement> {
        let scope = self.effective_namespaces(inherited_ns);
        let mut out = Vec::new();
        for child in self.child_elements() {
            if child.name.matches(Some(MC), "AlternateContent") {
                let alt_scope = child.effective_namespaces(&scope);
                let mut picked: Option<&XmlElement> = None;
                for branch in child.child_elements() {
                    if branch.name.matches(Some(MC), "Choice") {
                        let branch_scope = branch.effective_namespaces(&alt_scope);
                        let requires = branch.attr("Requires").unwrap_or("");
                        let all_supported = !requires.is_empty()
                            && requires.split_whitespace().all(|pref| {
                                branch_scope
                                    .iter()
                                    .rev()
                                    .find(|(p, _)| p.as_deref() == Some(pref))
                                    .is_some_and(|(_, uri)| {
                                        supported_namespaces
                                            .iter()
                                            .any(|&s| ns::ns_eq(Some(uri.as_str()), Some(s)))
                                    })
                            });
                        if all_supported {
                            picked = Some(branch);
                            break;
                        }
                    }
                }
                if picked.is_none() {
                    picked = child.child(Some(MC), "Fallback");
                }
                if let Some(branch) = picked {
                    out.extend(branch.child_elements());
                }
            } else {
                out.push(child);
            }
        }
        out
    }
}

/// A child node inside an [`XmlElement`] or document prolog/epilog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum XmlNode {
    /// Child element.
    Element(XmlElement),
    /// Text character data.
    Text(String),
    /// CDATA section.
    CData(String),
    /// Comment.
    Comment(String),
    /// Processing instruction.
    ProcessingInstruction {
        /// PI target name.
        target: String,
        /// Optional PI body.
        data: Option<String>,
    },
}

fn collect_needed_inherited_ns(
    elem: &XmlElement,
    scope: &mut Vec<(Option<String>, String)>,
    needed: &mut BTreeMap<Option<String>, String>,
) {
    let saved_len = scope.len();
    for decl in &elem.ns_decls {
        scope.push((decl.prefix.clone(), decl.uri.clone()));
    }

    // Element's own namespace/prefix.
    if let Some(uri) = &elem.name.namespace {
        let pref = elem.name.prefix.clone();
        if pref.as_deref() != Some("xml") && !is_declared_on_or_below(scope, saved_len, &pref) {
            needed.entry(pref).or_insert_with(|| uri.clone());
        }
    }

    // Attributes' namespaces/prefixes.
    for attr in &elem.attributes {
        if let Some(uri) = &attr.name.namespace {
            let pref = attr.name.prefix.clone();
            if pref.as_deref() != Some("xml")
                && uri != XML
                && !is_declared_on_or_below(scope, saved_len, &pref)
            {
                needed.entry(pref).or_insert_with(|| uri.clone());
            }
        }
    }

    // Recurse into children.
    for child in elem.child_elements() {
        collect_needed_inherited_ns_descendant(child, scope, saved_len, needed);
    }

    scope.truncate(saved_len);
}

fn collect_needed_inherited_ns_descendant(
    elem: &XmlElement,
    scope: &mut Vec<(Option<String>, String)>,
    root_saved_len: usize,
    needed: &mut BTreeMap<Option<String>, String>,
) {
    let saved_len = scope.len();
    for decl in &elem.ns_decls {
        scope.push((decl.prefix.clone(), decl.uri.clone()));
    }

    if let Some(uri) = &elem.name.namespace {
        let pref = elem.name.prefix.clone();
        if pref.as_deref() != Some("xml") && !is_declared_on_or_below(scope, root_saved_len, &pref)
        {
            needed.entry(pref).or_insert_with(|| uri.clone());
        }
    }

    for attr in &elem.attributes {
        if let Some(uri) = &attr.name.namespace {
            let pref = attr.name.prefix.clone();
            if pref.as_deref() != Some("xml")
                && uri != XML
                && !is_declared_on_or_below(scope, root_saved_len, &pref)
            {
                needed.entry(pref).or_insert_with(|| uri.clone());
            }
        }
    }

    for child in elem.child_elements() {
        collect_needed_inherited_ns_descendant(child, scope, root_saved_len, needed);
    }

    scope.truncate(saved_len);
}

fn is_declared_on_or_below(
    scope: &[(Option<String>, String)],
    since: usize,
    prefix: &Option<String>,
) -> bool {
    scope[since..].iter().any(|(p, _)| p == prefix)
}

fn write_element<W: Write>(w: &mut XmlWriter<W>, elem: &XmlElement) -> Result<()> {
    let lexical = elem.name.lexical_name();
    let mut start = w.start_element(&lexical)?;
    for decl in &elem.ns_decls {
        start.ns_decl(decl)?;
    }
    for attr in &elem.attributes {
        let attr_name = attr.name.lexical_name();
        start.attr(&attr_name, &attr.value)?;
    }
    if elem.children.is_empty() {
        start.finish_empty()?;
    } else {
        start.finish()?;
        for child in &elem.children {
            write_node(w, child)?;
        }
        w.end_element(&lexical)?;
    }
    Ok(())
}

fn write_node<W: Write>(w: &mut XmlWriter<W>, node: &XmlNode) -> Result<()> {
    match node {
        XmlNode::Element(el) => write_element(w, el),
        XmlNode::Text(t) => w.write_text(t),
        XmlNode::CData(c) => w.write_cdata(c),
        XmlNode::Comment(c) => w.write_comment(c),
        XmlNode::ProcessingInstruction { target, data } => w.write_pi(target, data.as_deref()),
    }
}
