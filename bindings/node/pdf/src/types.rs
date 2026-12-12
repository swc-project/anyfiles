//! Input option, selection, angle, and merge part types for PDF page functions.

use anyfiles_pdf as pdf;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::runtime::{BindingError, BindingResult, argument};

/// A PDF file from `index.js`: its bytes, or the path of the file.
/// `index.js` checks the strings, makes a `Uint8Array` of an `ArrayBuffer`,
/// and converts a file URL to a path. The `#[napi]` functions spell the type
/// out, because the generated `binding.d.ts` does not know the alias.
pub(crate) type SourceArg = Either<Uint8Array, String>;

/// A password: a string, encoded as the security handler requires, or bytes
/// that are used as is.
pub(crate) type PasswordArg = Either<String, Uint8Array>;

fn to_password(password: &Option<PasswordArg>) -> Option<pdf::Password> {
    password.as_ref().map(|password| match password {
        Either::A(text) => pdf::Password::Text(text.clone()),
        Either::B(bytes) => pdf::Password::Bytes(bytes.to_vec()),
    })
}

/// Reads a page selection that `index.js` encoded as four numbers for each
/// item: `[0, index, 0, 0]` for a page index, and `[1, start, end, step]`
/// for a range, where NaN is a default value. `index.js` checks that the
/// values are integers; `±Infinity` becomes the `i64` extreme.
pub(crate) fn to_selection(values: &[f64]) -> Vec<pdf::SelectionItem> {
    let bound = |value: f64| (!value.is_nan()).then_some(value as i64);
    let (items, _) = values.as_chunks::<4>();
    items
        .iter()
        .map(|&[kind, a, b, c]| {
            if kind == 0.0 {
                pdf::SelectionItem::Index(a as i64)
            } else {
                pdf::SelectionItem::Range(pdf::PageRange {
                    start: bound(a),
                    end: bound(b),
                    step: bound(c),
                })
            }
        })
        .collect()
}

/// Converts an integer angle to `i64`. An angle outside the range of `i64`
/// is reduced modulo 360 (exact for an `f64`), which keeps it a multiple of
/// 90 or not.
fn to_angle(angle: f64) -> i64 {
    if angle.abs() < 9.0e18 {
        angle as i64
    } else {
        (angle % 360.0) as i64
    }
}

fn parse_choice<T: Copy>(name: &str, value: &str, choices: &[(&str, T)]) -> BindingResult<T> {
    choices
        .iter()
        .find(|(choice, _)| *choice == value)
        .map(|(_, result)| *result)
        .ok_or_else(|| {
            let names: Vec<String> = choices
                .iter()
                .map(|(choice, _)| format!("'{choice}'"))
                .collect();
            argument(format!(
                "{name} must be {}, not \"{value}\"",
                names.join(" or ")
            ))
        })
}

const ROTATE_MODES: [(&str, pdf::RotateMode); 2] =
    [("add", pdf::RotateMode::Add), ("set", pdf::RotateMode::Set)];
const FORM_FIELDS: [(&str, pdf::FormFields); 2] = [
    ("rename", pdf::FormFields::Rename),
    ("join", pdf::FormFields::Join),
];

/// The options of the page functions, after `index.js` checked their types.
/// Each function reads only its own options.
#[napi(object, object_to_js = false)]
#[derive(Default)]
pub struct PageOptions {
    /// The password of the input.
    #[napi(ts_type = "string | Uint8Array")]
    pub password: Option<PasswordArg>,
    /// Write object streams and a cross-reference stream.
    pub object_streams: Option<bool>,
    /// The version in the header of the output.
    pub version: Option<String>,
    /// Copy the outline items.
    pub outlines: Option<bool>,
    /// Copy the page labels.
    pub page_labels: Option<bool>,
    /// 'rename' or 'join'.
    pub form_fields: Option<String>,
    /// `mergePdfs`: the index of the base document.
    pub base: Option<f64>,
    /// `splitPdf`: one encoded selection for each output.
    pub ranges: Option<Vec<Float64Array>>,
    /// `splitPdf`: the number of pages of each output.
    pub every: Option<f64>,
    /// `splitPdf`: keep the document-level data in each output.
    pub document_data: Option<bool>,
    /// `rotatePages`: 'add' or 'set'.
    pub mode: Option<String>,
}

impl PageOptions {
    pub(crate) fn password(&self) -> Option<pdf::Password> {
        to_password(&self.password)
    }

    pub(crate) fn write(&self) -> pdf::WriteOptions {
        pdf::WriteOptions {
            object_streams: self.object_streams,
            version: self.version.clone(),
        }
    }

