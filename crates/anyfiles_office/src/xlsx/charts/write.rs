use super::validate::{c_elem, c_val, strip_leading_eq, validate_chart};
use super::write_parts::{
    build_axis_element, build_literal_title, build_marker_element, build_num_ref, build_ref_title,
    build_sp_pr, build_str_ref_cache, build_str_ref_single,
};
use crate::ooxml::ns::{self, CHART, DRAWINGML, Dialect, OFFICE_RELS};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::styles::normalize_color_token;
use crate::xlsx::types::{XlsxCategoryCache, XlsxChart, XlsxSeries};

/// Callback type used to resolve cell display values for chart title/name/point caches.
pub type CellDisplayResolver<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

/// Builds a complete DrawingML `<c:chartSpace>` XML document from an [`XlsxChart`].
pub fn build_chart_xml(
    chart: &XlsxChart,
    dialect: Dialect,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XlsxResult<XmlDocument> {
    validate_chart(chart)?;
    let c_ns = ns::uri_for_dialect(CHART, dialect);
    let a_ns = ns::uri_for_dialect(DRAWINGML, dialect);
    let r_ns = ns::uri_for_dialect(OFFICE_RELS, dialect);

    let mut root = XmlElement::new(QName::new(Some(c_ns), Some("c"), "chartSpace"));
    root.ensure_ns_decl(Some("c"), c_ns);
    root.ensure_ns_decl(Some("a"), a_ns);
    root.ensure_ns_decl(Some("r"), r_ns);

    if let Some(si) = chart.style_index {
        let mut style_el = c_elem("style", c_ns);
        style_el.set_attr(QName::local("val"), si.to_string());
        root.children.push(XmlNode::Element(style_el));
    }

    let mut chart_el = c_elem("chart", c_ns);

    // Chart title
    if let Some(title) = &chart.title {
        chart_el
            .children
            .push(XmlNode::Element(build_literal_title(title, c_ns, a_ns)));
        let mut atd = c_elem("autoTitleDeleted", c_ns);
        atd.set_attr(QName::local("val"), "0");
        chart_el.children.push(XmlNode::Element(atd));
    } else if let Some(tref) = &chart.title_ref {
        chart_el
            .children
            .push(XmlNode::Element(build_ref_title(tref, c_ns, resolver)));
        let mut atd = c_elem("autoTitleDeleted", c_ns);
        atd.set_attr(QName::local("val"), "0");
        chart_el.children.push(XmlNode::Element(atd));
    } else {
        let mut atd = c_elem("autoTitleDeleted", c_ns);
        atd.set_attr(QName::local("val"), "1");
        chart_el.children.push(XmlNode::Element(atd));
    }

    // 3D view for surface3D and contour
    if chart.chart_type == "surface3D" {
        let mut view = c_elem("view3D", c_ns);
        view.children
            .push(XmlNode::Element(c_val("rotX", "15", c_ns)));
        view.children
            .push(XmlNode::Element(c_val("rotY", "20", c_ns)));
        view.children
            .push(XmlNode::Element(c_val("rAngAx", "1", c_ns)));
        chart_el.children.push(XmlNode::Element(view));
    } else if chart.chart_type == "contour" {
        // Spec: top-down view with rotX=90, rotY=0, rAngAx=false, perspective=0
        let mut view = c_elem("view3D", c_ns);
        view.children
            .push(XmlNode::Element(c_val("rotX", "90", c_ns)));
        view.children
            .push(XmlNode::Element(c_val("rotY", "0", c_ns)));
        view.children
            .push(XmlNode::Element(c_val("rAngAx", "0", c_ns)));
        view.children
            .push(XmlNode::Element(c_val("perspective", "0", c_ns)));
        chart_el.children.push(XmlNode::Element(view));
    }

    // Plot area
    let mut plot_area = c_elem("plotArea", c_ns);
    plot_area
        .children
        .push(XmlNode::Element(c_elem("layout", c_ns)));

    // Partition series into chart groups by (effective_type, is_secondary).
    type SeriesGroup<'a> = (String, bool, Vec<(usize, &'a XlsxSeries)>);
    let mut groups: Vec<SeriesGroup<'_>> = Vec::new();
    for (idx, ser) in chart.series.iter().enumerate() {
        let stype = ser
            .series_type
            .clone()
            .unwrap_or_else(|| chart.chart_type.clone());
        let is_sec = ser.axis.as_deref() == Some("secondary");
        if let Some(g) = groups
            .iter_mut()
            .find(|(t, sec, _)| t == &stype && *sec == is_sec)
        {
            g.2.push((idx, ser));
        } else {
            groups.push((stype, is_sec, vec![(idx, ser)]));
        }
    }

    let has_secondary = groups.iter().any(|(_, sec, _)| *sec);
    let primary_x_id: u32 = 100_001;
    let primary_y_id: u32 = 100_002;
    let series_ax_id: u32 = 100_003;
    let secondary_x_id: u32 = 200_001;
    let secondary_y_id: u32 = 200_002;

    let mut needs_primary_axes = false;
    let mut needs_series_axis = false;
    let mut primary_x_is_val = false;
    let mut secondary_x_is_val = false;

    for (stype, is_sec, items) in &groups {
        let ax_ids: Vec<u32> = match stype.as_str() {
            "pie" | "doughnut" => vec![],
            "surface3D" | "contour" => {
                needs_primary_axes = true;
                needs_series_axis = true;
                vec![primary_x_id, primary_y_id, series_ax_id]
            }
            "scatter" | "bubble" => {
                if *is_sec {
                    secondary_x_is_val = true;
                    vec![secondary_x_id, secondary_y_id]
                } else {
                    needs_primary_axes = true;
                    primary_x_is_val = true;
                    vec![primary_x_id, primary_y_id]
                }
            }
            _ => {
                if *is_sec {
                    vec![secondary_x_id, secondary_y_id]
                } else {
                    needs_primary_axes = true;
                    vec![primary_x_id, primary_y_id]
                }
            }
        };

        let grp_el = build_chart_group(stype, chart, items, &ax_ids, c_ns, a_ns, resolver)?;
        plot_area.children.push(XmlNode::Element(grp_el));
    }

    // Emit axes
    if needs_primary_axes {
        let x_ax_kind = if primary_x_is_val {
            "value"
        } else {
            chart
                .x_axis
                .as_ref()
                .and_then(|a| a.axis_type.as_deref())
                .unwrap_or("category")
        };
        plot_area.children.push(XmlNode::Element(build_axis_element(
            x_ax_kind,
            primary_x_id,
            primary_y_id,
            "b",
            chart.x_axis.as_ref(),
            chart.x_title.as_deref(),
            chart.x_title_ref.as_ref(),
            false,
            c_ns,
            a_ns,
            resolver,
        )));

        let hide_val_ax = chart.chart_type == "contour";
        plot_area.children.push(XmlNode::Element(build_axis_element(
            "value",
            primary_y_id,
            primary_x_id,
            "l",
            chart.y_axis.as_ref(),
            chart.y_title.as_deref(),
            chart.y_title_ref.as_ref(),
            hide_val_ax,
            c_ns,
            a_ns,
            resolver,
        )));

        if needs_series_axis {
            plot_area.children.push(XmlNode::Element(build_axis_element(
                "series",
                series_ax_id,
                primary_x_id,
                "b",
                None,
                None,
                None,
                false,
                c_ns,
                a_ns,
                resolver,
            )));
        }
    }

    if has_secondary {
        let sx_kind = if secondary_x_is_val {
            "value"
        } else {
            chart
                .secondary_x_axis
                .as_ref()
                .and_then(|a| a.axis_type.as_deref())
                .unwrap_or("category")
        };
        plot_area.children.push(XmlNode::Element(build_axis_element(
            sx_kind,
            secondary_x_id,
            secondary_y_id,
            "t",
            chart.secondary_x_axis.as_ref(),
            None,
            None,
            false,
            c_ns,
            a_ns,
            resolver,
        )));
        plot_area.children.push(XmlNode::Element(build_axis_element(
            "value",
            secondary_y_id,
            secondary_x_id,
            "r",
            chart.secondary_y_axis.as_ref(),
            None,
            None,
            false,
            c_ns,
            a_ns,
            resolver,
        )));
    }

    // Data table
    if let Some(dt) = &chart.data_table {
        let mut d_el = c_elem("dTable", c_ns);
        d_el.children.push(XmlNode::Element(c_val(
            "showHorzBorder",
            if dt.horizontal.unwrap_or(true) {
                "1"
            } else {
                "0"
            },
            c_ns,
        )));
        d_el.children.push(XmlNode::Element(c_val(
            "showVertBorder",
            if dt.vertical.unwrap_or(true) {
                "1"
            } else {
                "0"
            },
            c_ns,
        )));
        d_el.children.push(XmlNode::Element(c_val(
            "showOutline",
            if dt.outline.unwrap_or(true) { "1" } else { "0" },
            c_ns,
        )));
        d_el.children.push(XmlNode::Element(c_val(
            "showKeys",
            if dt.legend_keys.unwrap_or(false) {
                "1"
            } else {
                "0"
            },
            c_ns,
        )));
        plot_area.children.push(XmlNode::Element(d_el));
    }

    chart_el.children.push(XmlNode::Element(plot_area));

    // Legend
    if let Some(leg) = &chart.legend {
        if leg != "none" {
            let mut l_el = c_elem("legend", c_ns);
            let pos = match leg.as_str() {
                "bottom" | "b" => "b",
                "top" | "t" => "t",
                "left" | "l" => "l",
                "right" | "r" => "r",
                "topRight" | "tr" => "tr",
                other => other,
            };
            l_el.children
                .push(XmlNode::Element(c_val("legendPos", pos, c_ns)));
            chart_el.children.push(XmlNode::Element(l_el));
        }
    } else {
        let mut l_el = c_elem("legend", c_ns);
        l_el.children
            .push(XmlNode::Element(c_val("legendPos", "r", c_ns)));
        chart_el.children.push(XmlNode::Element(l_el));
    }

    // plotVisOnly (inverse of showHiddenData)
    let plot_vis_only = !chart.show_hidden_data.unwrap_or(false);
    chart_el.children.push(XmlNode::Element(c_val(
        "plotVisOnly",
        if plot_vis_only { "1" } else { "0" },
        c_ns,
    )));

    if let Some(db) = &chart.display_blanks {
        chart_el
            .children
            .push(XmlNode::Element(c_val("dispBlanksAs", db, c_ns)));
    }

    root.children.push(XmlNode::Element(chart_el));
    Ok(XmlDocument::new(root))
}

