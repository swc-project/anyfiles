//! Node.js binding for the pdf family of `anyformat`.

#![deny(clippy::all)]

use napi_derive::napi;

/// Returns `true` when `data` starts with a PDF file header.
#[napi]
pub fn is_pdf(data: &[u8]) -> bool {
    anyformat::pdf::detect(data).is_some()
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`.
///
/// Returns `null` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[napi]
pub fn detect_version(data: &[u8]) -> Option<String> {
    anyformat::pdf::detect_version(data).map(|version| version.to_string())
}
