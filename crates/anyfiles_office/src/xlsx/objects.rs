//! Report object serialization and parsing: Excel Tables, AutoFilters, Drawings (Images,
//! Charts, TextBoxes), Comments/Notes, Data Validations, Conditional Formatting, Sparklines,
//! and Worksheet Protection hashing.

mod comments_protection;
mod drawings;
mod rules;
mod tables;
#[cfg(test)]
mod tests;

pub use comments_protection::{
    apply_comments_vml, build_comments_vml, build_comments_xml, build_sheet_protection_element,
    hash_excel_password, parse_comments_xml, parse_sheet_protection_element,
};
pub use drawings::{
    EMU_PER_PIXEL, PLACEHOLDER_PNG_1X1, build_chart_frame_element, build_picture_element,
    build_textbox_element, image_extension_for_media_type, intrinsic_image_dimensions,
    marker_to_emu, parse_anchor_element, parse_textbox_formatting, register_drawing_link,
    wrap_in_anchor,
};
pub use rules::{
    build_conditional_formattings, build_conditional_formattings_avoiding, build_data_validations,
    build_sparklines_ext, merge_preserved_x14_conditional_formattings,
    parse_conditional_formatting, parse_data_validations, parse_sparklines_ext,
    preserved_x14_rule_ids,
};
pub use tables::{
    build_autofilter_element, build_table_xml, parse_autofilter_element, parse_table_xml,
};
