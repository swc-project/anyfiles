//! Report object serialization and parsing: Excel Tables, AutoFilters, Drawings (Images,
//! Charts, TextBoxes), Comments/Notes, Data Validations, Conditional Formatting, Sparklines,
//! and Worksheet Protection hashing.

use sha2::{Digest, Sha512};

use crate::ooxml::ns::{self, ASVG, Dialect, SPREADSHEET_DRAWING, SPREADSHEETML, X14, XM};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange, parse_internal_single_cell_ref};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::{
    StyleSheet, build_color_element, normalize_color_token, parse_color_element,
};
use crate::xlsx::types::{
    XlsxAnchor, XlsxAnchorSpec, XlsxCondition, XlsxDateGroup, XlsxFilter, XlsxFilterColumn,
    XlsxImage, XlsxLink, XlsxMarker, XlsxNote, XlsxNoteEntry, XlsxProtection, XlsxRule, XlsxRun,
    XlsxSortKey, XlsxSparkline, XlsxTable, XlsxTableColumn, XlsxTextBox, XlsxThreshold,
};

/// EMUs per 96-DPI pixel (`914400 / 96 = 9525`).
pub const EMU_PER_PIXEL: f64 = 9525.0;

/// Minimal valid 1x1 transparent PNG used as fallback when embedding an SVG without a caller-supplied PNG.
pub const PLACEHOLDER_PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// Parses intrinsic `(width_px, height_px)` from PNG, JPEG, GIF, or BMP headers (at 96 DPI fallback).
pub fn intrinsic_image_dimensions(data: &[u8], media_type: &str) -> (f64, f64) {
    // PNG: signature + IHDR
    if data.len() >= 24 && &data[..8] == b"\x89PNG\r\n\x1a\n" && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // GIF: GIF87a / GIF89a
    if data.len() >= 10 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a") {
        let w = u16::from_le_bytes([data[6], data[7]]);
        let h = u16::from_le_bytes([data[8], data[9]]);
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // BMP: BM header + DIB header
    if data.len() >= 26 && &data[..2] == b"BM" {
        let w = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
        let h = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // JPEG: scan for SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2usize;
        while i + 4 < data.len() {
            if data[i] != 0xFF {
                break;
            }
            while i < data.len() && data[i] == 0xFF {
                i += 1;
            }
            if i >= data.len() {
                break;
            }
            let marker = data[i];
            i += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 2 > data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > data.len() {
                break;
            }
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && seg_len >= 7
            {
                let h = u16::from_be_bytes([data[i + 3], data[i + 4]]);
                let w = u16::from_be_bytes([data[i + 5], data[i + 6]]);
                if w > 0 && h > 0 {
                    return (f64::from(w), f64::from(h));
                }
            }
            i += seg_len;
        }
    }
    let _ = media_type;
    (100.0, 100.0)
}

/// Returns the canonical file extension for an image MIME type.
pub fn image_extension_for_media_type(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "image/x-wmf" | "image/wmf" => "wmf",
        "image/x-emf" | "image/emf" => "emf",
        _ => "bin",
    }
}

// ---------------------------------------------------------------------------
// AutoFilter parsing & serialization

/// Parses an `<autoFilter>` XML element into an [`XlsxFilter`].
pub fn parse_autofilter_element(el: &XmlElement) -> Option<XlsxFilter> {
    let range = el.attr("ref")?.to_owned();
    let mut columns = Vec::new();
    for fc in el.children_named(Some(SPREADSHEETML), "filterColumn") {
        let col_id = fc.attr("colId").and_then(|s| s.parse::<u32>().ok());
        if let Some(filters) = fc.child(Some(SPREADSHEETML), "filters") {
            let blank = filters.attr("blank").map(|v| v == "1" || v == "true");
            let values: Vec<String> = filters
                .children_named(Some(SPREADSHEETML), "filter")
                .filter_map(|f| f.attr("val").map(str::to_owned))
                .collect();
            let date_groups: Vec<XlsxDateGroup> = filters
                .children_named(Some(SPREADSHEETML), "dateGroupItem")
                .filter_map(|dg| {
                    let unit = dg.attr("dateTimeGrouping")?.to_owned();
                    let year = dg.attr("year")?.parse::<i32>().ok()?;
                    Some(XlsxDateGroup {
                        unit,
                        year,
                        month: dg.attr("month").and_then(|s| s.parse::<u32>().ok()),
                        day: dg.attr("day").and_then(|s| s.parse::<u32>().ok()),
                        hour: dg.attr("hour").and_then(|s| s.parse::<u32>().ok()),
                        minute: dg.attr("minute").and_then(|s| s.parse::<u32>().ok()),
                        second: dg.attr("second").and_then(|s| s.parse::<u32>().ok()),
                    })
                })
                .collect();
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("values".to_owned()),
                values: if values.is_empty() {
                    None
                } else {
                    Some(values)
                },
                date_groups: if date_groups.is_empty() {
                    None
                } else {
                    Some(date_groups)
                },
                operator: None,
                value: None,
                second_operator: None,
                second_value: None,
                join: None,
                blank,
            });
        } else if let Some(cf) = fc.child(Some(SPREADSHEETML), "customFilters") {
            let join = if cf.attr("and") == Some("1") {
                Some("and".to_owned())
            } else {
                Some("or".to_owned())
            };
            let items: Vec<&XmlElement> = cf
                .children_named(Some(SPREADSHEETML), "customFilter")
                .collect();
            let first = items.first();
            let second = items.get(1);
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("custom".to_owned()),
                values: None,
                date_groups: None,
                operator: first.and_then(|e| e.attr("operator")).map(str::to_owned),
                value: first.and_then(|e| e.attr("val")).map(str::to_owned),
                second_operator: second.and_then(|e| e.attr("operator")).map(str::to_owned),
                second_value: second.and_then(|e| e.attr("val")).map(str::to_owned),
                join,
                blank: None,
            });
        } else if let Some(t10) = fc.child(Some(SPREADSHEETML), "top10") {
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("top10".to_owned()),
                values: None,
                date_groups: None,
                operator: None,
                value: t10.attr("val").map(str::to_owned),
                second_operator: None,
                second_value: None,
                join: None,
                blank: None,
            });
        } else if let Some(dynf) = fc.child(Some(SPREADSHEETML), "dynamicFilter") {
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("dynamic".to_owned()),
                values: None,
                date_groups: None,
                operator: dynf.attr("type").map(str::to_owned),
                value: dynf.attr("val").map(str::to_owned),
                second_operator: None,
                second_value: None,
                join: None,
                blank: None,
            });
        } else if let Some(colf) = fc.child(Some(SPREADSHEETML), "colorFilter") {
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("color".to_owned()),
                values: None,
                date_groups: None,
                operator: None,
                value: colf.attr("dxfId").map(str::to_owned),
                second_operator: None,
                second_value: None,
                join: None,
                blank: None,
            });
        }
    }

    let mut sort = Vec::new();
    if let Some(ss) = el.child(Some(SPREADSHEETML), "sortState") {
        let base_col = CellRange::parse_a1(&range)
            .map(|r| r.start.col)
            .unwrap_or(1);
        for sc in ss.children_named(Some(SPREADSHEETML), "sortCondition") {
            let col = sc.attr("ref").and_then(|r| {
                CellRange::parse_a1(r)
                    .ok()
                    .map(|cr| cr.start.col.saturating_sub(base_col))
            });
            let descending = sc.attr("descending").map(|v| v == "1" || v == "true");
            sort.push(XlsxSortKey {
                column: col,
                descending,
            });
        }
    }

    Some(XlsxFilter {
        range,
        columns: if columns.is_empty() {
            None
        } else {
            Some(columns)
        },
        sort: if sort.is_empty() { None } else { Some(sort) },
    })
}

/// Serializes an [`XlsxFilter`] into an `<autoFilter>` XML element.
pub fn build_autofilter_element(filter: &XlsxFilter, s_ns: &str) -> XlsxResult<XmlElement> {
    let parsed_range = CellRange::parse_a1(&filter.range)?;
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "autoFilter"));
    el.set_attr(QName::local("ref"), parsed_range.to_a1());

    if let Some(cols) = &filter.columns {
        for fc in cols {
            let mut fc_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "filterColumn"));
            fc_el.set_attr(QName::local("colId"), fc.column.unwrap_or(0).to_string());
            match fc.filter_type.as_deref().unwrap_or("values") {
                "custom" => {
                    let mut cf =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "customFilters"));
                    if fc.join.as_deref() == Some("and") {
                        cf.set_attr(QName::local("and"), "1");
                    }
                    if fc.operator.is_some() || fc.value.is_some() {
                        let mut c1 =
                            XmlElement::new(QName::new(Some(s_ns), None::<&str>, "customFilter"));
                        if let Some(op) = &fc.operator {
                            c1.set_attr(QName::local("operator"), op);
                        }
                        if let Some(val) = &fc.value {
                            c1.set_attr(QName::local("val"), val);
                        }
                        cf.children.push(XmlNode::Element(c1));
                    }
                    if fc.second_operator.is_some() || fc.second_value.is_some() {
                        let mut c2 =
                            XmlElement::new(QName::new(Some(s_ns), None::<&str>, "customFilter"));
                        if let Some(op) = &fc.second_operator {
                            c2.set_attr(QName::local("operator"), op);
                        }
                        if let Some(val) = &fc.second_value {
                            c2.set_attr(QName::local("val"), val);
                        }
                        cf.children.push(XmlNode::Element(c2));
                    }
                    fc_el.children.push(XmlNode::Element(cf));
                }
                "top10" => {
                    let mut t10 = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "top10"));
                    t10.set_attr(QName::local("val"), fc.value.as_deref().unwrap_or("10"));
                    fc_el.children.push(XmlNode::Element(t10));
                }
                "dynamic" => {
                    let mut df =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dynamicFilter"));
                    df.set_attr(
                        QName::local("type"),
                        fc.operator.as_deref().unwrap_or("aboveAverage"),
                    );
                    if let Some(v) = &fc.value {
                        df.set_attr(QName::local("val"), v);
                    }
                    fc_el.children.push(XmlNode::Element(df));
                }
                "color" => {
                    let mut cf =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "colorFilter"));
                    if let Some(v) = &fc.value {
                        cf.set_attr(QName::local("dxfId"), v);
                    }
                    fc_el.children.push(XmlNode::Element(cf));
                }
                _ => {
                    let mut fs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "filters"));
                    if fc.blank == Some(true) {
                        fs.set_attr(QName::local("blank"), "1");
                    }
                    if let Some(vals) = &fc.values {
                        for v in vals {
                            let mut f =
                                XmlElement::new(QName::new(Some(s_ns), None::<&str>, "filter"));
                            f.set_attr(QName::local("val"), v);
                            fs.children.push(XmlNode::Element(f));
                        }
                    }
                    if let Some(dgs) = &fc.date_groups {
                        for dg in dgs {
                            let mut d_el = XmlElement::new(QName::new(
                                Some(s_ns),
                                None::<&str>,
                                "dateGroupItem",
                            ));
                            d_el.set_attr(QName::local("year"), dg.year.to_string());
                            if let Some(m) = dg.month {
                                d_el.set_attr(QName::local("month"), m.to_string());
                            }
                            if let Some(d) = dg.day {
                                d_el.set_attr(QName::local("day"), d.to_string());
                            }
                            if let Some(h) = dg.hour {
                                d_el.set_attr(QName::local("hour"), h.to_string());
                            }
                            if let Some(mi) = dg.minute {
                                d_el.set_attr(QName::local("minute"), mi.to_string());
                            }
                            if let Some(s) = dg.second {
                                d_el.set_attr(QName::local("second"), s.to_string());
                            }
                            d_el.set_attr(QName::local("dateTimeGrouping"), &dg.unit);
                            fs.children.push(XmlNode::Element(d_el));
                        }
                    }
                    fc_el.children.push(XmlNode::Element(fs));
                }
            }
            el.children.push(XmlNode::Element(fc_el));
        }
    }

    if let Some(sort_keys) = &filter.sort
        && !sort_keys.is_empty()
    {
        let mut ss = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sortState"));
        ss.set_attr(QName::local("ref"), parsed_range.to_a1());
        for key in sort_keys {
            let mut sc = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sortCondition"));
            let col = parsed_range.start.col + key.column.unwrap_or(0);
            let sc_range = CellRange {
                start: CellCoord {
                    row: parsed_range.start.row,
                    col,
                },
                end: CellCoord {
                    row: parsed_range.end.row,
                    col,
                },
            };
            sc.set_attr(QName::local("ref"), sc_range.to_a1());
            if key.descending == Some(true) {
                sc.set_attr(QName::local("descending"), "1");
            }
            ss.children.push(XmlNode::Element(sc));
        }
        el.children.push(XmlNode::Element(ss));
    }

    Ok(el)
}

