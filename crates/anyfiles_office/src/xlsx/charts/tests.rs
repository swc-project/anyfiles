use super::*;
use crate::ooxml::ns::Dialect;
use crate::xlsx::types::{
    XlsxAnchorSpec, XlsxCategoryCache, XlsxChart, XlsxChartAxis, XlsxChartMarker, XlsxScalar,
    XlsxSeries, XlsxSeriesPoint,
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

fn chart_xml_with_cache(cache: &str) -> crate::ooxml::xml::XmlDocument {
    let chart = base_chart("Cache", "line", vec![base_series("Sheet1!$B$2:$B$4")]);
    let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
    let xml = doc.to_xml_string().unwrap();
    let xml = xml.replace(
        "<c:val>",
        &format!("<c:cat><c:numRef><c:f>Sheet1!$A$2:$A$4</c:f>{cache}</c:numRef></c:cat><c:val>"),
    );
    crate::ooxml::xml::XmlDocument::parse_slice(xml.as_bytes()).unwrap()
}

fn num_cache(count: &str, points: &[(usize, &str)]) -> String {
    let pts: String = points
        .iter()
        .map(|(i, v)| format!(r#"<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>"#))
        .collect();
    format!(
        r#"<c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{count}"/>{pts}</c:numCache>"#
    )
}

#[test]
fn chart_cache_keeps_sparse_positions_within_the_budget() {
    let doc = chart_xml_with_cache(&num_cache("5", &[(1, "2.5"), (3, "4")]));
    let parsed = parse_chart_xml(&doc, "Cache".to_owned(), sample_anchor()).unwrap();
    assert_eq!(
        parsed.series[0].category_cache,
        Some(XlsxCategoryCache::Numbers(vec![
            None,
            Some(2.5),
            None,
            Some(4.0),
            None
        ]))
    );
    let caches = read::extract_chart_caches(&doc).unwrap();
    assert_eq!(
        caches[0].categories,
        Some(vec![
            XlsxScalar::Null,
            XlsxScalar::Number(2.5),
            XlsxScalar::Null,
            XlsxScalar::Number(4.0),
            XlsxScalar::Null
        ])
    );
}

#[test]
fn chart_cache_extent_beyond_the_limit_is_a_limit_error() {
    // The extent comes from `ptCount` or from the highest point index.
    for cache in [
        num_cache("4294967295", &[]),
        num_cache(&usize::MAX.to_string(), &[(0, "1")]),
        num_cache("2", &[(1_000_000_000_000, "1")]),
        num_cache(&((1usize << 20) + 1).to_string(), &[]),
    ] {
        let doc = chart_xml_with_cache(&cache);
        let err = parse_chart_xml(&doc, "Cache".to_owned(), sample_anchor()).unwrap_err();
        assert_eq!(err.code, crate::xlsx::XlsxErrorCode::Limit, "{cache}");
        let err = read::extract_chart_caches(&doc).unwrap_err();
        assert_eq!(err.code, crate::xlsx::XlsxErrorCode::Limit, "{cache}");
    }
}

#[test]
fn chart_theme_tints_survive_save_reopen_save() {
    for token in [
        "theme:5:0.4",
        "theme:5:-0.25",
        "theme:5:0.8",
        "theme:3",
        "theme:7:0.05",
    ] {
        let mut ser = base_series("Sheet1!$B$2:$B$4");
        ser.color = Some(token.to_owned());
        ser.marker = Some(XlsxChartMarker {
            symbol: "circle".to_owned(),
            size: Some(6),
            fill: Some(token.to_owned()),
            border: Some(token.to_owned()),
        });
        ser.points = Some(vec![XlsxSeriesPoint {
            index: 0,
            label: None,
            fill: Some(token.to_owned()),
            border: Some(token.to_owned()),
        }]);
        let chart = base_chart("Tints", "line", vec![ser]);
        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        let ser = &parsed.series[0];
        let marker = ser.marker.as_ref().unwrap();
        let point = &ser.points.as_ref().unwrap()[0];
        for got in [
            ser.color.as_deref(),
            marker.fill.as_deref(),
            marker.border.as_deref(),
            point.fill.as_deref(),
            point.border.as_deref(),
        ] {
            assert_eq!(got, Some(token));
        }
        // The second save writes the same DrawingML as the first.
        let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
        assert_eq!(doc2.to_xml_string().unwrap(), doc.to_xml_string().unwrap());
    }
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
fn chart_cache_budget_is_shared_by_the_caches_of_one_chart() {
    let doc = chart_xml_with_cache(&num_cache("5", &[(0, "1")]));
    let parse = |budget: &mut read::CacheBudget| {
        read::parse_chart_xml_with_budget(&doc, "Cache".to_owned(), sample_anchor(), budget)
    };
    // The chart has one category cache of five points.
    assert!(parse(&mut read::CacheBudget::new(5, 5)).is_ok());
    let err = parse(&mut read::CacheBudget::new(4, 100)).unwrap_err();
    assert_eq!(err.code, crate::xlsx::XlsxErrorCode::Limit);
    let err = parse(&mut read::CacheBudget::new(100, 4)).unwrap_err();
    assert_eq!(err.code, crate::xlsx::XlsxErrorCode::Limit);

    let three_points = chart_xml_with_cache(&num_cache("3", &[]));
    let mut budget = read::CacheBudget::new(3, 5);
    assert!(read::extract_chart_caches_with_budget(&three_points, &mut budget).is_ok());
    let mut budget = read::CacheBudget::new(3, 2);
    let err = read::extract_chart_caches_with_budget(&three_points, &mut budget).unwrap_err();
    assert_eq!(err.code, crate::xlsx::XlsxErrorCode::Limit);
}

#[test]
fn chart_rgb_and_indexed_colors_roundtrip_unchanged() {
    let mut ser = base_series("Sheet1!$B$2:$B$4");
    ser.color = Some("00FF00".to_owned());
    ser.marker = Some(XlsxChartMarker {
        symbol: "circle".to_owned(),
        size: None,
        fill: Some("indexed:10".to_owned()),
        border: Some("FF0000FF".to_owned()),
    });
    let chart = base_chart("Plain", "line", vec![ser]);
    let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
    let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
    let ser = &parsed.series[0];
    let marker = ser.marker.as_ref().unwrap();
    assert_eq!(ser.color.as_deref(), Some("00FF00"));
    assert_eq!(marker.fill.as_deref(), Some("FF0000"));
    assert_eq!(marker.border.as_deref(), Some("0000FF"));
    let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
    assert_eq!(doc2.to_xml_string().unwrap(), doc.to_xml_string().unwrap());
}

#[test]
fn chart_color_alpha_is_written_and_survives_roundtrip() {
    let mut ser = base_series("Sheet1!$B$2:$B$4");
    ser.color = Some("8000FF00".to_owned());
    ser.marker = Some(XlsxChartMarker {
        symbol: "circle".to_owned(),
        size: None,
        fill: Some("#80ff00ff".to_owned()),
        border: Some("8000FF00".to_owned()),
    });
    ser.points = Some(vec![XlsxSeriesPoint {
        index: 1,
        label: None,
        fill: Some("8000FF00".to_owned()),
        border: Some("8000FF00".to_owned()),
    }]);
    let chart = base_chart("Alpha", "line", vec![ser]);
    let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
    let xml = doc.to_xml_string().unwrap();
    // Series color, marker fill and border, point fill and border.
    assert_eq!(
        xml.matches(r#"<a:srgbClr val="00FF00"><a:alpha val="50196"/></a:srgbClr>"#)
            .count(),
        4
    );
    assert!(xml.contains(r#"<a:srgbClr val="FF00FF"><a:alpha val="50196"/></a:srgbClr>"#));

    let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
    let ser = &parsed.series[0];
    let marker = ser.marker.as_ref().unwrap();
    let point = &ser.points.as_ref().unwrap()[0];
    assert_eq!(ser.color.as_deref(), Some("8000FF00"));
    assert_eq!(marker.fill.as_deref(), Some("80FF00FF"));
    assert_eq!(marker.border.as_deref(), Some("8000FF00"));
    assert_eq!(point.fill.as_deref(), Some("8000FF00"));
    assert_eq!(point.border.as_deref(), Some("8000FF00"));
    let doc2 = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
    assert_eq!(doc2.to_xml_string().unwrap(), xml);
}

#[test]
fn chart_color_alpha_transform_is_kept_when_reading_drawingml() {
    let chart = base_chart("Read", "line", vec![base_series("Sheet1!$B$2:$B$4")]);
    let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
    let xml = doc.to_xml_string().unwrap().replace(
        "<c:val>",
        concat!(
            r#"<c:spPr><a:solidFill><a:srgbClr val="00FF00"><a:alpha val="50000"/></a:srgbClr>"#,
            "</a:solidFill></c:spPr><c:val>"
        ),
    );
    let source = crate::ooxml::xml::XmlDocument::parse_slice(xml.as_bytes()).unwrap();
    let parsed = parse_chart_xml(&source, chart.name.clone(), sample_anchor()).unwrap();
    assert_eq!(parsed.series[0].color.as_deref(), Some("8000FF00"));
    let saved = build_chart_xml(&parsed, Dialect::Transitional, None).unwrap();
    // 50000 reads as the nearest alpha byte (0x80) and is written as 50196.
    assert!(
        saved
            .to_xml_string()
            .unwrap()
            .contains(r#"<a:alpha val="50196"/>"#)
    );
}

#[test]
fn opaque_chart_colors_get_no_alpha_transform() {
    for token in ["00FF00", "FF00FF00", "#00ff00"] {
        let mut ser = base_series("Sheet1!$B$2:$B$4");
        ser.color = Some(token.to_owned());
        let chart = base_chart("Opaque", "line", vec![ser]);
        let doc = build_chart_xml(&chart, Dialect::Transitional, None).unwrap();
        let xml = doc.to_xml_string().unwrap();
        assert!(!xml.contains("alpha"), "{token}");
        let parsed = parse_chart_xml(&doc, chart.name.clone(), sample_anchor()).unwrap();
        assert_eq!(parsed.series[0].color.as_deref(), Some("00FF00"));
    }

    // An explicit full-opacity transform from another producer is dropped as redundant.
    let source = crate::ooxml::xml::XmlDocument::parse_slice(
        br#"<a:solidFill xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:srgbClr val="00FF00"><a:alpha val="100000"/></a:srgbClr></a:solidFill>"#,
    )
    .unwrap();
    assert_eq!(
        validate::parse_solid_fill_color(&source.root).as_deref(),
        Some("00FF00")
    );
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
