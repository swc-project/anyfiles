use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxDateGroup, XlsxFilter, XlsxFilterColumn, XlsxSortKey, XlsxTable, XlsxTableColumn,
};

// ---------------------------------------------------------------------------
// AutoFilter parsing & serialization

/// Reads an `xsd:boolean` attribute value (`1`, `true`, `0`, `false`).
fn parse_xml_bool(v: &str) -> bool {
    matches!(v, "1" | "true")
}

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
                ..Default::default()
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
                ..Default::default()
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
                top: t10.attr("top").map(parse_xml_bool),
                percent: t10.attr("percent").map(parse_xml_bool),
                ..Default::default()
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
                ..Default::default()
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
                ..Default::default()
            });
        } else if let Some(icon) = fc.child(Some(SPREADSHEETML), "iconFilter") {
            columns.push(XlsxFilterColumn {
                column: col_id,
                filter_type: Some("icon".to_owned()),
                icon_set: icon.attr("iconSet").map(str::to_owned),
                icon_id: icon.attr("iconId").and_then(|s| s.parse::<u32>().ok()),
                ..Default::default()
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
    let width = parsed_range.end.col - parsed_range.start.col + 1;
    let check_offset = |what: &str, offset: u32| -> XlsxResult<()> {
        if offset >= width {
            return Err(XlsxError::value(format!(
                "{what} column offset {offset} is outside the filter range {} ({width} column{})",
                parsed_range.to_a1(),
                if width == 1 { "" } else { "s" }
            )));
        }
        Ok(())
    };

    if let Some(cols) = &filter.columns {
        for fc in cols {
            check_offset("filter", fc.column.unwrap_or(0))?;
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
                    if let Some(top) = fc.top {
                        t10.set_attr(QName::local("top"), if top { "1" } else { "0" });
                    }
                    if let Some(percent) = fc.percent {
                        t10.set_attr(QName::local("percent"), if percent { "1" } else { "0" });
                    }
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
                "icon" => {
                    let mut icon =
                        XmlElement::new(QName::new(Some(s_ns), None::<&str>, "iconFilter"));
                    if let Some(set) = &fc.icon_set {
                        icon.set_attr(QName::local("iconSet"), set);
                    }
                    if let Some(id) = fc.icon_id {
                        icon.set_attr(QName::local("iconId"), id.to_string());
                    }
                    fc_el.children.push(XmlNode::Element(icon));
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
            let offset = key.column.unwrap_or(0);
            check_offset("sort key", offset)?;
            let col = parsed_range.start.col + offset;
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