// ---------------------------------------------------------------------------
// Excel Tables (`xl/tables/tableN.xml`)

/// Parses an `xl/tables/tableN.xml` document into an [`XlsxTable`].
pub fn parse_table_xml(doc: &XmlDocument, styles: &StyleSheet) -> XlsxResult<XlsxTable> {
    let root = &doc.root;
    if !root.name.matches(Some(SPREADSHEETML), "table") {
        return Err(XlsxError::invalid(
            Some(XlsxErrorReason::InvalidXml),
            format!(
                "unexpected table root element <{}>",
                root.name.lexical_name()
            ),
        ));
    }
    let name = root
        .attr("name")
        .or_else(|| root.attr("displayName"))
        .ok_or_else(|| XlsxError::invalid(Some(XlsxErrorReason::InvalidXml), "table missing name"))?
        .to_owned();
    let range = root
        .attr("ref")
        .ok_or_else(|| XlsxError::invalid(Some(XlsxErrorReason::InvalidXml), "table missing ref"))?
        .to_owned();
    let header_row_count = root
        .attr("headerRowCount")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(1);
    let totals_row_count = root
        .attr("totalsRowCount")
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);

    let filter_settings = root
        .child(Some(SPREADSHEETML), "autoFilter")
        .and_then(parse_autofilter_element);
    let filter = filter_settings.is_some();

    let mut columns = Vec::new();
    if let Some(cols_el) = root.child(Some(SPREADSHEETML), "tableColumns") {
        for col in cols_el.children_named(Some(SPREADSHEETML), "tableColumn") {
            let col_name = col.attr("name").unwrap_or("").to_owned();
            let formula = col
                .child(Some(SPREADSHEETML), "calculatedColumnFormula")
                .map(XmlElement::text_content);
            let total_function = col.attr("totalsRowFunction").map(str::to_owned);
            let total_label = col.attr("totalsRowLabel").map(str::to_owned);
            let total_formula = col
                .child(Some(SPREADSHEETML), "totalsRowFormula")
                .map(XmlElement::text_content);
            let body_style = col
                .attr("dataDxfId")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|id| styles.dxfs.get(id).cloned());
            let filter_button = col
                .attr("filterButton")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            columns.push(XlsxTableColumn {
                name: col_name,
                formula,
                total_function,
                total_label,
                total_formula,
                total_cached: None,
                filter_button,
                body_style,
            });
        }
    }

    let style_el = root.child(Some(SPREADSHEETML), "tableStyleInfo");
    let style = style_el.and_then(|s| s.attr("name")).map(str::to_owned);
    let flag = |n: &str| {
        style_el
            .and_then(|s| s.attr(n))
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    };
    let row_bands = flag("showRowStripes");
    let column_bands = flag("showColumnStripes");
    let first_column = flag("showFirstColumn");
    let last_column = flag("showLastColumn");

    Ok(XlsxTable {
        name,
        range,
        columns,
        style,
        totals: Some(totals_row_count > 0),
        header: Some(header_row_count > 0),
        filter: Some(filter),
        stripes: row_bands,
        first_column,
        last_column,
        row_bands,
        column_bands,
        filter_settings,
    })
}

/// Serializes an [`XlsxTable`] to `xl/tables/tableN.xml`, interning column `bodyStyle` DXFs.
pub fn build_table_xml(
    table: &XlsxTable,
    table_id: u32,
    styles: &mut StyleSheet,
    dialect: Dialect,
) -> XlsxResult<XmlDocument> {
    let parsed_range = CellRange::parse_a1(&table.range)?;
    if table.columns.len() != parsed_range.width() as usize {
        return Err(XlsxError::value(format!(
            "table {:?} column count ({}) must match range width ({})",
            table.name,
            table.columns.len(),
            parsed_range.width()
        )));
    }
    let has_header = table.header.unwrap_or(true);
    let has_totals = table.totals.unwrap_or(false);
    let min_rows = u32::from(has_header) + u32::from(has_totals) + 1;
    if parsed_range.height() < min_rows {
        return Err(XlsxError::value(format!(
            "table {:?} range {:?} is too short for its header/body/totals rows",
            table.name, table.range
        )));
    }
    // Check duplicate header names (case-insensitive)
    for i in 0..table.columns.len() {
        for j in (i + 1)..table.columns.len() {
            if table.columns[i]
                .name
                .eq_ignore_ascii_case(&table.columns[j].name)
            {
                return Err(XlsxError::value(format!(
                    "table {:?} has duplicate column name {:?}",
                    table.name, table.columns[i].name
                )));
            }
        }
    }

    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "table"));
    root.ensure_ns_decl(None, s_ns);
    root.set_attr(QName::local("id"), table_id.to_string());
    root.set_attr(QName::local("name"), &table.name);
    root.set_attr(QName::local("displayName"), &table.name);
    root.set_attr(QName::local("ref"), parsed_range.to_a1());
    if !has_header {
        root.set_attr(QName::local("headerRowCount"), "0");
    }
    if has_totals {
        root.set_attr(QName::local("totalsRowCount"), "1");
    } else {
        root.set_attr(QName::local("totalsRowShown"), "0");
    }

    if let Some(fs) = &table.filter_settings {
        root.children
            .push(XmlNode::Element(build_autofilter_element(fs, s_ns)?));
    } else if table.filter.unwrap_or(true) && has_header {
        let af_end_row = if has_totals {
            parsed_range.end.row.saturating_sub(1)
        } else {
            parsed_range.end.row
        };
        let af_range = CellRange {
            start: parsed_range.start,
            end: CellCoord {
                row: af_end_row,
                col: parsed_range.end.col,
            },
        };
        let mut af = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "autoFilter"));
        af.set_attr(QName::local("ref"), af_range.to_a1());
        root.children.push(XmlNode::Element(af));
    }

    let mut cols_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "tableColumns"));
    cols_el.set_attr(QName::local("count"), table.columns.len().to_string());
    for (idx, col) in table.columns.iter().enumerate() {
        let mut c_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "tableColumn"));
        c_el.set_attr(QName::local("id"), (idx + 1).to_string());
        c_el.set_attr(QName::local("name"), &col.name);
        if let Some(tf) = &col.total_function {
            c_el.set_attr(QName::local("totalsRowFunction"), tf);
        } else if col.total_formula.is_some() {
            c_el.set_attr(QName::local("totalsRowFunction"), "custom");
        }
        if let Some(tl) = &col.total_label {
            c_el.set_attr(QName::local("totalsRowLabel"), tl);
        }
        if let Some(fb) = col.filter_button {
            c_el.set_attr(QName::local("filterButton"), if fb { "1" } else { "0" });
        }
        if let Some(bs) = &col.body_style {
            let dxf_id = styles.intern_dxf(bs.clone())?;
            c_el.set_attr(QName::local("dataDxfId"), dxf_id.to_string());
        }
        if let Some(f) = &col.formula {
            let mut cf = XmlElement::new(QName::new(
                Some(s_ns),
                None::<&str>,
                "calculatedColumnFormula",
            ));
            cf.set_text(f.strip_prefix('=').unwrap_or(f));
            c_el.children.push(XmlNode::Element(cf));
        }
        if let Some(tf) = &col.total_formula {
            let mut trf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "totalsRowFormula"));
            trf.set_text(tf.strip_prefix('=').unwrap_or(tf));
            c_el.children.push(XmlNode::Element(trf));
        }
        cols_el.children.push(XmlNode::Element(c_el));
    }
    root.children.push(XmlNode::Element(cols_el));

    let row_bands = table.row_bands.or(table.stripes).unwrap_or(true);
    let col_bands = table.column_bands.unwrap_or(false);
    let first_col = table.first_column.unwrap_or(false);
    let last_col = table.last_column.unwrap_or(false);

    let mut tsi = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "tableStyleInfo"));
    tsi.set_attr(
        QName::local("name"),
        table.style.as_deref().unwrap_or("TableStyleMedium2"),
    );
    tsi.set_attr(
        QName::local("showFirstColumn"),
        if first_col { "1" } else { "0" },
    );
    tsi.set_attr(
        QName::local("showLastColumn"),
        if last_col { "1" } else { "0" },
    );
    tsi.set_attr(
        QName::local("showRowStripes"),
        if row_bands { "1" } else { "0" },
    );
    tsi.set_attr(
        QName::local("showColumnStripes"),
        if col_bands { "1" } else { "0" },
    );
    root.children.push(XmlNode::Element(tsi));

    Ok(XmlDocument::new(root))
}