    pub(crate) fn copy(&self) -> BindingResult<pdf::CopyOptions> {
        let defaults = pdf::CopyOptions::default();
        Ok(pdf::CopyOptions {
            write: self.write(),
            outlines: self.outlines.unwrap_or(defaults.outlines),
            page_labels: self.page_labels.unwrap_or(defaults.page_labels),
            form_fields: match &self.form_fields {
                Some(value) => parse_choice("options.formFields", value, &FORM_FIELDS)?,
                None => defaults.form_fields,
            },
        })
    }

    pub(crate) fn merge(&self) -> BindingResult<pdf::MergeOptions> {
        Ok(pdf::MergeOptions {
            copy: self.copy()?,
            base: self.base.map(|base| base as i64),
        })
    }

    pub(crate) fn split(&self) -> BindingResult<pdf::SplitOptions> {
        let by = match (&self.ranges, self.every) {
            (Some(_), Some(_)) => {
                return Err(argument(
                    "options.ranges and options.every must not be set together",
                ));
            }
            (Some(ranges), None) => {
                pdf::SplitBy::Ranges(ranges.iter().map(|range| to_selection(range)).collect())
            }
            (None, Some(every)) => pdf::SplitBy::Every(every as usize),
            (None, None) => pdf::SplitBy::EachPage,
        };
        Ok(pdf::SplitOptions {
            copy: self.copy()?,
            by,
            document_data: self.document_data.unwrap_or(false),
        })
    }

    pub(crate) fn mode(&self) -> BindingResult<pdf::RotateMode> {
        match &self.mode {
            Some(value) => parse_choice("options.mode", value, &ROTATE_MODES),
            None => Ok(pdf::RotateMode::default()),
        }
    }
}

/// The angles of `rotatePages`, after `index.js` checked them.
#[napi(object, object_to_js = false)]
pub struct AnglesInput {
    /// 'number': one angle for the pages of `values` (an encoded selection),
    /// or for all pages when `values` is not set. 'map': pairs of a page
    /// index and an angle. 'list': the angle of each page, NaN for no change.
    pub kind: String,
    /// The angle of 'number'.
    pub angle: Option<f64>,
    /// The values of the kind.
    pub values: Option<Float64Array>,
}

impl AnglesInput {
    pub(crate) fn to_core(&self) -> BindingResult<pdf::PageAngles> {
        let values: &[f64] = self.values.as_deref().unwrap_or(&[]);
        Ok(match self.kind.as_str() {
            "number" => pdf::PageAngles::Uniform {
                angle: to_angle(self.angle.unwrap_or(0.0)),
                pages: self.values.as_deref().map(to_selection),
            },
            "map" => pdf::PageAngles::Map(
                values
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&[page, angle]| (page as i64, to_angle(angle)))
                    .collect(),
            ),
            "list" => pdf::PageAngles::List(
                values
                    .iter()
                    .map(|&angle| (!angle.is_nan()).then(|| to_angle(angle)))
                    .collect(),
            ),
            kind => return Err(argument(format!("unknown kind of angles \"{kind}\""))),
        })
    }
}

/// An input of `mergePdfs`, after `index.js` checked it.
#[napi(object, object_to_js = false)]
pub struct PartInput {
    /// The index of the PDF file in the sources.
    pub source: u32,
    /// The encoded selection of the pages to copy. Default: all pages.
    pub pages: Option<Float64Array>,
    /// An angle in degrees, a multiple of 90.
    pub rotate: Option<f64>,
    /// 'add' or 'set'.
    pub rotate_mode: Option<String>,
    /// The password of the source.
    #[napi(ts_type = "string | Uint8Array")]
    pub password: Option<PasswordArg>,
    /// The title of an outline item for the part.
    pub outline: Option<String>,
    /// Copy the outline items of the source with this part.
    pub outlines: Option<bool>,
    /// The part is a separate copy of its source.
    pub separate: Option<bool>,
}

impl PartInput {
    pub(crate) fn to_core(&self, input: usize) -> BindingResult<pdf::Part> {
        let rotate_mode = match &self.rotate_mode {
            Some(value) => {
                parse_choice(&format!("inputs[{input}].rotateMode"), value, &ROTATE_MODES).map_err(
                    |error| match error {
                        BindingError::Argument { message, .. } => BindingError::Argument {
                            message,
                            input: Some(input),
                        },
                        error => error,
                    },
                )?
            }
            None => pdf::RotateMode::default(),
        };
        Ok(pdf::Part {
            source: self.source as usize,
            pages: self.pages.as_deref().map(to_selection),
            rotate: self.rotate.map_or(0, to_angle),
            rotate_mode,
            password: to_password(&self.password),
            outline: self.outline.clone(),
            outlines: self.outlines,
            separate: self.separate.unwrap_or(false),
        })
    }
}
