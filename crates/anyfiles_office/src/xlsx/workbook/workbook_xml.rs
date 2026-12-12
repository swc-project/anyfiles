use std::collections::BTreeMap;

use super::WorkbookTab;
use crate::ooxml::ns::{self, Dialect, OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::properties::{
    CoreProperties, CustomProperties, CustomPropertyValue, ExtendedProperties,
};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::sheet_names_eq;
use crate::xlsx::dates::DateSystem;
use crate::xlsx::objects::hash_excel_password;
use crate::xlsx::types::{
    SheetVisibility, XlsxBookView, XlsxCalculation, XlsxCoreProps, XlsxCustomPropValue,
    XlsxDefinedName, XlsxWorkbookProtection,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn build_workbook_xml(
    dialect: Dialect,
    date_system: DateSystem,
    privacy: bool,
    protection: Option<&XlsxWorkbookProtection>,
    preserved_protection_attrs: &[(String, String)],
    view: &XlsxBookView,
    active_tab_idx: usize,
    sheets: &[(u32, String, SheetVisibility, String)],
    defined_names: &[XlsxDefinedName],
    print_defined_names: &[(usize, String, String)],
    tabs: &[WorkbookTab],
    calc: &XlsxCalculation,
    content_dirty: bool,
    original_doc: Option<&XmlDocument>,
    remove_external_links: bool,
) -> XmlDocument {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

    let mut root = if let Some(orig) = original_doc {
        let mut r = orig.root.clone();
        r.ensure_ns_decl(None, s_ns);
        r.ensure_ns_decl(Some("r"), r_ns);
        r
    } else {
        let mut r = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbook"));
        r.ensure_ns_decl(None, s_ns);
        r.ensure_ns_decl(Some("r"), r_ns);
        r
    };

    // Preserve unmodeled attributes on `<workbookPr>` if one existed in the source document.
    let existing_wpr = root.child(Some(SPREADSHEETML), "workbookPr").cloned();

    // Strip modeled elements (and externalReferences when explicitly removing external links)
    // so we can re-insert updated modeled elements in OOXML CT_Workbook schema order while
    // keeping all unmodeled elements (such as <fileVersion>, <externalReferences>, <extLst>).
    root.children.retain(|node| {
        let XmlNode::Element(el) = node else {
            return true;
        };
        if remove_external_links && el.name.local == "externalReferences" {
            return false;
        }
        !matches!(
            el.name.local.as_str(),
            "workbookPr"
                | "workbookProtection"
                | "bookViews"
                | "sheets"
                | "definedNames"
                | "calcPr"
        )
    });

    // <workbookPr>
    if date_system == DateSystem::Epoch1904 || privacy || existing_wpr.is_some() {
        let mut wpr = existing_wpr
            .unwrap_or_else(|| XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookPr")));
        if date_system == DateSystem::Epoch1904 {
            wpr.set_attr(QName::local("date1904"), "1");
        } else {
            wpr.remove_attr(None, "date1904");
        }
        if privacy {
            wpr.set_attr(QName::local("filterPrivacy"), "1");
        } else {
            wpr.remove_attr(None, "filterPrivacy");
        }
        if !wpr.attributes.is_empty() || !wpr.children.is_empty() {
            insert_workbook_child(&mut root, wpr);
        }
    }

    // <workbookProtection>
    if let Some(prot) = protection {
        let mut wp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookProtection"));
        if prot.lock_structure == Some(true) {
            wp.set_attr(QName::local("lockStructure"), "1");
        }
        if prot.lock_windows == Some(true) {
            wp.set_attr(QName::local("lockWindows"), "1");
        }
        if let Some(pw) = &prot.password {
            let (alg, hash, salt, sc) = hash_excel_password(pw, 100_000);
            wp.set_attr(QName::local("workbookAlgorithmName"), alg);
            wp.set_attr(QName::local("workbookHashValue"), hash);
            wp.set_attr(QName::local("workbookSaltValue"), salt);
            wp.set_attr(QName::local("workbookSpinCount"), sc.to_string());
        } else {
            for (k, v) in preserved_protection_attrs {
                wp.set_attr(QName::local(k), v);
            }
        }
        insert_workbook_child(&mut root, wp);
    }

    // <bookViews>
    {
        let mut bvs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "bookViews"));
        let mut wv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "workbookView"));
        if let Some(x) = view.x {
            wv.set_attr(QName::local("xWindow"), x.to_string());
        }
        if let Some(y) = view.y {
            wv.set_attr(QName::local("yWindow"), y.to_string());
        }
        if let Some(w) = view.width {
            wv.set_attr(QName::local("windowWidth"), w.to_string());
        }
        if let Some(h) = view.height {
            wv.set_attr(QName::local("windowHeight"), h.to_string());
        }
        if let Some(ft) = view.first_tab {
            wv.set_attr(QName::local("firstSheet"), ft.to_string());
        }
        if let Some(vis) = &view.visibility {
            wv.set_attr(QName::local("visibility"), vis);
        }
        if active_tab_idx > 0 {
            wv.set_attr(QName::local("activeTab"), active_tab_idx.to_string());
        }
        bvs.children.push(XmlNode::Element(wv));
        insert_workbook_child(&mut root, bvs);
    }

    // <sheets>
    {
        let mut shs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheets"));
        for (id, name, vis, rid) in sheets {
            let mut s = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheet"));
            s.set_attr(QName::local("name"), name);
            s.set_attr(QName::local("sheetId"), id.to_string());
            if *vis != SheetVisibility::Visible {
                s.set_attr(QName::local("state"), vis.as_str());
            }
            s.set_attr(QName::new(Some(r_ns), Some("r"), "id"), rid);
            shs.children.push(XmlNode::Element(s));
        }
        insert_workbook_child(&mut root, shs);
    }

    // <definedNames>
    if !defined_names.is_empty() || !print_defined_names.is_empty() {
        let mut dns = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedNames"));
        for dn in defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), &dn.name);
            if let Some(sh) = &dn.sheet
                && let Some(idx) = tabs.iter().position(|t| sheet_names_eq(t.name(), sh))
            {
                el.set_attr(QName::local("localSheetId"), idx.to_string());
            }
            if let Some(comment) = &dn.comment {
                el.set_attr(QName::local("comment"), comment);
            }
            if dn.hidden == Some(true) {
                el.set_attr(QName::local("hidden"), "1");
            }
            el.set_text(&dn.formula);
            dns.children.push(XmlNode::Element(el));
        }
        for (lsid, pname, pformula) in print_defined_names {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "definedName"));
            el.set_attr(QName::local("name"), pname);
            el.set_attr(QName::local("localSheetId"), lsid.to_string());
            el.set_text(pformula);
            dns.children.push(XmlNode::Element(el));
        }
        insert_workbook_child(&mut root, dns);
    }

    // <calcPr>
    {
        let mut cp = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "calcPr"));
        cp.set_attr(QName::local("calcId"), "191029");
        if let Some(mode) = &calc.mode {
            cp.set_attr(QName::local("calcMode"), mode);
        }
        let full_calc = calc.full_calc_on_load.unwrap_or(content_dirty);
        if full_calc {
            cp.set_attr(QName::local("fullCalcOnLoad"), "1");
        }
        if calc.force_full_calc == Some(true) {
            cp.set_attr(QName::local("forceFullCalc"), "1");
        }
        if calc.iterate == Some(true) {
            cp.set_attr(QName::local("iterate"), "1");
        }
        if let Some(ic) = calc.iterate_count {
            cp.set_attr(QName::local("iterateCount"), ic.to_string());
        }
        if let Some(id) = calc.iterate_delta {
            cp.set_attr(QName::local("iterateDelta"), id.to_string());
        }
        insert_workbook_child(&mut root, cp);
    }

    XmlDocument::new(root)
}