// ---------------------------------------------------------------------------
// Drawings (`xl/drawings/drawingN.xml`) — anchors, images, charts, text boxes

/// Computes marker EMU offset `(col, colOff, row, rowOff)` from an [`XlsxMarker`].
pub fn marker_to_emu(
    marker: &XlsxMarker,
    col_width_chars: Option<f64>,
    row_height_pts: Option<f64>,
) -> XlsxResult<(u32, i64, u32, i64)> {
    let coord = CellCoord::parse_a1(marker.cell.as_deref().unwrap_or("A1"))?;
    if marker.x.is_some() && marker.fraction_x.is_some() {
        return Err(XlsxError::value(
            "marker cannot specify both x and fractionX",
        ));
    }
    if marker.y.is_some() && marker.fraction_y.is_some() {
        return Err(XlsxError::value(
            "marker cannot specify both y and fractionY",
        ));
    }

    let is_exceljs = marker.fraction_metric.as_deref() == Some("exceljs");
    let col_off = if let Some(px) = marker.x {
        (px * EMU_PER_PIXEL).round() as i64
    } else if let Some(fx) = marker.fraction_x {
        let metric = if is_exceljs {
            match col_width_chars {
                Some(w) => (w * 10_000.0).floor(),
                None => 640_000.0,
            }
        } else {
            let px = col_width_chars.map_or(64.0, |w| (w * 7.0 + 5.0).round());
            px * EMU_PER_PIXEL
        };
        (fx * metric).floor() as i64
    } else {
        0
    };

    let row_off = if let Some(py) = marker.y {
        (py * EMU_PER_PIXEL).round() as i64
    } else if let Some(fy) = marker.fraction_y {
        let metric = if is_exceljs {
            match row_height_pts {
                Some(h) => (h * 10_000.0).floor(),
                None => 180_000.0,
            }
        } else {
            let pts = row_height_pts.unwrap_or(15.0);
            pts * 12_700.0
        };
        (fy * metric).floor() as i64
    } else {
        0
    };

    Ok((coord.col - 1, col_off, coord.row - 1, row_off))
}

/// Wraps a drawing payload element (`xdr:pic`, `xdr:graphicFrame`, or `xdr:sp`) in the appropriate
/// anchor element (`xdr:twoCellAnchor`, `xdr:oneCellAnchor`, or `xdr:absoluteAnchor`).
pub fn wrap_in_anchor(
    anchor: &XlsxAnchorSpec,
    payload: XmlElement,
    default_ext_px: Option<(f64, f64)>,
    xdr_ns: &str,
) -> XlsxResult<XmlElement> {
    let build_marker_el = |tag: &str, col: u32, col_off: i64, row: u32, row_off: i64| {
        let mut m = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), tag));
        for (k, v) in [
            ("col", col.to_string()),
            ("colOff", col_off.to_string()),
            ("row", row.to_string()),
            ("rowOff", row_off.to_string()),
        ] {
            let mut c = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), k));
            c.set_text(v);
            m.children.push(XmlNode::Element(c));
        }
        m
    };

    let edit_as_attr = |pos: Option<&str>| match pos {
        Some("move") => Some("oneCell"),
        Some("fixed") => Some("absolute"),
        Some("moveAndSize") => Some("twoCell"),
        _ => None,
    };

    match anchor {
        XlsxAnchorSpec::Range(r_str) => {
            let range = CellRange::parse_a1(r_str)?;
            let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "twoCellAnchor"));
            a.children.push(XmlNode::Element(build_marker_el(
                "from",
                range.start.col - 1,
                0,
                range.start.row - 1,
                0,
            )));
            a.children.push(XmlNode::Element(build_marker_el(
                "to",
                range.end.col,
                0,
                range.end.row,
                0,
            )));
            a.children.push(XmlNode::Element(payload));
            a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                Some(xdr_ns),
                Some("xdr"),
                "clientData",
            ))));
            Ok(a)
        }
        XlsxAnchorSpec::Anchor(anc) => {
            if let (Some(from), Some(to)) = (&anc.from, &anc.to) {
                let (fc, fco, fr, fro) = marker_to_emu(from, None, None)?;
                let (tc, tco, tr, tro) = marker_to_emu(to, None, None)?;
                let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "twoCellAnchor"));
                if let Some(ea) = edit_as_attr(anc.positioning.as_deref()) {
                    a.set_attr(QName::local("editAs"), ea);
                }
                a.children
                    .push(XmlNode::Element(build_marker_el("from", fc, fco, fr, fro)));
                a.children
                    .push(XmlNode::Element(build_marker_el("to", tc, tco, tr, tro)));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            } else if let Some(from) = &anc.from {
                let (fc, fco, fr, fro) = marker_to_emu(from, None, None)?;
                let (dw, dh) = default_ext_px.unwrap_or((100.0, 100.0));
                let cx = (anc.width.unwrap_or(dw) * EMU_PER_PIXEL).round() as i64;
                let cy = (anc.height.unwrap_or(dh) * EMU_PER_PIXEL).round() as i64;
                let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "oneCellAnchor"));
                a.children
                    .push(XmlNode::Element(build_marker_el("from", fc, fco, fr, fro)));
                let mut ext = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "ext"));
                ext.set_attr(QName::local("cx"), cx.to_string());
                ext.set_attr(QName::local("cy"), cy.to_string());
                a.children.push(XmlNode::Element(ext));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            } else {
                let x = (anc.x.unwrap_or(0.0) * EMU_PER_PIXEL).round() as i64;
                let y = (anc.y.unwrap_or(0.0) * EMU_PER_PIXEL).round() as i64;
                let (dw, dh) = default_ext_px.unwrap_or((100.0, 100.0));
                let cx = (anc.width.unwrap_or(dw) * EMU_PER_PIXEL).round() as i64;
                let cy = (anc.height.unwrap_or(dh) * EMU_PER_PIXEL).round() as i64;
                let mut a =
                    XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "absoluteAnchor"));
                let mut pos = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "pos"));
                pos.set_attr(QName::local("x"), x.to_string());
                pos.set_attr(QName::local("y"), y.to_string());
                a.children.push(XmlNode::Element(pos));
                let mut ext = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "ext"));
                ext.set_attr(QName::local("cx"), cx.to_string());
                ext.set_attr(QName::local("cy"), cy.to_string());
                a.children.push(XmlNode::Element(ext));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            }
        }
    }
}

/// Parses an anchor element (`twoCellAnchor`, `oneCellAnchor`, `absoluteAnchor`) into [`XlsxAnchorSpec`].
pub fn parse_anchor_element(anchor_el: &XmlElement) -> XlsxAnchorSpec {
    let parse_marker = |el: &XmlElement| -> XlsxMarker {
        let col = el
            .child(Some(SPREADSHEET_DRAWING), "col")
            .and_then(|e| e.text_content().trim().parse::<u32>().ok())
            .unwrap_or(0);
        let row = el
            .child(Some(SPREADSHEET_DRAWING), "row")
            .and_then(|e| e.text_content().trim().parse::<u32>().ok())
            .unwrap_or(0);
        let col_off = el
            .child(Some(SPREADSHEET_DRAWING), "colOff")
            .and_then(|e| e.text_content().trim().parse::<i64>().ok())
            .unwrap_or(0);
        let row_off = el
            .child(Some(SPREADSHEET_DRAWING), "rowOff")
            .and_then(|e| e.text_content().trim().parse::<i64>().ok())
            .unwrap_or(0);
        let coord = CellCoord {
            row: row + 1,
            col: col + 1,
        };
        XlsxMarker {
            cell: Some(coord.to_a1()),
            x: if col_off != 0 {
                Some(col_off as f64 / EMU_PER_PIXEL)
            } else {
                None
            },
            y: if row_off != 0 {
                Some(row_off as f64 / EMU_PER_PIXEL)
            } else {
                None
            },
            fraction_x: None,
            fraction_y: None,
            fraction_metric: None,
        }
    };

    let positioning = match anchor_el.attr("editAs") {
        Some("oneCell") => Some("move".to_owned()),
        Some("absolute") => Some("fixed".to_owned()),
        Some("twoCell") => Some("moveAndSize".to_owned()),
        _ => None,
    };

    match anchor_el.name.local.as_str() {
        "twoCellAnchor" => {
            let from = anchor_el
                .child(Some(SPREADSHEET_DRAWING), "from")
                .map(parse_marker);
            let to = anchor_el
                .child(Some(SPREADSHEET_DRAWING), "to")
                .map(parse_marker);
            if let (Some(f), Some(t)) = (&from, &to)
                && f.x.is_none()
                && f.y.is_none()
                && t.x.is_none()
                && t.y.is_none()
                && positioning.is_none()
                && let (Some(fc), Some(tc)) = (f.cell.as_deref(), t.cell.as_deref())
                && let (Ok(c1), Ok(c2)) = (CellCoord::parse_a1(fc), CellCoord::parse_a1(tc))
                && c2.row > c1.row
                && c2.col > c1.col
            {
                let end = CellCoord {
                    row: c2.row - 1,
                    col: c2.col - 1,
                };
                return XlsxAnchorSpec::Range(CellRange::from_corners(c1, end).to_a1());
            }
            XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                from,
                to,
                positioning,
                ..XlsxAnchor::default()
            }))
        }
        "oneCellAnchor" => {
            let from = anchor_el
                .child(Some(SPREADSHEET_DRAWING), "from")
                .map(parse_marker);
            let ext = anchor_el.child(Some(SPREADSHEET_DRAWING), "ext");
            let width = ext
                .and_then(|e| e.attr("cx"))
                .and_then(|s| s.parse::<f64>().ok())
                .map(|v| v / EMU_PER_PIXEL);
            let height = ext
                .and_then(|e| e.attr("cy"))
                .and_then(|s| s.parse::<f64>().ok())
                .map(|v| v / EMU_PER_PIXEL);
            XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                from,
                width,
                height,
                positioning,
                ..XlsxAnchor::default()
            }))
        }
        _ => {
            let pos = anchor_el.child(Some(SPREADSHEET_DRAWING), "pos");
            let ext = anchor_el.child(Some(SPREADSHEET_DRAWING), "ext");
            XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                x: pos
                    .and_then(|p| p.attr("x"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                y: pos
                    .and_then(|p| p.attr("y"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                width: ext
                    .and_then(|e| e.attr("cx"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                height: ext
                    .and_then(|e| e.attr("cy"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                positioning,
                ..XlsxAnchor::default()
            }))
        }
    }
}

/// Builds an `<xdr:pic>` element for an embedded image (including SVG `asvg:svgBlip` and optional link).
#[allow(clippy::too_many_arguments)]
pub fn build_picture_element(
    obj_id: u32,
    image: &XlsxImage,
    blip_rid: &str,
    svg_rid: Option<&str>,
    link_rid: Option<&str>,
    xdr_ns: &str,
    a_ns: &str,
    r_ns: &str,
) -> XmlElement {
    let mut pic = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "pic"));
    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvPicPr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), &image.name);
    if let Some(alt) = &image.alt {
        cnv.set_attr(QName::local("descr"), alt);
    }
    if let Some(title) = &image.title {
        cnv.set_attr(QName::local("title"), title);
    }
    if let Some(lrid) = link_rid {
        let mut hl = XmlElement::new(QName::new(Some(a_ns), Some("a"), "hlinkClick"));
        hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), lrid);
        if let Some(tt) = image.link.as_ref().and_then(|l| l.tooltip.as_deref()) {
            hl.set_attr(QName::local("tooltip"), tt);
        }
        cnv.children.push(XmlNode::Element(hl));
    }
    if image.decorative == Some(true) {
        let ext_xml = r#"<a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst>"#;
        if let Ok(ext_el) = XmlElement::parse_fragment(ext_xml, &[], 16) {
            cnv.children.push(XmlNode::Element(ext_el));
        }
    }
    nv.children.push(XmlNode::Element(cnv));
    nv.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(xdr_ns),
            Some("xdr"),
            "cNvPicPr",
        ))));
    pic.children.push(XmlNode::Element(nv));

    let mut bf = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "blipFill"));
    let mut blip = XmlElement::new(QName::new(Some(a_ns), Some("a"), "blip"));
    blip.set_attr(QName::new(Some(r_ns), Some("r"), "embed"), blip_rid);
    if let Some(srid) = svg_rid {
        let mut ext_lst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "extLst"));
        let mut ext = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ext"));
        ext.set_attr(
            QName::local("uri"),
            "{96DAC541-7B7A-43D3-8B79-37D633B846F1}",
        );
        let mut sblip = XmlElement::new(QName::new(Some(ASVG), Some("asvg"), "svgBlip"));
        sblip.ensure_ns_decl(Some("asvg"), ASVG);
        sblip.set_attr(QName::new(Some(r_ns), Some("r"), "embed"), srid);
        ext.children.push(XmlNode::Element(sblip));
        ext_lst.children.push(XmlNode::Element(ext));
        blip.children.push(XmlNode::Element(ext_lst));
    }
    bf.children.push(XmlNode::Element(blip));
    let mut stretch = XmlElement::new(QName::new(Some(a_ns), Some("a"), "stretch"));
    stretch
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "fillRect",
        ))));
    bf.children.push(XmlNode::Element(stretch));
    pic.children.push(XmlNode::Element(bf));

    let mut sp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "spPr"));
    let mut prst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "prstGeom"));
    prst.set_attr(QName::local("prst"), "rect");
    prst.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "avLst",
        ))));
    sp.children.push(XmlNode::Element(prst));
    pic.children.push(XmlNode::Element(sp));

    pic
}

