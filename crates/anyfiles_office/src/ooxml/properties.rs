//! OOXML document properties: Core (`docProps/core.xml`), Extended (`docProps/app.xml`),
//! and Custom (`docProps/custom.xml`).

use std::io::{Read, Write};

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};

use crate::ooxml::error::{Error, Result};
use crate::ooxml::ns::{
    self, CORE_PROPERTIES, CUSTOM_PROPERTIES, DC, DCMITYPE, DCTERMS, DOC_PROPS_VTYPES, Dialect,
    EXTENDED_PROPERTIES, XSI,
};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode, XmlWriter};

/// Standard FMTID GUID for user-defined custom properties (ECMA-376 Part 1 §22.3.2.2).
pub const CUSTOM_PROPERTY_FMTID: &str = "{D5CDD505-2E9C-101B-9397-08002B2CF9AE}";

/// OPC Core Properties (`docProps/core.xml`, ECMA-376 Part 2 §11).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CoreProperties {
    /// Document title (`dc:title`).
    pub title: Option<String>,
    /// Document subject (`dc:subject`).
    pub subject: Option<String>,
    /// Document creator (`dc:creator`).
    pub creator: Option<String>,
    /// Last modifier (`cp:lastModifiedBy`).
    pub last_modified_by: Option<String>,
    /// Document description (`dc:description`).
    pub description: Option<String>,
    /// Keywords (`cp:keywords`).
    pub keywords: Option<String>,
    /// Category (`cp:category`).
    pub category: Option<String>,
    /// Content status (`cp:contentStatus`).
    pub status: Option<String>,
    /// Identifier (`dc:identifier`).
    pub identifier: Option<String>,
    /// Language (`dc:language`).
    pub language: Option<String>,
    /// Revision (`cp:revision`).
    pub revision: Option<String>,
    /// Version (`cp:version`).
    pub version: Option<String>,
    /// Creation timestamp (`dcterms:created`).
    pub created: Option<DateTime<Utc>>,
    /// Modification timestamp (`dcterms:modified`).
    pub modified: Option<DateTime<Utc>>,
    /// Last printed timestamp (`cp:lastPrinted`).
    pub last_printed: Option<DateTime<Utc>>,
}

impl CoreProperties {
    /// Returns `true` if every property field is `None`.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// Parses `docProps/core.xml` from `reader`.
    pub fn parse<R: Read>(reader: R, max_depth: usize) -> Result<Self> {
        let doc = XmlDocument::parse(reader, max_depth)?;
        if !doc
            .root
            .name
            .matches(Some(CORE_PROPERTIES), "coreProperties")
        {
            return Err(Error::xml(format!(
                "unexpected root element <{}> in core properties",
                doc.root.name.lexical_name()
            )));
        }

        let mut props = Self::default();
        for child in doc.root.child_elements() {
            let text = child.text_content();
            let ns_uri = child.name.namespace.as_deref();
            match (ns_uri, child.name.local.as_str()) {
                (Some(DC), "title") => props.title = Some(text),
                (Some(DC), "subject") => props.subject = Some(text),
                (Some(DC), "creator") => props.creator = Some(text),
                (Some(DC), "description") => props.description = Some(text),
                (Some(DC), "identifier") => props.identifier = Some(text),
                (Some(DC), "language") => props.language = Some(text),
                (Some(CORE_PROPERTIES), "lastModifiedBy") => props.last_modified_by = Some(text),
                (Some(CORE_PROPERTIES), "keywords") => props.keywords = Some(text),
                (Some(CORE_PROPERTIES), "category") => props.category = Some(text),
                (Some(CORE_PROPERTIES), "contentStatus") => props.status = Some(text),
                (Some(CORE_PROPERTIES), "revision") => props.revision = Some(text),
                (Some(CORE_PROPERTIES), "version") => props.version = Some(text),
                (Some(DCTERMS), "created") => props.created = parse_w3cdtf_opt(&text)?,
                (Some(DCTERMS), "modified") => props.modified = parse_w3cdtf_opt(&text)?,
                (Some(CORE_PROPERTIES), "lastPrinted") => {
                    props.last_printed = parse_w3cdtf_opt(&text)?;
                }
                _ => {}
            }
        }
        Ok(props)
    }

