use serde_json::{Map, Value as Json, json};

use super::charts::{encode_chart, encode_chart_cache};
use super::layout::encode_layout;
use super::objects::encode_object;
use super::values::{encode_run, get_bool, get_f64, get_i32, get_str, get_string, get_u32};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;
use crate::xlsx::workbook::ChartSheet;
use crate::xlsx::worksheet::Worksheet;

// ---------------------------------------------------------------------------
// Workbook Properties, Views, Calculation, Defined Names, Tabs

/// Encodes [`XlsxTab`].
pub fn encode_tab(t: &XlsxTab) -> Json {
    json!({
        "id": t.id,
        "name": t.name,
        "kind": t.kind,
        "visibility": t.visibility.as_str(),
    })
}

/// Encodes [`XlsxBookView`].
pub fn encode_book_view(v: &XlsxBookView) -> Json {
    let mut m = Map::new();
    if let Some(x) = v.x {
        m.insert("x".into(), json!(x));
    }
    if let Some(x) = v.y {
        m.insert("y".into(), json!(x));
    }
    if let Some(x) = v.width {
        m.insert("width".into(), json!(x));
    }
    if let Some(x) = v.height {
        m.insert("height".into(), json!(x));
    }
    if let Some(x) = v.first_tab {
        m.insert("firstTab".into(), json!(x));
    }
    if let Some(x) = &v.visibility {
        m.insert("visibility".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxBookView`].
pub fn decode_book_view(v: &Json) -> XlsxResult<XlsxBookView> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("book view must be an object"))?;
    Ok(XlsxBookView {
        x: get_i32(obj, "x"),
        y: get_i32(obj, "y"),
        width: get_u32(obj, "width"),
        height: get_u32(obj, "height"),
        first_tab: get_u32(obj, "firstTab"),
        visibility: get_string(obj, "visibility"),
    })
}

/// Encodes [`XlsxCalculation`].
pub fn encode_calculation(c: &XlsxCalculation) -> Json {
    let mut m = Map::new();
    if let Some(x) = &c.mode {
        m.insert("mode".into(), json!(x));
    }
    if let Some(x) = c.full_calc_on_load {
        m.insert("fullCalcOnLoad".into(), json!(x));
    }
    if let Some(x) = c.force_full_calc {
        m.insert("forceFullCalc".into(), json!(x));
    }
    if let Some(x) = c.iterate {
        m.insert("iterate".into(), json!(x));
    }
    if let Some(x) = c.iterate_count {
        m.insert("iterateCount".into(), json!(x));
    }
    if let Some(x) = c.iterate_delta {
        m.insert("iterateDelta".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxCalculation`].
pub fn decode_calculation(v: &Json) -> XlsxResult<XlsxCalculation> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("calculation must be an object"))?;
    Ok(XlsxCalculation {
        mode: get_string(obj, "mode"),
        full_calc_on_load: get_bool(obj, "fullCalcOnLoad"),
        force_full_calc: get_bool(obj, "forceFullCalc"),
        iterate: get_bool(obj, "iterate"),
        iterate_count: get_u32(obj, "iterateCount"),
        iterate_delta: get_f64(obj, "iterateDelta"),
    })
}

/// Encodes [`XlsxWorkbookProtection`].
pub fn encode_wb_protection(p: &XlsxWorkbookProtection) -> Json {
    let mut m = Map::new();
    if let Some(x) = p.lock_structure {
        m.insert("lockStructure".into(), json!(x));
    }
    if let Some(x) = p.lock_windows {
        m.insert("lockWindows".into(), json!(x));
    }
    Json::Object(m)
}

/// Decodes [`XlsxWorkbookProtection`].
pub fn decode_wb_protection(v: &Json) -> XlsxResult<XlsxWorkbookProtection> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("workbook protection must be an object"))?;
    Ok(XlsxWorkbookProtection {
        lock_structure: get_bool(obj, "lockStructure"),
        lock_windows: get_bool(obj, "lockWindows"),
        password: get_string(obj, "password"),
    })
}