/// Builds an `<xdr:graphicFrame>` referencing an embedded chart `chart_rid`.
pub fn build_chart_frame_element(
    obj_id: u32,
    name: &str,
    chart_rid: &str,
    xdr_ns: &str,
    a_ns: &str,
    c_ns: &str,
    r_ns: &str,
) -> XmlElement {
    let mut gf = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "graphicFrame"));
    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvGraphicFramePr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), name);
    nv.children.push(XmlNode::Element(cnv));
    nv.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(xdr_ns),
            Some("xdr"),
            "cNvGraphicFramePr",
        ))));
    gf.children.push(XmlNode::Element(nv));

    let mut xfrm = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "xfrm"));
    let mut off = XmlElement::new(QName::new(Some(a_ns), Some("a"), "off"));
    off.set_attr(QName::local("x"), "0");
    off.set_attr(QName::local("y"), "0");
    let mut ext = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ext"));
    ext.set_attr(QName::local("cx"), "0");
    ext.set_attr(QName::local("cy"), "0");
    xfrm.children.push(XmlNode::Element(off));
    xfrm.children.push(XmlNode::Element(ext));
    gf.children.push(XmlNode::Element(xfrm));

    let mut graphic = XmlElement::new(QName::new(Some(a_ns), Some("a"), "graphic"));
    let mut gdata = XmlElement::new(QName::new(Some(a_ns), Some("a"), "graphicData"));
    gdata.set_attr(QName::local("uri"), c_ns);
    let mut chart_ref = XmlElement::new(QName::new(Some(c_ns), Some("c"), "chart"));
    chart_ref.ensure_ns_decl(Some("c"), c_ns);
    chart_ref.set_attr(QName::new(Some(r_ns), Some("r"), "id"), chart_rid);
    gdata.children.push(XmlNode::Element(chart_ref));
    graphic.children.push(XmlNode::Element(gdata));
    gf.children.push(XmlNode::Element(graphic));

    gf
}

/// Builds an `<xdr:sp>` element for a drawing text box (supporting `textRef`, rich runs, and click link).
#[allow(clippy::too_many_arguments)]
pub fn build_textbox_element(
    obj_id: u32,
    tb: &XlsxTextBox,
    link_rid: Option<&str>,
    xdr_ns: &str,
    a_ns: &str,
    r_ns: &str,
) -> XlsxResult<XmlElement> {
    if let Some(tref) = &tb.text_ref {
        parse_internal_single_cell_ref(tref)?;
    }

    let mut sp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "sp"));
    if let Some(tref) = &tb.text_ref {
        sp.set_attr(QName::local("textlink"), tref);
    }

    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvSpPr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), &tb.name);
    if let Some(lrid) = link_rid {
        let mut hl = XmlElement::new(QName::new(Some(a_ns), Some("a"), "hlinkClick"));
        hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), lrid);
        if let Some(tt) = tb.link.as_ref().and_then(|l| l.tooltip.as_deref()) {
            hl.set_attr(QName::local("tooltip"), tt);
        }
        cnv.children.push(XmlNode::Element(hl));
    }
    nv.children.push(XmlNode::Element(cnv));
    let mut cnvsp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvSpPr"));
    cnvsp.set_attr(QName::local("txBox"), "1");
    nv.children.push(XmlNode::Element(cnvsp));
    sp.children.push(XmlNode::Element(nv));

    let mut sp_pr = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "spPr"));
    let mut prst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "prstGeom"));
    prst.set_attr(QName::local("prst"), "rect");
    prst.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "avLst",
        ))));
    sp_pr.children.push(XmlNode::Element(prst));
    if let Some(fill) = tb.style.as_ref().and_then(|s| s.fill.as_deref())
        && let Ok(norm) = normalize_color_token(fill)
        && let Ok(clr) = crate::xlsx::charts::build_drawingml_color(&norm, a_ns)
    {
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children.push(XmlNode::Element(clr));
        sp_pr.children.push(XmlNode::Element(sf));
    }
    sp.children.push(XmlNode::Element(sp_pr));

    let mut tx_body = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "txBody"));
    tx_body
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "bodyPr",
        ))));
    tx_body
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "lstStyle",
        ))));
    let mut p = XmlElement::new(QName::new(Some(a_ns), Some("a"), "p"));
    if tb.text_ref.is_some() {
        let mut fld = XmlElement::new(QName::new(Some(a_ns), Some("a"), "fld"));
        fld.set_attr(QName::local("id"), "{00000000-0000-0000-0000-000000000001}");
        fld.set_attr(QName::local("type"), "TxLink");
        let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
        t.set_text(&tb.text);
        fld.children.push(XmlNode::Element(t));
        p.children.push(XmlNode::Element(fld));
    } else if let Some(runs) = &tb.runs {
        for run in runs {
            let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
            if let Some(font) = &run.font {
                let mut rpr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "rPr"));
                if let Some(sz) = font.size {
                    rpr.set_attr(
                        QName::local("sz"),
                        ((sz * 100.0).round() as u32).to_string(),
                    );
                }
                if font.bold == Some(true) {
                    rpr.set_attr(QName::local("b"), "1");
                }
                if font.italic == Some(true) {
                    rpr.set_attr(QName::local("i"), "1");
                }
                if let Some(col) = &font.color
                    && let Ok(norm) = normalize_color_token(col)
                    && let Ok(clr) = crate::xlsx::charts::build_drawingml_color(&norm, a_ns)
                {
                    let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
                    sf.children.push(XmlNode::Element(clr));
                    rpr.children.push(XmlNode::Element(sf));
                }
                if let Some(name) = &font.name {
                    let mut lat = XmlElement::new(QName::new(Some(a_ns), Some("a"), "latin"));
                    lat.set_attr(QName::local("typeface"), name);
                    rpr.children.push(XmlNode::Element(lat));
                }
                r.children.push(XmlNode::Element(rpr));
            }
            let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
            t.set_text(&run.text);
            r.children.push(XmlNode::Element(t));
            p.children.push(XmlNode::Element(r));
        }
    } else {
        let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
        let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
        t.set_text(&tb.text);
        r.children.push(XmlNode::Element(t));
        p.children.push(XmlNode::Element(r));
    }
    tx_body.children.push(XmlNode::Element(p));
    sp.children.push(XmlNode::Element(tx_body));

    Ok(sp)
}

// ---------------------------------------------------------------------------
// Data Validations & Conditional Formatting

/// Parses worksheet `<dataValidations>` into [`XlsxRule`] items.
pub fn parse_data_validations(el: &XmlElement) -> Vec<XlsxRule> {
    let mut out = Vec::new();
    for (idx, dv) in el
        .children_named(Some(SPREADSHEETML), "dataValidation")
        .enumerate()
    {
        let range = dv.attr("sqref").unwrap_or("A1").to_owned();
        let rule_type = dv.attr("type").unwrap_or("any").to_owned();
        let operator = dv.attr("operator").map(str::to_owned);
        let allow_blank = dv.attr("allowBlank").map(|v| v == "1" || v == "true");
        let show_prompt = dv.attr("showInputMessage").map(|v| v == "1" || v == "true");
        let show_error = dv.attr("showErrorMessage").map(|v| v == "1" || v == "true");
        // In OOXML, showDropDown="1" actually HIDES the dropdown arrow!
        let show_dropdown = Some(
            !dv.attr("showDropDown")
                .is_some_and(|v| v == "1" || v == "true"),
        );
        let error_style = dv.attr("errorStyle").map(str::to_owned);
        let prompt_title = dv.attr("promptTitle").map(str::to_owned);
        let prompt = dv.attr("prompt").map(str::to_owned);
        let error_title = dv.attr("errorTitle").map(str::to_owned);
        let error_text = dv.attr("error").map(str::to_owned);
        let mut formulas = Vec::new();
        if let Some(f1) = dv.child(Some(SPREADSHEETML), "formula1") {
            formulas.push(f1.text_content());
        }
        if let Some(f2) = dv.child(Some(SPREADSHEETML), "formula2") {
            formulas.push(f2.text_content());
        }
        out.push(XlsxRule {
            kind: "validation".to_owned(),
            name: format!("validation_{}", idx + 1),
            range,
            rule_type,
            operator,
            formulas,
            style: None,
            allow_blank,
            message: prompt.clone().or_else(|| error_text.clone()),
            prompt_title,
            prompt,
            error_title,
            error_text,
            show_prompt,
            show_error,
            show_dropdown,
            error_style,
            priority: None,
            stop_if_true: None,
            condition: None,
        });
    }
    out
}