fn workbook_child_rank(local: &str) -> u8 {
    match local {
        "fileVersion" => 0,
        "fileSharing" => 1,
        "workbookPr" => 2,
        "workbookProtection" => 3,
        "bookViews" => 4,
        "sheets" => 5,
        "functionGroups" => 6,
        "externalReferences" => 7,
        "definedNames" => 8,
        "calcPr" => 9,
        "oleSize" => 10,
        "customWorkbookViews" => 11,
        "pivotCaches" => 12,
        "smartTagPr" => 13,
        "smartTagTypes" => 14,
        "webPublishing" => 15,
        "fileRecoveryPr" => 16,
        "webPublishObjects" => 17,
        "extLst" => 18,
        _ => 19,
    }
}

fn insert_workbook_child(root: &mut XmlElement, el: XmlElement) {
    let rank = workbook_child_rank(&el.name.local);
    let pos = root
        .children
        .iter()
        .position(|n| matches!(n, XmlNode::Element(c) if workbook_child_rank(&c.name.local) > rank))
        .unwrap_or(root.children.len());
    root.children.insert(pos, XmlNode::Element(el));
}

pub(crate) fn combine_core_props(core: &CoreProperties, ext: &ExtendedProperties) -> XlsxCoreProps {
    XlsxCoreProps {
        title: core.title.clone(),
        subject: core.subject.clone(),
        creator: core.creator.clone(),
        last_modified_by: core.last_modified_by.clone(),
        description: core.description.clone(),
        keywords: core.keywords.clone(),
        category: core.category.clone(),
        status: core.status.clone(),
        identifier: core.identifier.clone(),
        language: core.language.clone(),
        revision: core.revision.clone(),
        version: core.version.clone(),
        created: core.created,
        modified: core.modified,
        last_printed: core.last_printed,
        company: ext.company.clone(),
        manager: ext.manager.clone(),
    }
}