/// Encodes [`XlsxDefinedName`].
pub fn encode_defined_name(dn: &XlsxDefinedName) -> Json {
    let mut m = Map::new();
    m.insert("name".into(), json!(dn.name));
    m.insert("formula".into(), json!(dn.formula));
    if let Some(s) = &dn.sheet {
        m.insert("sheet".into(), json!(s));
    }
    if let Some(h) = dn.hidden {
        m.insert("hidden".into(), json!(h));
    }
    if let Some(c) = &dn.comment {
        m.insert("comment".into(), json!(c));
    }
    Json::Object(m)
}

/// Decodes [`XlsxDefinedName`].
pub fn decode_defined_name(v: &Json) -> XlsxResult<XlsxDefinedName> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("defined name must be an object"))?;
    Ok(XlsxDefinedName {
        name: get_string(obj, "name")
            .ok_or_else(|| XlsxError::value("definedName missing name"))?,
        formula: get_string(obj, "formula")
            .ok_or_else(|| XlsxError::value("definedName missing formula"))?,
        sheet: get_string(obj, "sheet"),
        hidden: get_bool(obj, "hidden"),
        comment: get_string(obj, "comment"),
    })
}

/// Encodes [`XlsxCoreProps`].
pub fn encode_core_props(p: &XlsxCoreProps) -> Json {
    let mut m = Map::new();
    let mut put = |k: &str, v: &Option<String>| {
        if let Some(s) = v {
            m.insert(k.into(), json!(s));
        }
    };
    put("title", &p.title);
    put("subject", &p.subject);
    put("creator", &p.creator);
    put("lastModifiedBy", &p.last_modified_by);
    put("description", &p.description);
    put("keywords", &p.keywords);
    put("category", &p.category);
    put("company", &p.company);
    put("manager", &p.manager);
    put("status", &p.status);
    put("identifier", &p.identifier);
    put("language", &p.language);
    put("version", &p.version);
    put("revision", &p.revision);
    if let Some(dt) = p.created {
        m.insert("created".into(), json!(dt.to_rfc3339()));
    }
    if let Some(dt) = p.modified {
        m.insert("modified".into(), json!(dt.to_rfc3339()));
    }
    if let Some(dt) = p.last_printed {
        m.insert("lastPrinted".into(), json!(dt.to_rfc3339()));
    }
    Json::Object(m)
}

fn parse_utc_dt(s: Option<String>) -> Option<chrono::DateTime<chrono::Utc>> {
    s.and_then(|raw| {
        chrono::DateTime::parse_from_rfc3339(&raw)
            .map(|dt| dt.with_timezone(&chrono::Utc))
            .ok()
    })
}

/// Decodes [`XlsxCoreProps`].
pub fn decode_core_props(v: &Json) -> XlsxResult<XlsxCoreProps> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("properties must be an object"))?;
    Ok(XlsxCoreProps {
        title: get_string(obj, "title"),
        subject: get_string(obj, "subject"),
        creator: get_string(obj, "creator"),
        last_modified_by: get_string(obj, "lastModifiedBy"),
        description: get_string(obj, "description"),
        keywords: get_string(obj, "keywords"),
        category: get_string(obj, "category"),
        company: get_string(obj, "company"),
        manager: get_string(obj, "manager"),
        status: get_string(obj, "status"),
        identifier: get_string(obj, "identifier"),
        language: get_string(obj, "language"),
        version: get_string(obj, "version"),
        revision: get_string(obj, "revision"),
        created: parse_utc_dt(get_string(obj, "created")),
        modified: parse_utc_dt(get_string(obj, "modified")),
        last_printed: parse_utc_dt(get_string(obj, "lastPrinted")),
    })
}

