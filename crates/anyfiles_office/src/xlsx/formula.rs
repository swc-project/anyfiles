//! Clean-room Excel formula lexer, reference extraction, translation, rewriting,
//! future-function prefix expansion, and dynamic-array function detection.

mod functions;
mod lexer;
mod rewrite;
#[cfg(test)]
mod tests;
mod translate;

pub use functions::{
    contains_dynamic_function, expand_future_functions, future_function_prefix,
    parse_repeat_columns, parse_repeat_rows, unwrap_legacy_array_formula,
};
pub use rewrite::{
    rewrite_formula_on_move_range, rewrite_formula_on_row_splice_cells, rewrite_formula_on_splice,
};
pub use translate::{
    formula_references, formula_references_sheet, rewrite_formula_on_sheet_rename,
    translate_formula,
};
