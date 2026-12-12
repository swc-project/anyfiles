//! DrawingML Chart (`xl/charts/chartN.xml`) parsing, serialization, and cache extraction.
//!
//! Supports all chart presets (`area`, `bar`, `column`, `line`, `pie`, `doughnut`, `scatter`,
//! `bubble`, `radar`, `stock`, `surface3D`, `contour`), combination charts, secondary axes,
//! date/category/value/series axes, cell-linked titles/names/point labels, explicit caches,
//! data tables, error bars, markers, trendlines, and `styleIndex` (1..=48).

use crate::ooxml::ns::{self, CHART, DRAWINGML, Dialect, OFFICE_RELS};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{
    parse_internal_single_cell_ref, quote_sheet_name, split_sheet_qualified_ref,
};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::{DEFAULT_INDEXED_COLORS, normalize_color_token};
use crate::xlsx::types::{
    XlsxAnchorSpec, XlsxCategoryCache, XlsxChart, XlsxChartAxis, XlsxChartCache,
    XlsxChartDataTable, XlsxChartMarker, XlsxErrorBars, XlsxLabel, XlsxPointLabel, XlsxScalar,
    XlsxSeries, XlsxSeriesPoint, XlsxTrendline,
};

/// Validates an [`XlsxChart`] specification before writing.
pub fn validate_chart(chart: &XlsxChart) -> XlsxResult<()> {
    if chart.name.is_empty() {
        return Err(XlsxError::value("chart name cannot be empty"));
    }
    if chart.series.is_empty() {
        return Err(XlsxError::value(format!(
            "chart {:?} must have at least one series",
            chart.name
        )));
    }
    if let Some(si) = chart.style_index
        && !(1..=48).contains(&si)
    {
        return Err(XlsxError::value(format!(
            "chart styleIndex {si} must be in 1..=48"
        )));
    }
    if let Some(hs) = chart.hole_size
        && !(10..=90).contains(&hs)
    {
        return Err(XlsxError::value(format!(
            "doughnut holeSize {hs} must be in 10..=90"
        )));
    }
    if chart.title.is_some() && chart.title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal title and titleRef",
        ));
    }
    if chart.x_title.is_some() && chart.x_title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal xTitle and xTitleRef",
        ));
    }
    if chart.y_title.is_some() && chart.y_title_ref.is_some() {
        return Err(XlsxError::value(
            "chart cannot specify both literal yTitle and yTitleRef",
        ));
    }
    if let Some(tr) = &chart.title_ref {
        validate_cell_ref_label(tr, "titleRef")?;
    }
    if let Some(tr) = &chart.x_title_ref {
        validate_cell_ref_label(tr, "xTitleRef")?;
    }
    if let Some(tr) = &chart.y_title_ref {
        validate_cell_ref_label(tr, "yTitleRef")?;
    }

    let is_surface = matches!(chart.chart_type.as_str(), "surface3D" | "contour");
    let valid_types = [
        "area",
        "bar",
        "column",
        "line",
        "pie",
        "doughnut",
        "scatter",
        "bubble",
        "radar",
        "stock",
        "surface3D",
        "contour",
    ];
    if !valid_types.contains(&chart.chart_type.as_str()) {
        return Err(XlsxError::value(format!(
            "unsupported chart type {:?}",
            chart.chart_type
        )));
    }

    for s in &chart.series {
        if s.values.trim().is_empty() {
            return Err(XlsxError::value(
                "chart series values reference is required",
            ));
        }
        if s.name.is_some() && s.name_ref.is_some() {
            return Err(XlsxError::value(
                "chart series cannot specify both literal name and nameRef",
            ));
        }
        if let Some(nr) = &s.name_ref {
            validate_cell_ref_label(nr, "series.nameRef")?;
        }
        if is_surface {
            if s.axis.as_deref() == Some("secondary") {
                return Err(XlsxError::value(format!(
                    "secondary axis is not supported on {} charts",
                    chart.chart_type
                )));
            }
            if let Some(st) = &s.series_type
                && st != &chart.chart_type
            {
                return Err(XlsxError::value(format!(
                    "combination series type {st:?} is not supported on {} charts",
                    chart.chart_type
                )));
            }
        }
        if s.category_cache.is_some() && s.categories.is_none() && s.x_values.is_none() {
            return Err(XlsxError::value(
                "series categoryCache requires a matching categories or xValues reference",
            ));
        }
        if let Some(XlsxCategoryCache::Numbers(nums)) = &s.category_cache {
            for v in nums.iter().flatten() {
                if !v.is_finite() {
                    return Err(XlsxError::value(
                        "series categoryCache numeric points must be finite",
                    ));
                }
            }
        }
        if let Some(vals) = &s.value_cache {
            for v in vals.iter().flatten() {
                if !v.is_finite() {
                    return Err(XlsxError::value(
                        "series valueCache numeric points must be finite",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate_cell_ref_label(label: &XlsxPointLabel, field: &str) -> XlsxResult<()> {
    let (sheet, _) = parse_internal_single_cell_ref(&label.cell).map_err(|_| {
        XlsxError::value(format!(
            "{field} cell reference {:?} must be a single sheet-qualified cell",
            label.cell
        ))
    })?;
    if sheet.is_none() {
        return Err(XlsxError::value(format!(
            "{field} cell reference {:?} must include a worksheet name",
            label.cell
        )));
    }
    Ok(())
}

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

#[allow(clippy::too_many_arguments)]
fn build_axis_element(
    kind: &str,
    ax_id: u32,
    cross_ax: u32,
    pos: &str,
    cfg: Option<&XlsxChartAxis>,
    literal_title: Option<&str>,
    title_ref: Option<&XlsxPointLabel>,
    delete_axis: bool,
    c_ns: &str,
    a_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let tag = match kind {
        "date" => "dateAx",
        "value" => "valAx",
        "series" => "serAx",
        _ => "catAx",
    };
    let mut ax = c_elem(tag, c_ns);
    ax.children
        .push(XmlNode::Element(c_val("axId", &ax_id.to_string(), c_ns)));

    let mut scaling = c_elem("scaling", c_ns);
    let orient = if cfg.and_then(|c| c.reverse).unwrap_or(false) {
        "maxMin"
    } else {
        "minMax"
    };
    scaling
        .children
        .push(XmlNode::Element(c_val("orientation", orient, c_ns)));
    if let Some(lb) = cfg.and_then(|c| c.log_base) {
        scaling
            .children
            .push(XmlNode::Element(c_val("logBase", &lb.to_string(), c_ns)));
    }
    if let Some(max) = cfg.and_then(|c| c.max) {
        scaling
            .children
            .push(XmlNode::Element(c_val("max", &max.to_string(), c_ns)));
    }
    if let Some(min) = cfg.and_then(|c| c.min) {
        scaling
            .children
            .push(XmlNode::Element(c_val("min", &min.to_string(), c_ns)));
    }
    ax.children.push(XmlNode::Element(scaling));

    ax.children.push(XmlNode::Element(c_val(
        "delete",
        if delete_axis { "1" } else { "0" },
        c_ns,
    )));
    ax.children
        .push(XmlNode::Element(c_val("axPos", pos, c_ns)));

    // Axis title
    let eff_title = literal_title.or_else(|| cfg.and_then(|c| c.title.as_deref()));
    if let Some(tref) = title_ref {
        ax.children
            .push(XmlNode::Element(build_ref_title(tref, c_ns, resolver)));
    } else if let Some(t) = eff_title {
        ax.children
            .push(XmlNode::Element(build_literal_title(t, c_ns, a_ns)));
    }

    if let Some(nf) = cfg.and_then(|c| c.number_format.as_deref()) {
        let mut n = c_elem("numFmt", c_ns);
        n.set_attr(QName::local("formatCode"), nf);
        n.set_attr(QName::local("sourceLinked"), "0");
        ax.children.push(XmlNode::Element(n));
    }

    ax.children.push(XmlNode::Element(c_val(
        "crossAx",
        &cross_ax.to_string(),
        c_ns,
    )));

    if kind == "date" {
        if let Some(btu) = cfg.and_then(|c| c.base_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("baseTimeUnit", btu, c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.major_unit) {
            ax.children
                .push(XmlNode::Element(c_val("majorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mtu) = cfg.and_then(|c| c.major_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("majorTimeUnit", mtu, c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.minor_unit) {
            ax.children
                .push(XmlNode::Element(c_val("minorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mtu) = cfg.and_then(|c| c.minor_time_unit.as_deref()) {
            ax.children
                .push(XmlNode::Element(c_val("minorTimeUnit", mtu, c_ns)));
        }
    } else if kind == "value" {
        if let Some(mu) = cfg.and_then(|c| c.major_unit) {
            ax.children
                .push(XmlNode::Element(c_val("majorUnit", &mu.to_string(), c_ns)));
        }
        if let Some(mu) = cfg.and_then(|c| c.minor_unit) {
            ax.children
                .push(XmlNode::Element(c_val("minorUnit", &mu.to_string(), c_ns)));
        }
    }

    ax
}

fn build_literal_title(text: &str, c_ns: &str, a_ns: &str) -> XmlElement {
    let mut title = c_elem("title", c_ns);
    let mut tx = c_elem("tx", c_ns);
    let mut rich = c_elem("rich", c_ns);
    rich.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "bodyPr",
        ))));
    rich.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "lstStyle",
        ))));
    let mut p = XmlElement::new(QName::new(Some(a_ns), Some("a"), "p"));
    let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
    let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
    t.set_text(text);
    r.children.push(XmlNode::Element(t));
    p.children.push(XmlNode::Element(r));
    rich.children.push(XmlNode::Element(p));
    tx.children.push(XmlNode::Element(rich));
    title.children.push(XmlNode::Element(tx));
    title
}

fn build_ref_title(
    label: &XlsxPointLabel,
    c_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let mut title = c_elem("title", c_ns);
    let mut tx = c_elem("tx", c_ns);
    tx.children.push(XmlNode::Element(build_str_ref_single(
        label, c_ns, resolver,
    )));
    title.children.push(XmlNode::Element(tx));
    title
}

fn build_str_ref_single(
    label: &XlsxPointLabel,
    c_ns: &str,
    resolver: Option<CellDisplayResolver<'_>>,
) -> XmlElement {
    let f_str = strip_leading_eq(&label.cell);
    let cached_text = label.cached.clone().or_else(|| {
        let res = resolver?;
        let (sheet, local) = split_sheet_qualified_ref(f_str)?;
        res(&sheet, local)
    });
    let mut sref = c_elem("strRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(f_str);
    sref.children.push(XmlNode::Element(f));
    if let Some(text) = cached_text {
        let mut cache = c_elem("strCache", c_ns);
        cache
            .children
            .push(XmlNode::Element(c_val("ptCount", "1", c_ns)));
        let mut pt = c_elem("pt", c_ns);
        pt.set_attr(QName::local("idx"), "0");
        let mut v = c_elem("v", c_ns);
        v.set_text(text);
        pt.children.push(XmlNode::Element(v));
        cache.children.push(XmlNode::Element(pt));
        sref.children.push(XmlNode::Element(cache));
    }
    sref
}

fn build_str_ref_cache(formula: &str, cache: Option<&[Option<String>]>, c_ns: &str) -> XmlElement {
    let mut sref = c_elem("strRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(formula);
    sref.children.push(XmlNode::Element(f));
    if let Some(items) = cache {
        let mut sc = c_elem("strCache", c_ns);
        sc.children.push(XmlNode::Element(c_val(
            "ptCount",
            &items.len().to_string(),
            c_ns,
        )));
        for (i, item) in items.iter().enumerate() {
            if let Some(text) = item {
                let mut pt = c_elem("pt", c_ns);
                pt.set_attr(QName::local("idx"), i.to_string());
                let mut v = c_elem("v", c_ns);
                v.set_text(text.as_str());
                pt.children.push(XmlNode::Element(v));
                sc.children.push(XmlNode::Element(pt));
            }
        }
        sref.children.push(XmlNode::Element(sc));
    }
    sref
}

fn build_num_ref(formula: &str, cache: Option<&[Option<f64>]>, c_ns: &str) -> XmlElement {
    let mut nref = c_elem("numRef", c_ns);
    let mut f = c_elem("f", c_ns);
    f.set_text(formula);
    nref.children.push(XmlNode::Element(f));
    if let Some(items) = cache {
        let mut nc = c_elem("numCache", c_ns);
        let mut fc = c_elem("formatCode", c_ns);
        fc.set_text("General");
        nc.children.push(XmlNode::Element(fc));
        nc.children.push(XmlNode::Element(c_val(
            "ptCount",
            &items.len().to_string(),
            c_ns,
        )));
        for (i, item) in items.iter().enumerate() {
            if let Some(val) = item {
                let mut pt = c_elem("pt", c_ns);
                pt.set_attr(QName::local("idx"), i.to_string());
                let mut v = c_elem("v", c_ns);
                v.set_text(val.to_string());
                pt.children.push(XmlNode::Element(v));
                nc.children.push(XmlNode::Element(pt));
            }
        }
        nref.children.push(XmlNode::Element(nc));
    }
    nref
}

fn build_marker_element(m: &XlsxChartMarker, c_ns: &str, a_ns: &str) -> XlsxResult<XmlElement> {
    let mut el = c_elem("marker", c_ns);
    el.children
        .push(XmlNode::Element(c_val("symbol", &m.symbol, c_ns)));
    if let Some(sz) = m.size {
        el.children
            .push(XmlNode::Element(c_val("size", &sz.to_string(), c_ns)));
    }
    if m.fill.is_some() || m.border.is_some() {
        let f = m.fill.as_deref().map(normalize_color_token).transpose()?;
        let b = m.border.as_deref().map(normalize_color_token).transpose()?;
        el.children.push(XmlNode::Element(build_sp_pr(
            f.as_deref(),
            b.as_deref(),
            c_ns,
            a_ns,
        )?));
    }
    Ok(el)
}

fn build_sp_pr(
    fill_token: Option<&str>,
    border_token: Option<&str>,
    c_ns: &str,
    a_ns: &str,
) -> XlsxResult<XmlElement> {
    let mut sp = c_elem("spPr", c_ns);
    if let Some(tok) = fill_token {
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children
            .push(XmlNode::Element(build_drawingml_color(tok, a_ns)?));
        sp.children.push(XmlNode::Element(sf));
    }
    if let Some(tok) = border_token {
        let mut ln = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ln"));
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children
            .push(XmlNode::Element(build_drawingml_color(tok, a_ns)?));
        ln.children.push(XmlNode::Element(sf));
        sp.children.push(XmlNode::Element(ln));
    }
    Ok(sp)
}

const THEME_SCHEME_NAMES: [&str; 12] = [
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

pub(crate) fn build_drawingml_color(token: &str, a_ns: &str) -> XlsxResult<XmlElement> {
    if let Some(rest) = token.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        let idx: usize = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| XlsxError::value(format!("invalid chart theme color {token:?}")))?;
        let scheme = THEME_SCHEME_NAMES.get(idx).ok_or_else(|| {
            XlsxError::value(format!(
                "chart theme color index {idx} is out of range 0..=11"
            ))
        })?;
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "schemeClr"));
        clr.set_attr(QName::local("val"), *scheme);
        if let Some(tint_s) = parts.next()
            && let Ok(tint) = tint_s.parse::<f64>()
            && tint.is_finite()
            && tint != 0.0
        {
            if tint > 0.0 {
                let lum_mod = ((1.0 - tint) * 100_000.0).round() as i64;
                let lum_off = (tint * 100_000.0).round() as i64;
                let mut m = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumMod"));
                m.set_attr(QName::local("val"), lum_mod.to_string());
                clr.children.push(XmlNode::Element(m));
                let mut o = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumOff"));
                o.set_attr(QName::local("val"), lum_off.to_string());
                clr.children.push(XmlNode::Element(o));
            } else {
                let lum_mod = ((1.0 + tint) * 100_000.0).round() as i64;
                let mut m = XmlElement::new(QName::new(Some(a_ns), Some("a"), "lumMod"));
                m.set_attr(QName::local("val"), lum_mod.to_string());
                clr.children.push(XmlNode::Element(m));
            }
        }
        return Ok(clr);
    }

    if let Some(rest) = token.strip_prefix("indexed:") {
        let idx: usize = rest
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid chart indexed color {token:?}")))?;
        let rgb = if let Some(entry) = DEFAULT_INDEXED_COLORS.get(idx) {
            &entry[entry.len().saturating_sub(6)..]
        } else if idx == 64 {
            "000000"
        } else if idx == 65 {
            "FFFFFF"
        } else {
            return Err(XlsxError::value(format!(
                "chart indexed color {idx} is out of standard palette range 0..=65"
            )));
        };
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "srgbClr"));
        clr.set_attr(QName::local("val"), rgb);
        return Ok(clr);
    }

    let hex = token.strip_prefix('#').unwrap_or(token);
    if (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let rgb = &hex[hex.len() - 6..];
        let mut clr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "srgbClr"));
        clr.set_attr(QName::local("val"), rgb.to_ascii_uppercase());
        return Ok(clr);
    }

    Err(XlsxError::value(format!(
        "unsupported chart color token {token:?}"
    )))
}