    /// Writes `docProps/core.xml` to `writer`.
    pub fn write_to<W: Write>(&self, writer: W) -> Result<()> {
        let mut w = XmlWriter::new(writer);
        w.write_xml_decl(Some(true))?;
        let mut root = w.start_element("cp:coreProperties")?;
        root.ns(Some("cp"), CORE_PROPERTIES)?;
        root.ns(Some("dc"), DC)?;
        root.ns(Some("dcterms"), DCTERMS)?;
        root.ns(Some("dcmitype"), DCMITYPE)?;
        root.ns(Some("xsi"), XSI)?;
        root.finish()?;

        write_opt_text_elem(&mut w, "dc:title", self.title.as_deref())?;
        write_opt_text_elem(&mut w, "dc:subject", self.subject.as_deref())?;
        write_opt_text_elem(&mut w, "dc:creator", self.creator.as_deref())?;
        write_opt_text_elem(&mut w, "cp:keywords", self.keywords.as_deref())?;
        write_opt_text_elem(&mut w, "dc:description", self.description.as_deref())?;
        write_opt_text_elem(
            &mut w,
            "cp:lastModifiedBy",
            self.last_modified_by.as_deref(),
        )?;
        write_opt_text_elem(&mut w, "cp:revision", self.revision.as_deref())?;
        if let Some(dt) = self.last_printed {
            write_opt_text_elem(&mut w, "cp:lastPrinted", Some(&format_w3cdtf(dt)))?;
        }
        if let Some(dt) = self.created {
            let mut el = w.start_element("dcterms:created")?;
            el.attr("xsi:type", "dcterms:W3CDTF")?;
            el.finish()?;
            w.write_text(&format_w3cdtf(dt))?;
            w.end_element("dcterms:created")?;
        }
        if let Some(dt) = self.modified {
            let mut el = w.start_element("dcterms:modified")?;
            el.attr("xsi:type", "dcterms:W3CDTF")?;
            el.finish()?;
            w.write_text(&format_w3cdtf(dt))?;
            w.end_element("dcterms:modified")?;
        }
        write_opt_text_elem(&mut w, "cp:category", self.category.as_deref())?;
        write_opt_text_elem(&mut w, "cp:contentStatus", self.status.as_deref())?;
        write_opt_text_elem(&mut w, "dc:identifier", self.identifier.as_deref())?;
        write_opt_text_elem(&mut w, "dc:language", self.language.as_deref())?;
        write_opt_text_elem(&mut w, "cp:version", self.version.as_deref())?;

        w.end_element("cp:coreProperties")?;
        Ok(())
    }

    /// Serializes `docProps/core.xml` to UTF-8 bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out)?;
        Ok(out)
    }
}

/// OOXML Extended (Application) Properties (`docProps/app.xml`, ECMA-376 Part 1 §22.2).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExtendedProperties {
    /// Application name (`Application`).
    pub application: Option<String>,
    /// Application version (`AppVersion`).
    pub app_version: Option<String>,
    /// Company (`Company`).
    pub company: Option<String>,
    /// Manager (`Manager`).
    pub manager: Option<String>,
    /// Shared document flag (`SharedDoc`).
    pub shared_doc: Option<bool>,
    /// Links up-to-date flag (`LinksUpToDate`).
    pub links_up_to_date: Option<bool>,
    /// Hyperlinks changed flag (`HyperlinksChanged`).
    pub hyperlinks_changed: Option<bool>,
    /// Scale crop flag (`ScaleCrop`).
    pub scale_crop: Option<bool>,
    /// Document security bitmask (`DocSecurity`).
    pub doc_security: Option<i32>,
}

