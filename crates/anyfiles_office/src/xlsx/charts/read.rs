use super::validate::parse_solid_fill_color;
use crate::ooxml::ns::{CHART, DRAWINGML};
use crate::ooxml::xml::{XmlDocument, XmlElement};
use crate::xlsx::address::quote_sheet_name;
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::types::{
    XlsxAnchorSpec, XlsxCategoryCache, XlsxChart, XlsxChartAxis, XlsxChartCache,
    XlsxChartDataTable, XlsxChartMarker, XlsxErrorBars, XlsxLabel, XlsxPointLabel, XlsxScalar,
    XlsxSeries, XlsxSeriesPoint, XlsxTrendline,
};

// ---------------------------------------------------------------------------
// Parsing `<c:chartSpace>` back into `XlsxChart` and `Vec<XlsxChartCache>`

/// Limits the number of points that the caches of one chart may retain.
///
/// A cache declares its extent in `ptCount` and in the `idx` of its points, and the retained
/// vectors are sized from that metadata, so the declared extent must be checked before it is
/// used to allocate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CacheBudget {
    /// Largest extent of one cache. The default is the number of rows of a worksheet.
    per_cache: usize,
    /// Points that the remaining caches of the chart may still retain.
    remaining: usize,
}

impl Default for CacheBudget {
    fn default() -> Self {
        Self {
            per_cache: 1 << 20,
            remaining: 4 << 20,
        }
    }
}

impl CacheBudget {
    #[cfg(test)]
    pub(crate) fn new(per_cache: usize, total: usize) -> Self {
        Self {
            per_cache,
            remaining: total,
        }
    }

    /// Returns the checked extent of a `strCache`, `numCache`, `strLit`, or `numLit` element,
    /// and charges it to the budget.
    fn charge(&mut self, cache_el: &XmlElement) -> XlsxResult<usize> {
        let mut extent = cache_el
            .child(Some(CHART), "ptCount")
            .and_then(|e| e.attr("val"))
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        for pt in cache_el.children_named(Some(CHART), "pt") {
            if let Some(idx) = pt.attr("idx").and_then(|s| s.parse::<usize>().ok())
                && pt.child(Some(CHART), "v").is_some()
            {
                extent = extent.max(idx.saturating_add(1));
            }
        }
        if extent > self.per_cache || extent > self.remaining {
            return Err(XlsxError::limit(format!(
                "chart cache extent of {extent} points exceeds the limit of {} points",
                self.per_cache.min(self.remaining)
            )));
        }
        self.remaining -= extent;
        Ok(extent)
    }
}

/// Parses a DrawingML `<c:chartSpace>` document into an [`XlsxChart`].
pub fn parse_chart_xml(
    doc: &XmlDocument,
    name: String,
    anchor: XlsxAnchorSpec,
) -> XlsxResult<XlsxChart> {
    parse_chart_xml_with_budget(doc, name, anchor, &mut CacheBudget::default())
}

