//! Namespace-aware QName path query and mutation engine for OOXML elements.
//!
//! Supports slash-separated immediate-child QName segments with optional one-based `[n]`
//! index selectors, an optional final `@attr` attribute selector, `.` for the current
//! element, canonical OOXML prefixes (`s`, `r`, `c`, `a`, `xdr`, `x14`, `x14ac`, `x15`,
//! `asvg`, `mc`, `vt`, `cp`, etc.), in-scope document prefixes, and Clark notation
//! `{namespace}local`.

use crate::ooxml::error::{Error, ErrorReason, Result};
use crate::ooxml::ns::{self, Dialect, XML};
use crate::ooxml::xml::chars::is_valid_ncname;
use crate::ooxml::xml::reader::QName;
use crate::ooxml::xml::tree::{XmlElement, XmlNode};

/// A parsed QName specification inside a path segment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PathQName {
    /// Unprefixed local name.
    Unprefixed(String),
    /// Prefixed name (`prefix:local`).
    Prefixed {
        /// Namespace prefix.
        prefix: String,
        /// Local name.
        local: String,
    },
    /// Clark notation `{namespace_uri}local` (empty `{}` means no namespace).
    Clark {
        /// Namespace URI (`None` if `{}`).
        namespace: Option<String>,
        /// Local name.
        local: String,
    },
}

/// A single child-element step in an [`XmlPath`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathStep {
    /// Element name matcher.
    pub name: PathQName,
    /// Optional one-based occurrence index (`[1]`, `[2]`, ...).
    pub index: Option<usize>,
}

/// A parsed OOXML QName path relative to a selected element.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlPath {
    /// Ordered child-element steps (empty when targeting `.` or `@attr`).
    pub steps: Vec<PathStep>,
    /// Optional final attribute selector (`@name`).
    pub attr: Option<PathQName>,
}

/// Parses a QName path expression.
///
/// Examples:
/// - `"."`
/// - `"@val"`
/// - `"c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val"`
/// - `"c:chart/c:plotArea/c:barChart/c:ser[2]/c:idx/@val"`
/// - `"{http://schemas.openxmlformats.org/drawingml/2006/chart}chart/@r:id"`
pub fn parse_path(path: &str) -> Result<XmlPath> {
    if path.is_empty() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            "XML path must not be empty",
        ));
    }
    if path == "." {
        return Ok(XmlPath {
            steps: Vec::new(),
            attr: None,
        });
    }

    let segments = split_path_segments(path)?;
    let mut steps = Vec::new();
    let mut attr = None;

    for (i, seg) in segments.iter().enumerate() {
        let is_last = i + 1 == segments.len();
        if *seg == "." {
            if segments.len() == 1 {
                continue;
            }
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("'.' is only allowed as the entire XML path, got {path:?}"),
            ));
        }
        if let Some(attr_spec) = seg.strip_prefix('@') {
            if !is_last {
                return Err(Error::value(
                    Some(ErrorReason::InvalidPath),
                    format!("attribute selector {seg:?} must be the final segment in {path:?}"),
                ));
            }
            attr = Some(parse_path_qname(attr_spec)?);
            continue;
        }
        steps.push(parse_step(seg)?);
    }

    Ok(XmlPath { steps, attr })
}

/// Splits path on `/` while ignoring `/` inside `{...}` Clark namespace URIs.
fn split_path_segments(path: &str) -> Result<Vec<&str>> {
    let mut out = Vec::new();
    let mut in_braces = false;
    let mut start = 0usize;
    let bytes = path.as_bytes();

    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => {
                if in_braces {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPath),
                        format!("nested '{{' in XML path {path:?}"),
                    ));
                }
                in_braces = true;
            }
            b'}' => {
                if !in_braces {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPath),
                        format!("unmatched '}}' in XML path {path:?}"),
                    ));
                }
                in_braces = false;
            }
            b'/' if !in_braces => {
                let seg = &path[start..i];
                if seg.is_empty() {
                    return Err(Error::value(
                        Some(ErrorReason::InvalidPath),
                        format!("empty segment in XML path {path:?}"),
                    ));
                }
                out.push(seg);
                start = i + 1;
            }
            _ => {}
        }
    }
    if in_braces {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            format!("unterminated '{{' in XML path {path:?}"),
        ));
    }
    let last = &path[start..];
    if last.is_empty() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            format!("trailing '/' in XML path {path:?}"),
        ));
    }
    out.push(last);
    Ok(out)
}