impl ExtendedProperties {
    /// Returns `true` if every property field is `None`.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// Parses `docProps/app.xml` from `reader` (supporting both Strict and Transitional URIs).
    pub fn parse<R: Read>(reader: R, max_depth: usize) -> Result<Self> {
        let doc = XmlDocument::parse(reader, max_depth)?;
        if !doc
            .root
            .name
            .matches(Some(EXTENDED_PROPERTIES), "Properties")
        {
            return Err(Error::xml(format!(
                "unexpected root element <{}> in extended properties",
                doc.root.name.lexical_name()
            )));
        }

        let mut props = Self::default();
        for child in doc.root.child_elements() {
            if !ns::ns_eq(child.name.namespace.as_deref(), Some(EXTENDED_PROPERTIES)) {
                continue;
            }
            let text = child.text_content();
            match child.name.local.as_str() {
                "Application" => props.application = Some(text),
                "AppVersion" => props.app_version = Some(text),
                "Company" => props.company = Some(text),
                "Manager" => props.manager = Some(text),
                "SharedDoc" => props.shared_doc = parse_xml_bool_opt(&text)?,
                "LinksUpToDate" => props.links_up_to_date = parse_xml_bool_opt(&text)?,
                "HyperlinksChanged" => props.hyperlinks_changed = parse_xml_bool_opt(&text)?,
                "ScaleCrop" => props.scale_crop = parse_xml_bool_opt(&text)?,
                "DocSecurity" => {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        props.doc_security = Some(trimmed.parse::<i32>().map_err(|_| {
                            Error::xml(format!("invalid DocSecurity integer {trimmed:?}"))
                        })?);
                    }
                }
                _ => {}
            }
        }
        Ok(props)
    }

    /// Writes `docProps/app.xml` in the requested [`Dialect`].
    pub fn write_to<W: Write>(&self, writer: W, dialect: Dialect) -> Result<()> {
        let ep_ns = ns::uri_for_dialect(EXTENDED_PROPERTIES, dialect);
        let vt_ns = ns::uri_for_dialect(DOC_PROPS_VTYPES, dialect);

        let mut w = XmlWriter::new(writer);
        w.write_xml_decl(Some(true))?;
        let mut root = w.start_element("Properties")?;
        root.ns(None, ep_ns)?;
        root.ns(Some("vt"), vt_ns)?;
        root.finish()?;

        write_opt_text_elem(&mut w, "Application", self.application.as_deref())?;
        if let Some(sec) = self.doc_security {
            write_opt_text_elem(&mut w, "DocSecurity", Some(&sec.to_string()))?;
        }
        write_opt_bool_elem(&mut w, "ScaleCrop", self.scale_crop)?;
        write_opt_text_elem(&mut w, "Manager", self.manager.as_deref())?;
        write_opt_text_elem(&mut w, "Company", self.company.as_deref())?;
        write_opt_bool_elem(&mut w, "LinksUpToDate", self.links_up_to_date)?;
        write_opt_bool_elem(&mut w, "SharedDoc", self.shared_doc)?;
        write_opt_bool_elem(&mut w, "HyperlinksChanged", self.hyperlinks_changed)?;
        write_opt_text_elem(&mut w, "AppVersion", self.app_version.as_deref())?;

        w.end_element("Properties")?;
        Ok(())
    }

    /// Serializes `docProps/app.xml` to UTF-8 bytes.
    pub fn to_bytes(&self, dialect: Dialect) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out, dialect)?;
        Ok(out)
    }
}

/// Typed value of an OOXML custom property (`docProps/custom.xml`, `vt:*`).
#[derive(Clone, Debug, PartialEq)]
pub enum CustomPropertyValue {
    /// String (`vt:lpwstr`).
    String(String),
    /// Signed 32-bit integer (`vt:i4`).
    I4(i32),
    /// IEEE 754 binary64 floating-point number (`vt:r8`).
    R8(f64),
    /// Boolean (`vt:bool`).
    Bool(bool),
    /// UTC timestamp (`vt:filetime`).
    DateTime(DateTime<Utc>),
    /// Preserved unmodeled `vt:*` XML element for lossless round-tripping.
    Raw(XmlElement),
}

/// A single `<property>` entry in `docProps/custom.xml` (ECMA-376 Part 1 §22.3).
#[derive(Clone, Debug, PartialEq)]
pub struct CustomProperty {
    /// Property name (`name` attribute).
    pub name: String,
    /// Format ID GUID (`fmtid` attribute; defaults to [`CUSTOM_PROPERTY_FMTID`]).
    pub fmtid: String,
    /// Property ID (`pid` attribute; >= 2).
    pub pid: u32,
    /// Optional bookmark / defined-name link target (`linkTarget` attribute).
    pub link_target: Option<String>,
    /// Typed value (or cached value when `link_target` is set).
    pub value: CustomPropertyValue,
}

/// Collection of OOXML Custom Properties (`docProps/custom.xml`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomProperties {
    /// Ordered custom property definitions.
    pub properties: Vec<CustomProperty>,
}