/// Builds a `<dataValidations>` XML element from validation [`XlsxRule`] items.
pub fn build_data_validations(rules: &[&XlsxRule], s_ns: &str) -> XlsxResult<XmlElement> {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataValidations"));
    el.set_attr(QName::local("count"), rules.len().to_string());
    for r in rules {
        let ranges = CellRange::parse_sqref(&r.range)?;
        let mut dv = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataValidation"));
        if r.rule_type != "any" && !r.rule_type.is_empty() {
            dv.set_attr(QName::local("type"), &r.rule_type);
        }
        if let Some(op) = &r.operator {
            dv.set_attr(QName::local("operator"), op);
        }
        if r.allow_blank == Some(true) {
            dv.set_attr(QName::local("allowBlank"), "1");
        }
        // showDropdown defaults to true; in OOXML showDropDown="1" hides the arrow.
        if r.show_dropdown == Some(false) {
            dv.set_attr(QName::local("showDropDown"), "1");
        }
        if let Some(es) = &r.error_style {
            dv.set_attr(QName::local("errorStyle"), es);
        }
        let has_prompt = r.prompt.is_some() || r.prompt_title.is_some();
        if r.show_prompt.unwrap_or(has_prompt) {
            dv.set_attr(QName::local("showInputMessage"), "1");
        }
        let eff_err = r.error_text.as_deref().or(r.message.as_deref());
        let has_err = eff_err.is_some() || r.error_title.is_some();
        if r.show_error.unwrap_or(has_err) {
            dv.set_attr(QName::local("showErrorMessage"), "1");
        }
        if let Some(pt) = &r.prompt_title {
            dv.set_attr(QName::local("promptTitle"), pt);
        }
        if let Some(p) = &r.prompt {
            dv.set_attr(QName::local("prompt"), p);
        }
        if let Some(et) = &r.error_title {
            dv.set_attr(QName::local("errorTitle"), et);
        }
        if let Some(e) = eff_err {
            dv.set_attr(QName::local("error"), e);
        }
        dv.set_attr(QName::local("sqref"), CellRange::format_sqref(&ranges));
        if r.rule_type != "any" {
            if let Some(f1) = r.formulas.first() {
                let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula1"));
                f_el.set_text(f1.as_str());
                dv.children.push(XmlNode::Element(f_el));
            }
            if let Some(f2) = r.formulas.get(1) {
                let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula2"));
                f_el.set_text(f2.as_str());
                dv.children.push(XmlNode::Element(f_el));
            }
        }
        el.children.push(XmlNode::Element(dv));
    }
    Ok(el)
}

/// Parses `<conditionalFormatting>` elements into [`XlsxRule`] items.
pub fn parse_conditional_formatting(
    cf_el: &XmlElement,
    styles: &StyleSheet,
    start_idx: usize,
) -> Vec<XlsxRule> {
    let range = cf_el.attr("sqref").unwrap_or("A1").to_owned();
    let mut out = Vec::new();
    for (offset, rule) in cf_el
        .children_named(Some(SPREADSHEETML), "cfRule")
        .enumerate()
    {
        let rule_type = rule.attr("type").unwrap_or("expression").to_owned();
        let operator = rule.attr("operator").map(str::to_owned);
        let priority = rule.attr("priority").and_then(|s| s.parse::<u32>().ok());
        let stop_if_true = rule.attr("stopIfTrue").map(|v| v == "1" || v == "true");
        let style = rule
            .attr("dxfId")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|id| styles.dxfs.get(id).cloned());
        let formulas: Vec<String> = rule
            .children_named(Some(SPREADSHEETML), "formula")
            .map(XmlElement::text_content)
            .collect();

        let mut cond = XlsxCondition::default();
        let mut has_cond = false;
        if let Some(r) = rule.attr("rank").and_then(|s| s.parse::<f64>().ok()) {
            cond.rank = Some(r);
            has_cond = true;
        }
        if let Some(p) = rule.attr("percent").map(|v| v == "1" || v == "true") {
            cond.percent = Some(p);
            has_cond = true;
        }
        if let Some(b) = rule.attr("bottom").map(|v| v == "1" || v == "true") {
            cond.bottom = Some(b);
            has_cond = true;
        }
        if let Some(t) = rule.attr("text") {
            cond.text = Some(t.to_owned());
            has_cond = true;
        }
        if let Some(tp) = rule.attr("timePeriod") {
            cond.time_period = Some(tp.to_owned());
            has_cond = true;
        }
        if let Some(aa) = rule.attr("aboveAverage").map(|v| v == "1" || v == "true") {
            cond.above_average = Some(aa);
            has_cond = true;
        }
        if let Some(ea) = rule.attr("equalAverage").map(|v| v == "1" || v == "true") {
            cond.equal_average = Some(ea);
            has_cond = true;
        }
        if let Some(sd) = rule.attr("stdDev").and_then(|s| s.parse::<f64>().ok()) {
            cond.std_dev = Some(sd);
            has_cond = true;
        }

        if let Some(cs) = rule.child(Some(SPREADSHEETML), "colorScale") {
            has_cond = true;
            cond.thresholds = Some(parse_cfvo_list(cs));
            let colors: Vec<String> = cs
                .children_named(Some(SPREADSHEETML), "color")
                .filter_map(parse_color_element)
                .collect();
            if !colors.is_empty() {
                cond.colors = Some(colors);
            }
        }
        if let Some(db) = rule.child(Some(SPREADSHEETML), "dataBar") {
            has_cond = true;
            cond.thresholds = Some(parse_cfvo_list(db));
            cond.bar_color = db
                .child(Some(SPREADSHEETML), "color")
                .and_then(parse_color_element);
            cond.show_value = db.attr("showValue").map(|v| v == "1" || v == "true");
            cond.min_length = db.attr("minLength").and_then(|s| s.parse::<f64>().ok());
            cond.max_length = db.attr("maxLength").and_then(|s| s.parse::<f64>().ok());
        }
        if let Some(is) = rule.child(Some(SPREADSHEETML), "iconSet") {
            has_cond = true;
            cond.icon_set = is.attr("iconSet").map(str::to_owned);
            cond.reverse = is.attr("reverse").map(|v| v == "1" || v == "true");
            cond.icons_only = is.attr("showValue").map(|v| v == "0" || v == "false");
            cond.show_value = is.attr("showValue").map(|v| v == "1" || v == "true");
            cond.thresholds = Some(parse_cfvo_list(is));
        }

        out.push(XlsxRule {
            kind: "conditionalFormat".to_owned(),
            name: format!("cf_{}", start_idx + offset + 1),
            range: range.clone(),
            rule_type,
            operator,
            formulas,
            style,
            allow_blank: None,
            message: None,
            prompt_title: None,
            prompt: None,
            error_title: None,
            error_text: None,
            show_prompt: None,
            show_error: None,
            show_dropdown: None,
            error_style: None,
            priority,
            stop_if_true,
            condition: if has_cond { Some(cond) } else { None },
        });
    }
    out
}

fn parse_cfvo_list(parent: &XmlElement) -> Vec<XlsxThreshold> {
    parent
        .children_named(Some(SPREADSHEETML), "cfvo")
        .map(|c| XlsxThreshold {
            threshold_type: c.attr("type").unwrap_or("min").to_owned(),
            value: c.attr("val").map(str::to_owned),
            color: None,
        })
        .collect()
}

