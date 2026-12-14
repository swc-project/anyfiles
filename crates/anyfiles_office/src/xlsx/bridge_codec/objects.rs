use serde_json::{Map, Value as Json, json};

use super::cells::{
    decode_anchor_spec, decode_link, decode_row_write, encode_anchor_spec, encode_link,
};
use super::charts::{decode_chart, encode_chart};
use super::styles::{decode_style, encode_style};
use super::values::{
    decode_b64, decode_run, decode_scalar, encode_b64, encode_run, encode_scalar, get_bool,
    get_f64, get_i32, get_str, get_str_vec, get_string, get_u32,
};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;

// ---------------------------------------------------------------------------
// Objects (Table, Chart, Image, Rule, TextBox, Sparkline)

/// Encodes [`XlsxFilter`].
pub fn encode_filter(f: &XlsxFilter) -> Json {
    let mut m = Map::new();
    m.insert("range".into(), json!(f.range));
    if let Some(cols) = &f.columns {
        m.insert(
            "columns".into(),
            json!(cols.iter().map(encode_filter_column).collect::<Vec<_>>()),
        );
    }
    if let Some(sort) = &f.sort {
        m.insert(
            "sort".into(),
            json!(
                sort.iter()
                    .map(|s| {
                        let mut sm = Map::new();
                        if let Some(c) = s.column {
                            sm.insert("column".into(), json!(c));
                        }
                        if let Some(d) = s.descending {
                            sm.insert("descending".into(), json!(d));
                        }
                        Json::Object(sm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn encode_filter_column(fc: &XlsxFilterColumn) -> Json {
    let mut m = Map::new();
    if let Some(v) = fc.column {
        m.insert("column".into(), json!(v));
    }
    if let Some(v) = &fc.filter_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &fc.values {
        m.insert("values".into(), json!(v));
    }
    if let Some(v) = &fc.operator {
        m.insert("operator".into(), json!(v));
    }
    if let Some(v) = &fc.value {
        m.insert("value".into(), json!(v));
    }
    if let Some(v) = &fc.second_operator {
        m.insert("secondOperator".into(), json!(v));
    }
    if let Some(v) = &fc.second_value {
        m.insert("secondValue".into(), json!(v));
    }
    if let Some(v) = &fc.join {
        m.insert("join".into(), json!(v));
    }
    if let Some(v) = fc.blank {
        m.insert("blank".into(), json!(v));
    }
    if let Some(v) = fc.top {
        m.insert("top".into(), json!(v));
    }
    if let Some(v) = fc.percent {
        m.insert("percent".into(), json!(v));
    }
    if let Some(v) = &fc.icon_set {
        m.insert("iconSet".into(), json!(v));
    }
    if let Some(v) = fc.icon_id {
        m.insert("iconId".into(), json!(v));
    }
    if let Some(dgs) = &fc.date_groups {
        m.insert(
            "dateGroups".into(),
            json!(
                dgs.iter()
                    .map(|d| {
                        let mut dm = Map::new();
                        dm.insert("unit".into(), json!(d.unit));
                        dm.insert("year".into(), json!(d.year));
                        if let Some(v) = d.month {
                            dm.insert("month".into(), json!(v));
                        }
                        if let Some(v) = d.day {
                            dm.insert("day".into(), json!(v));
                        }
                        if let Some(v) = d.hour {
                            dm.insert("hour".into(), json!(v));
                        }
                        if let Some(v) = d.minute {
                            dm.insert("minute".into(), json!(v));
                        }
                        if let Some(v) = d.second {
                            dm.insert("second".into(), json!(v));
                        }
                        Json::Object(dm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

/// Decodes [`XlsxFilter`].
pub fn decode_filter(v: &Json) -> XlsxResult<XlsxFilter> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("filter must be an object"))?;
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("filter column must be an object"))?;
                let val_str = |k: &str| {
                    co.get(k).and_then(|x| match x {
                        Json::String(s) => Some(s.clone()),
                        Json::Number(n) => Some(n.to_string()),
                        _ => None,
                    })
                };
                let date_groups = match co.get("dateGroups").and_then(Json::as_array) {
                    Some(darr) => {
                        let mut dout = Vec::with_capacity(darr.len());
                        for di in darr {
                            let dob = di
                                .as_object()
                                .ok_or_else(|| XlsxError::value("dateGroup must be an object"))?;
                            dout.push(XlsxDateGroup {
                                unit: get_string(dob, "unit").unwrap_or_else(|| "day".to_owned()),
                                year: get_i32(dob, "year").unwrap_or(2000),
                                month: get_u32(dob, "month"),
                                day: get_u32(dob, "day"),
                                hour: get_u32(dob, "hour"),
                                minute: get_u32(dob, "minute"),
                                second: get_u32(dob, "second"),
                            });
                        }
                        Some(dout)
                    }
                    None => None,
                };
                out.push(XlsxFilterColumn {
                    column: get_u32(co, "column"),
                    filter_type: get_string(co, "type"),
                    values: get_str_vec(co, "values"),
                    operator: get_string(co, "operator"),
                    value: val_str("value"),
                    second_operator: get_string(co, "secondOperator"),
                    second_value: val_str("secondValue"),
                    join: get_string(co, "join"),
                    blank: get_bool(co, "blank"),
                    top: get_bool(co, "top"),
                    percent: get_bool(co, "percent"),
                    icon_set: get_string(co, "iconSet"),
                    icon_id: get_u32(co, "iconId"),
                    date_groups,
                });
            }
            Some(out)
        }
        None => None,
    };
    let sort = obj.get("sort").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(Json::as_object)
            .map(|so| XlsxSortKey {
                column: get_u32(so, "column"),
                descending: get_bool(so, "descending"),
            })
            .collect()
    });
    Ok(XlsxFilter {
        range: get_string(obj, "range").ok_or_else(|| XlsxError::value("filter missing range"))?,
        columns,
        sort,
    })
}

/// Encodes [`XlsxObject`].
pub fn encode_object(o: &XlsxObject) -> Json {
    match o {
        XlsxObject::Table(t) => encode_table(t),
        XlsxObject::Chart(c) => encode_chart(c),
        XlsxObject::Image(i) => encode_image(i),
        XlsxObject::Rule(r) => encode_rule(r),
        XlsxObject::TextBox(tb) => encode_textbox(tb),
        XlsxObject::Sparkline(sp) => encode_sparkline(sp),
    }
}

fn encode_table(t: &XlsxTable) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("table"));
    m.insert("name".into(), json!(t.name));
    m.insert("range".into(), json!(t.range));
    if let Some(v) = t.totals {
        m.insert("totals".into(), json!(v));
    }
    if let Some(v) = t.header {
        m.insert("header".into(), json!(v));
    }
    if let Some(v) = &t.style {
        m.insert("style".into(), json!(v));
    }
    if let Some(v) = t.filter {
        m.insert("filter".into(), json!(v));
    }
    if let Some(v) = &t.filter_settings {
        m.insert("filterSettings".into(), encode_filter(v));
    }
    if let Some(v) = t.stripes {
        m.insert("stripes".into(), json!(v));
    }
    if let Some(v) = t.row_bands {
        m.insert("rowBands".into(), json!(v));
    }
    if let Some(v) = t.column_bands {
        m.insert("columnBands".into(), json!(v));
    }
    if let Some(v) = t.first_column {
        m.insert("firstColumn".into(), json!(v));
    }
    if let Some(v) = t.last_column {
        m.insert("lastColumn".into(), json!(v));
    }
    m.insert(
        "columns".into(),
        json!(
            t.columns
                .iter()
                .map(|c| {
                    let mut cm = Map::new();
                    cm.insert("name".into(), json!(c.name));
                    if let Some(v) = &c.formula {
                        cm.insert("formula".into(), json!(v));
                    }
                    if let Some(v) = &c.total_function {
                        cm.insert("totalFunction".into(), json!(v));
                    }
                    if let Some(v) = &c.total_label {
                        cm.insert("totalLabel".into(), json!(v));
                    }
                    if let Some(v) = &c.total_formula {
                        cm.insert("totalFormula".into(), json!(v));
                    }
                    if let Some(v) = &c.total_cached {
                        cm.insert("totalCached".into(), encode_scalar(v));
                    }
                    if let Some(v) = c.filter_button {
                        cm.insert("filterButton".into(), json!(v));
                    }
                    if let Some(v) = &c.body_style {
                        cm.insert("bodyStyle".into(), encode_style(v));
                    }
                    Json::Object(cm)
                })
                .collect::<Vec<_>>()
        ),
    );
    Json::Object(m)
}

fn encode_image(i: &XlsxImage) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("image"));
    m.insert("name".into(), json!(i.name));
    m.insert("anchor".into(), encode_anchor_spec(&i.anchor));
    m.insert("dataBase64".into(), json!(encode_b64(&i.data)));
    m.insert("mediaType".into(), json!(i.media_type));
    if let Some(fb) = &i.fallback_png {
        m.insert("fallbackPngBase64".into(), json!(encode_b64(fb)));
    }
    if let Some(v) = &i.alt {
        m.insert("alt".into(), json!(v));
    }
    if let Some(v) = &i.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &i.link {
        m.insert("link".into(), encode_link(v));
    }
    if let Some(v) = &i.placement {
        m.insert("placement".into(), json!(v));
    }
    if let Some(v) = i.decorative {
        m.insert("decorative".into(), json!(v));
    }
    Json::Object(m)
}

fn encode_condition(c: &XlsxCondition) -> Json {
    let mut m = Map::new();
    if let Some(th) = &c.thresholds {
        m.insert(
            "thresholds".into(),
            json!(
                th.iter()
                    .map(|t| {
                        let mut tm = Map::new();
                        tm.insert("type".into(), json!(t.threshold_type));
                        if let Some(v) = &t.value {
                            tm.insert("value".into(), json!(v));
                        }
                        if let Some(v) = &t.color {
                            tm.insert("color".into(), json!(v));
                        }
                        Json::Object(tm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(v) = &c.colors {
        m.insert("colors".into(), json!(v));
    }
    if let Some(v) = &c.icon_set {
        m.insert("iconSet".into(), json!(v));
    }
    if let Some(v) = c.reverse {
        m.insert("reverse".into(), json!(v));
    }
    if let Some(v) = c.icons_only {
        m.insert("iconsOnly".into(), json!(v));
    }
    if let Some(v) = c.show_value {
        m.insert("showValue".into(), json!(v));
    }
    if let Some(v) = &c.bar_color {
        m.insert("barColor".into(), json!(v));
    }
    if let Some(v) = &c.negative_color {
        m.insert("negativeColor".into(), json!(v));
    }
    if let Some(v) = &c.axis_color {
        m.insert("axisColor".into(), json!(v));
    }
    if let Some(v) = &c.axis_position {
        m.insert("axisPosition".into(), json!(v));
    }
    if let Some(v) = &c.border_color {
        m.insert("borderColor".into(), json!(v));
    }
    if let Some(v) = c.bar_border {
        m.insert("barBorder".into(), json!(v));
    }
    if let Some(v) = &c.direction {
        m.insert("direction".into(), json!(v));
    }
    if let Some(v) = c.gradient {
        m.insert("gradient".into(), json!(v));
    }
    if let Some(v) = c.min_length {
        m.insert("minLength".into(), json!(v));
    }
    if let Some(v) = c.max_length {
        m.insert("maxLength".into(), json!(v));
    }
    if let Some(v) = c.rank {
        m.insert("rank".into(), json!(v));
    }
    if let Some(v) = c.percent {
        m.insert("percent".into(), json!(v));
    }
    if let Some(v) = c.bottom {
        m.insert("bottom".into(), json!(v));
    }
    if let Some(v) = &c.text {
        m.insert("text".into(), json!(v));
    }
    if let Some(v) = &c.time_period {
        m.insert("timePeriod".into(), json!(v));
    }
    if let Some(v) = c.above_average {
        m.insert("aboveAverage".into(), json!(v));
    }
    if let Some(v) = c.equal_average {
        m.insert("equalAverage".into(), json!(v));
    }
    if let Some(v) = c.std_dev {
        m.insert("stdDev".into(), json!(v));
    }
    Json::Object(m)
}

fn encode_rule(r: &XlsxRule) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!(r.kind));
    m.insert("name".into(), json!(r.name));
    m.insert("range".into(), json!(r.range));
    m.insert("type".into(), json!(r.rule_type));
    if let Some(v) = &r.operator {
        m.insert("operator".into(), json!(v));
    }
    if !r.formulas.is_empty() {
        m.insert("formulas".into(), json!(r.formulas));
    }
    if let Some(v) = &r.style {
        m.insert("style".into(), encode_style(v));
    }
    if let Some(v) = r.allow_blank {
        m.insert("allowBlank".into(), json!(v));
    }
    if let Some(v) = r.show_dropdown {
        m.insert("showDropdown".into(), json!(v));
    }
    if let Some(v) = r.priority {
        m.insert("priority".into(), json!(v));
    }
    if let Some(v) = r.stop_if_true {
        m.insert("stopIfTrue".into(), json!(v));
    }
    if let Some(v) = &r.prompt_title {
        m.insert("promptTitle".into(), json!(v));
    }
    if let Some(v) = &r.prompt {
        m.insert("prompt".into(), json!(v));
    }
    if let Some(v) = &r.message {
        m.insert("message".into(), json!(v));
    }
    if let Some(v) = &r.error_title {
        m.insert("errorTitle".into(), json!(v));
    }
    if let Some(v) = &r.error_text {
        m.insert("errorText".into(), json!(v));
    }
    if let Some(v) = &r.error_style {
        m.insert("errorStyle".into(), json!(v));
    }
    if let Some(v) = r.show_prompt {
        m.insert("showPrompt".into(), json!(v));
    }
    if let Some(v) = r.show_error {
        m.insert("showError".into(), json!(v));
    }
    if let Some(v) = &r.condition {
        m.insert("condition".into(), encode_condition(v));
    }
    Json::Object(m)
}

fn encode_textbox(tb: &XlsxTextBox) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("textBox"));
    m.insert("name".into(), json!(tb.name));
    m.insert("anchor".into(), encode_anchor_spec(&tb.anchor));
    m.insert("text".into(), json!(tb.text));
    if let Some(v) = &tb.text_ref {
        m.insert("textRef".into(), json!(v));
    }
    if let Some(v) = &tb.link {
        m.insert("link".into(), encode_link(v));
    }
    if let Some(rs) = &tb.runs {
        m.insert(
            "runs".into(),
            json!(rs.iter().map(encode_run).collect::<Vec<_>>()),
        );
    }
    if let Some(v) = &tb.style {
        m.insert("style".into(), encode_style(v));
    }
    Json::Object(m)
}

fn encode_sparkline(sp: &XlsxSparkline) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("sparkline"));
    m.insert("name".into(), json!(sp.name));
    if let Some(v) = &sp.range {
        m.insert("range".into(), json!(v));
    }
    m.insert("targets".into(), json!(sp.targets));
    m.insert("sources".into(), json!(sp.sources));
    if let Some(v) = &sp.sparkline_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &sp.color {
        m.insert("color".into(), json!(v));
    }
    if let Some(v) = &sp.negative_color {
        m.insert("negativeColor".into(), json!(v));
    }
    if let Some(v) = sp.highlight_negative {
        m.insert("highlightNegative".into(), json!(v));
    }
    Json::Object(m)
}

/// Decodes [`XlsxObject`] from JSON (with optional out-of-band `binary_data` for images).
pub fn decode_object(v: &Json, binary_data: Option<Vec<u8>>) -> XlsxResult<XlsxObject> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("object must be a JSON object"))?;
    let kind = get_str(obj, "kind").ok_or_else(|| XlsxError::value("object missing kind"))?;
    match kind {
        "table" => {
            let cols = match obj.get("columns").and_then(Json::as_array) {
                Some(arr) => {
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let co = item
                            .as_object()
                            .ok_or_else(|| XlsxError::value("table column must be an object"))?;
                        out.push(XlsxTableColumn {
                            name: get_string(co, "name").unwrap_or_default(),
                            formula: get_string(co, "formula"),
                            total_function: get_string(co, "totalFunction"),
                            total_label: get_string(co, "totalLabel"),
                            total_formula: get_string(co, "totalFormula"),
                            total_cached: co
                                .get("totalCached")
                                .filter(|x| !x.is_null())
                                .map(decode_scalar)
                                .transpose()?,
                            filter_button: get_bool(co, "filterButton"),
                            body_style: co
                                .get("bodyStyle")
                                .filter(|x| !x.is_null())
                                .map(decode_style)
                                .transpose()?,
                        });
                    }
                    out
                }
                None => Vec::new(),
            };
            Ok(XlsxObject::Table(XlsxTable {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("table missing name"))?,
                range: get_string(obj, "range")
                    .ok_or_else(|| XlsxError::value("table missing range"))?,
                totals: get_bool(obj, "totals"),
                header: get_bool(obj, "header"),
                style: get_string(obj, "style"),
                filter: get_bool(obj, "filter"),
                filter_settings: obj
                    .get("filterSettings")
                    .filter(|x| !x.is_null())
                    .map(decode_filter)
                    .transpose()?,
                stripes: get_bool(obj, "stripes"),
                row_bands: get_bool(obj, "rowBands"),
                column_bands: get_bool(obj, "columnBands"),
                first_column: get_bool(obj, "firstColumn"),
                last_column: get_bool(obj, "lastColumn"),
                columns: cols,
            }))
        }
        "chart" => Ok(XlsxObject::Chart(decode_chart(v)?)),
        "image" => {
            let data = if let Some(b) = binary_data {
                b
            } else if let Some(b64) = get_str(obj, "dataBase64") {
                decode_b64(b64)?
            } else {
                return Err(XlsxError::value("image missing data"));
            };
            let fallback_png = match get_str(obj, "fallbackPngBase64") {
                Some(b64) => Some(decode_b64(b64)?),
                None => None,
            };
            let anchor = match obj.get("anchor") {
                Some(a) if !a.is_null() => decode_anchor_spec(a)?,
                _ => XlsxAnchorSpec::Range("A1".to_owned()),
            };
            Ok(XlsxObject::Image(XlsxImage {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("image missing name"))?,
                anchor,
                data,
                media_type: get_string(obj, "mediaType")
                    .ok_or_else(|| XlsxError::value("image missing mediaType"))?,
                fallback_png,
                alt: get_string(obj, "alt"),
                title: get_string(obj, "title"),
                link: obj
                    .get("link")
                    .filter(|x| !x.is_null())
                    .map(decode_link)
                    .transpose()?,
                placement: get_string(obj, "placement"),
                decorative: get_bool(obj, "decorative"),
            }))
        }
        "validation" | "conditionalFormat" => Ok(XlsxObject::Rule(decode_rule(v)?)),
        "textBox" => {
            let runs = match obj.get("runs").and_then(Json::as_array) {
                Some(arr) => Some(arr.iter().map(decode_run).collect::<XlsxResult<Vec<_>>>()?),
                None => None,
            };
            let anchor = match obj.get("anchor") {
                Some(a) if !a.is_null() => decode_anchor_spec(a)?,
                _ => XlsxAnchorSpec::Range("A1:D4".to_owned()),
            };
            Ok(XlsxObject::TextBox(XlsxTextBox {
                name: get_string(obj, "name")
                    .ok_or_else(|| XlsxError::value("textBox missing name"))?,
                anchor,
                text: get_string(obj, "text").unwrap_or_default(),
                text_ref: get_string(obj, "textRef"),
                link: obj
                    .get("link")
                    .filter(|x| !x.is_null())
                    .map(decode_link)
                    .transpose()?,
                runs,
                style: obj
                    .get("style")
                    .filter(|x| !x.is_null())
                    .map(decode_style)
                    .transpose()?,
            }))
        }
        "sparkline" => Ok(XlsxObject::Sparkline(XlsxSparkline {
            name: get_string(obj, "name")
                .ok_or_else(|| XlsxError::value("sparkline missing name"))?,
            range: get_string(obj, "range"),
            targets: get_str_vec(obj, "targets").unwrap_or_default(),
            sources: get_str_vec(obj, "sources").unwrap_or_default(),
            sparkline_type: get_string(obj, "type"),
            color: get_string(obj, "color"),
            negative_color: get_string(obj, "negativeColor"),
            highlight_negative: get_bool(obj, "highlightNegative"),
        })),
        other => Err(XlsxError::value(format!("unknown object kind {other:?}"))),
    }
}