impl CustomProperties {
    /// Creates an empty custom properties collection.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if no custom properties are defined.
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty()
    }

    /// Looks up a custom property by name.
    pub fn get(&self, name: &str) -> Option<&CustomProperty> {
        self.properties.iter().find(|p| p.name == name)
    }

    /// Inserts or replaces a custom property by name, assigning a valid `pid >= 2`.
    pub fn set(
        &mut self,
        name: impl Into<String>,
        value: CustomPropertyValue,
        link_target: Option<String>,
    ) {
        let name = name.into();
        if let Some(existing) = self.properties.iter_mut().find(|p| p.name == name) {
            existing.value = value;
            existing.link_target = link_target;
        } else {
            let next_pid = self
                .properties
                .iter()
                .map(|p| p.pid)
                .max()
                .unwrap_or(1)
                .max(1)
                .saturating_add(1);
            self.properties.push(CustomProperty {
                name,
                fmtid: CUSTOM_PROPERTY_FMTID.to_owned(),
                pid: next_pid,
                link_target,
                value,
            });
        }
    }

    /// Removes a custom property by name and returns it if present.
    pub fn remove(&mut self, name: &str) -> Option<CustomProperty> {
        let pos = self.properties.iter().position(|p| p.name == name)?;
        Some(self.properties.remove(pos))
    }

    /// Parses `docProps/custom.xml` from `reader` (Strict or Transitional).
    pub fn parse<R: Read>(reader: R, max_depth: usize) -> Result<Self> {
        let doc = XmlDocument::parse(reader, max_depth)?;
        if !doc.root.name.matches(Some(CUSTOM_PROPERTIES), "Properties") {
            return Err(Error::xml(format!(
                "unexpected root element <{}> in custom properties",
                doc.root.name.lexical_name()
            )));
        }

        let mut props = Self::new();
        for child in doc.root.child_elements() {
            if !child.name.matches(Some(CUSTOM_PROPERTIES), "property") {
                continue;
            }
            let name = child
                .attr("name")
                .ok_or_else(|| Error::xml("custom property missing name attribute"))?
                .to_owned();
            let fmtid = child
                .attr("fmtid")
                .unwrap_or(CUSTOM_PROPERTY_FMTID)
                .to_owned();
            let pid = child
                .attr("pid")
                .ok_or_else(|| Error::xml("custom property missing pid attribute"))?
                .parse::<u32>()
                .map_err(|_| Error::xml("invalid custom property pid"))?;
            let link_target = child.attr("linkTarget").map(str::to_owned);

            let Some(val_el) = child.child_elements().next() else {
                return Err(Error::xml(format!(
                    "custom property {name:?} has no value element"
                )));
            };
            let value = parse_vt_value(val_el)?;
            props.properties.push(CustomProperty {
                name,
                fmtid,
                pid,
                link_target,
                value,
            });
        }
        Ok(props)
    }

    /// Writes `docProps/custom.xml` in the requested [`Dialect`].
    pub fn write_to<W: Write>(&self, writer: W, dialect: Dialect) -> Result<()> {
        let op_ns = ns::uri_for_dialect(CUSTOM_PROPERTIES, dialect);
        let vt_ns = ns::uri_for_dialect(DOC_PROPS_VTYPES, dialect);

        let mut root = XmlElement::new(QName::new(Some(op_ns), None::<&str>, "Properties"));
        root.ensure_ns_decl(None, op_ns);
        root.ensure_ns_decl(Some("vt"), vt_ns);

        for prop in &self.properties {
            let mut p_el = XmlElement::new(QName::new(Some(op_ns), None::<&str>, "property"));
            p_el.set_attr(QName::local("fmtid"), &prop.fmtid);
            p_el.set_attr(QName::local("pid"), prop.pid.to_string());
            p_el.set_attr(QName::local("name"), &prop.name);
            if let Some(link) = &prop.link_target {
                p_el.set_attr(QName::local("linkTarget"), link);
            }

            let val_el = build_vt_element(&prop.value, vt_ns);
            p_el.children.push(XmlNode::Element(val_el));
            root.children.push(XmlNode::Element(p_el));
        }

        let doc = XmlDocument::new(root);
        doc.write_to(writer)
    }

    /// Serializes `docProps/custom.xml` to UTF-8 bytes.
    pub fn to_bytes(&self, dialect: Dialect) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.write_to(&mut out, dialect)?;
        Ok(out)
    }
}