fn parse_solid_fill_color(sf: &XmlElement) -> Option<String> {
    if let Some(srgb) = sf.child(Some(DRAWINGML), "srgbClr")
        && let Some(val) = srgb.attr("val")
    {
        return Some(val.to_owned());
    }
    if let Some(scheme) = sf.child(Some(DRAWINGML), "schemeClr")
        && let Some(val) = scheme.attr("val")
        && let Some(idx) = THEME_SCHEME_NAMES.iter().position(|&n| n == val)
    {
        return Some(format!("theme:{idx}"));
    }
    None
}

fn c_elem(local: &str, c_ns: &str) -> XmlElement {
    XmlElement::new(QName::new(Some(c_ns), Some("c"), local))
}

fn c_val(local: &str, val: &str, c_ns: &str) -> XmlElement {
    let mut el = c_elem(local, c_ns);
    el.set_attr(QName::local("val"), val);
    el
}

fn strip_leading_eq(s: &str) -> &str {
    s.strip_prefix('=').unwrap_or(s)
}

// ---------------------------------------------------------------------------
// Parsing `<c:chartSpace>` back into `XlsxChart` and `Vec<XlsxChartCache>`

/// Parses a DrawingML `<c:chartSpace>` document into an [`XlsxChart`].
pub fn parse_chart_xml(
    doc: &XmlDocument,
    name: String,
    anchor: XlsxAnchorSpec,
) -> XlsxResult<XlsxChart> {
    let root = &doc.root;
    if !root.name.matches(Some(CHART), "chartSpace") {
        return Err(XlsxError::invalid(
            Some(XlsxErrorReason::InvalidXml),
            format!(
                "unexpected chart root element <{}>",
                root.name.lexical_name()
            ),
        ));
    }

    let style_index = root
        .child(Some(CHART), "style")
        .and_then(|e| e.attr("val"))
        .and_then(|s| s.parse::<u32>().ok());

    let chart_el = root.child(Some(CHART), "chart").ok_or_else(|| {
        XlsxError::invalid(
            Some(XlsxErrorReason::InvalidXml),
            "chartSpace missing <c:chart>",
        )
    })?;

    let (title, title_ref) = chart_el
        .child(Some(CHART), "title")
        .map(parse_title_element)
        .unwrap_or((None, None));

    let legend = match chart_el.child(Some(CHART), "legend") {
        None => Some("none".to_owned()),
        Some(l) => l
            .child(Some(CHART), "legendPos")
            .and_then(|p| p.attr("val"))
            .map(str::to_owned),
    };

    let show_hidden_data = chart_el
        .child(Some(CHART), "plotVisOnly")
        .and_then(|e| e.attr("val"))
        .map(|v| v == "0" || v.eq_ignore_ascii_case("false"));

    let display_blanks = chart_el
        .child(Some(CHART), "dispBlanksAs")
        .and_then(|e| e.attr("val"))
        .map(str::to_owned);

    let plot_area = chart_el.child(Some(CHART), "plotArea").ok_or_else(|| {
        XlsxError::invalid(
            Some(XlsxErrorReason::InvalidXml),
            "chart missing <c:plotArea>",
        )
    })?;

    // Parse axes by ID
    type ParsedAxisEntry = (
        u32,
        String,
        XlsxChartAxis,
        Option<String>,
        Option<XlsxPointLabel>,
    );
    let mut axes_by_id: Vec<ParsedAxisEntry> = Vec::new();
    for ch in plot_area.child_elements() {
        let ax_kind = match ch.name.local.as_str() {
            "catAx" => "category",
            "dateAx" => "date",
            "valAx" => "value",
            "serAx" => "series",
            _ => continue,
        };
        let Some(ax_id) = ch
            .child(Some(CHART), "axId")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let (ax_cfg, ax_t, ax_tr) = parse_axis_element(ch, ax_kind);
        axes_by_id.push((ax_id, ax_kind.to_owned(), ax_cfg, ax_t, ax_tr));
    }

    let mut chart_type = String::new();
    let mut grouping = None;
    let mut wireframe = None;
    let mut hole_size = None;
    let mut series_list = Vec::new();
    let mut first_ax_ids: Vec<u32> = Vec::new();
    let mut second_ax_ids: Vec<u32> = Vec::new();

    for ch in plot_area.child_elements() {
        let mapped_type = match ch.name.local.as_str() {
            "areaChart" | "area3DChart" => "area",
            "barChart" | "bar3DChart" => {
                if ch.child(Some(CHART), "barDir").and_then(|e| e.attr("val")) == Some("bar") {
                    "bar"
                } else {
                    "column"
                }
            }
            "lineChart" | "line3DChart" => "line",
            "pieChart" | "pie3DChart" | "ofPieChart" => "pie",
            "doughnutChart" => "doughnut",
            "scatterChart" => "scatter",
            "bubbleChart" => "bubble",
            "radarChart" => "radar",
            "stockChart" => "stock",
            "surface3DChart" => "surface3D",
            "surfaceChart" => "contour",
            _ => continue,
        };

        if chart_type.is_empty() {
            chart_type = mapped_type.to_owned();
        }
        if grouping.is_none() {
            grouping = ch
                .child(Some(CHART), "grouping")
                .and_then(|e| e.attr("val"))
                .map(str::to_owned);
        }
        if wireframe.is_none() {
            wireframe = ch
                .child(Some(CHART), "wireframe")
                .and_then(|e| e.attr("val"))
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        }
        if hole_size.is_none() {
            hole_size = ch
                .child(Some(CHART), "holeSize")
                .and_then(|e| e.attr("val"))
                .and_then(|s| s.parse::<u32>().ok());
        }

        let grp_ax_ids: Vec<u32> = ch
            .children_named(Some(CHART), "axId")
            .filter_map(|e| e.attr("val").and_then(|s| s.parse::<u32>().ok()))
            .collect();

        let is_secondary = if first_ax_ids.is_empty() {
            first_ax_ids = grp_ax_ids;
            false
        } else if grp_ax_ids != first_ax_ids && !grp_ax_ids.is_empty() {
            if second_ax_ids.is_empty() {
                second_ax_ids = grp_ax_ids;
            }
            true
        } else {
            false
        };

        for ser_el in ch.children_named(Some(CHART), "ser") {
            let mut s = parse_series_element(ser_el);
            if is_secondary {
                s.axis = Some("secondary".to_owned());
            }
            if mapped_type != chart_type {
                s.series_type = Some(mapped_type.to_owned());
            }
            series_list.push(s);
        }
    }

    if chart_type.is_empty() {
        chart_type = "column".to_owned();
    }

    let data_table = plot_area.child(Some(CHART), "dTable").map(|dt| {
        let flag = |n: &str| {
            dt.child(Some(CHART), n)
                .and_then(|e| e.attr("val"))
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        };
        XlsxChartDataTable {
            horizontal: flag("showHorzBorder"),
            vertical: flag("showVertBorder"),
            outline: flag("showOutline"),
            legend_keys: flag("showKeys"),
        }
    });

    let find_ax = |id: u32| axes_by_id.iter().find(|(aid, _, _, _, _)| *aid == id);
    let (x_axis, x_title, x_title_ref) = first_ax_ids
        .first()
        .and_then(|&id| find_ax(id))
        .map(|(_, _, cfg, t, tr)| (Some(cfg.clone()), t.clone(), tr.clone()))
        .unwrap_or((None, None, None));
    let (y_axis, y_title, y_title_ref) = first_ax_ids
        .get(1)
        .and_then(|&id| find_ax(id))
        .map(|(_, _, cfg, t, tr)| (Some(cfg.clone()), t.clone(), tr.clone()))
        .unwrap_or((None, None, None));
    let secondary_x_axis = second_ax_ids
        .first()
        .and_then(|&id| find_ax(id))
        .map(|(_, _, cfg, _, _)| cfg.clone());
    let secondary_y_axis = second_ax_ids
        .get(1)
        .and_then(|&id| find_ax(id))
        .map(|(_, _, cfg, _, _)| cfg.clone());

    Ok(XlsxChart {
        name,
        anchor,
        chart_type,
        series: series_list,
        title,
        title_ref,
        legend,
        x_title,
        x_title_ref,
        y_title,
        y_title_ref,
        grouping,
        style_index,
        wireframe,
        hole_size,
        display_blanks,
        show_hidden_data,
        data_table,
        x_axis,
        y_axis,
        secondary_x_axis,
        secondary_y_axis,
    })
}