fn parse_step(seg: &str) -> Result<PathStep> {
    // A Clark namespace URI may contain '[' (for example an IPv6 host), so only look for an
    // occurrence predicate after the closing '}' of the namespace.
    let name_start = if seg.starts_with('{') {
        seg.find('}').map_or(0, |end| end + 1)
    } else {
        0
    };
    if let Some(bracket) = seg[name_start..].rfind('[').map(|i| i + name_start) {
        if !seg.ends_with(']') {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("unterminated index predicate in segment {seg:?}"),
            ));
        }
        let idx_str = &seg[bracket + 1..seg.len() - 1];
        let idx: usize = idx_str.parse().map_err(|_| {
            Error::value(
                Some(ErrorReason::InvalidPath),
                format!("invalid index predicate [{idx_str}] in segment {seg:?}"),
            )
        })?;
        if idx == 0 {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("XML path predicates are one-based, got [0] in {seg:?}"),
            ));
        }
        let name = parse_path_qname(&seg[..bracket])?;
        Ok(PathStep {
            name,
            index: Some(idx),
        })
    } else {
        Ok(PathStep {
            name: parse_path_qname(seg)?,
            index: None,
        })
    }
}

fn parse_path_qname(spec: &str) -> Result<PathQName> {
    if spec.is_empty() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            "empty QName in XML path",
        ));
    }
    if let Some(rest) = spec.strip_prefix('{') {
        let Some(end) = rest.find('}') else {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("unterminated Clark namespace in {spec:?}"),
            ));
        };
        let uri = &rest[..end];
        let local = &rest[end + 1..];
        if !is_valid_ncname(local) {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("invalid local name {local:?} in Clark QName {spec:?}"),
            ));
        }
        return Ok(PathQName::Clark {
            namespace: (!uri.is_empty()).then(|| uri.to_owned()),
            local: local.to_owned(),
        });
    }
    if let Some((prefix, local)) = spec.split_once(':') {
        if !is_valid_ncname(prefix) || !is_valid_ncname(local) {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("invalid QName {spec:?} in XML path"),
            ));
        }
        return Ok(PathQName::Prefixed {
            prefix: prefix.to_owned(),
            local: local.to_owned(),
        });
    }
    if !is_valid_ncname(spec) {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            format!("invalid NCName {spec:?} in XML path"),
        ));
    }
    Ok(PathQName::Unprefixed(spec.to_owned()))
}

fn resolve_path_qname(
    spec: &PathQName,
    in_scope: &[(Option<String>, String)],
    dialect: Dialect,
    is_element: bool,
) -> Result<QName> {
    match spec {
        PathQName::Clark { namespace, local } => {
            let prefix = namespace.as_deref().and_then(|uri| {
                // Prefer existing in-scope prefix for this URI, else canonical prefix.
                in_scope
                    .iter()
                    .rev()
                    .find(|(p, u)| p.is_some() && ns::ns_eq(Some(u.as_str()), Some(uri)))
                    .and_then(|(p, _)| p.clone())
                    .or_else(|| ns::uri_to_prefix(uri).map(str::to_owned))
            });
            Ok(QName {
                namespace: namespace.clone(),
                prefix,
                local: local.clone(),
            })
        }
        PathQName::Prefixed { prefix, local } => {
            if prefix == "xml" {
                return Ok(QName {
                    namespace: Some(XML.to_owned()),
                    prefix: Some("xml".to_owned()),
                    local: local.clone(),
                });
            }
            if let Some((_, uri)) = in_scope
                .iter()
                .rev()
                .find(|(p, _)| p.as_deref() == Some(prefix.as_str()))
            {
                return Ok(QName {
                    namespace: Some(uri.clone()),
                    prefix: Some(prefix.clone()),
                    local: local.clone(),
                });
            }
            if let Some(uri) = ns::prefix_to_uri(prefix, dialect) {
                return Ok(QName {
                    namespace: Some(uri.to_owned()),
                    prefix: Some(prefix.clone()),
                    local: local.clone(),
                });
            }
            Err(Error::value(
                Some(ErrorReason::InvalidPath),
                format!("unknown namespace prefix {prefix:?} in XML path"),
            ))
        }
        PathQName::Unprefixed(local) => {
            if !is_element {
                return Ok(QName::local(local.clone()));
            }
            // For an unprefixed element step, use the active default namespace if present.
            let default_ns = in_scope
                .iter()
                .rev()
                .find(|(p, _)| p.is_none())
                .map(|(_, u)| u.clone())
                .filter(|u| !u.is_empty());
            Ok(QName {
                namespace: default_ns,
                prefix: None,
                local: local.clone(),
            })
        }
    }
}