/// Decodes [`XlsxRule`].
pub fn decode_rule(v: &Json) -> XlsxResult<XlsxRule> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("rule must be an object"))?;
    let condition = match obj.get("condition").and_then(Json::as_object) {
        Some(co) => {
            let thresholds = match co.get("thresholds").and_then(Json::as_array) {
                Some(arr) => {
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let to = item
                            .as_object()
                            .ok_or_else(|| XlsxError::value("threshold must be an object"))?;
                        let val_str = to.get("value").and_then(|x| match x {
                            Json::String(s) => Some(s.clone()),
                            Json::Number(n) => Some(n.to_string()),
                            _ => None,
                        });
                        out.push(XlsxThreshold {
                            threshold_type: get_string(to, "type")
                                .unwrap_or_else(|| "min".to_owned()),
                            value: val_str,
                            color: get_string(to, "color"),
                        });
                    }
                    Some(out)
                }
                None => None,
            };
            Some(XlsxCondition {
                thresholds,
                colors: get_str_vec(co, "colors"),
                icon_set: get_string(co, "iconSet"),
                reverse: get_bool(co, "reverse"),
                icons_only: get_bool(co, "iconsOnly"),
                show_value: get_bool(co, "showValue"),
                bar_color: get_string(co, "barColor"),
                negative_color: get_string(co, "negativeColor"),
                axis_color: get_string(co, "axisColor"),
                axis_position: get_string(co, "axisPosition"),
                border_color: get_string(co, "borderColor"),
                bar_border: get_bool(co, "barBorder"),
                direction: get_string(co, "direction"),
                gradient: get_bool(co, "gradient"),
                min_length: get_f64(co, "minLength"),
                max_length: get_f64(co, "maxLength"),
                rank: get_f64(co, "rank"),
                percent: get_bool(co, "percent"),
                bottom: get_bool(co, "bottom"),
                text: get_string(co, "text"),
                time_period: get_string(co, "timePeriod"),
                above_average: get_bool(co, "aboveAverage"),
                equal_average: get_bool(co, "equalAverage"),
                std_dev: get_f64(co, "stdDev"),
                x14_id: None,
            })
        }
        None => None,
    };
    Ok(XlsxRule {
        kind: get_string(obj, "kind").ok_or_else(|| XlsxError::value("rule missing kind"))?,
        name: get_string(obj, "name").ok_or_else(|| XlsxError::value("rule missing name"))?,
        range: get_string(obj, "range").ok_or_else(|| XlsxError::value("rule missing range"))?,
        rule_type: get_string(obj, "type").ok_or_else(|| XlsxError::value("rule missing type"))?,
        operator: get_string(obj, "operator"),
        formulas: get_str_vec(obj, "formulas").unwrap_or_default(),
        style: obj
            .get("style")
            .filter(|x| !x.is_null())
            .map(decode_style)
            .transpose()?,
        allow_blank: get_bool(obj, "allowBlank"),
        show_dropdown: get_bool(obj, "showDropdown"),
        priority: get_u32(obj, "priority"),
        stop_if_true: get_bool(obj, "stopIfTrue"),
        prompt_title: get_string(obj, "promptTitle"),
        prompt: get_string(obj, "prompt"),
        message: get_string(obj, "message"),
        error_title: get_string(obj, "errorTitle"),
        error_text: get_string(obj, "errorText").or_else(|| get_string(obj, "error")),
        error_style: get_string(obj, "errorStyle"),
        show_prompt: get_bool(obj, "showPrompt"),
        show_error: get_bool(obj, "showError"),
        condition,
    })
}

/// Decodes [`XlsxTableEdit`].
pub fn decode_table_edit(v: &Json) -> XlsxResult<XlsxTableEdit> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("table edit must be an object"))?;
    let rows = match obj.get("rows").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for row in arr {
                out.push(decode_row_write(row)?);
            }
            Some(out)
        }
        None => None,
    };
    let columns = match obj.get("columns").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let co = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("table column must be an object"))?;
                out.push(XlsxTableColumn {
                    name: get_string(co, "name").unwrap_or_default(),
                    formula: get_string(co, "formula"),
                    total_function: get_string(co, "totalFunction"),
                    total_label: get_string(co, "totalLabel"),
                    total_formula: get_string(co, "totalFormula"),
                    total_cached: co
                        .get("totalCached")
                        .filter(|x| !x.is_null())
                        .map(decode_scalar)
                        .transpose()?,
                    filter_button: get_bool(co, "filterButton"),
                    body_style: co
                        .get("bodyStyle")
                        .filter(|x| !x.is_null())
                        .map(decode_style)
                        .transpose()?,
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxTableEdit {
        index: get_u32(obj, "index"),
        append: get_bool(obj, "append"),
        delete_count: get_u32(obj, "deleteCount"),
        rows,
        columns,
    })
}