/// Extracts cached category/value/x-value arrays from each series of a `<c:chartSpace>` document.
pub fn extract_chart_caches(doc: &XmlDocument) -> Vec<XlsxChartCache> {
    let mut out = Vec::new();
    let Some(chart_el) = doc.root.child(Some(CHART), "chart") else {
        return out;
    };
    let Some(plot_area) = chart_el.child(Some(CHART), "plotArea") else {
        return out;
    };
    for grp in plot_area.child_elements() {
        for ser in grp.children_named(Some(CHART), "ser") {
            let name = ser
                .child(Some(CHART), "tx")
                .map(|tx| {
                    if let Some(v) = tx.child(Some(CHART), "v") {
                        v.text_content()
                    } else if let Some(sr) = tx.child(Some(CHART), "strRef") {
                        sr.child(Some(CHART), "strCache")
                            .and_then(|sc| sc.child(Some(CHART), "pt"))
                            .and_then(|pt| pt.child(Some(CHART), "v"))
                            .map(XmlElement::text_content)
                            .unwrap_or_default()
                    } else {
                        String::new()
                    }
                })
                .unwrap_or_default();

            let categories = ser.child(Some(CHART), "cat").and_then(extract_scalar_cache);
            let values = ser
                .child(Some(CHART), "val")
                .or_else(|| ser.child(Some(CHART), "yVal"))
                .and_then(extract_scalar_cache);
            let x_values = ser
                .child(Some(CHART), "xVal")
                .and_then(extract_scalar_cache);

            out.push(XlsxChartCache {
                name,
                categories,
                values,
                x_values,
            });
        }
    }
    out
}