/// Reads the attribute value or concatenated text content of the first node matching `path`.
///
/// Returns `Ok(None)` if no element or attribute matches.
pub fn read(
    root: &XmlElement,
    inherited_ns: &[(Option<String>, String)],
    path: &str,
    dialect: Dialect,
) -> Result<Option<String>> {
    let parsed = parse_path(path)?;
    let matches = find_elements(root, inherited_ns, &parsed.steps, dialect)?;
    let Some((elem, scope)) = matches.into_iter().next() else {
        return Ok(None);
    };
    if let Some(attr_spec) = &parsed.attr {
        // `scope` holds the bindings of the parent; the attribute lives on `elem`, which may
        // declare or rebind prefixes itself.
        let elem_scope = elem.effective_namespaces(&scope);
        let attr_qname = resolve_path_qname(attr_spec, &elem_scope, dialect, false)?;
        Ok(elem
            .attributes
            .iter()
            .find(|a| {
                a.name
                    .matches(attr_qname.namespace.as_deref(), &attr_qname.local)
            })
            .map(|a| a.value.clone()))
    } else {
        Ok(Some(elem.text_content()))
    }
}

/// Returns each matching element serialized as self-contained XML with all required
/// in-scope namespace declarations.
///
/// Rejects attribute paths (`@attr`), since `nodes` selects elements.
pub fn nodes(
    root: &XmlElement,
    inherited_ns: &[(Option<String>, String)],
    path: &str,
    dialect: Dialect,
) -> Result<Vec<String>> {
    let parsed = parse_path(path)?;
    if parsed.attr.is_some() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            "XML nodes() path must select elements, not an attribute",
        ));
    }
    let matches = find_elements(root, inherited_ns, &parsed.steps, dialect)?;
    let mut out = Vec::with_capacity(matches.len());
    for (elem, parent_scope) in matches {
        out.push(elem.to_self_contained_xml(&parent_scope)?);
    }
    Ok(out)
}

/// Sets a scalar attribute value or element text at `path`, creating missing singleton
/// ancestors when `value` is `Some(_)`, or removing the attribute/element when `None`.
pub fn set(
    root: &mut XmlElement,
    inherited_ns: &[(Option<String>, String)],
    path: &str,
    value: Option<&str>,
    dialect: Dialect,
) -> Result<()> {
    let parsed = parse_path(path)?;

    if value.is_none() {
        // Deletion mode: do not create ancestors.
        if parsed.steps.is_empty() {
            if let Some(attr_spec) = &parsed.attr {
                let scope = root.effective_namespaces(inherited_ns);
                let attr_qname = resolve_path_qname(attr_spec, &scope, dialect, false)?;
                root.remove_attr(attr_qname.namespace.as_deref(), &attr_qname.local);
                return Ok(());
            }
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                "cannot remove the root element itself via set('.', null)",
            ));
        }

        if let Some(attr_spec) = &parsed.attr {
            if let Some((target, scope)) =
                find_element_mut(root, inherited_ns, &parsed.steps, dialect)?
            {
                let attr_qname = resolve_path_qname(attr_spec, &scope, dialect, false)?;
                target.remove_attr(attr_qname.namespace.as_deref(), &attr_qname.local);
            }
            return Ok(());
        }

        // Remove matched element from its parent.
        let (parent_steps, last_step) = parsed.steps.split_at(parsed.steps.len() - 1);
        if let Some((parent, scope)) = find_element_mut(root, inherited_ns, parent_steps, dialect)?
        {
            let target_qname = resolve_path_qname(&last_step[0].name, &scope, dialect, true)?;
            remove_matching_child(parent, &target_qname, last_step[0].index);
        }
        return Ok(());
    }

    let val = value.expect("checked Some");
    let (target, scope) = ensure_element_mut(root, inherited_ns, &parsed.steps, dialect)?;
    if let Some(attr_spec) = &parsed.attr {
        let mut attr_qname = resolve_path_qname(attr_spec, &scope, dialect, false)?;
        ensure_attr_ns_declared(target, &scope, &mut attr_qname);
        target.set_attr(attr_qname, val);
    } else {
        target.set_text(val);
    }
    Ok(())
}