/// Builds `<conditionalFormatting>` elements (and optional `x14:conditionalFormattings` extension
/// for extended data bar options like `direction`, `barBorder`/`borderColor`, `axisPosition`,
/// `negativeColor`, `axisColor`, `gradient`).
pub fn build_conditional_formattings(
    rules: &[&XlsxRule],
    styles: &mut StyleSheet,
    s_ns: &str,
) -> XlsxResult<(Vec<XmlElement>, Option<XmlElement>)> {
    let mut cfs = Vec::new();
    let mut x14_entries = Vec::new();

    for (idx, r) in rules.iter().enumerate() {
        let ranges = CellRange::parse_sqref(&r.range)?;
        let sqref = CellRange::format_sqref(&ranges);
        let mut cf_el = XmlElement::new(QName::new(
            Some(s_ns),
            None::<&str>,
            "conditionalFormatting",
        ));
        cf_el.set_attr(QName::local("sqref"), &sqref);

        let mut rule_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cfRule"));
        rule_el.set_attr(QName::local("type"), &r.rule_type);
        let prio = r.priority.unwrap_or((idx + 1) as u32);
        rule_el.set_attr(QName::local("priority"), prio.to_string());
        if let Some(op) = &r.operator {
            rule_el.set_attr(QName::local("operator"), op);
        }
        if r.stop_if_true == Some(true) {
            rule_el.set_attr(QName::local("stopIfTrue"), "1");
        }
        if let Some(st) = &r.style {
            let dxf_id = styles.intern_dxf(st.clone())?;
            rule_el.set_attr(QName::local("dxfId"), dxf_id.to_string());
        }

        let mut base_rule_guid: Option<String> = None;
        if let Some(cond) = &r.condition {
            if let Some(rank) = cond.rank {
                rule_el.set_attr(QName::local("rank"), rank.to_string());
            }
            if cond.percent == Some(true) {
                rule_el.set_attr(QName::local("percent"), "1");
            }
            if cond.bottom == Some(true) {
                rule_el.set_attr(QName::local("bottom"), "1");
            }
            if let Some(t) = &cond.text {
                rule_el.set_attr(QName::local("text"), t);
            }
            if let Some(tp) = &cond.time_period {
                rule_el.set_attr(QName::local("timePeriod"), tp);
            }
            if let Some(aa) = cond.above_average {
                rule_el.set_attr(QName::local("aboveAverage"), if aa { "1" } else { "0" });
            }
            if cond.equal_average == Some(true) {
                rule_el.set_attr(QName::local("equalAverage"), "1");
            }
            if let Some(sd) = cond.std_dev {
                rule_el.set_attr(QName::local("stdDev"), sd.to_string());
            }

            match r.rule_type.as_str() {
                "colorScale" => {
                    let mut cs =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "colorScale"));
                    let thresholds = cond.thresholds.as_deref().unwrap_or(&[]);
                    for th in thresholds {
                        cs.children
                            .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                    }
                    if let Some(colors) = &cond.colors {
                        for c in colors {
                            let norm = normalize_color_token(c)?;
                            cs.children
                                .push(XmlNode::Element(build_color_element("color", s_ns, &norm)));
                        }
                    } else {
                        for th in thresholds {
                            if let Some(c) = &th.color {
                                let norm = normalize_color_token(c)?;
                                cs.children.push(XmlNode::Element(build_color_element(
                                    "color", s_ns, &norm,
                                )));
                            }
                        }
                    }
                    rule_el.children.push(XmlNode::Element(cs));
                }
                "dataBar" => {
                    let mut db = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dataBar"));
                    if let Some(sv) = cond.show_value {
                        db.set_attr(QName::local("showValue"), if sv { "1" } else { "0" });
                    }
                    if let Some(ml) = cond.min_length {
                        db.set_attr(QName::local("minLength"), ml.to_string());
                    }
                    if let Some(ml) = cond.max_length {
                        db.set_attr(QName::local("maxLength"), ml.to_string());
                    }
                    let thresholds = cond.thresholds.as_deref().unwrap_or(&[]);
                    if thresholds.is_empty() {
                        db.children.push(XmlNode::Element(build_cfvo_element(
                            &XlsxThreshold {
                                threshold_type: "min".to_owned(),
                                value: None,
                                color: None,
                            },
                            s_ns,
                        )));
                        db.children.push(XmlNode::Element(build_cfvo_element(
                            &XlsxThreshold {
                                threshold_type: "max".to_owned(),
                                value: None,
                                color: None,
                            },
                            s_ns,
                        )));
                    } else {
                        for th in thresholds {
                            db.children
                                .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                        }
                    }
                    let bar_col = cond
                        .bar_color
                        .as_deref()
                        .map(normalize_color_token)
                        .transpose()?
                        .unwrap_or_else(|| "FF638EC6".to_owned());
                    db.children.push(XmlNode::Element(build_color_element(
                        "color", s_ns, &bar_col,
                    )));
                    rule_el.children.push(XmlNode::Element(db));

                    // Extended x14 dataBar options
                    if cond.direction.is_some()
                        || cond.bar_border.is_some()
                        || cond.border_color.is_some()
                        || cond.axis_position.is_some()
                        || cond.negative_color.is_some()
                        || cond.axis_color.is_some()
                        || cond.gradient.is_some()
                    {
                        let rule_guid =
                            format!("{{A1B2C3D4-0001-4000-8000-{:012X}}}", x14_entries.len() + 1);
                        let mut xcf = XmlElement::new(QName::new(
                            Some(X14),
                            Some("x14"),
                            "conditionalFormatting",
                        ));
                        let mut xrule =
                            XmlElement::new(QName::new(Some(X14), Some("x14"), "cfRule"));
                        xrule.set_attr(QName::local("type"), "dataBar");
                        xrule.set_attr(QName::local("id"), &rule_guid);
                        let mut xdb =
                            XmlElement::new(QName::new(Some(X14), Some("x14"), "dataBar"));
                        if let Some(g) = cond.gradient {
                            xdb.set_attr(QName::local("gradient"), if g { "1" } else { "0" });
                        }
                        if let Some(bb) = cond.bar_border {
                            xdb.set_attr(QName::local("border"), if bb { "1" } else { "0" });
                        }
                        if let Some(dir) = &cond.direction {
                            xdb.set_attr(QName::local("direction"), dir);
                        }
                        if let Some(ap) = &cond.axis_position {
                            xdb.set_attr(QName::local("axisPosition"), ap);
                        }
                        if let Some(bc) = &cond.border_color {
                            let norm = normalize_color_token(bc)?;
                            let mut el = build_color_element("borderColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        if let Some(nc) = &cond.negative_color {
                            let norm = normalize_color_token(nc)?;
                            let mut el = build_color_element("negativeFillColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        if let Some(ac) = &cond.axis_color {
                            let norm = normalize_color_token(ac)?;
                            let mut el = build_color_element("axisColor", X14, &norm);
                            el.name.prefix = Some("x14".to_owned());
                            xdb.children.push(XmlNode::Element(el));
                        }
                        xrule.children.push(XmlNode::Element(xdb));
                        xcf.children.push(XmlNode::Element(xrule));
                        let mut xsq = XmlElement::new(QName::new(Some(XM), Some("xm"), "sqref"));
                        xsq.set_text(&sqref);
                        xcf.children.push(XmlNode::Element(xsq));
                        x14_entries.push(xcf);
                        base_rule_guid = Some(rule_guid);
                    }
                }
                "iconSet" => {
                    let mut is = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "iconSet"));
                    if let Some(name) = &cond.icon_set {
                        is.set_attr(QName::local("iconSet"), name);
                    }
                    if cond.reverse == Some(true) {
                        is.set_attr(QName::local("reverse"), "1");
                    }
                    if cond.icons_only == Some(true) || cond.show_value == Some(false) {
                        is.set_attr(QName::local("showValue"), "0");
                    }
                    for th in cond.thresholds.as_deref().unwrap_or(&[]) {
                        is.children
                            .push(XmlNode::Element(build_cfvo_element(th, s_ns)));
                    }
                    rule_el.children.push(XmlNode::Element(is));
                }
                _ => {}
            }
        }

        for f in &r.formulas {
            let mut f_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "formula"));
            f_el.set_text(f.as_str());
            rule_el.children.push(XmlNode::Element(f_el));
        }

        if let Some(guid) = base_rule_guid {
            let mut ext_lst = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "extLst"));
            let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
            ext.set_attr(
                QName::local("uri"),
                "{B025F937-C7B1-47D3-B67F-A62EFF666E3E}",
            );
            ext.ensure_ns_decl(Some("x14"), X14);
            let mut id_el = XmlElement::new(QName::new(Some(X14), Some("x14"), "id"));
            id_el.set_text(guid);
            ext.children.push(XmlNode::Element(id_el));
            ext_lst.children.push(XmlNode::Element(ext));
            rule_el.children.push(XmlNode::Element(ext_lst));
        }

        cf_el.children.push(XmlNode::Element(rule_el));
        cfs.push(cf_el);
    }

    let x14_ext = if x14_entries.is_empty() {
        None
    } else {
        let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
        ext.set_attr(
            QName::local("uri"),
            "{78C0D931-6437-407d-A8EE-F3AAD75D9E15}",
        );
        ext.ensure_ns_decl(Some("x14"), X14);
        ext.ensure_ns_decl(Some("xm"), XM);
        let mut group =
            XmlElement::new(QName::new(Some(X14), Some("x14"), "conditionalFormattings"));
        for e in x14_entries {
            group.children.push(XmlNode::Element(e));
        }
        ext.children.push(XmlNode::Element(group));
        Some(ext)
    };

    Ok((cfs, x14_ext))
}

fn build_cfvo_element(th: &XlsxThreshold, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cfvo"));
    el.set_attr(QName::local("type"), &th.threshold_type);
    if let Some(v) = &th.value {
        el.set_attr(QName::local("val"), v);
    }
    el
}

// ---------------------------------------------------------------------------
// Sparklines (`x14:sparklineGroups`)

/// Builds an `<ext>` element containing `<x14:sparklineGroups>`.
pub fn build_sparklines_ext(sparklines: &[&XlsxSparkline], s_ns: &str) -> XlsxResult<XmlElement> {
    let mut ext = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "ext"));
    ext.set_attr(
        QName::local("uri"),
        "{05C60535-1F16-4fd2-B633-F4F36F0B64E0}",
    );
    ext.ensure_ns_decl(Some("x14"), X14);
    ext.ensure_ns_decl(Some("xm"), XM);
    let mut groups = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklineGroups"));
    for sp in sparklines {
        if sp.targets.len() != sp.sources.len() {
            return Err(XlsxError::value(format!(
                "sparkline {:?} targets ({}) and sources ({}) lengths must match",
                sp.name,
                sp.targets.len(),
                sp.sources.len()
            )));
        }
        let mut grp = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklineGroup"));
        if let Some(t) = &sp.sparkline_type
            && t != "line"
        {
            grp.set_attr(QName::local("type"), t);
        }
        if sp.highlight_negative == Some(true) {
            grp.set_attr(QName::local("negative"), "1");
        }
        if let Some(c) = &sp.color {
            let norm = normalize_color_token(c)?;
            let mut el = build_color_element("colorSeries", X14, &norm);
            el.name.prefix = Some("x14".to_owned());
            grp.children.push(XmlNode::Element(el));
        }
        if let Some(nc) = &sp.negative_color {
            let norm = normalize_color_token(nc)?;
            let mut el = build_color_element("colorNegative", X14, &norm);
            el.name.prefix = Some("x14".to_owned());
            grp.children.push(XmlNode::Element(el));
        }
        let mut list = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparklines"));
        for (target, source) in sp.targets.iter().zip(&sp.sources) {
            let mut item = XmlElement::new(QName::new(Some(X14), Some("x14"), "sparkline"));
            let mut f = XmlElement::new(QName::new(Some(XM), Some("xm"), "f"));
            f.set_text(source.strip_prefix('=').unwrap_or(source));
            let mut sq = XmlElement::new(QName::new(Some(XM), Some("xm"), "sqref"));
            sq.set_text(target.as_str());
            item.children.push(XmlNode::Element(f));
            item.children.push(XmlNode::Element(sq));
            list.children.push(XmlNode::Element(item));
        }
        grp.children.push(XmlNode::Element(list));
        groups.children.push(XmlNode::Element(grp));
    }
    ext.children.push(XmlNode::Element(groups));
    Ok(ext)
}

