//! DrawingML Chart (`xl/charts/chartN.xml`) parsing, serialization, and cache extraction.
//!
//! Supports all chart presets (`area`, `bar`, `column`, `line`, `pie`, `doughnut`, `scatter`,
//! `bubble`, `radar`, `stock`, `surface3D`, `contour`), combination charts, secondary axes,
//! date/category/value/series axes, cell-linked titles/names/point labels, explicit caches,
//! data tables, error bars, markers, trendlines, and `styleIndex` (1..=48).

mod read;
#[cfg(test)]
mod tests;
mod validate;
mod write;
mod write_parts;

pub use read::{extract_chart_caches, parse_chart_xml};
pub use validate::validate_chart;
pub(crate) use validate::{build_drawingml_color, parse_drawingml_fill_token};
pub use write::{CellDisplayResolver, build_chart_xml};