/// Parses and validates a single namespace-well-formed XML element and appends it to the
/// element selected by `parent_path`.
pub fn append(
    root: &mut XmlElement,
    inherited_ns: &[(Option<String>, String)],
    parent_path: &str,
    xml: &str,
    dialect: Dialect,
    schema_order: Option<&[&str]>,
) -> Result<()> {
    let parsed = parse_path(parent_path)?;
    if parsed.attr.is_some() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            "append() parent path must select an element, not an attribute",
        ));
    }

    let Some((parent, scope)) = find_element_mut(root, inherited_ns, &parsed.steps, dialect)?
    else {
        return Err(Error::lookup(
            Some(ErrorReason::InvalidPath),
            format!("parent element not found for XML path {parent_path:?}"),
        ));
    };

    let mut seed = scope.clone();
    seed_canonical_namespaces(&mut seed, dialect);

    let mut elem = XmlElement::parse_fragment(xml, &seed, 256)?;
    // Ensure any canonical prefixes used in the fragment that weren't actually declared on
    // `parent` or its ancestors are explicitly declared on the inserted element so the
    // resulting document stays 100% namespace-well-formed!
    declare_missing_prefixes(&mut elem, &scope);

    if let Some(order) = schema_order {
        parent.insert_child_ordered(elem, order);
    } else {
        parent.children.push(XmlNode::Element(elem));
    }
    Ok(())
}

/// Replaces the element selected by `path` with `xml` (or removes it when `xml` is `None`).
pub fn replace(
    root: &mut XmlElement,
    inherited_ns: &[(Option<String>, String)],
    path: &str,
    xml: Option<&str>,
    dialect: Dialect,
) -> Result<()> {
    let parsed = parse_path(path)?;
    if parsed.attr.is_some() {
        return Err(Error::value(
            Some(ErrorReason::InvalidPath),
            "replace() path must select an element, not an attribute",
        ));
    }

    if parsed.steps.is_empty() {
        let Some(fragment) = xml else {
            return Err(Error::value(
                Some(ErrorReason::InvalidPath),
                "cannot remove the root element via replace('.', null)",
            ));
        };
        let scope = root.effective_namespaces(inherited_ns);
        let mut replacement = XmlElement::parse_fragment(fragment, &scope, 256)?;
        declare_missing_prefixes(&mut replacement, inherited_ns);
        *root = replacement;
        return Ok(());
    }

    let (parent_steps, last_step) = parsed.steps.split_at(parsed.steps.len() - 1);
    let Some((parent, scope)) = find_element_mut(root, inherited_ns, parent_steps, dialect)? else {
        if xml.is_none() {
            return Ok(());
        }
        return Err(Error::lookup(
            Some(ErrorReason::InvalidPath),
            format!("target element not found for XML path {path:?}"),
        ));
    };

    let target_qname = resolve_path_qname(&last_step[0].name, &scope, dialect, true)?;
    let Some(child_pos) = find_child_index(parent, &target_qname, last_step[0].index) else {
        if xml.is_none() {
            return Ok(());
        }
        return Err(Error::lookup(
            Some(ErrorReason::InvalidPath),
            format!("target element not found for XML path {path:?}"),
        ));
    };

    match xml {
        None => {
            parent.children.remove(child_pos);
        }
        Some(fragment) => {
            let mut seed = scope.clone();
            seed_canonical_namespaces(&mut seed, dialect);
            let mut replacement = XmlElement::parse_fragment(fragment, &seed, 256)?;
            declare_missing_prefixes(&mut replacement, &scope);
            parent.children[child_pos] = XmlNode::Element(replacement);
        }
    }
    Ok(())
}

type NsScope = Vec<(Option<String>, String)>;

fn seed_canonical_namespaces(seed: &mut NsScope, dialect: Dialect) {
    for canonical_pref in [
        "s", "r", "c", "a", "xdr", "cdr", "w", "p", "ep", "op", "vt", "cp", "dc", "dcterms",
        "dcmitype", "xsi", "mc", "x14", "x14ac", "x15", "x16r2", "xm", "xr", "xr2", "xr3", "xda",
        "xlrd", "xlrd2", "asvg", "a14", "c14", "v", "o", "x",
    ] {
        if !seed
            .iter()
            .any(|(p, _)| p.as_deref() == Some(canonical_pref))
            && let Some(uri) = ns::prefix_to_uri(canonical_pref, dialect)
        {
            seed.push((Some(canonical_pref.to_owned()), uri.to_owned()));
        }
    }
}