/// Parses `<x14:sparklineGroups>` into [`XlsxSparkline`] items.
pub fn parse_sparklines_ext(ext_lst: &XmlElement) -> Vec<XlsxSparkline> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    for ext in ext_lst.children_named(Some(SPREADSHEETML), "ext") {
        if let Some(groups) = ext.child(Some(X14), "sparklineGroups") {
            for grp in groups.children_named(Some(X14), "sparklineGroup") {
                idx += 1;
                let sparkline_type = Some(grp.attr("type").unwrap_or("line").to_owned());
                let highlight_negative = grp.attr("negative").map(|v| v == "1" || v == "true");
                let color = grp
                    .child(Some(X14), "colorSeries")
                    .and_then(parse_color_element);
                let negative_color = grp
                    .child(Some(X14), "colorNegative")
                    .and_then(parse_color_element);
                let mut targets = Vec::new();
                let mut sources = Vec::new();
                if let Some(list) = grp.child(Some(X14), "sparklines") {
                    for sp in list.children_named(Some(X14), "sparkline") {
                        if let (Some(f), Some(sq)) =
                            (sp.child(Some(XM), "f"), sp.child(Some(XM), "sqref"))
                        {
                            sources.push(f.text_content());
                            targets.push(sq.text_content());
                        }
                    }
                }
                out.push(XlsxSparkline {
                    name: format!("sparkline_{idx}"),
                    range: None,
                    targets,
                    sources,
                    sparkline_type,
                    color,
                    highlight_negative,
                    negative_color,
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Legacy Notes / Comments (`xl/commentsN.xml` + VML)

/// Parses `xl/commentsN.xml` into a list of `(CellCoord, XlsxNote)`.
pub fn parse_comments_xml(doc: &XmlDocument) -> XlsxResult<Vec<(CellCoord, XlsxNote)>> {
    let root = &doc.root;
    let mut authors = Vec::new();
    if let Some(auths) = root.child(Some(SPREADSHEETML), "authors") {
        for a in auths.children_named(Some(SPREADSHEETML), "author") {
            authors.push(crate::ooxml::xml::chars::unescape_excel_xstring(
                &a.text_content(),
            ));
        }
    }
    let mut by_cell: Vec<(CellCoord, XlsxNote)> = Vec::new();
    if let Some(list) = root.child(Some(SPREADSHEETML), "commentList") {
        for cm in list.children_named(Some(SPREADSHEETML), "comment") {
            let Some(ref_s) = cm.attr("ref") else {
                continue;
            };
            let Ok(coord) = CellCoord::parse_a1(ref_s) else {
                continue;
            };
            let author_id = cm
                .attr("authorId")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let author = authors.get(author_id).cloned().unwrap_or_default();
            let mut text = String::new();
            let mut runs = Vec::new();
            if let Some(txt_el) = cm.child(Some(SPREADSHEETML), "text") {
                let mut is_rich = false;
                for ch in txt_el.child_elements() {
                    if ch.name.matches(Some(SPREADSHEETML), "r") {
                        is_rich = true;
                        let font = ch
                            .child(Some(SPREADSHEETML), "rPr")
                            .map(crate::xlsx::styles::parse_font_element);
                        let t = ch
                            .child(Some(SPREADSHEETML), "t")
                            .map(|el| {
                                crate::ooxml::xml::chars::unescape_excel_xstring(&el.text_content())
                            })
                            .unwrap_or_default();
                        text.push_str(&t);
                        runs.push(XlsxRun { text: t, font });
                    } else if ch.name.matches(Some(SPREADSHEETML), "t") {
                        text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(
                            &ch.text_content(),
                        ));
                    }
                }
                if !is_rich {
                    runs.clear();
                }
            }
            let runs_opt = if runs.is_empty() { None } else { Some(runs) };

            if let Some((_, existing)) = by_cell.iter_mut().find(|(c, _)| *c == coord) {
                let entries = existing.entries.get_or_insert_with(|| {
                    vec![XlsxNoteEntry {
                        author: existing.author.clone(),
                        text: existing.text.clone(),
                        runs: existing.runs.clone(),
                    }]
                });
                entries.push(XlsxNoteEntry {
                    author,
                    text,
                    runs: runs_opt,
                });
            } else {
                by_cell.push((
                    coord,
                    XlsxNote {
                        author,
                        text,
                        runs: runs_opt,
                        visible: None,
                        box_geom: None,
                        entries: None,
                    },
                ));
            }
        }
    }
    Ok(by_cell)
}

/// Builds `xl/commentsN.xml` from `(CellCoord, &XlsxNote)` pairs.
pub fn build_comments_xml(notes: &[(CellCoord, &XlsxNote)], dialect: Dialect) -> XmlDocument {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "comments"));
    root.ensure_ns_decl(None, s_ns);

    let mut authors: Vec<String> = Vec::new();
    let mut intern_author = |name: &str| -> usize {
        if let Some(pos) = authors.iter().position(|a| a == name) {
            pos
        } else {
            authors.push(name.to_owned());
            authors.len() - 1
        }
    };

    let mut comment_els = Vec::new();
    for &(coord, note) in notes {
        let emit_one = |text: &str, runs: Option<&[XlsxRun]>, aid: usize| -> XmlElement {
            let mut cm = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "comment"));
            cm.set_attr(QName::local("ref"), coord.to_a1());
            cm.set_attr(QName::local("authorId"), aid.to_string());
            let mut txt = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "text"));
            if let Some(rs) = runs {
                for run in rs {
                    let mut r = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "r"));
                    if let Some(f) = &run.font {
                        r.children.push(XmlNode::Element(
                            crate::xlsx::styles::build_font_element_tagged(f, s_ns, true),
                        ));
                    }
                    let mut t = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "t"));
                    t.set_attr(QName::new(Some(ns::XML), Some("xml"), "space"), "preserve");
                    t.set_text(crate::ooxml::xml::chars::escape_excel_xstring(&run.text));
                    r.children.push(XmlNode::Element(t));
                    txt.children.push(XmlNode::Element(r));
                }
            } else {
                let mut t = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "t"));
                t.set_attr(QName::new(Some(ns::XML), Some("xml"), "space"), "preserve");
                t.set_text(crate::ooxml::xml::chars::escape_excel_xstring(text));
                txt.children.push(XmlNode::Element(t));
            }
            cm.children.push(XmlNode::Element(txt));
            cm
        };

        if let Some(entries) = &note.entries
            && !entries.is_empty()
        {
            for entry in entries {
                let aid = intern_author(&entry.author);
                let txt = if let Some(rs) = &entry.runs {
                    rs.iter().map(|r| r.text.as_str()).collect::<String>()
                } else {
                    entry.text.clone()
                };
                comment_els.push(emit_one(&txt, entry.runs.as_deref(), aid));
            }
        } else {
            let aid = intern_author(&note.author);
            let txt = if let Some(rs) = &note.runs {
                rs.iter().map(|r| r.text.as_str()).collect::<String>()
            } else {
                note.text.clone()
            };
            comment_els.push(emit_one(&txt, note.runs.as_deref(), aid));
        }
    }

    let mut auths_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "authors"));
    for a in &authors {
        let mut a_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "author"));
        a_el.set_text(crate::ooxml::xml::chars::escape_excel_xstring(a));
        auths_el.children.push(XmlNode::Element(a_el));
    }
    root.children.push(XmlNode::Element(auths_el));

    let mut list_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "commentList"));
    for cm in comment_els {
        list_el.children.push(XmlNode::Element(cm));
    }
    root.children.push(XmlNode::Element(list_el));

    XmlDocument::new(root)
}

/// Builds a companion VML drawing XML string (`xl/drawings/vmlDrawingN.vml`) for legacy comments.
pub fn build_comments_vml(notes: &[(CellCoord, &XlsxNote)]) -> Vec<u8> {
    let mut s = String::from(
        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>"#,
    );
    for (idx, &(coord, note)) in notes.iter().enumerate() {
        let vis = if note.visible == Some(true) {
            "visible"
        } else {
            "hidden"
        };
        let row0 = coord.row - 1;
        let col0 = coord.col - 1;
        let width = note
            .box_geom
            .as_ref()
            .and_then(|b| b.width)
            .unwrap_or(144.0);
        let height = note
            .box_geom
            .as_ref()
            .and_then(|b| b.height)
            .unwrap_or(72.0);
        let visible_tag = if note.visible == Some(true) {
            "<x:Visible/>"
        } else {
            ""
        };
        let move_with_cells = match note
            .box_geom
            .as_ref()
            .and_then(|b| b.positioning.as_deref())
        {
            Some("fixed") => "<x:MoveWithCells/><x:SizeWithCells/>",
            Some("move") => "<x:SizeWithCells/>",
            _ => "",
        };
        s.push_str(&format!(
            r##"<v:shape id="_x0000_s{id}" type="#_x0000_t202" style="position:absolute;width:{width}pt;height:{height}pt;visibility:{vis}" fillcolor="#ffffe1" o:insetmode="auto"><x:ClientData ObjectType="Note">{move_with_cells}<x:Anchor>{c1}, 15, {r1}, 2, {c2}, 15, {r2}, 10</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{row0}</x:Row><x:Column>{col0}</x:Column>{visible_tag}</x:ClientData></v:shape>"##,
            id = 1025 + idx,
            c1 = col0 + 1,
            r1 = row0,
            c2 = col0 + 3,
            r2 = row0 + 4,
        ));
    }
    s.push_str("</xml>");
    s.into_bytes()
}

// ---------------------------------------------------------------------------
// Worksheet & Workbook Protection Password Hashing (ECMA-376 SHA-512)

/// Computes ECMA-376 Agile SHA-512 password hash `(algorithmName, hashValue_b64, saltValue_b64, spinCount)`.
pub fn hash_excel_password(password: &str, spin_count: u32) -> (String, String, String, u32) {
    // Deterministic salt derived from password+spinCount (cryptographically clean, reproducible, zero extra deps).
    let salt_digest =
        Sha512::digest(format!("anyfiles-xlsx-salt:{spin_count}:{password}").as_bytes());
    let salt = &salt_digest[..16];

    // UTF-16LE password bytes
    let mut pw_utf16 = Vec::with_capacity(password.len() * 2);
    for u in password.encode_utf16() {
        pw_utf16.extend_from_slice(&u.to_le_bytes());
    }

    // H_0 = SHA512(salt || pw_utf16le)
    let mut hasher = Sha512::new();
    hasher.update(salt);
    hasher.update(&pw_utf16);
    let mut h = hasher.finalize();

    // H_i = SHA512(H_{i-1} || LE32(i))
    for i in 0..spin_count {
        let mut iter_hasher = Sha512::new();
        iter_hasher.update(h);
        iter_hasher.update(i.to_le_bytes());
        h = iter_hasher.finalize();
    }

    let hash_b64 = base64_simd::STANDARD.encode_to_string(h);
    let salt_b64 = base64_simd::STANDARD.encode_to_string(salt);
    ("SHA-512".to_owned(), hash_b64, salt_b64, spin_count)
}