/// Encodes [`crate::ooxml::ExtendedProperties`].
pub fn encode_ext_props(p: &crate::ooxml::ExtendedProperties) -> Json {
    let mut m = Map::new();
    if let Some(v) = &p.application {
        m.insert("application".into(), json!(v));
    }
    if let Some(v) = &p.app_version {
        m.insert("appVersion".into(), json!(v));
    }
    if let Some(v) = p.shared_doc {
        m.insert("sharedDoc".into(), json!(v));
    }
    if let Some(v) = p.links_up_to_date {
        m.insert("linksUpToDate".into(), json!(v));
    }
    if let Some(v) = p.hyperlinks_changed {
        m.insert("hyperlinksChanged".into(), json!(v));
    }
    if let Some(v) = p.scale_crop {
        m.insert("scaleCrop".into(), json!(v));
    }
    if let Some(v) = p.doc_security {
        m.insert("docSecurity".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`crate::ooxml::ExtendedProperties`].
pub fn decode_ext_props(v: &Json) -> XlsxResult<crate::ooxml::ExtendedProperties> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("extendedProperties must be an object"))?;
    Ok(crate::ooxml::ExtendedProperties {
        application: get_string(obj, "application"),
        app_version: get_string(obj, "appVersion"),
        company: None,
        manager: None,
        shared_doc: get_bool(obj, "sharedDoc"),
        links_up_to_date: get_bool(obj, "linksUpToDate"),
        hyperlinks_changed: get_bool(obj, "hyperlinksChanged"),
        scale_crop: get_bool(obj, "scaleCrop"),
        doc_security: get_i32(obj, "docSecurity"),
    })
}

/// Encodes [`XlsxCustomPropValue`].
pub fn encode_custom_prop(v: &XlsxCustomPropValue) -> Json {
    match v {
        XlsxCustomPropValue::String(s) => json!(s),
        XlsxCustomPropValue::Bool(b) => json!(b),
        XlsxCustomPropValue::I4(i) => json!({"$t": "propNum", "type": "i4", "value": i}),
        XlsxCustomPropValue::R8(f) => json!({"$t": "propNum", "type": "r8", "value": f}),
        XlsxCustomPropValue::DateTime(dt) => json!({"$t": "propDate", "iso": dt.to_rfc3339()}),
        XlsxCustomPropValue::Linked {
            link_target,
            cached,
        } => {
            let mut m = Map::new();
            m.insert("$t".into(), json!("linkedProp"));
            m.insert("linkTarget".into(), json!(link_target));
            if let Some(c) = cached {
                m.insert("cached".into(), encode_custom_prop(c));
            }
            Json::Object(m)
        }
    }
}

/// Decodes [`XlsxCustomPropValue`].
pub fn decode_custom_prop(v: &Json) -> XlsxResult<XlsxCustomPropValue> {
    match v {
        Json::String(s) => Ok(XlsxCustomPropValue::String(s.clone())),
        Json::Bool(b) => Ok(XlsxCustomPropValue::Bool(*b)),
        Json::Number(n) => {
            let f = n
                .as_f64()
                .ok_or_else(|| XlsxError::value("custom property number out of range"))?;
            if f.fract() == 0.0 && f >= f64::from(i32::MIN) && f <= f64::from(i32::MAX) {
                Ok(XlsxCustomPropValue::I4(f as i32))
            } else {
                Ok(XlsxCustomPropValue::R8(f))
            }
        }
        Json::Object(obj) => match get_str(obj, "$t") {
            Some("propNum") => {
                let f = get_f64(obj, "value")
                    .ok_or_else(|| XlsxError::value("propertyNumber missing value"))?;
                match get_str(obj, "type") {
                    Some("i4") => {
                        if !f.is_finite()
                            || f.fract() != 0.0
                            || f < f64::from(i32::MIN)
                            || f > f64::from(i32::MAX)
                        {
                            return Err(XlsxError::value(
                                "i4 custom property must be a 32-bit integer",
                            ));
                        }
                        Ok(XlsxCustomPropValue::I4(f as i32))
                    }
                    Some("r8") => {
                        if !f.is_finite() {
                            return Err(XlsxError::value("r8 custom property must be finite"));
                        }
                        Ok(XlsxCustomPropValue::R8(f))
                    }
                    other => Err(XlsxError::value(format!(
                        "invalid propertyNumber type {other:?}"
                    ))),
                }
            }
            Some("propDate") => {
                let iso = get_string(obj, "iso")
                    .ok_or_else(|| XlsxError::value("propDate missing iso"))?;
                let dt = parse_utc_dt(Some(iso))
                    .ok_or_else(|| XlsxError::value("invalid RFC3339 date in custom property"))?;
                Ok(XlsxCustomPropValue::DateTime(dt))
            }
            Some("linkedProp") => {
                let link_target = get_string(obj, "linkTarget")
                    .ok_or_else(|| XlsxError::value("linkedProperty missing linkTarget"))?;
                let cached = obj
                    .get("cached")
                    .filter(|x| !x.is_null())
                    .map(|c| decode_custom_prop(c).map(Box::new))
                    .transpose()?;
                Ok(XlsxCustomPropValue::Linked {
                    link_target,
                    cached,
                })
            }
            _ => Err(XlsxError::value(format!("invalid custom property: {v}"))),
        },
        _ => Err(XlsxError::value(format!("invalid custom property: {v}"))),
    }
}