fn build_chart_group(
    stype: &str,
    chart: &XlsxChart,
    items: &[(usize, &XlsxSeries)],
    ax_ids: &[u32],
    c_ns: &str,
    a_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XlsxResult<XmlElement> {
    let tag = match stype {
        "area" => "areaChart",
        "bar" | "column" => "barChart",
        "line" => "lineChart",
        "pie" => "pieChart",
        "doughnut" => "doughnutChart",
        "scatter" => "scatterChart",
        "bubble" => "bubbleChart",
        "radar" => "radarChart",
        "stock" => "stockChart",
        "surface3D" => "surface3DChart",
        "contour" => "surfaceChart",
        other => {
            return Err(XlsxError::value(format!(
                "unsupported chart type {other:?}"
            )));
        }
    };

    let mut grp = c_elem(tag, c_ns);

    match stype {
        "bar" | "column" => {
            let dir = if stype == "bar" { "bar" } else { "col" };
            grp.children
                .push(XmlNode::Element(c_val("barDir", dir, c_ns)));
            let grouping = match chart.grouping.as_deref() {
                Some("clustered" | "stacked" | "percentStacked" | "standard") => {
                    chart.grouping.as_deref().unwrap()
                }
                _ => "clustered",
            };
            grp.children
                .push(XmlNode::Element(c_val("grouping", grouping, c_ns)));
        }
        "area" | "line" => {
            let grouping = match chart.grouping.as_deref() {
                Some("standard" | "stacked" | "percentStacked") => {
                    chart.grouping.as_deref().unwrap()
                }
                _ => "standard",
            };
            grp.children
                .push(XmlNode::Element(c_val("grouping", grouping, c_ns)));
        }
        "scatter" => {
            grp.children
                .push(XmlNode::Element(c_val("scatterStyle", "lineMarker", c_ns)));
        }
        "radar" => {
            grp.children
                .push(XmlNode::Element(c_val("radarStyle", "marker", c_ns)));
        }
        "surface3D" | "contour" => {
            if let Some(wf) = chart.wireframe {
                grp.children.push(XmlNode::Element(c_val(
                    "wireframe",
                    if wf { "1" } else { "0" },
                    c_ns,
                )));
            }
        }
        _ => {}
    }

    let is_xy = matches!(stype, "scatter" | "bubble");
    let is_bubble = stype == "bubble";

    for &(idx, ser) in items {
        grp.children.push(XmlNode::Element(build_series_element(
            idx, ser, is_xy, is_bubble, c_ns, a_ns, resolver,
        )?));
    }

    if stype == "doughnut" {
        let hs = chart.hole_size.unwrap_or(50);
        grp.children
            .push(XmlNode::Element(c_val("holeSize", &hs.to_string(), c_ns)));
    }

    for &aid in ax_ids {
        grp.children
            .push(XmlNode::Element(c_val("axId", &aid.to_string(), c_ns)));
    }

    Ok(grp)
}

fn build_series_element(
    idx: usize,
    ser: &XlsxSeries,
    is_xy: bool,
    is_bubble: bool,
    c_ns: &str,
    a_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XlsxResult<XmlElement> {
    let mut el = c_elem("ser", c_ns);
    el.children
        .push(XmlNode::Element(c_val("idx", &idx.to_string(), c_ns)));
    el.children
        .push(XmlNode::Element(c_val("order", &idx.to_string(), c_ns)));

    // Series title (`tx`)
    if let Some(nr) = &ser.name_ref {
        let mut tx = c_elem("tx", c_ns);
        tx.children
            .push(XmlNode::Element(build_str_ref_single(nr, c_ns, resolver)));
        el.children.push(XmlNode::Element(tx));
    } else if let Some(name) = &ser.name {
        let mut tx = c_elem("tx", c_ns);
        let mut v = c_elem("v", c_ns);
        v.set_text(name.as_str());
        tx.children.push(XmlNode::Element(v));
        el.children.push(XmlNode::Element(tx));
    }

    // Series color (`spPr`)
    if let Some(color) = &ser.color {
        let norm = normalize_color_token(color)?;
        el.children.push(XmlNode::Element(build_sp_pr(
            Some(&norm),
            None,
            c_ns,
            a_ns,
        )?));
    }

    // Marker
    if let Some(m) = &ser.marker {
        el.children
            .push(XmlNode::Element(build_marker_element(m, c_ns, a_ns)?));
    }

    // Per-point styles (`dPt`)
    if let Some(pts) = &ser.points {
        for p in pts {
            if p.fill.is_some() || p.border.is_some() {
                let mut dpt = c_elem("dPt", c_ns);
                dpt.children
                    .push(XmlNode::Element(c_val("idx", &p.index.to_string(), c_ns)));
                let fill_norm = p.fill.as_deref().map(normalize_color_token).transpose()?;
                let border_norm = p.border.as_deref().map(normalize_color_token).transpose()?;
                dpt.children.push(XmlNode::Element(build_sp_pr(
                    fill_norm.as_deref(),
                    border_norm.as_deref(),
                    c_ns,
                    a_ns,
                )?));
                el.children.push(XmlNode::Element(dpt));
            }
        }
    }

    // Data labels (`dLbls`) including per-point linked labels (`dLbl`)
    let has_point_labels = ser
        .points
        .as_ref()
        .is_some_and(|pts| pts.iter().any(|p| p.label.is_some()));
    if ser.labels.is_some() || has_point_labels {
        let mut dlbls = c_elem("dLbls", c_ns);
        if let Some(pts) = &ser.points {
            for p in pts {
                if let Some(lbl) = &p.label {
                    let mut dlbl = c_elem("dLbl", c_ns);
                    dlbl.children
                        .push(XmlNode::Element(c_val("idx", &p.index.to_string(), c_ns)));
                    let mut tx = c_elem("tx", c_ns);
                    tx.children
                        .push(XmlNode::Element(build_str_ref_single(lbl, c_ns, resolver)));
                    dlbl.children.push(XmlNode::Element(tx));
                    if let Some(pos) = &lbl.position {
                        dlbl.children
                            .push(XmlNode::Element(c_val("dLblPos", pos, c_ns)));
                    }
                    dlbls.children.push(XmlNode::Element(dlbl));
                }
            }
        }
        if let Some(lbls) = &ser.labels {
            if let Some(nf) = &lbls.number_format {
                let mut n = c_elem("numFmt", c_ns);
                n.set_attr(QName::local("formatCode"), nf);
                n.set_attr(QName::local("sourceLinked"), "0");
                dlbls.children.push(XmlNode::Element(n));
            }
            if let Some(pos) = &lbls.position {
                dlbls
                    .children
                    .push(XmlNode::Element(c_val("dLblPos", pos, c_ns)));
            }
            if let Some(v) = lbls.value {
                dlbls.children.push(XmlNode::Element(c_val(
                    "showVal",
                    if v { "1" } else { "0" },
                    c_ns,
                )));
            }
            if let Some(v) = lbls.category {
                dlbls.children.push(XmlNode::Element(c_val(
                    "showCatName",
                    if v { "1" } else { "0" },
                    c_ns,
                )));
            }
            if let Some(v) = lbls.series {
                dlbls.children.push(XmlNode::Element(c_val(
                    "showSerName",
                    if v { "1" } else { "0" },
                    c_ns,
                )));
            }
            if let Some(v) = lbls.percentage {
                dlbls.children.push(XmlNode::Element(c_val(
                    "showPercent",
                    if v { "1" } else { "0" },
                    c_ns,
                )));
            }
        }
        el.children.push(XmlNode::Element(dlbls));
    }

    // Trendline
    if let Some(tl) = &ser.trendline {
        let mut t_el = c_elem("trendline", c_ns);
        t_el.children.push(XmlNode::Element(c_val(
            "trendlineType",
            tl.trend_type.as_deref().unwrap_or("linear"),
            c_ns,
        )));
        if let Some(order) = tl.order {
            t_el.children
                .push(XmlNode::Element(c_val("order", &order.to_string(), c_ns)));
        }
        if let Some(period) = tl.period {
            t_el.children
                .push(XmlNode::Element(c_val("period", &period.to_string(), c_ns)));
        }
        el.children.push(XmlNode::Element(t_el));
    }

    // Error bars
    if let Some(ebars) = &ser.error_bars {
        for eb in ebars {
            let mut e_el = c_elem("errBars", c_ns);
            e_el.children
                .push(XmlNode::Element(c_val("errDir", &eb.axis, c_ns)));
            e_el.children.push(XmlNode::Element(c_val(
                "errBarType",
                eb.direction.as_deref().unwrap_or("both"),
                c_ns,
            )));
            let val_type = match eb.err_type.as_str() {
                "standardError" => "stdErr",
                "standardDeviation" => "stdDev",
                "percentage" => "percentage",
                "fixed" => "fixedVal",
                "custom" => "cust",
                other => other,
            };
            e_el.children
                .push(XmlNode::Element(c_val("errValType", val_type, c_ns)));
            if let Some(plus) = &eb.plus {
                let mut p_el = c_elem("plus", c_ns);
                p_el.children.push(XmlNode::Element(build_num_ref(
                    strip_leading_eq(plus),
                    None,
                    c_ns,
                )));
                e_el.children.push(XmlNode::Element(p_el));
            }
            if let Some(minus) = &eb.minus {
                let mut m_el = c_elem("minus", c_ns);
                m_el.children.push(XmlNode::Element(build_num_ref(
                    strip_leading_eq(minus),
                    None,
                    c_ns,
                )));
                e_el.children.push(XmlNode::Element(m_el));
            }
            if let Some(v) = eb.value {
                e_el.children
                    .push(XmlNode::Element(c_val("val", &v.to_string(), c_ns)));
            }
            el.children.push(XmlNode::Element(e_el));
        }
    }

    // Categories / X values & Values / Y values
    if is_xy {
        if let Some(xv) = ser.x_values.as_deref().or(ser.categories.as_deref()) {
            let mut x_el = c_elem("xVal", c_ns);
            let num_cache = match &ser.category_cache {
                Some(XlsxCategoryCache::Numbers(nums)) => Some(nums.as_slice()),
                _ => None,
            };
            x_el.children.push(XmlNode::Element(build_num_ref(
                strip_leading_eq(xv),
                num_cache,
                c_ns,
            )));
            el.children.push(XmlNode::Element(x_el));
        }
        let mut y_el = c_elem("yVal", c_ns);
        y_el.children.push(XmlNode::Element(build_num_ref(
            strip_leading_eq(&ser.values),
            ser.value_cache.as_deref(),
            c_ns,
        )));
        el.children.push(XmlNode::Element(y_el));
        if is_bubble && let Some(bs) = &ser.bubble_sizes {
            let mut b_el = c_elem("bubbleSize", c_ns);
            b_el.children.push(XmlNode::Element(build_num_ref(
                strip_leading_eq(bs),
                None,
                c_ns,
            )));
            el.children.push(XmlNode::Element(b_el));
        }
    } else {
        if let Some(cats) = &ser.categories {
            let mut cat_el = c_elem("cat", c_ns);
            let f_str = strip_leading_eq(cats);
            match &ser.category_cache {
                Some(XlsxCategoryCache::Numbers(nums)) => {
                    cat_el.children.push(XmlNode::Element(build_num_ref(
                        f_str,
                        Some(nums.as_slice()),
                        c_ns,
                    )));
                }
                Some(XlsxCategoryCache::Strings(strs)) => {
                    cat_el.children.push(XmlNode::Element(build_str_ref_cache(
                        f_str,
                        Some(strs.as_slice()),
                        c_ns,
                    )));
                }
                None => {
                    cat_el
                        .children
                        .push(XmlNode::Element(build_str_ref_cache(f_str, None, c_ns)));
                }
            }
            el.children.push(XmlNode::Element(cat_el));
        }
        let mut val_el = c_elem("val", c_ns);
        val_el.children.push(XmlNode::Element(build_num_ref(
            strip_leading_eq(&ser.values),
            ser.value_cache.as_deref(),
            c_ns,
        )));
        el.children.push(XmlNode::Element(val_el));
    }

    Ok(el)
}