/// Builds a `<sheetProtection>` element from an [`XlsxProtection`] specification.
pub fn build_sheet_protection_element(prot: &XlsxProtection, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheetProtection"));
    el.set_attr(QName::local("sheet"), "1");
    if let Some(pw) = &prot.password {
        let spin = prot.spin_count.unwrap_or(100_000);
        let (alg, hash, salt, sc) = hash_excel_password(pw, spin);
        el.set_attr(QName::local("algorithmName"), alg);
        el.set_attr(QName::local("hashValue"), hash);
        el.set_attr(QName::local("saltValue"), salt);
        el.set_attr(QName::local("spinCount"), sc.to_string());
    } else if let (Some(alg), Some(hash), Some(salt)) =
        (&prot.hash_algorithm, &prot.hash_value, &prot.salt_value)
    {
        el.set_attr(QName::local("algorithmName"), alg);
        el.set_attr(QName::local("hashValue"), hash);
        el.set_attr(QName::local("saltValue"), salt);
        if let Some(sc) = prot.spin_count {
            el.set_attr(QName::local("spinCount"), sc.to_string());
        }
    }

    let allowed = prot.allowed.as_deref().unwrap_or(&[]);
    let is_allowed = |op: &str| allowed.iter().any(|a| a == op);

    // In SpreadsheetML:
    // - selectLockedCells / selectUnlockedCells / objects / scenarios default to 0 (meaning allowed unless set to 1 -> disallowed!)
    // - formatCells, formatColumns, formatRows, insertColumns, insertRows, insertHyperlinks,
    //   deleteColumns, deleteRows, sort, autoFilter, pivotTables default to 1 (disallowed; set to 0 to allow!)
    el.set_attr(
        QName::local("objects"),
        if is_allowed("objects") { "0" } else { "1" },
    );
    el.set_attr(
        QName::local("scenarios"),
        if is_allowed("scenarios") { "0" } else { "1" },
    );
    if !is_allowed("selectLockedCells") {
        el.set_attr(QName::local("selectLockedCells"), "1");
    }
    if !is_allowed("selectUnlockedCells") {
        el.set_attr(QName::local("selectUnlockedCells"), "1");
    }
    for op in [
        "formatCells",
        "formatColumns",
        "formatRows",
        "insertColumns",
        "insertRows",
        "insertHyperlinks",
        "deleteColumns",
        "deleteRows",
        "sort",
        "autoFilter",
        "pivotTables",
    ] {
        if is_allowed(op) {
            el.set_attr(QName::local(op), "0");
        }
    }
    el
}

/// Parses a `<sheetProtection>` element into an [`XlsxProtection`].
pub fn parse_sheet_protection_element(el: &XmlElement) -> XlsxProtection {
    let mut allowed = Vec::new();
    let flag_zero_means_allowed = |attr: &str, default_allowed: bool| -> bool {
        match el.attr(attr) {
            Some("0" | "false") => true,
            Some("1" | "true") => false,
            _ => default_allowed,
        }
    };
    if flag_zero_means_allowed("selectLockedCells", true) {
        allowed.push("selectLockedCells".to_owned());
    }
    if flag_zero_means_allowed("selectUnlockedCells", true) {
        allowed.push("selectUnlockedCells".to_owned());
    }
    if flag_zero_means_allowed("objects", true) {
        allowed.push("objects".to_owned());
    }
    if flag_zero_means_allowed("scenarios", true) {
        allowed.push("scenarios".to_owned());
    }
    for op in [
        "formatCells",
        "formatColumns",
        "formatRows",
        "insertColumns",
        "insertRows",
        "insertHyperlinks",
        "deleteColumns",
        "deleteRows",
        "sort",
        "autoFilter",
        "pivotTables",
    ] {
        if flag_zero_means_allowed(op, false) {
            allowed.push(op.to_owned());
        }
    }

    XlsxProtection {
        password: None,
        hash_algorithm: el.attr("algorithmName").map(str::to_owned),
        hash_value: el.attr("hashValue").map(str::to_owned),
        salt_value: el.attr("saltValue").map(str::to_owned),
        spin_count: el.attr("spinCount").and_then(|s| s.parse::<u32>().ok()),
        allowed: Some(allowed),
        editable_ranges: None,
    }
}

/// Helper to attach an optional `XlsxLink` to a drawing `.rels` and return its `rId`.
pub fn register_drawing_link(
    rels: &mut crate::ooxml::Relationships,
    link: &XlsxLink,
    dialect: Dialect,
) -> Option<String> {
    let target = link.target.as_deref().or(link.location.as_deref())?;
    let is_external = link.target.is_some();
    let rel_type = ns::rel_type_for_dialect(ns::rel_type::HYPERLINK, dialect);
    let mode = if is_external {
        crate::ooxml::TargetMode::External
    } else {
        crate::ooxml::TargetMode::Internal
    };
    let final_target = if is_external {
        target.to_owned()
    } else {
        format!("#{target}")
    };
    Some(rels.add(rel_type, final_target, mode))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparklines_serialize_theme_and_indexed_colors_with_token_helper() {
        let sp = XlsxSparkline {
            name: "Sp1".to_owned(),
            targets: vec!["B1".to_owned()],
            sources: vec!["A1:A5".to_owned()],
            range: None,
            sparkline_type: Some("column".to_owned()),
            color: Some("theme:4:0.25".to_owned()),
            highlight_negative: Some(true),
            negative_color: Some("indexed:10".to_owned()),
        };
        let ext = build_sparklines_ext(&[&sp], SPREADSHEETML).unwrap();
        let xml = ext.to_self_contained_xml(&[]).unwrap();
        assert!(xml.contains(r#"theme="4""#));
        assert!(xml.contains(r#"tint="0.25""#));
        assert!(xml.contains(r#"indexed="10""#));
        assert!(!xml.contains(r#"rgb="theme:"#));
        assert!(!xml.contains(r#"rgb="indexed:"#));

        let mut ext_lst = XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "extLst"));
        ext_lst.children.push(XmlNode::Element(ext));
        let parsed = parse_sparklines_ext(&ext_lst);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].color.as_deref(), Some("theme:4:0.25"));
        assert_eq!(parsed[0].negative_color.as_deref(), Some("indexed:10"));
    }

    #[test]
    fn comments_escape_and_unescape_excel_xstrings() {
        let plain_text = "ctrl\u{0001}and_x0041_lit";
        let rich_text = "rich\u{0002}_x0042_";
        let plain_note = XlsxNote {
            author: "Auth\u{0001}".to_owned(),
            text: plain_text.to_owned(),
            runs: None,
            visible: None,
            box_geom: None,
            entries: None,
        };
        let rich_note = XlsxNote {
            author: "Bob".to_owned(),
            text: rich_text.to_owned(),
            runs: Some(vec![XlsxRun {
                text: rich_text.to_owned(),
                font: None,
            }]),
            visible: None,
            box_geom: None,
            entries: None,
        };
        let doc = build_comments_xml(
            &[
                (CellCoord { row: 1, col: 1 }, &plain_note),
                (CellCoord { row: 2, col: 1 }, &rich_note),
            ],
            Dialect::Transitional,
        );
        let xml = doc.to_xml_string().unwrap();
        assert!(xml.contains("_x0001_"));
        assert!(xml.contains("_x005F_x0041_"));
        assert!(xml.contains("_x0002_"));
        assert!(xml.contains("_x005F_x0042_"));

        let reparsed_doc = XmlDocument::parse_slice(xml.as_bytes()).unwrap();
        let parsed = parse_comments_xml(&reparsed_doc).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].1.author, "Auth\u{0001}");
        assert_eq!(parsed[0].1.text, plain_text);
        assert_eq!(parsed[1].1.text, rich_text);
        assert_eq!(parsed[1].1.runs.as_ref().unwrap()[0].text, rich_text);
    }

    #[test]
    fn text_box_serializes_theme_and_indexed_colors_cleanly() {
        use crate::xlsx::{XlsxFont, XlsxStyle};

        let tb = XlsxTextBox {
            name: "Callout".to_owned(),
            anchor: XlsxAnchorSpec::Range("A1:B2".to_owned()),
            text: "Hello".to_owned(),
            text_ref: None,
            link: None,
            runs: Some(vec![XlsxRun {
                text: "Hello".to_owned(),
                font: Some(XlsxFont {
                    color: Some("indexed:10".to_owned()),
                    ..XlsxFont::default()
                }),
            }]),
            style: Some(XlsxStyle {
                fill: Some("theme:4".to_owned()),
                ..XlsxStyle::default()
            }),
        };
        let sp = build_textbox_element(
            1,
            &tb,
            None,
            ns::SPREADSHEET_DRAWING,
            ns::DRAWINGML,
            ns::OFFICE_RELS,
        )
        .unwrap();
        let xml = sp.to_self_contained_xml(&[]).unwrap();
        assert!(xml.contains(r#"<a:schemeClr val="accent1""#));
        assert!(xml.contains(r#"<a:srgbClr val="FF0000""#));
        assert!(!xml.contains("heme:4"));
        assert!(!xml.contains("xed:10"));
    }

    #[test]
    fn extended_databar_links_base_and_x14_rules_with_matching_guid() {
        let mut styles = StyleSheet::new_default();
        let rule = XlsxRule {
            kind: "conditionalFormat".to_owned(),
            name: "Bars".to_owned(),
            range: "A1:A10".to_owned(),
            rule_type: "dataBar".to_owned(),
            operator: None,
            formulas: Vec::new(),
            style: None,
            allow_blank: Some(false),
            message: None,
            prompt_title: None,
            prompt: None,
            error_title: None,
            error_text: None,
            show_prompt: None,
            show_error: None,
            show_dropdown: None,
            error_style: None,
            priority: Some(1),
            stop_if_true: None,
            condition: Some(XlsxCondition {
                direction: Some("rightToLeft".to_owned()),
                gradient: Some(false),
                negative_color: Some("#FF0000".to_owned()),
                ..XlsxCondition::default()
            }),
        };
        let (cfs, x14_ext) =
            build_conditional_formattings(&[&rule], &mut styles, SPREADSHEETML).unwrap();
        let base_xml = cfs[0].to_self_contained_xml(&[]).unwrap();
        let ext_xml = x14_ext
            .expect("x14 extension")
            .to_self_contained_xml(&[])
            .unwrap();
        let expected_guid = "{A1B2C3D4-0001-4000-8000-000000000001}";
        assert!(base_xml.contains("{B025F937-C7B1-47D3-B67F-A62EFF666E3E}"));
        assert!(base_xml.contains(&format!("<x14:id>{expected_guid}</x14:id>")));
        assert!(ext_xml.contains(&format!(r#"id="{expected_guid}""#)));
    }
}
