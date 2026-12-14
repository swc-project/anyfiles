use serde_json::{Map, Value as Json, json};

use super::objects::{decode_filter, encode_filter};
use super::values::{
    decode_b64, encode_b64, get_bool, get_f64, get_str, get_str_vec, get_string, get_u32,
};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::*;

// ---------------------------------------------------------------------------
// Sheet Layout

/// Encodes [`XlsxLayout`].
pub fn encode_layout(l: &XlsxLayout) -> Json {
    let mut m = Map::new();
    if let Some(v) = l.freeze_rows {
        m.insert("freezeRows".into(), json!(v));
    }
    if let Some(v) = l.freeze_columns {
        m.insert("freezeColumns".into(), json!(v));
    }
    if let Some(v) = &l.auto_filter {
        m.insert("autoFilter".into(), json!(v));
    }
    if let Some(v) = &l.filter {
        m.insert("filter".into(), encode_filter(v));
    }
    if let Some(v) = &l.orientation {
        m.insert("orientation".into(), json!(v));
    }
    if let Some(v) = l.paper_size {
        m.insert("paperSize".into(), json!(v));
    }
    if let Some(v) = &l.print_area {
        m.insert("printArea".into(), json!(v));
    }
    if let Some(v) = &l.print_areas {
        m.insert("printAreas".into(), json!(v));
    }
    if let Some(v) = &l.print_area_encoding {
        m.insert("printAreaEncoding".into(), json!(v));
    }
    if let Some(v) = &l.repeat_rows {
        m.insert("repeatRows".into(), json!(v));
    }
    if let Some(v) = &l.repeat_columns {
        m.insert("repeatColumns".into(), json!(v));
    }
    if let Some(v) = l.grid_lines {
        m.insert("gridLines".into(), json!(v));
    }
    if let Some(v) = l.fit_width {
        m.insert("fitWidth".into(), json!(v));
    }
    if let Some(v) = l.fit_height {
        m.insert("fitHeight".into(), json!(v));
    }
    if let Some(v) = l.scale {
        m.insert("scale".into(), json!(v));
    }
    if let Some(v) = l.print_grid_lines {
        m.insert("printGridLines".into(), json!(v));
    }
    if let Some(v) = l.print_headings {
        m.insert("printHeadings".into(), json!(v));
    }
    if let Some(v) = l.black_and_white {
        m.insert("blackAndWhite".into(), json!(v));
    }
    if let Some(v) = l.draft_quality {
        m.insert("draftQuality".into(), json!(v));
    }
    if let Some(v) = l.horizontal_dpi {
        m.insert("horizontalDpi".into(), json!(v));
    }
    if let Some(v) = l.vertical_dpi {
        m.insert("verticalDpi".into(), json!(v));
    }
    if let Some(v) = &l.print_errors {
        m.insert("printErrors".into(), json!(v));
    }
    if let Some(v) = &l.cell_comments {
        m.insert("cellComments".into(), json!(v));
    }
    if let Some(v) = l.first_page_number {
        m.insert("firstPageNumber".into(), json!(v));
    }
    if let Some(v) = &l.page_order {
        m.insert("pageOrder".into(), json!(v));
    }
    if let Some(v) = l.center_horizontal {
        m.insert("centerHorizontal".into(), json!(v));
    }
    if let Some(v) = l.center_vertical {
        m.insert("centerVertical".into(), json!(v));
    }
    if let Some(mg) = &l.margins {
        m.insert("margins".into(), encode_margins(mg));
    }
    if let Some(h) = &l.headers {
        let mut hm = Map::new();
        if let Some(v) = &h.odd_header {
            hm.insert("oddHeader".into(), json!(v));
        }
        if let Some(v) = &h.odd_footer {
            hm.insert("oddFooter".into(), json!(v));
        }
        if let Some(v) = &h.even_header {
            hm.insert("evenHeader".into(), json!(v));
        }
        if let Some(v) = &h.even_footer {
            hm.insert("evenFooter".into(), json!(v));
        }
        if let Some(v) = &h.first_header {
            hm.insert("firstHeader".into(), json!(v));
        }
        if let Some(v) = &h.first_footer {
            hm.insert("firstFooter".into(), json!(v));
        }
        if let Some(v) = h.different_odd_even {
            hm.insert("differentOddEven".into(), json!(v));
        }
        if let Some(v) = h.different_first {
            hm.insert("differentFirst".into(), json!(v));
        }
        m.insert("headers".into(), Json::Object(hm));
    }
    if let Some(his) = &l.headers_images {
        m.insert(
            "headersImages".into(),
            json!(
                his.iter()
                    .map(|hi| {
                        let mut him = Map::new();
                        him.insert("section".into(), json!(hi.section));
                        him.insert("page".into(), json!(hi.page));
                        him.insert("dataBase64".into(), json!(encode_b64(&hi.data)));
                        him.insert("mediaType".into(), json!(hi.media_type));
                        if let Some(v) = hi.width {
                            him.insert("width".into(), json!(v));
                        }
                        if let Some(v) = hi.height {
                            him.insert("height".into(), json!(v));
                        }
                        Json::Object(him)
                    })
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(v) = &l.row_breaks {
        m.insert("rowBreaks".into(), json!(v));
    }
    if let Some(v) = &l.column_breaks {
        m.insert("columnBreaks".into(), json!(v));
    }
    if let Some(v) = &l.row_break_spans {
        m.insert("rowBreakSpans".into(), encode_page_breaks(v));
    }
    if let Some(v) = &l.column_break_spans {
        m.insert("columnBreakSpans".into(), encode_page_breaks(v));
    }
    if let Some(v) = &l.tab_color {
        m.insert("tabColor".into(), json!(v));
    }
    if let Some(v) = l.default_row_height {
        m.insert("defaultRowHeight".into(), json!(v));
    }
    if let Some(v) = l.default_rows_hidden {
        m.insert("defaultRowsHidden".into(), json!(v));
    }
    if let Some(v) = l.default_column_width {
        m.insert("defaultColumnWidth".into(), json!(v));
    }
    if let Some(v) = l.summary_below {
        m.insert("summaryBelow".into(), json!(v));
    }
    if let Some(v) = l.summary_right {
        m.insert("summaryRight".into(), json!(v));
    }
    if let Some(v) = &l.default_date_format {
        m.insert("defaultDateFormat".into(), json!(v));
    }
    if let Some(v) = &l.view {
        m.insert("view".into(), encode_view(v));
    }
    if let Some(p_opt) = &l.protection {
        match p_opt {
            None => {
                m.insert("protection".into(), Json::Null);
            }
            Some(p) => {
                m.insert("protection".into(), encode_protection(p));
            }
        }
    }
    if let Some(ies) = &l.ignored_errors {
        m.insert(
            "ignoredErrors".into(),
            json!(
                ies.iter()
                    .map(|e| json!({"range": e.range, "types": e.types}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn encode_page_breaks(pbs: &[XlsxPageBreak]) -> Json {
    json!(
        pbs.iter()
            .map(|pb| {
                let mut m = Map::new();
                m.insert("after".into(), json!(pb.after));
                if let Some(v) = pb.first {
                    m.insert("first".into(), json!(v));
                }
                if let Some(v) = pb.last {
                    m.insert("last".into(), json!(v));
                }
                Json::Object(m)
            })
            .collect::<Vec<_>>()
    )
}

fn decode_page_breaks(arr: &[Json]) -> XlsxResult<Vec<XlsxPageBreak>> {
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| XlsxError::value("page break must be an object"))?;
        out.push(XlsxPageBreak {
            after: get_u32(obj, "after")
                .ok_or_else(|| XlsxError::value("page break missing after"))?,
            first: get_u32(obj, "first"),
            last: get_u32(obj, "last"),
        });
    }
    Ok(out)
}

fn encode_view(v: &XlsxView) -> Json {
    let mut m = Map::new();
    if let Some(x) = &v.mode {
        m.insert("mode".into(), json!(x));
    }
    if let Some(x) = v.zoom {
        m.insert("zoom".into(), json!(x));
    }
    if let Some(x) = v.normal_zoom {
        m.insert("normalZoom".into(), json!(x));
    }
    if let Some(x) = v.right_to_left {
        m.insert("rightToLeft".into(), json!(x));
    }
    if let Some(x) = v.show_headings {
        m.insert("showHeadings".into(), json!(x));
    }
    if let Some(x) = v.show_ruler {
        m.insert("showRuler".into(), json!(x));
    }
    if let Some(x) = v.show_zeros {
        m.insert("showZeros".into(), json!(x));
    }
    if let Some(x) = &v.top_left {
        m.insert("topLeft".into(), json!(x));
    }
    if let Some(x) = &v.pane_top_left {
        m.insert("paneTopLeft".into(), json!(x));
    }
    if let Some(x) = &v.active_cell {
        m.insert("activeCell".into(), json!(x));
    }
    if let Some(x) = &v.selection {
        m.insert("selection".into(), json!(x));
    }
    if let Some(x) = v.split_x {
        m.insert("splitX".into(), json!(x));
    }
    if let Some(x) = v.split_y {
        m.insert("splitY".into(), json!(x));
    }
    if let Some(x) = &v.active_pane {
        m.insert("activePane".into(), json!(x));
    }
    if let Some(x) = &v.state {
        m.insert("state".into(), json!(x));
    }
    Json::Object(m)
}

fn decode_view(v: &Json) -> XlsxResult<XlsxView> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("view must be an object"))?;
    Ok(XlsxView {
        mode: get_string(obj, "mode"),
        zoom: get_f64(obj, "zoom"),
        normal_zoom: get_f64(obj, "normalZoom"),
        right_to_left: get_bool(obj, "rightToLeft"),
        show_headings: get_bool(obj, "showHeadings"),
        show_ruler: get_bool(obj, "showRuler"),
        show_zeros: get_bool(obj, "showZeros"),
        top_left: get_string(obj, "topLeft"),
        pane_top_left: get_string(obj, "paneTopLeft"),
        active_cell: get_string(obj, "activeCell"),
        selection: get_string(obj, "selection"),
        split_x: get_f64(obj, "splitX"),
        split_y: get_f64(obj, "splitY"),
        active_pane: get_string(obj, "activePane"),
        state: get_string(obj, "state"),
    })
}

fn encode_protection(p: &XlsxProtection) -> Json {
    let mut m = Map::new();
    if let Some(v) = &p.allowed {
        m.insert("allowed".into(), json!(v));
    }
    if let Some(v) = p.spin_count {
        m.insert("spinCount".into(), json!(v));
    }
    if let Some(ers) = &p.editable_ranges {
        m.insert(
            "editableRanges".into(),
            json!(
                ers.iter()
                    .map(|e| json!({"name": e.name, "range": e.range}))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Json::Object(m)
}

fn decode_protection(v: &Json) -> XlsxResult<XlsxProtection> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("protection must be an object"))?;
    let editable_ranges = match obj.get("editableRanges").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let eo = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("editableRange must be an object"))?;
                out.push(XlsxEditableRange {
                    name: get_string(eo, "name").unwrap_or_default(),
                    range: get_string(eo, "range").unwrap_or_default(),
                    password: get_string(eo, "password"),
                });
            }
            Some(out)
        }
        None => None,
    };
    Ok(XlsxProtection {
        password: get_string(obj, "password"),
        legacy_password_hash: None,
        hash_algorithm: None,
        hash_value: None,
        salt_value: None,
        spin_count: get_u32(obj, "spinCount"),
        allowed: get_str_vec(obj, "allowed").or_else(|| get_str_vec(obj, "allow")),
        editable_ranges,
    })
}

/// Encodes [`XlsxMargins`].
pub(super) fn encode_margins(mg: &XlsxMargins) -> Json {
    let mut mm = Map::new();
    if let Some(v) = mg.left {
        mm.insert("left".into(), json!(v));
    }
    if let Some(v) = mg.right {
        mm.insert("right".into(), json!(v));
    }
    if let Some(v) = mg.top {
        mm.insert("top".into(), json!(v));
    }
    if let Some(v) = mg.bottom {
        mm.insert("bottom".into(), json!(v));
    }
    if let Some(v) = mg.header {
        mm.insert("header".into(), json!(v));
    }
    if let Some(v) = mg.footer {
        mm.insert("footer".into(), json!(v));
    }
    Json::Object(mm)
}

/// Decodes [`XlsxLayout`].
pub fn decode_layout(v: &Json) -> XlsxResult<XlsxLayout> {
    let obj = v
        .as_object()
        .ok_or_else(|| XlsxError::value("layout must be an object"))?;
    let opt_opt_str = |k: &str| -> Option<Option<String>> {
        obj.get(k).map(|val| val.as_str().map(str::to_owned))
    };
    let margins = obj
        .get("margins")
        .and_then(Json::as_object)
        .map(|mo| XlsxMargins {
            left: get_f64(mo, "left"),
            right: get_f64(mo, "right"),
            top: get_f64(mo, "top"),
            bottom: get_f64(mo, "bottom"),
            header: get_f64(mo, "header"),
            footer: get_f64(mo, "footer"),
        });
    let headers = obj
        .get("headers")
        .and_then(Json::as_object)
        .map(|ho| XlsxHeaders {
            odd_header: get_string(ho, "oddHeader"),
            odd_footer: get_string(ho, "oddFooter"),
            even_header: get_string(ho, "evenHeader"),
            even_footer: get_string(ho, "evenFooter"),
            first_header: get_string(ho, "firstHeader"),
            first_footer: get_string(ho, "firstFooter"),
            different_odd_even: get_bool(ho, "differentOddEven"),
            different_first: get_bool(ho, "differentFirst"),
        });
    let headers_images = match obj.get("headersImages").and_then(Json::as_array) {
        Some(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let ho = item
                    .as_object()
                    .ok_or_else(|| XlsxError::value("headerImage must be an object"))?;
                let b64 = get_str(ho, "dataBase64")
                    .ok_or_else(|| XlsxError::value("headerImage missing dataBase64"))?;
                out.push(XlsxHeaderImage {
                    section: get_string(ho, "section").unwrap_or_else(|| "center".to_owned()),
                    page: get_string(ho, "page").unwrap_or_else(|| "oddHeader".to_owned()),
                    data: decode_b64(b64)?,
                    media_type: get_string(ho, "mediaType")
                        .unwrap_or_else(|| "image/png".to_owned()),
                    width: get_f64(ho, "width"),
                    height: get_f64(ho, "height"),
                });
            }
            Some(out)
        }
        None => None,
    };
    let row_breaks = obj.get("rowBreaks").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_u64().and_then(|v| u32::try_from(v).ok()))
            .collect()
    });
    let column_breaks = obj.get("columnBreaks").and_then(Json::as_array).map(|arr| {
        arr.iter()
            .filter_map(|x| x.as_u64().and_then(|v| u32::try_from(v).ok()))
            .collect()
    });
    let row_break_spans = match obj.get("rowBreakSpans").and_then(Json::as_array) {
        Some(arr) => Some(decode_page_breaks(arr)?),
        None => None,
    };
    let column_break_spans = match obj.get("columnBreakSpans").and_then(Json::as_array) {
        Some(arr) => Some(decode_page_breaks(arr)?),
        None => None,
    };
    let protection = match obj.get("protection") {
        None => None,
        Some(Json::Null) => Some(None),
        Some(p) => Some(Some(decode_protection(p)?)),
    };
    let ignored_errors = obj
        .get("ignoredErrors")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_object)
                .map(|eo| XlsxIgnoredError {
                    range: get_string(eo, "range").unwrap_or_default(),
                    types: get_str_vec(eo, "types")
                        .or_else(|| get_str_vec(eo, "errors"))
                        .unwrap_or_default(),
                })
                .collect()
        });
    Ok(XlsxLayout {
        freeze_rows: get_u32(obj, "freezeRows"),
        freeze_columns: get_u32(obj, "freezeColumns"),
        auto_filter: opt_opt_str("autoFilter"),
        filter: obj
            .get("filter")
            .filter(|x| !x.is_null())
            .map(decode_filter)
            .transpose()?,
        orientation: get_string(obj, "orientation"),
        paper_size: get_u32(obj, "paperSize"),
        print_area: opt_opt_str("printArea"),
        print_areas: get_str_vec(obj, "printAreas"),
        print_area_encoding: get_string(obj, "printAreaEncoding"),
        repeat_rows: opt_opt_str("repeatRows"),
        repeat_columns: opt_opt_str("repeatColumns"),
        grid_lines: get_bool(obj, "gridLines"),
        fit_width: get_u32(obj, "fitWidth"),
        fit_height: get_u32(obj, "fitHeight"),
        scale: get_u32(obj, "scale"),
        print_grid_lines: get_bool(obj, "printGridLines"),
        print_headings: get_bool(obj, "printHeadings"),
        black_and_white: get_bool(obj, "blackAndWhite"),
        draft_quality: get_bool(obj, "draftQuality"),
        horizontal_dpi: get_u32(obj, "horizontalDpi"),
        vertical_dpi: get_u32(obj, "verticalDpi"),
        print_errors: get_string(obj, "printErrors"),
        cell_comments: get_string(obj, "cellComments"),
        first_page_number: get_u32(obj, "firstPageNumber"),
        page_order: get_string(obj, "pageOrder"),
        center_horizontal: get_bool(obj, "centerHorizontal"),
        center_vertical: get_bool(obj, "centerVertical"),
        margins,
        headers,
        headers_images,
        row_breaks,
        column_breaks,
        row_break_spans,
        column_break_spans,
        tab_color: get_string(obj, "tabColor"),
        default_row_height: get_f64(obj, "defaultRowHeight"),
        default_rows_hidden: get_bool(obj, "defaultRowsHidden"),
        default_column_width: get_f64(obj, "defaultColumnWidth"),
        summary_below: get_bool(obj, "summaryBelow"),
        summary_right: get_bool(obj, "summaryRight"),
        default_date_format: get_string(obj, "defaultDateFormat"),
        view: obj
            .get("view")
            .filter(|x| !x.is_null())
            .map(decode_view)
            .transpose()?,
        protection,
        ignored_errors,
    })
}