/// Finds all matching elements along `steps`, returning each element paired with the
/// in-scope namespace bindings of its parent (or `inherited_ns` for the root).
fn find_elements<'a>(
    root: &'a XmlElement,
    inherited_ns: &[(Option<String>, String)],
    steps: &[PathStep],
    dialect: Dialect,
) -> Result<Vec<(&'a XmlElement, NsScope)>> {
    let mut current: Vec<(&'a XmlElement, NsScope)> = vec![(root, inherited_ns.to_vec())];

    for step in steps {
        let mut next = Vec::new();
        for (elem, parent_scope) in current {
            // Keep an explicit `xmlns=""` in the scope so that `nodes` can preserve it.
            let elem_scope = elem.effective_namespaces_with_undeclared(&parent_scope);
            let target_qname = resolve_path_qname(&step.name, &elem_scope, dialect, true)?;
            let mut occurrence = 0usize;
            for child in elem.child_elements() {
                if child
                    .name
                    .matches(target_qname.namespace.as_deref(), &target_qname.local)
                {
                    occurrence += 1;
                    if step.index.is_none_or(|wanted| wanted == occurrence) {
                        next.push((child, elem_scope.clone()));
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }

    Ok(current)
}

fn find_child_index(parent: &XmlElement, target: &QName, index: Option<usize>) -> Option<usize> {
    let wanted = index.unwrap_or(1);
    let mut seen = 0usize;
    for (i, node) in parent.children.iter().enumerate() {
        if let XmlNode::Element(child) = node
            && child
                .name
                .matches(target.namespace.as_deref(), &target.local)
        {
            seen += 1;
            if seen == wanted {
                return Some(i);
            }
        }
    }
    None
}

fn remove_matching_child(parent: &mut XmlElement, target: &QName, index: Option<usize>) {
    if let Some(wanted) = index {
        if let Some(pos) = find_child_index(parent, target, Some(wanted)) {
            parent.children.remove(pos);
        }
    } else {
        parent.children.retain(|node| {
            !matches!(
                node,
                XmlNode::Element(child)
                    if child.name.matches(target.namespace.as_deref(), &target.local)
            )
        });
    }
}

fn find_element_mut<'a>(
    root: &'a mut XmlElement,
    inherited_ns: &[(Option<String>, String)],
    steps: &[PathStep],
    dialect: Dialect,
) -> Result<Option<(&'a mut XmlElement, NsScope)>> {
    let mut elem = root;
    let mut scope = elem.effective_namespaces(inherited_ns);

    for step in steps {
        let target_qname = resolve_path_qname(&step.name, &scope, dialect, true)?;
        let Some(pos) = find_child_index(elem, &target_qname, step.index) else {
            return Ok(None);
        };
        let XmlNode::Element(child) = &mut elem.children[pos] else {
            unreachable!("checked element index");
        };
        scope = child.effective_namespaces(&scope);
        elem = child;
    }

    Ok(Some((elem, scope)))
}

fn ensure_element_mut<'a>(
    root: &'a mut XmlElement,
    inherited_ns: &[(Option<String>, String)],
    steps: &[PathStep],
    dialect: Dialect,
) -> Result<(&'a mut XmlElement, NsScope)> {
    let mut elem = root;
    let mut scope = elem.effective_namespaces(inherited_ns);

    for step in steps {
        let mut target_qname = resolve_path_qname(&step.name, &scope, dialect, true)?;
        let pos = if let Some(existing) = find_child_index(elem, &target_qname, step.index) {
            existing
        } else {
            if let Some(idx) = step.index
                && idx > 1
            {
                return Err(Error::lookup(
                    Some(ErrorReason::InvalidPath),
                    format!(
                        "cannot auto-create indexed element [{}] when preceding siblings do not exist",
                        idx
                    ),
                ));
            }
            // If target_qname's namespace matches the active default namespace, prefer
            // writing it unprefixed (cleaner SpreadsheetML output), unless the step explicitly
            // chose a prefix that is already declared in scope.
            let mut new_elem = XmlElement::new(target_qname.clone());
            if let Some(uri) = &target_qname.namespace {
                let default_matches = scope
                    .iter()
                    .rev()
                    .find(|(p, _)| p.is_none())
                    .is_some_and(|(_, u)| ns::ns_eq(Some(u.as_str()), Some(uri.as_str())));
                if let Some(pref) = &target_qname.prefix {
                    let pref_bound = scope.iter().rev().any(|(p, u)| {
                        p.as_deref() == Some(pref.as_str())
                            && ns::ns_eq(Some(u.as_str()), Some(uri.as_str()))
                    });
                    if !pref_bound {
                        if default_matches {
                            target_qname.prefix = None;
                            new_elem.name.prefix = None;
                        } else {
                            new_elem.ensure_ns_decl(Some(pref), uri);
                        }
                    }
                } else if !default_matches {
                    new_elem.ensure_ns_decl(None, uri);
                }
            }
            elem.children.push(XmlNode::Element(new_elem));
            elem.children.len() - 1
        };

        let XmlNode::Element(child) = &mut elem.children[pos] else {
            unreachable!("checked element index");
        };
        scope = child.effective_namespaces(&scope);
        elem = child;
    }

    Ok((elem, scope))
}

fn ensure_attr_ns_declared(
    elem: &mut XmlElement,
    scope: &[(Option<String>, String)],
    attr_qname: &mut QName,
) {
    let Some(uri) = attr_qname.namespace.as_deref() else {
        return;
    };
    if uri == XML {
        attr_qname.prefix = Some("xml".to_owned());
        return;
    }
    // Reuse a prefix that is already bound to this URI.
    let bound_to_uri = |pref: &str| {
        scope
            .iter()
            .rev()
            .find(|(p, _)| p.as_deref() == Some(pref))
            .is_some_and(|(_, u)| ns::ns_eq(Some(u.as_str()), Some(uri)))
    };
    if let Some(pref) = attr_qname.prefix.as_deref()
        && bound_to_uri(pref)
    {
        return;
    }
    // Attribute with a namespace must have a prefix in XML 1.0!
    let existing_pref = attr_qname.prefix.is_none().then(|| {
        scope
            .iter()
            .rev()
            .find(|(p, u)| p.is_some() && ns::ns_eq(Some(u.as_str()), Some(uri)))
            .and_then(|(p, _)| p.clone())
    });
    if let Some(Some(p)) = existing_pref {
        attr_qname.prefix = Some(p);
        return;
    }
    // Declaring a prefix that is already in scope for another URI would rebind it for
    // every descendant that inherits it, so fall back to a prefix that is still free.
    let preferred = attr_qname
        .prefix
        .clone()
        .or_else(|| ns::uri_to_prefix(uri).map(str::to_owned))
        .unwrap_or_else(|| "ns0".to_owned());
    let in_use = |pref: &str| scope.iter().any(|(p, _)| p.as_deref() == Some(pref));
    let prefix = if in_use(&preferred) {
        (0usize..)
            .map(|n| format!("ns{n}"))
            .find(|candidate| !in_use(candidate))
            .expect("an unbounded range yields a free prefix")
    } else {
        preferred
    };
    elem.ensure_ns_decl(Some(&prefix), uri);
    attr_qname.prefix = Some(prefix);
}

fn declare_missing_prefixes(elem: &mut XmlElement, parent_scope: &[(Option<String>, String)]) {
    let mut missing: Vec<(Option<String>, String)> = Vec::new();
    let mut scope = parent_scope.to_vec();
    find_undeclared_in_subtree(elem, &mut scope, &mut missing);
    for (pref, uri) in missing {
        elem.ensure_ns_decl(pref.as_deref(), &uri);
    }
}

fn find_undeclared_in_subtree(
    elem: &XmlElement,
    scope: &mut Vec<(Option<String>, String)>,
    missing: &mut Vec<(Option<String>, String)>,
) {
    let saved = scope.len();
    for d in &elem.ns_decls {
        scope.push((d.prefix.clone(), d.uri.clone()));
    }

    if let Some(uri) = &elem.name.namespace {
        let pref = elem.name.prefix.clone();
        if pref.as_deref() != Some("xml")
            && !scope
                .iter()
                .rev()
                .find(|(p, _)| p == &pref)
                .is_some_and(|(_, u)| u == uri)
            && !missing.iter().any(|(p, _)| p == &pref)
        {
            missing.push((pref, uri.clone()));
        }
    }

    for attr in &elem.attributes {
        if let Some(uri) = &attr.name.namespace
            && uri != XML
        {
            let pref = attr.name.prefix.clone();
            if pref.as_deref() != Some("xml")
                && !scope
                    .iter()
                    .rev()
                    .find(|(p, _)| p == &pref)
                    .is_some_and(|(_, u)| u == uri)
                && !missing.iter().any(|(p, _)| p == &pref)
            {
                missing.push((pref, uri.clone()));
            }
        }
    }

    for child in elem.child_elements() {
        find_undeclared_in_subtree(child, scope, missing);
    }
    scope.truncate(saved);
}