fn extract_scalar_cache(container: &XmlElement) -> Option<Vec<XlsxScalar>> {
    if let Some(sr) = container.child(Some(CHART), "strRef")
        && let Some(sc) = sr.child(Some(CHART), "strCache")
    {
        return Some(parse_str_cache_scalars(sc));
    }
    if let Some(sl) = container.child(Some(CHART), "strLit") {
        return Some(parse_str_cache_scalars(sl));
    }
    if let Some(nr) = container.child(Some(CHART), "numRef")
        && let Some(nc) = nr.child(Some(CHART), "numCache")
    {
        return Some(parse_num_cache_scalars(nc));
    }
    if let Some(nl) = container.child(Some(CHART), "numLit") {
        return Some(parse_num_cache_scalars(nl));
    }
    None
}

fn parse_str_cache_scalars(cache_el: &XmlElement) -> Vec<XlsxScalar> {
    let count = cache_el
        .child(Some(CHART), "ptCount")
        .and_then(|e| e.attr("val"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut vals = vec![XlsxScalar::Null; count];
    for pt in cache_el.children_named(Some(CHART), "pt") {
        if let Some(idx) = pt.attr("idx").and_then(|s| s.parse::<usize>().ok())
            && let Some(v) = pt.child(Some(CHART), "v")
        {
            if idx >= vals.len() {
                vals.resize(idx + 1, XlsxScalar::Null);
            }
            vals[idx] = XlsxScalar::String(v.text_content());
        }
    }
    vals
}

fn parse_num_cache_scalars(cache_el: &XmlElement) -> Vec<XlsxScalar> {
    let count = cache_el
        .child(Some(CHART), "ptCount")
        .and_then(|e| e.attr("val"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut vals = vec![XlsxScalar::Null; count];
    for pt in cache_el.children_named(Some(CHART), "pt") {
        if let Some(idx) = pt.attr("idx").and_then(|s| s.parse::<usize>().ok())
            && let Some(v) = pt.child(Some(CHART), "v")
        {
            if idx >= vals.len() {
                vals.resize(idx + 1, XlsxScalar::Null);
            }
            let txt = v.text_content();
            if let Ok(num) = txt.trim().parse::<f64>()
                && num.is_finite()
            {
                vals[idx] = XlsxScalar::Number(num);
            } else {
                vals[idx] = XlsxScalar::String(txt);
            }
        }
    }
    vals
}

fn parse_title_element(el: &XmlElement) -> (Option<String>, Option<XlsxPointLabel>) {
    let Some(tx) = el.child(Some(CHART), "tx") else {
        return (None, None);
    };
    if let Some(sref) = tx.child(Some(CHART), "strRef")
        && let Some(f) = sref.child(Some(CHART), "f")
    {
        let cached = sref
            .child(Some(CHART), "strCache")
            .and_then(|sc| sc.child(Some(CHART), "pt"))
            .and_then(|pt| pt.child(Some(CHART), "v"))
            .map(XmlElement::text_content);
        return (
            None,
            Some(XlsxPointLabel {
                cell: f.text_content(),
                cached,
                position: None,
            }),
        );
    }
    if let Some(rich) = tx.child(Some(CHART), "rich") {
        return (Some(rich.text_content()), None);
    }
    (None, None)
}

fn parse_axis_element(
    el: &XmlElement,
    kind: &str,
) -> (XlsxChartAxis, Option<String>, Option<XlsxPointLabel>) {
    let scaling = el.child(Some(CHART), "scaling");
    let reverse = scaling
        .and_then(|s| s.child(Some(CHART), "orientation"))
        .and_then(|o| o.attr("val"))
        .map(|v| v == "maxMin");
    let min = scaling
        .and_then(|s| s.child(Some(CHART), "min"))
        .and_then(|o| o.attr("val"))
        .and_then(|s| s.parse::<f64>().ok());
    let max = scaling
        .and_then(|s| s.child(Some(CHART), "max"))
        .and_then(|o| o.attr("val"))
        .and_then(|s| s.parse::<f64>().ok());
    let log_base = scaling
        .and_then(|s| s.child(Some(CHART), "logBase"))
        .and_then(|o| o.attr("val"))
        .and_then(|s| s.parse::<f64>().ok());
    let major_unit = el
        .child(Some(CHART), "majorUnit")
        .and_then(|o| o.attr("val"))
        .and_then(|s| s.parse::<f64>().ok());
    let minor_unit = el
        .child(Some(CHART), "minorUnit")
        .and_then(|o| o.attr("val"))
        .and_then(|s| s.parse::<f64>().ok());
    let base_time_unit = el
        .child(Some(CHART), "baseTimeUnit")
        .and_then(|o| o.attr("val"))
        .map(str::to_owned);
    let major_time_unit = el
        .child(Some(CHART), "majorTimeUnit")
        .and_then(|o| o.attr("val"))
        .map(str::to_owned);
    let minor_time_unit = el
        .child(Some(CHART), "minorTimeUnit")
        .and_then(|o| o.attr("val"))
        .map(str::to_owned);
    let number_format = el
        .child(Some(CHART), "numFmt")
        .and_then(|n| n.attr("formatCode"))
        .map(str::to_owned);
    let (title, title_ref) = el
        .child(Some(CHART), "title")
        .map(parse_title_element)
        .unwrap_or((None, None));

    let cfg = XlsxChartAxis {
        axis_type: Some(kind.to_owned()),
        base_time_unit,
        major_time_unit,
        minor_time_unit,
        min,
        max,
        major_unit,
        minor_unit,
        log_base,
        reverse,
        title: title.clone(),
        number_format,
    };
    (cfg, title, title_ref)
}

fn parse_series_element(ser: &XmlElement) -> XlsxSeries {
    let mut name = None;
    let mut name_ref = None;
    if let Some(tx) = ser.child(Some(CHART), "tx") {
        if let Some(v) = tx.child(Some(CHART), "v") {
            name = Some(v.text_content());
        } else if let Some(sref) = tx.child(Some(CHART), "strRef")
            && let Some(f) = sref.child(Some(CHART), "f")
        {
            let cached = sref
                .child(Some(CHART), "strCache")
                .and_then(|sc| sc.child(Some(CHART), "pt"))
                .and_then(|pt| pt.child(Some(CHART), "v"))
                .map(XmlElement::text_content);
            name_ref = Some(XlsxPointLabel {
                cell: f.text_content(),
                cached,
                position: None,
            });
        }
    }

    let mut categories = None;
    let mut category_cache = None;
    if let Some(cat) = ser.child(Some(CHART), "cat") {
        if let Some(sr) = cat.child(Some(CHART), "strRef") {
            categories = sr.child(Some(CHART), "f").map(XmlElement::text_content);
            if let Some(sc) = sr.child(Some(CHART), "strCache") {
                category_cache = Some(XlsxCategoryCache::Strings(parse_str_cache_opts(sc)));
            }
        } else if let Some(nr) = cat.child(Some(CHART), "numRef") {
            categories = nr.child(Some(CHART), "f").map(XmlElement::text_content);
            if let Some(nc) = nr.child(Some(CHART), "numCache") {
                category_cache = Some(XlsxCategoryCache::Numbers(parse_num_cache_opts(nc)));
            }
        }
    }

    let mut x_values = None;
    if let Some(x) = ser.child(Some(CHART), "xVal")
        && let Some(nr) = x.child(Some(CHART), "numRef")
    {
        x_values = nr.child(Some(CHART), "f").map(XmlElement::text_content);
        if category_cache.is_none()
            && let Some(nc) = nr.child(Some(CHART), "numCache")
        {
            category_cache = Some(XlsxCategoryCache::Numbers(parse_num_cache_opts(nc)));
        }
    }

    let mut values = String::new();
    let mut value_cache = None;
    if let Some(v_el) = ser
        .child(Some(CHART), "val")
        .or_else(|| ser.child(Some(CHART), "yVal"))
        && let Some(nr) = v_el.child(Some(CHART), "numRef")
    {
        if let Some(f) = nr.child(Some(CHART), "f") {
            values = f.text_content();
        }
        if let Some(nc) = nr.child(Some(CHART), "numCache") {
            value_cache = Some(parse_num_cache_opts(nc));
        }
    }

    let bubble_sizes = ser
        .child(Some(CHART), "bubbleSize")
        .and_then(|b| b.child(Some(CHART), "numRef"))
        .and_then(|nr| nr.child(Some(CHART), "f"))
        .map(XmlElement::text_content);

    let color = ser
        .child(Some(CHART), "spPr")
        .and_then(|sp| sp.child(Some(DRAWINGML), "solidFill"))
        .and_then(parse_solid_fill_color);

    let marker = ser.child(Some(CHART), "marker").map(|m| XlsxChartMarker {
        symbol: m
            .child(Some(CHART), "symbol")
            .and_then(|s| s.attr("val"))
            .unwrap_or("auto")
            .to_owned(),
        size: m
            .child(Some(CHART), "size")
            .and_then(|s| s.attr("val"))
            .and_then(|v| v.parse::<u32>().ok()),
        fill: m
            .child(Some(CHART), "spPr")
            .and_then(|sp| sp.child(Some(DRAWINGML), "solidFill"))
            .and_then(parse_solid_fill_color),
        border: m
            .child(Some(CHART), "spPr")
            .and_then(|sp| sp.child(Some(DRAWINGML), "ln"))
            .and_then(|ln| ln.child(Some(DRAWINGML), "solidFill"))
            .and_then(parse_solid_fill_color),
    });

    let trendline = ser.child(Some(CHART), "trendline").map(|tl| XlsxTrendline {
        trend_type: tl
            .child(Some(CHART), "trendlineType")
            .and_then(|e| e.attr("val"))
            .map(str::to_owned),
        order: tl
            .child(Some(CHART), "order")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<u32>().ok()),
        period: tl
            .child(Some(CHART), "period")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<u32>().ok()),
    });

    let mut error_bars = Vec::new();
    for eb in ser.children_named(Some(CHART), "errBars") {
        let axis = eb
            .child(Some(CHART), "errDir")
            .and_then(|e| e.attr("val"))
            .unwrap_or("y")
            .to_owned();
        let direction = eb
            .child(Some(CHART), "errBarType")
            .and_then(|e| e.attr("val"))
            .map(str::to_owned);
        let raw_type = eb
            .child(Some(CHART), "errValType")
            .and_then(|e| e.attr("val"))
            .unwrap_or("fixedVal");
        let err_type = match raw_type {
            "stdErr" => "standardError",
            "stdDev" => "standardDeviation",
            "fixedVal" => "fixed",
            "cust" => "custom",
            other => other,
        }
        .to_owned();
        let value = eb
            .child(Some(CHART), "val")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<f64>().ok());
        let plus = eb
            .child(Some(CHART), "plus")
            .and_then(|p| p.child(Some(CHART), "numRef"))
            .and_then(|nr| nr.child(Some(CHART), "f"))
            .map(XmlElement::text_content);
        let minus = eb
            .child(Some(CHART), "minus")
            .and_then(|m| m.child(Some(CHART), "numRef"))
            .and_then(|nr| nr.child(Some(CHART), "f"))
            .map(XmlElement::text_content);
        error_bars.push(XlsxErrorBars {
            axis,
            err_type,
            direction,
            value,
            plus,
            minus,
        });
    }

    let mut points: Vec<XlsxSeriesPoint> = Vec::new();
    for dpt in ser.children_named(Some(CHART), "dPt") {
        if let Some(index) = dpt
            .child(Some(CHART), "idx")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<u32>().ok())
        {
            let fill = dpt
                .child(Some(CHART), "spPr")
                .and_then(|sp| sp.child(Some(DRAWINGML), "solidFill"))
                .and_then(parse_solid_fill_color);
            let border = dpt
                .child(Some(CHART), "spPr")
                .and_then(|sp| sp.child(Some(DRAWINGML), "ln"))
                .and_then(|ln| ln.child(Some(DRAWINGML), "solidFill"))
                .and_then(parse_solid_fill_color);
            points.push(XlsxSeriesPoint {
                index,
                label: None,
                fill,
                border,
            });
        }
    }

    let mut labels = None;
    if let Some(dlbls) = ser.child(Some(CHART), "dLbls") {
        let flag = |n: &str| {
            dlbls
                .child(Some(CHART), n)
                .and_then(|e| e.attr("val"))
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        };
        let lbl = XlsxLabel {
            value: flag("showVal"),
            category: flag("showCatName"),
            series: flag("showSerName"),
            percentage: flag("showPercent"),
            position: dlbls
                .child(Some(CHART), "dLblPos")
                .and_then(|e| e.attr("val"))
                .map(str::to_owned),
            number_format: dlbls
                .child(Some(CHART), "numFmt")
                .and_then(|e| e.attr("formatCode"))
                .map(str::to_owned),
        };
        if lbl != XlsxLabel::default() {
            labels = Some(lbl);
        }
        for dlbl in dlbls.children_named(Some(CHART), "dLbl") {
            if let Some(index) = dlbl
                .child(Some(CHART), "idx")
                .and_then(|e| e.attr("val"))
                .and_then(|s| s.parse::<u32>().ok())
                && let Some(tx) = dlbl.child(Some(CHART), "tx")
                && let Some(sref) = tx.child(Some(CHART), "strRef")
                && let Some(f) = sref.child(Some(CHART), "f")
            {
                let cached = sref
                    .child(Some(CHART), "strCache")
                    .and_then(|sc| sc.child(Some(CHART), "pt"))
                    .and_then(|pt| pt.child(Some(CHART), "v"))
                    .map(XmlElement::text_content);
                let position = dlbl
                    .child(Some(CHART), "dLblPos")
                    .and_then(|e| e.attr("val"))
                    .map(str::to_owned);
                let pl = XlsxPointLabel {
                    cell: f.text_content(),
                    cached,
                    position,
                };
                if let Some(existing) = points.iter_mut().find(|p| p.index == index) {
                    existing.label = Some(pl);
                } else {
                    points.push(XlsxSeriesPoint {
                        index,
                        label: Some(pl),
                        fill: None,
                        border: None,
                    });
                }
            }
        }
    }

    let _ = quote_sheet_name;
    XlsxSeries {
        values,
        name,
        name_ref,
        categories,
        category_cache,
        value_cache,
        x_values,
        bubble_sizes,
        axis: None,
        series_type: None,
        color,
        labels,
        trendline,
        marker,
        error_bars: if error_bars.is_empty() {
            None
        } else {
            Some(error_bars)
        },
        points: if points.is_empty() {
            None
        } else {
            Some(points)
        },
    }
}

