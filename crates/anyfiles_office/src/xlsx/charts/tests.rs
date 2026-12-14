use super::*;
use crate::ooxml::ns::Dialect;
use crate::xlsx::types::{
    XlsxAnchorSpec, XlsxCategoryCache, XlsxChart, XlsxChartAxis, XlsxChartMarker, XlsxSeries,
};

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

fn assert_axes_survive_roundtrip(chart: &XlsxChart, expected: &[(&str, Option<&str>)]) {
    let doc = build_chart_xml(chart, Dialect::Transitional, None).unwrap();
    let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
    let axes = |c: &XlsxChart| -> Vec<(String, Option<String>)> {
        c.series
            .iter()
            .map(|s| (s.values.clone(), s.axis.clone()))
            .collect()
    };
    let want: Vec<(String, Option<String>)> = expected
        .iter()
        .map(|(v, a)| ((*v).to_owned(), a.map(str::to_owned)))
        .collect();
    assert_eq!(axes(&parsed), want);

    // A second save must keep the assignment as well.
    let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
    let parsed2 = parse_chart_xml(&doc2, chart.name.clone(), sample_anchor()).unwrap();
    assert_eq!(axes(&parsed2), want);
    assert_eq!(parsed2.x_axis, parsed.x_axis);
    assert_eq!(parsed2.y_axis, parsed.y_axis);
    assert_eq!(parsed2.secondary_x_axis, parsed.secondary_x_axis);
    assert_eq!(parsed2.secondary_y_axis, parsed.secondary_y_axis);
}

#[test]
fn secondary_first_combination_chart_keeps_series_axes() {
    for (first_type, second_type) in [(None, None), (Some("line"), None), (None, Some("line"))] {
        let mut s_sec = base_series("Sheet1!$B$2:$B$4");
        s_sec.axis = Some("secondary".to_owned());
        s_sec.series_type = first_type.map(str::to_owned);
        let mut s_pri = base_series("Sheet1!$C$2:$C$4");
        s_pri.series_type = second_type.map(str::to_owned);
        let mut chart = base_chart("SecFirst", "column", vec![s_sec, s_pri]);
        chart.y_axis = Some(XlsxChartAxis {
            max: Some(10.0),
            ..Default::default()
        });
        chart.secondary_y_axis = Some(XlsxChartAxis {
            max: Some(500.0),
            ..Default::default()
        });
        assert_axes_survive_roundtrip(
            &chart,
            &[
                ("Sheet1!$B$2:$B$4", Some("secondary")),
                ("Sheet1!$C$2:$C$4", None),
            ],
        );

        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(parsed.y_axis.as_ref().and_then(|a| a.max), Some(10.0));
        assert_eq!(
            parsed.secondary_y_axis.as_ref().and_then(|a| a.max),
            Some(500.0)
        );
    }
}

#[test]
fn primary_first_combination_chart_keeps_series_axes() {
    let s_pri = base_series("Sheet1!$B$2:$B$4");
    let mut s_sec = base_series("Sheet1!$C$2:$C$4");
    s_sec.axis = Some("secondary".to_owned());
    s_sec.series_type = Some("line".to_owned());
    let chart = base_chart("PriFirst", "column", vec![s_pri, s_sec]);
    assert_axes_survive_roundtrip(
        &chart,
        &[
            ("Sheet1!$B$2:$B$4", None),
            ("Sheet1!$C$2:$C$4", Some("secondary")),
        ],
    );
}
