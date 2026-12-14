//! Comprehensive integration tests for the clean-room XLSX engine (`anyfiles_office::xlsx`).

mod anchor_extent;
mod array_group_scalar_write;
mod autofilter;
mod autofilter_roundtrip;
mod cf_integer_attrs;
mod cf_x14_links;
mod conditional_formats;
mod drawing_marker_bounds;
mod formula_group_edit_errors;
mod formulas_and_dates;
mod note_box_geometry;
mod note_margins;
mod note_vml_anchor;
mod objects_and_export;
mod scan_excluded_shared_masters;
mod scanning_and_bridge;
mod shared_formula_group_budget;
mod sparse_formula_groups;
mod stream_writer;
mod text_box_roundtrip;
mod workbook;
mod worksheet_layout_and_splice;

use anyfiles_office::xlsx::types::{
    XlsxAnchorSpec, XlsxChart, XlsxInputCell, XlsxRowWrite, XlsxScalar, XlsxSeries, XlsxValue,
};

fn num(v: f64) -> XlsxValue {
    XlsxValue::Scalar(XlsxScalar::Number(v))
}

fn str_val(s: &str) -> XlsxValue {
    XlsxValue::Scalar(XlsxScalar::String(s.to_owned()))
}

fn row_cells(cells: Vec<XlsxInputCell>) -> XlsxRowWrite {
    XlsxRowWrite {
        index: None,
        layout: None,
        values: cells,
    }
}

fn make_series(name: &str, values: &str, categories: Option<&str>) -> XlsxSeries {
    XlsxSeries {
        name: Some(name.to_owned()),
        name_ref: None,
        values: values.to_owned(),
        categories: categories.map(str::to_owned),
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
        category_cache: None,
        value_cache: None,
    }
}

fn make_chart(
    name: &str,
    chart_type: &str,
    anchor: XlsxAnchorSpec,
    series: Vec<XlsxSeries>,
) -> XlsxChart {
    XlsxChart {
        name: name.to_owned(),
        chart_type: chart_type.to_owned(),
        anchor,
        series,
        title: None,
        title_ref: None,
        legend: None,
        grouping: None,
        x_title: None,
        x_title_ref: None,
        y_title: None,
        y_title_ref: None,
        x_axis: None,
        y_axis: None,
        secondary_x_axis: None,
        secondary_y_axis: None,
        display_blanks: None,
        show_hidden_data: None,
        hole_size: None,
        wireframe: None,
        style_index: None,
        data_table: None,
    }
}