fn parse_vt_value(el: &XmlElement) -> Result<CustomPropertyValue> {
    if !ns::ns_eq(el.name.namespace.as_deref(), Some(DOC_PROPS_VTYPES)) {
        return Ok(CustomPropertyValue::Raw(el.clone()));
    }
    let text = el.text_content();
    match el.name.local.as_str() {
        "lpwstr" | "lpstr" | "bstr" => Ok(CustomPropertyValue::String(text)),
        "i4" | "int" => {
            let v = text
                .trim()
                .parse::<i32>()
                .map_err(|_| Error::xml(format!("invalid vt:i4 value {text:?}")))?;
            Ok(CustomPropertyValue::I4(v))
        }
        "r8" | "r4" => {
            let v = text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| Error::xml(format!("invalid vt:r8 value {text:?}")))?;
            Ok(CustomPropertyValue::R8(v))
        }
        "bool" => {
            let b = parse_xml_bool_opt(&text)?
                .ok_or_else(|| Error::xml(format!("invalid vt:bool value {text:?}")))?;
            Ok(CustomPropertyValue::Bool(b))
        }
        "filetime" | "date" => {
            let dt = parse_w3cdtf_opt(&text)?
                .ok_or_else(|| Error::xml(format!("invalid vt:filetime value {text:?}")))?;
            Ok(CustomPropertyValue::DateTime(dt))
        }
        _ => Ok(CustomPropertyValue::Raw(el.clone())),
    }
}

fn build_vt_element(val: &CustomPropertyValue, vt_ns: &str) -> XmlElement {
    match val {
        CustomPropertyValue::String(s) => {
            let mut el = XmlElement::new(QName::new(Some(vt_ns), Some("vt"), "lpwstr"));
            el.set_text(s.as_str());
            el
        }
        CustomPropertyValue::I4(n) => {
            let mut el = XmlElement::new(QName::new(Some(vt_ns), Some("vt"), "i4"));
            el.set_text(n.to_string());
            el
        }
        CustomPropertyValue::R8(n) => {
            let mut el = XmlElement::new(QName::new(Some(vt_ns), Some("vt"), "r8"));
            el.set_text(n.to_string());
            el
        }
        CustomPropertyValue::Bool(b) => {
            let mut el = XmlElement::new(QName::new(Some(vt_ns), Some("vt"), "bool"));
            el.set_text(if *b { "true" } else { "false" });
            el
        }
        CustomPropertyValue::DateTime(dt) => {
            let mut el = XmlElement::new(QName::new(Some(vt_ns), Some("vt"), "filetime"));
            el.set_text(format_w3cdtf(*dt));
            el
        }
        CustomPropertyValue::Raw(el) => el.clone(),
    }
}

fn write_opt_text_elem<W: Write>(
    w: &mut XmlWriter<W>,
    name: &str,
    val: Option<&str>,
) -> Result<()> {
    if let Some(text) = val {
        w.start_element(name)?.finish()?;
        w.write_text(text)?;
        w.end_element(name)?;
    }
    Ok(())
}

fn write_opt_bool_elem<W: Write>(
    w: &mut XmlWriter<W>,
    name: &str,
    val: Option<bool>,
) -> Result<()> {
    if let Some(b) = val {
        write_opt_text_elem(w, name, Some(if b { "true" } else { "false" }))?;
    }
    Ok(())
}

fn parse_xml_bool_opt(s: &str) -> Result<Option<bool>> {
    match s.trim() {
        "" => Ok(None),
        "true" | "1" => Ok(Some(true)),
        "false" | "0" => Ok(Some(false)),
        other => Err(Error::xml(format!("invalid XML boolean value {other:?}"))),
    }
}

/// Parses an ISO-8601 / W3CDTF timestamp string into UTC.
pub fn parse_w3cdtf_opt(s: &str) -> Result<Option<DateTime<Utc>>> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Ok(Some(dt.with_timezone(&Utc)));
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S%.f") {
        return Ok(Some(ndt.and_utc()));
    }
    if let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%dT%H:%M:%S") {
        return Ok(Some(ndt.and_utc()));
    }
    if let Ok(nd) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return Ok(Some(
            nd.and_hms_opt(0, 0, 0)
                .expect("midnight is valid")
                .and_utc(),
        ));
    }
    Err(Error::xml(format!("invalid W3CDTF timestamp {trimmed:?}")))
}

/// Formats a UTC timestamp in canonical W3CDTF (`YYYY-MM-DDTHH:MM:SSZ` or with subseconds).
///
/// A nonzero fraction keeps its full precision: three, six, or nine digits.
pub fn format_w3cdtf(dt: DateTime<Utc>) -> String {
    if dt.timestamp_subsec_nanos() == 0 {
        dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        dt.format("%Y-%m-%dT%H:%M:%S%.fZ").to_string()
    }
}
