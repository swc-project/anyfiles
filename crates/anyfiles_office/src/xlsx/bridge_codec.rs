//! Canonical JSON serialization/deserialization between `serde_json::Value` and `xlsx::types`.
//!
//! Shared by both the Node.js (NAPI-RS) and Python (PyO3) bindings so every type, option,
//! projection, coercion, object, and structured error is 100% consistent across runtimes.

mod cells;
mod charts;
mod layout;
mod objects;
mod options;
mod styles;
mod values;
mod workbook;

pub use cells::{
    decode_anchor_spec, decode_cell_write, decode_cell_write_with_policy, decode_formula_group,
    decode_input_cell, decode_input_cell_with_policy, decode_link, decode_marker, decode_note,
    decode_row_write, decode_row_write_with_policy, encode_anchor_spec, encode_link, encode_marker,
    encode_note, encode_record, encode_row, encode_stored_cell,
};
pub use charts::{decode_chart, encode_chart, encode_chart_cache};
pub use layout::{decode_layout, encode_layout};
pub use objects::{
    decode_filter, decode_object, decode_rule, decode_table_edit, encode_filter, encode_object,
};
pub use options::{
    decode_coercion, decode_coercion_val, decode_limits, decode_projection, decode_read_options,
    decode_record_options, decode_row_options, decode_scan_options, decode_sheet_end,
    decode_stream_chart_sheet, decode_stream_sheet, decode_write_options,
};
pub use styles::{
    decode_axis_layout, decode_border, decode_borders, decode_fill, decode_font, decode_style,
    encode_axis_layout, encode_border, encode_borders, encode_fill, encode_font,
    encode_scanned_row_layout, encode_style,
};
pub use values::{
    decode_collision, decode_coord, decode_coord_str, decode_date_system, decode_run,
    decode_scalar, decode_scalar_with_policy, decode_sheet_selector, decode_value,
    decode_value_with_policy, decode_xml_target, encode_run, encode_scalar, encode_value,
    encode_xml_target, error_to_json,
};
pub use workbook::{
    decode_book_view, decode_calculation, decode_core_props, decode_custom_prop,
    decode_defined_name, decode_ext_props, decode_wb_protection, encode_book_view,
    encode_calculation, encode_chain_entry, encode_chart_sheet, encode_core_props,
    encode_custom_prop, encode_defined_name, encode_ext_props, encode_info,
    encode_shared_string_entry, encode_sheet_meta, encode_tab, encode_wb_protection,
};