/// Encodes [`XlsxInfo`].
pub fn encode_info(info: &XlsxInfo) -> Json {
    let mut cprops = Map::new();
    for (k, v) in &info.custom_properties {
        cprops.insert(k.clone(), encode_custom_prop(v));
    }
    json!({
        "tabs": info.tabs.iter().map(encode_tab).collect::<Vec<_>>(),
        "activeTab": info.active_tab,
        "dateSystem": info.date_system.as_str(),
        "properties": encode_core_props(&info.properties),
        "extendedProperties": encode_ext_props(&info.extended_properties),
        "customProperties": Json::Object(cprops),
    })
}

/// Encodes [`XlsxChainEntry`].
pub fn encode_chain_entry(e: &XlsxChainEntry) -> Json {
    let mut m = Map::new();
    m.insert("sheetId".into(), json!(e.sheet_id));
    m.insert("address".into(), json!(e.address));
    if let Some(v) = e.new_level {
        m.insert("newLevel".into(), json!(v));
    }
    if let Some(v) = e.child_chain {
        m.insert("childChain".into(), json!(v));
    }
    if let Some(v) = e.new_thread {
        m.insert("newThread".into(), json!(v));
    }
    if let Some(v) = e.array {
        m.insert("array".into(), json!(v));
    }
    Json::Object(m)
}

/// Encodes [`XlsxSharedStringEntry`].
pub fn encode_shared_string_entry(e: &XlsxSharedStringEntry) -> Json {
    let mut m = Map::new();
    m.insert("index".into(), json!(e.index));
    m.insert("text".into(), json!(e.text));
    if let Some(runs) = &e.runs {
        m.insert(
            "runs".into(),
            json!(runs.iter().map(encode_run).collect::<Vec<_>>()),
        );
    }
    Json::Object(m)
}

/// Encodes a [`ChartSheet`] snapshot.
pub fn encode_chart_sheet(cs: &ChartSheet) -> Json {
    json!({
        "id": cs.id,
        "name": cs.name,
        "chart": encode_chart(&cs.chart),
        "cache": cs.cache.iter().map(encode_chart_cache).collect::<Vec<_>>(),
    })
}

/// Encodes a [`Worksheet`] metadata snapshot.
pub fn encode_sheet_meta(ws: &Worksheet) -> Json {
    json!({
        "id": ws.id,
        "name": ws.name,
        "visibility": ws.visibility.as_str(),
        "usedRange": ws.used_range().map(|r| r.to_a1()),
        "declaredRange": ws.declared_range.map(|r| r.to_a1()),
        "merges": ws.merges.iter().map(|r| r.to_a1()).collect::<Vec<_>>(),
        "layout": encode_layout(&ws.layout),
        "objects": ws.objects.iter().map(encode_object).collect::<Vec<_>>(),
    })
}