pub(crate) fn split_core_and_ext(
    props: &XlsxCoreProps,
    base_ext: &ExtendedProperties,
) -> (CoreProperties, ExtendedProperties) {
    let core = CoreProperties {
        title: props.title.clone(),
        subject: props.subject.clone(),
        creator: props.creator.clone(),
        last_modified_by: props.last_modified_by.clone(),
        description: props.description.clone(),
        keywords: props.keywords.clone(),
        category: props.category.clone(),
        status: props.status.clone(),
        identifier: props.identifier.clone(),
        language: props.language.clone(),
        revision: props.revision.clone(),
        version: props.version.clone(),
        created: props.created,
        modified: props.modified,
        last_printed: props.last_printed,
    };
    let mut ext = base_ext.clone();
    if props.company.is_some() {
        ext.company = props.company.clone();
    }
    if props.manager.is_some() {
        ext.manager = props.manager.clone();
    }
    (core, ext)
}

pub(crate) fn ooxml_custom_to_map(cp: &CustomProperties) -> BTreeMap<String, XlsxCustomPropValue> {
    let mut out = BTreeMap::new();
    for p in &cp.properties {
        let base_val = match &p.value {
            CustomPropertyValue::String(s) => XlsxCustomPropValue::String(s.clone()),
            CustomPropertyValue::I4(n) => XlsxCustomPropValue::I4(*n),
            CustomPropertyValue::R8(n) => XlsxCustomPropValue::R8(*n),
            CustomPropertyValue::Bool(b) => XlsxCustomPropValue::Bool(*b),
            CustomPropertyValue::DateTime(dt) => XlsxCustomPropValue::DateTime(*dt),
            CustomPropertyValue::Raw(el) => XlsxCustomPropValue::String(el.text_content()),
        };
        let val = if let Some(lt) = &p.link_target {
            XlsxCustomPropValue::Linked {
                link_target: lt.clone(),
                cached: Some(Box::new(base_val)),
            }
        } else {
            base_val
        };
        out.insert(p.name.clone(), val);
    }
    out
}

