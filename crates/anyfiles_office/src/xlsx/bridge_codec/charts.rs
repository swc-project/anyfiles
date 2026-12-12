use serde_json::{Map, Value as Json, json};

use super::cells::{decode_anchor_spec, encode_anchor_spec};
use super::values::{encode_scalar, get_bool, get_f64, get_string, get_u32};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;

fn encode_point_label(lb: &XlsxPointLabel) -> Json {
    let mut m = Map::new();
    m.insert("cell".into(), json!(lb.cell));
    if let Some(v) = &lb.cached {
        m.insert("cached".into(), json!(v));
    }
    if let Some(v) = &lb.position {
        m.insert("position".into(), json!(v));
    }
    Json::Object(m)
}

fn decode_point_label(v: &Json) -> XlsxResult<XlsxPointLabel> {
    if let Some(s) = v.as_str() {
        return Ok(XlsxPointLabel {
            cell: s.to_owned(),
            cached: None,
            position: None,
        });
    }
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("point label must be a string or object"))?;
    Ok(XlsxPointLabel {
        cell: get_string(obj, "cell")
            .ok_or_else(|| XlsxError::value("point label missing cell"))?,
        cached: get_string(obj, "cached"),
        position: get_string(obj, "position"),
    })
}

/// Encodes [`XlsxChart`].
pub fn encode_chart(c: &XlsxChart) -> Json {
    let mut m = Map::new();
    m.insert("kind".into(), json!("chart"));
    m.insert("name".into(), json!(c.name));
    m.insert("type".into(), json!(c.chart_type));
    m.insert("anchor".into(), encode_anchor_spec(&c.anchor));
    m.insert(
        "series".into(),
        json!(c.series.iter().map(encode_series).collect::<Vec<_>>()),
    );
    if let Some(v) = &c.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &c.title_ref {
        m.insert("titleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.legend {
        m.insert("legend".into(), json!(v));
    }
    if let Some(v) = &c.grouping {
        m.insert("grouping".into(), json!(v));
    }
    if let Some(v) = &c.x_title {
        m.insert("xTitle".into(), json!(v));
    }
    if let Some(v) = &c.x_title_ref {
        m.insert("xTitleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.y_title {
        m.insert("yTitle".into(), json!(v));
    }
    if let Some(v) = &c.y_title_ref {
        m.insert("yTitleRef".into(), encode_point_label(v));
    }
    if let Some(v) = &c.x_axis {
        m.insert("xAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.y_axis {
        m.insert("yAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.secondary_x_axis {
        m.insert("secondaryXAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.secondary_y_axis {
        m.insert("secondaryYAxis".into(), encode_chart_axis(v));
    }
    if let Some(v) = &c.display_blanks {
        m.insert("displayBlanks".into(), json!(v));
    }
    if let Some(v) = c.show_hidden_data {
        m.insert("showHiddenData".into(), json!(v));
    }
    if let Some(v) = c.hole_size {
        m.insert("holeSize".into(), json!(v));
    }
    if let Some(v) = c.wireframe {
        m.insert("wireframe".into(), json!(v));
    }
    if let Some(v) = c.style_index {
        m.insert("styleIndex".into(), json!(v));
    }
    if let Some(dt) = &c.data_table {
        let mut dtm = Map::new();
        if let Some(v) = dt.horizontal {
            dtm.insert("horizontal".into(), json!(v));
        }
        if let Some(v) = dt.vertical {
            dtm.insert("vertical".into(), json!(v));
        }
        if let Some(v) = dt.outline {
            dtm.insert("outline".into(), json!(v));
        }
        if let Some(v) = dt.legend_keys {
            dtm.insert("legendKeys".into(), json!(v));
        }
        m.insert("dataTable".into(), Json::Object(dtm));
    }
    Json::Object(m)
}

fn encode_series(s: &XlsxSeries) -> Json {
    let mut m = Map::new();
    m.insert("values".into(), json!(s.values));
    if let Some(v) = &s.name {
        m.insert("name".into(), json!(v));
    }
    if let Some(v) = &s.name_ref {
        m.insert("nameRef".into(), encode_point_label(v));
    }
    if let Some(v) = &s.categories {
        m.insert("categories".into(), json!(v));
    }
    if let Some(v) = &s.x_values {
        m.insert("xValues".into(), json!(v));
    }
    if let Some(v) = &s.bubble_sizes {
        m.insert("bubbleSizes".into(), json!(v));
    }
    if let Some(v) = &s.axis {
        m.insert("axis".into(), json!(v));
    }
    if let Some(v) = &s.series_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &s.color {
        m.insert("color".into(), json!(v));
    }
    if let Some(l) = &s.labels {
        let mut lm = Map::new();
        if let Some(v) = l.value {
            lm.insert("value".into(), json!(v));
        }
        if let Some(v) = l.percentage {
            lm.insert("percentage".into(), json!(v));
        }
        if let Some(v) = l.category {
            lm.insert("category".into(), json!(v));
        }
        if let Some(v) = l.series {
            lm.insert("series".into(), json!(v));
        }
        if let Some(v) = &l.position {
            lm.insert("position".into(), json!(v));
        }
        if let Some(v) = &l.number_format {
            lm.insert("numberFormat".into(), json!(v));
        }
        m.insert("labels".into(), Json::Object(lm));
    }
    if let Some(tr) = &s.trendline {
        let mut tm = Map::new();
        if let Some(v) = &tr.trend_type {
            tm.insert("type".into(), json!(v));
        }
        if let Some(v) = tr.order {
            tm.insert("order".into(), json!(v));
        }
        if let Some(v) = tr.period {
            tm.insert("period".into(), json!(v));
        }
        m.insert("trendline".into(), Json::Object(tm));
    }
    if let Some(mk) = &s.marker {
        let mut mm = Map::new();
        mm.insert("symbol".into(), json!(mk.symbol));
        if let Some(v) = mk.size {
            mm.insert("size".into(), json!(v));
        }
        if let Some(v) = &mk.fill {
            mm.insert("fill".into(), json!(v));
        }
        if let Some(v) = &mk.border {
            mm.insert("border".into(), json!(v));
        }
        m.insert("marker".into(), Json::Object(mm));
    }
    if let Some(ebs) = &s.error_bars {
        m.insert(
            "errorBars".into(),
            json!(
                ebs.iter()
                    .map(|eb| {
                        let mut em = Map::new();
                        em.insert("axis".into(), json!(eb.axis));
                        em.insert("type".into(), json!(eb.err_type));
                        if let Some(v) = &eb.direction {
                            em.insert("direction".into(), json!(v));
                        }
                        if let Some(v) = eb.value {
                            em.insert("value".into(), json!(v));
                        }
                        if let Some(v) = &eb.plus {
                            em.insert("plus".into(), json!(v));
                        }
                        if let Some(v) = &eb.minus {
                            em.insert("minus".into(), json!(v));
                        }
                        Json::Object(em)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(pts) = &s.points {
        m.insert(
            "points".into(),
            json!(
                pts.iter()
                    .map(|p| {
                        let mut pm = Map::new();
                        pm.insert("index".into(), json!(p.index));
                        if let Some(lb) = &p.label {
                            pm.insert("label".into(), encode_point_label(lb));
                        }
                        if let Some(v) = &p.fill {
                            pm.insert("fill".into(), json!(v));
                        }
                        if let Some(v) = &p.border {
                            pm.insert("border".into(), json!(v));
                        }
                        Json::Object(pm)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(cc) = &s.category_cache {
        match cc {
            XlsxCategoryCache::Strings(v) => {
                m.insert("categoryCache".into(), json!(v));
            }
            XlsxCategoryCache::Numbers(v) => {
                m.insert("categoryCache".into(), json!(v));
            }
        }
    }
    if let Some(vc) = &s.value_cache {
        m.insert("valueCache".into(), json!(vc));
    }
    Json::Object(m)
}

fn encode_chart_axis(a: &XlsxChartAxis) -> Json {
    let mut m = Map::new();
    if let Some(v) = &a.title {
        m.insert("title".into(), json!(v));
    }
    if let Some(v) = &a.axis_type {
        m.insert("type".into(), json!(v));
    }
    if let Some(v) = &a.base_time_unit {
        m.insert("baseTimeUnit".into(), json!(v));
    }
    if let Some(v) = &a.major_time_unit {
        m.insert("majorTimeUnit".into(), json!(v));
    }
    if let Some(v) = &a.minor_time_unit {
        m.insert("minorTimeUnit".into(), json!(v));
    }
    if let Some(v) = a.min {
        m.insert("min".into(), json!(v));
    }
    if let Some(v) = a.max {
        m.insert("max".into(), json!(v));
    }
    if let Some(v) = a.major_unit {
        m.insert("majorUnit".into(), json!(v));
    }
    if let Some(v) = a.minor_unit {
        m.insert("minorUnit".into(), json!(v));
    }
    if let Some(v) = a.log_base {
        m.insert("logBase".into(), json!(v));
    }
    if let Some(v) = a.reverse {
        m.insert("reverse".into(), json!(v));
    }
    if let Some(v) = &a.number_format {
        m.insert("numberFormat".into(), json!(v));
    }
    Json::Object(m)
}

fn decode_chart_axis(v: &Json) -> XlsxResult<XlsxChartAxis> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart axis must be an object"))?;
    Ok(XlsxChartAxis {
        title: get_string(obj, "title"),
        axis_type: get_string(obj, "type"),
        base_time_unit: get_string(obj, "baseTimeUnit").or_else(|| get_string(obj, "baseUnit")),
        major_time_unit: get_string(obj, "majorTimeUnit"),
        minor_time_unit: get_string(obj, "minorTimeUnit"),
        min: get_f64(obj, "min"),
        max: get_f64(obj, "max"),
        major_unit: get_f64(obj, "majorUnit"),
        minor_unit: get_f64(obj, "minorUnit"),
        log_base: get_f64(obj, "logBase"),
        reverse: get_bool(obj, "reverse").or_else(|| get_bool(obj, "reversed")),
        number_format: get_string(obj, "numberFormat"),
    })
}

/// Decodes [`XlsxChart`].
pub fn decode_chart(v: &Json) -> XlsxResult<XlsxChart> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart must be an object"))?;
    let series_arr = obj
        .get("series")
        .and_then(Json::as_array)
        .ok_or_else(|| XlsxError::value("chart missing series array"))?;
    let mut series = Vec::with_capacity(series_arr.len());
    for item in series_arr {
        series.push(decode_series(item)?);
    }
    let anchor = match obj.get("anchor") {
        Some(a) if !a.is_null() => decode_anchor_spec(a)?,
        _ => XlsxAnchorSpec::Range("A1:H15".to_owned()),
    };
    let data_table = match obj.get("dataTable") {
        Some(Json::Bool(true)) => Some(XlsxChartDataTable {
            horizontal: Some(true),
            vertical: Some(true),
            outline: Some(true),
            legend_keys: Some(true),
        }),
        Some(Json::Object(dto)) => Some(XlsxChartDataTable {
            horizontal: get_bool(dto, "horizontal"),
            vertical: get_bool(dto, "vertical"),
            outline: get_bool(dto, "outline"),
            legend_keys: get_bool(dto, "legendKeys"),
        }),
        _ => None,
    };
    Ok(XlsxChart {
        name: get_string(obj, "name").unwrap_or_else(|| "Chart".to_owned()),
        chart_type: get_string(obj, "type")
            .ok_or_else(|| XlsxError::value("chart missing type"))?,
        anchor,
        series,
        title: get_string(obj, "title"),
        title_ref: obj
            .get("titleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        legend: get_string(obj, "legend"),
        grouping: get_string(obj, "grouping"),
        x_title: get_string(obj, "xTitle"),
        x_title_ref: obj
            .get("xTitleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        y_title: get_string(obj, "yTitle"),
        y_title_ref: obj
            .get("yTitleRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        x_axis: obj
            .get("xAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        y_axis: obj
            .get("yAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        secondary_x_axis: obj
            .get("secondaryXAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        secondary_y_axis: obj
            .get("secondaryYAxis")
            .filter(|x| !x.is_null())
            .map(decode_chart_axis)
            .transpose()?,
        display_blanks: get_string(obj, "displayBlanks"),
        show_hidden_data: get_bool(obj, "showHiddenData"),
        hole_size: get_u32(obj, "holeSize"),
        wireframe: get_bool(obj, "wireframe"),
        style_index: get_u32(obj, "styleIndex"),
        data_table,
    })
}

fn decode_series(v: &Json) -> XlsxResult<XlsxSeries> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("chart series must be an object"))?;
    let labels = obj
        .get("labels")
        .and_then(Json::as_object)
        .map(|lo| XlsxLabel {
            value: get_bool(lo, "value").or_else(|| get_bool(lo, "showValue")),
            percentage: get_bool(lo, "percentage").or_else(|| get_bool(lo, "showPercent")),
            category: get_bool(lo, "category").or_else(|| get_bool(lo, "showCategory")),
            series: get_bool(lo, "series").or_else(|| get_bool(lo, "showSeries")),
            position: get_string(lo, "position"),
            number_format: get_string(lo, "numberFormat"),
        });
    let trendline = obj
        .get("trendline")
        .and_then(Json::as_object)
        .map(|to| XlsxTrendline {
            trend_type: get_string(to, "type"),
            order: get_u32(to, "order"),
            period: get_u32(to, "period"),
        });
    let marker = obj
        .get("marker")
        .and_then(Json::as_object)
        .map(|mo| XlsxChartMarker {
            symbol: get_string(mo, "symbol").unwrap_or_else(|| "circle".to_owned()),
            size: get_u32(mo, "size"),
            fill: get_string(mo, "fill"),
            border: get_string(mo, "border"),
        });
    let parse_eb = |eo: &Map<String, Json>| XlsxErrorBars {
        axis: get_string(eo, "axis").unwrap_or_else(|| "y".to_owned()),
        err_type: get_string(eo, "type").unwrap_or_else(|| "fixed".to_owned()),
        direction: get_string(eo, "direction"),
        value: get_f64(eo, "value"),
        plus: get_string(eo, "plus"),
        minus: get_string(eo, "minus"),
    };
    let error_bars = match obj.get("errorBars") {
        Some(Json::Array(arr)) => Some(
            arr.iter()
                .filter_map(Json::as_object)
                .map(parse_eb)
                .collect::<Vec<_>>(),
        ),
        Some(Json::Object(eo)) => Some(vec![parse_eb(eo)]),
        _ => None,
    };
    let points = match obj.get("points").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let po = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("series point must be an object"))?;
                let label = po
                    .get("label")
                    .filter(|x| !x.is_null())
                    .map(decode_point_label)
                    .transpose()?;
                out.push(XlsxSeriesPoint {
                    index: get_u32(po, "index").unwrap_or(0),
                    label,
                    fill: get_string(po, "fill"),
                    border: get_string(po, "border"),
                });
            }
            Some(out)
        }
        None => None,
    };
    let category_cache = match obj.get("categoryCache").and_then(Json::as_array) {
        Some(arr) => {
            let all_nums = arr.iter().all(|x| x.is_number() || x.is_null());
            if all_nums && arr.iter().any(Json::is_number) {
                Some(XlsxCategoryCache::Numbers(
                    arr.iter().map(Json::as_f64).collect(),
                ))
            } else {
                Some(XlsxCategoryCache::Strings(
                    arr.iter()
                        .map(|x| match x {
                            Json::Null => None,
                            Json::String(s) => Some(s.clone()),
                            Json::Number(n) => Some(n.to_string()),
                            other => Some(other.to_string()),
                        })
                        .collect(),
                ))
            }
        }
        None => None,
    };
    let value_cache = obj
        .get("valueCache")
        .and_then(Json::as_array)
        .map(|arr| arr.iter().map(Json::as_f64).collect::<Vec<_>>());
    Ok(XlsxSeries {
        name: get_string(obj, "name"),
        name_ref: obj
            .get("nameRef")
            .filter(|x| !x.is_null())
            .map(decode_point_label)
            .transpose()?,
        values: get_string(obj, "values")
            .ok_or_else(|| XlsxError::value("chart series missing values"))?,
        categories: get_string(obj, "categories"),
        x_values: get_string(obj, "xValues"),
        bubble_sizes: get_string(obj, "bubbleSizes"),
        axis: get_string(obj, "axis"),
        series_type: get_string(obj, "type"),
        color: get_string(obj, "color"),
        labels,
        trendline,
        marker,
        error_bars,
        points,
        category_cache,
        value_cache,
    })
}

/// Encodes [`XlsxChartCache`].
pub fn encode_chart_cache(cc: &XlsxChartCache) -> Json {
    let mut m = Map::new();
    m.insert("name".into(), json!(cc.name));
    if let Some(c) = &cc.categories {
        m.insert(
            "categories".into(),
            json!(c.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    if let Some(v) = &cc.values {
        m.insert(
            "values".into(),
            json!(v.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    if let Some(x) = &cc.x_values {
        m.insert(
            "xValues".into(),
            json!(x.iter().map(encode_scalar).collect::<Vec<_>>()),
        );
    }
    Json::Object(m)
}