pub(crate) fn parse_chart_xml_with_budget(
    doc: &XmlDocument,
    name: String,
    anchor: XlsxAnchorSpec,
    budget: &mut CacheBudget,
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
    let mut secondary_looking_axes: Vec<u32> = Vec::new();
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
        if axis_looks_secondary(ch) {
            secondary_looking_axes.push(ax_id);
        }
        let (ax_cfg, ax_t, ax_tr) = parse_axis_element(ch, ax_kind);
        axes_by_id.push((ax_id, ax_kind.to_owned(), ax_cfg, ax_t, ax_tr));
    }

    let mut chart_type = String::new();
    let mut grouping = None;
    let mut wireframe = None;
    let mut hole_size = None;
    let mut series_list = Vec::new();
    let (first_ax_ids, second_ax_ids) = split_axis_groups(plot_area, &secondary_looking_axes);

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

        let grp_ax_ids = group_axis_ids(ch);
        let is_secondary = !grp_ax_ids.is_empty() && grp_ax_ids != first_ax_ids;

        for ser_el in ch.children_named(Some(CHART), "ser") {
            let mut s = parse_series_element(ser_el, budget)?;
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

fn group_axis_ids(group: &XmlElement) -> Vec<u32> {
    group
        .children_named(Some(CHART), "axId")
        .filter_map(|e| e.attr("val").and_then(|s| s.parse::<u32>().ok()))
        .collect()
}

/// Returns true when an axis sits on the top or right edge or crosses at the maximum, as the
/// secondary axes of a combination chart do.
fn axis_looks_secondary(axis: &XmlElement) -> bool {
    let pos = axis.child(Some(CHART), "axPos").and_then(|e| e.attr("val"));
    let crosses = axis
        .child(Some(CHART), "crosses")
        .and_then(|e| e.attr("val"));
    matches!(pos, Some("t" | "r")) || crosses == Some("max")
}

/// Splits the chart groups of a plot area into the primary and the secondary axis ID lists.
///
/// The first group's axes are primary, unless that group uses axes that look secondary and a
/// later group uses axes that do not: writers may emit a secondary-axis group first.
fn split_axis_groups(plot_area: &XmlElement, secondary_looking: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut distinct: Vec<Vec<u32>> = Vec::new();
    for group in plot_area.child_elements() {
        if !group.name.local.ends_with("Chart") {
            continue;
        }
        let ids = group_axis_ids(group);
        if !ids.is_empty() && !distinct.contains(&ids) {
            distinct.push(ids);
        }
    }
    let looks_secondary =
        |ids: &[u32]| !ids.is_empty() && ids.iter().all(|id| secondary_looking.contains(id));
    let looks_primary = |ids: &[u32]| !ids.iter().any(|id| secondary_looking.contains(id));
    let primary_pos = if distinct.first().is_some_and(|ids| looks_secondary(ids)) {
        distinct
            .iter()
            .skip(1)
            .position(|ids| looks_primary(ids))
            .map_or(0, |pos| pos + 1)
    } else {
        0
    };
    if distinct.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let primary = distinct.remove(primary_pos);
    let secondary = distinct.into_iter().next().unwrap_or_default();
    (primary, secondary)
}

/// Extracts cached category/value/x-value arrays from each series of a `<c:chartSpace>` document.
///
/// Returns a limit error when the declared extent of a cache exceeds the cache budget.
pub fn extract_chart_caches(doc: &XmlDocument) -> XlsxResult<Vec<XlsxChartCache>> {
    extract_chart_caches_with_budget(doc, &mut CacheBudget::default())
}

pub(crate) fn extract_chart_caches_with_budget(
    doc: &XmlDocument,
    budget: &mut CacheBudget,
) -> XlsxResult<Vec<XlsxChartCache>> {
    let mut out = Vec::new();
    let Some(chart_el) = doc.root.child(Some(CHART), "chart") else {
        return Ok(out);
    };
    let Some(plot_area) = chart_el.child(Some(CHART), "plotArea") else {
        return Ok(out);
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

            let categories = ser
                .child(Some(CHART), "cat")
                .map(|c| extract_scalar_cache(c, budget))
                .transpose()?
                .flatten();
            let values = ser
                .child(Some(CHART), "val")
                .or_else(|| ser.child(Some(CHART), "yVal"))
                .map(|c| extract_scalar_cache(c, budget))
                .transpose()?
                .flatten();
            let x_values = ser
                .child(Some(CHART), "xVal")
                .map(|c| extract_scalar_cache(c, budget))
                .transpose()?
                .flatten();

            out.push(XlsxChartCache {
                name,
                categories,
                values,
                x_values,
            });
        }
    }
    Ok(out)
}

fn extract_scalar_cache(
    container: &XmlElement,
    budget: &mut CacheBudget,
) -> XlsxResult<Option<Vec<XlsxScalar>>> {
    if let Some(sr) = container.child(Some(CHART), "strRef")
        && let Some(sc) = sr.child(Some(CHART), "strCache")
    {
        return parse_str_cache_scalars(sc, budget).map(Some);
    }
    if let Some(sl) = container.child(Some(CHART), "strLit") {
        return parse_str_cache_scalars(sl, budget).map(Some);
    }
    if let Some(nr) = container.child(Some(CHART), "numRef")
        && let Some(nc) = nr.child(Some(CHART), "numCache")
    {
        return parse_num_cache_scalars(nc, budget).map(Some);
    }
    if let Some(nl) = container.child(Some(CHART), "numLit") {
        return parse_num_cache_scalars(nl, budget).map(Some);
    }
    Ok(None)
}

fn parse_str_cache_scalars(
    cache_el: &XmlElement,
    budget: &mut CacheBudget,
) -> XlsxResult<Vec<XlsxScalar>> {
    let count = budget.charge(cache_el)?;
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
    Ok(vals)
}

fn parse_num_cache_scalars(
    cache_el: &XmlElement,
    budget: &mut CacheBudget,
) -> XlsxResult<Vec<XlsxScalar>> {
    let count = budget.charge(cache_el)?;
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
    Ok(vals)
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

fn parse_series_element(ser: &XmlElement, budget: &mut CacheBudget) -> XlsxResult<XlsxSeries> {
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
                category_cache = Some(XlsxCategoryCache::Strings(parse_str_cache_opts(
                    sc, budget,
                )?));
            }
        } else if let Some(nr) = cat.child(Some(CHART), "numRef") {
            categories = nr.child(Some(CHART), "f").map(XmlElement::text_content);
            if let Some(nc) = nr.child(Some(CHART), "numCache") {
                category_cache = Some(XlsxCategoryCache::Numbers(parse_num_cache_opts(
                    nc, budget,
                )?));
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
            category_cache = Some(XlsxCategoryCache::Numbers(parse_num_cache_opts(
                nc, budget,
            )?));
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
            value_cache = Some(parse_num_cache_opts(nc, budget)?);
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
    Ok(XlsxSeries {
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
    })
}

fn parse_str_cache_opts(
    cache_el: &XmlElement,
    budget: &mut CacheBudget,
) -> XlsxResult<Vec<Option<String>>> {
    let count = budget.charge(cache_el)?;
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
    Ok(vals)
}

fn parse_num_cache_opts(
    cache_el: &XmlElement,
    budget: &mut CacheBudget,
) -> XlsxResult<Vec<Option<f64>>> {
    let count = budget.charge(cache_el)?;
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
    Ok(vals)
}