pub(crate) fn map_to_ooxml_custom(map: &BTreeMap<String, XlsxCustomPropValue>) -> CustomProperties {
    let mut cp = CustomProperties::new();
    for (k, v) in map {
        match v {
            XlsxCustomPropValue::Linked {
                link_target,
                cached,
            } => {
                let inner = match cached.as_deref() {
                    Some(XlsxCustomPropValue::String(s)) => CustomPropertyValue::String(s.clone()),
                    Some(XlsxCustomPropValue::I4(n)) => CustomPropertyValue::I4(*n),
                    Some(XlsxCustomPropValue::R8(n)) => CustomPropertyValue::R8(*n),
                    Some(XlsxCustomPropValue::Bool(b)) => CustomPropertyValue::Bool(*b),
                    Some(XlsxCustomPropValue::DateTime(dt)) => CustomPropertyValue::DateTime(*dt),
                    _ => CustomPropertyValue::String(String::new()),
                };
                cp.set(k.clone(), inner, Some(link_target.clone()));
            }
            XlsxCustomPropValue::String(s) => {
                cp.set(k.clone(), CustomPropertyValue::String(s.clone()), None)
            }
            XlsxCustomPropValue::I4(n) => cp.set(k.clone(), CustomPropertyValue::I4(*n), None),
            XlsxCustomPropValue::R8(n) => cp.set(k.clone(), CustomPropertyValue::R8(*n), None),
            XlsxCustomPropValue::Bool(b) => cp.set(k.clone(), CustomPropertyValue::Bool(*b), None),
            XlsxCustomPropValue::DateTime(dt) => {
                cp.set(k.clone(), CustomPropertyValue::DateTime(*dt), None)
            }
        }
    }
    cp
}

pub(super) fn merge_core_props(
    base: &XlsxCoreProps,
    patch: Option<&XlsxCoreProps>,
) -> XlsxCoreProps {
    let Some(p) = patch else {
        return base.clone();
    };
    XlsxCoreProps {
        title: p.title.clone().or_else(|| base.title.clone()),
        subject: p.subject.clone().or_else(|| base.subject.clone()),
        creator: p.creator.clone().or_else(|| base.creator.clone()),
        last_modified_by: p
            .last_modified_by
            .clone()
            .or_else(|| base.last_modified_by.clone()),
        description: p.description.clone().or_else(|| base.description.clone()),
        keywords: p.keywords.clone().or_else(|| base.keywords.clone()),
        category: p.category.clone().or_else(|| base.category.clone()),
        status: p.status.clone().or_else(|| base.status.clone()),
        identifier: p.identifier.clone().or_else(|| base.identifier.clone()),
        language: p.language.clone().or_else(|| base.language.clone()),
        revision: p.revision.clone().or_else(|| base.revision.clone()),
        version: p.version.clone().or_else(|| base.version.clone()),
        created: p.created.or(base.created),
        modified: p.modified.or(base.modified),
        last_printed: p.last_printed.or(base.last_printed),
        company: p.company.clone().or_else(|| base.company.clone()),
        manager: p.manager.clone().or_else(|| base.manager.clone()),
    }
}

pub(super) fn merge_defined_names(
    base: &[XlsxDefinedName],
    overrides: Option<&[XlsxDefinedName]>,
) -> Vec<XlsxDefinedName> {
    let mut out = base.to_vec();
    if let Some(ovs) = overrides {
        for dn in ovs {
            if let Some(pos) = out.iter().position(|e| {
                e.name.eq_ignore_ascii_case(&dn.name)
                    && match (&e.sheet, &dn.sheet) {
                        (None, None) => true,
                        (Some(a), Some(b)) => sheet_names_eq(a, b),
                        _ => false,
                    }
            }) {
                out[pos] = dn.clone();
            } else {
                out.push(dn.clone());
            }
        }
    }
    out
}

pub(super) fn merge_custom_props(
    base: &BTreeMap<String, XlsxCustomPropValue>,
    overrides: Option<&BTreeMap<String, XlsxCustomPropValue>>,
) -> BTreeMap<String, XlsxCustomPropValue> {
    let mut out = base.clone();
    if let Some(ovs) = overrides {
        for (k, v) in ovs {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}