fn parse_str_cache_opts(cache_el: &XmlElement) -> Vec<Option<String>> {
    let count = cache_el
        .child(Some(CHART), "ptCount")
        .and_then(|e| e.attr("val"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut vals: Vec<Option<String>> = vec![None; count];
    for pt in cache_el.children_named(Some(CHART), "pt") {
        if let Some(idx) = pt.attr("idx").and_then(|s| s.parse::<usize>().ok())
            && let Some(v) = pt.child(Some(CHART), "v")
        {
            if idx >= vals.len() {
                vals.resize(idx + 1, None);
            }
            vals[idx] = Some(v.text_content());
        }
    }
    vals
}

fn parse_num_cache_opts(cache_el: &XmlElement) -> Vec<Option<f64>> {
    let count = cache_el
        .child(Some(CHART), "ptCount")
        .and_then(|e| e.attr("val"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let mut vals: Vec<Option<f64>> = vec![None; count];
    for pt in cache_el.children_named(Some(CHART), "pt") {
        if let Some(idx) = pt.attr("idx").and_then(|s| s.parse::<usize>().ok())
            && let Some(v) = pt.child(Some(CHART), "v")
            && let Ok(num) = v.text_content().trim().parse::<f64>()
            && num.is_finite()
        {
            if idx >= vals.len() {
                vals.resize(idx + 1, None);
            }
            vals[idx] = Some(num);
        }
    }
    vals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_anchor() -> XlsxAnchorSpec {
        XlsxAnchorSpec::Range("D2:K16".to_owned())
    }

    fn base_series(values: &str) -> XlsxSeries {
        XlsxSeries {
            values: values.to_owned(),
            name: None,
            name_ref: None,
            categories: None,
            category_cache: None,
            value_cache: None,
            x_values: None,
            bubble_sizes: None,
            axis: None,
            series_type: None,
            color: None,
            labels: None,
            trendline: None,
            marker: None,
            error_bars: None,
            points: None,
        }
    }

    fn base_chart(name: &str, chart_type: &str, series: Vec<XlsxSeries>) -> XlsxChart {
        XlsxChart {
            name: name.to_owned(),
            anchor: sample_anchor(),
            chart_type: chart_type.to_owned(),
            series,
            title: None,
            title_ref: None,
            legend: None,
            x_title: None,
            x_title_ref: None,
            y_title: None,
            y_title_ref: None,
            grouping: None,
            style_index: None,
            wireframe: None,
            hole_size: None,
            display_blanks: None,
            show_hidden_data: None,
            data_table: None,
            x_axis: None,
            y_axis: None,
            secondary_x_axis: None,
            secondary_y_axis: None,
        }
    }

    #[test]
    fn scatter_chart_roundtrips_x_value_numeric_cache() {
        let mut ser = base_series("Sheet1!$B$2:$B$4");
        ser.x_values = Some("Sheet1!$A$2:$A$4".to_owned());
        ser.category_cache = Some(XlsxCategoryCache::Numbers(vec![
            Some(1.0),
            Some(2.5),
            Some(4.0),
        ]));
        ser.value_cache = Some(vec![Some(10.0), Some(20.0), Some(30.0)]);
        let chart = base_chart("Scatter1", "scatter", vec![ser]);

        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(parsed.series.len(), 1);
        assert_eq!(
            parsed.series[0].x_values.as_deref(),
            Some("Sheet1!$A$2:$A$4")
        );
        assert_eq!(
            parsed.series[0].category_cache,
            Some(XlsxCategoryCache::Numbers(vec![
                Some(1.0),
                Some(2.5),
                Some(4.0),
            ]))
        );
        // Rebuilding the parsed chart must succeed and keep the xVal numCache.
        let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
        let parsed2 = parse_chart_xml(&doc2, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(
            parsed2.series[0].category_cache,
            parsed.series[0].category_cache
        );
    }

    #[test]
    fn chart_colors_handle_theme_and_indexed_tokens() {
        let mut ser = base_series("Sheet1!$B$2:$B$4");
        ser.color = Some("theme:4".to_owned());
        ser.marker = Some(XlsxChartMarker {
            symbol: "circle".to_owned(),
            size: Some(6),
            fill: Some("indexed:10".to_owned()),
            border: Some("theme:5:0.4".to_owned()),
        });
        let chart = base_chart("Colors", "line", vec![ser]);
        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let xml = doc.to_xml_string().unwrap();
        assert!(xml.contains(r#"<a:schemeClr val="accent1""#));
        assert!(xml.contains(r#"<a:srgbClr val="FF0000""#));
        assert!(xml.contains(r#"<a:schemeClr val="accent2""#));
        assert!(!xml.contains("heme:4"));
        assert!(!xml.contains("xed:10"));
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(parsed.series[0].color.as_deref(), Some("theme:4"));
        assert_eq!(
            parsed.series[0]
                .marker
                .as_ref()
                .and_then(|m| m.fill.as_deref()),
            Some("FF0000")
        );
    }

    #[test]
    fn chart_preserves_disabled_legend_across_roundtrip() {
        let mut chart = base_chart("NoLegend", "column", vec![base_series("Sheet1!$B$2:$B$4")]);
        chart.legend = Some("none".to_owned());
        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        assert!(!doc.to_xml_string().unwrap().contains("<c:legend"));

        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(parsed.legend.as_deref(), Some("none"));

        let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
        assert!(!doc2.to_xml_string().unwrap().contains("<c:legend"));
    }

    #[test]
    fn secondary_scatter_uses_value_x_axis() {
        let mut s1 = base_series("Sheet1!$B$2:$B$4");
        s1.x_values = Some("Sheet1!$A$2:$A$4".to_owned());
        let mut s2 = base_series("Sheet1!$C$2:$C$4");
        s2.x_values = Some("Sheet1!$A$2:$A$4".to_owned());
        s2.axis = Some("secondary".to_owned());
        let chart = base_chart("DualScatter", "scatter", vec![s1, s2]);

        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let xml = doc.to_xml_string().unwrap();
        assert!(!xml.contains("<c:catAx"));
        assert!(xml.contains(r#"<c:valAx><c:axId val="200001""#));
    }

    #[test]
    fn combo_chart_normalizes_bar_grouping_for_line_and_area_groups() {
        let s_col = base_series("Sheet1!$B$2:$B$4");
        let mut s_line = base_series("Sheet1!$C$2:$C$4");
        s_line.series_type = Some("line".to_owned());
        let chart = base_chart("Combo", "column", vec![s_col, s_line]);

        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
        let xml2 = doc2.to_xml_string().unwrap();

        assert!(xml2.contains(r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>"#));
        assert!(xml2.contains(r#"<c:lineChart><c:grouping val="standard"/>"#));
        assert!(!xml2.contains(r#"<c:lineChart><c:grouping val="clustered"/>"#));
    }
}
