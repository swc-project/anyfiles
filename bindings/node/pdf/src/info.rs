//! `readPdfInfo` result types and sync/async bindings.

use anyfiles_napi::PanicSafe;
use anyfiles_pdf as pdf;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::runtime::{pdf_task, run_sync};
use crate::types::PageOptions;

/// A rectangle in PDF user space.
#[napi(object, object_from_js = false)]
pub struct PdfRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<pdf::Rect> for PdfRect {
    fn from(rect: pdf::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

/// The boxes and the rotation of a page.
#[napi(object, object_from_js = false)]
pub struct PdfPageInfo {
    pub width: f64,
    pub height: f64,
    pub rotation: u32,
    pub media_box: PdfRect,
    pub crop_box: PdfRect,
    pub bleed_box: PdfRect,
    pub trim_box: PdfRect,
    pub art_box: PdfRect,
    pub user_unit: f64,
    pub defined_boxes: Vec<&'static str>,
}

/// The result of `readPdfInfo`.
#[napi(object, object_from_js = false)]
pub struct PdfInfo {
    pub version: String,
    pub page_count: u32,
    pub encrypted: bool,
    pub repaired: bool,
    pub pages: Vec<PdfPageInfo>,
}

impl From<pdf::PdfInfo> for PdfInfo {
    fn from(info: pdf::PdfInfo) -> Self {
        let pages: Vec<PdfPageInfo> = info
            .pages
            .into_iter()
            .map(|page| PdfPageInfo {
                width: page.width,
                height: page.height,
                rotation: u32::from(page.rotation),
                media_box: page.media_box.into(),
                crop_box: page.crop_box.into(),
                bleed_box: page.bleed_box.into(),
                trim_box: page.trim_box.into(),
                art_box: page.art_box.into(),
                user_unit: page.user_unit,
                defined_boxes: page
                    .defined_boxes
                    .into_iter()
                    .map(pdf::PageBox::as_str)
                    .collect(),
            })
            .collect();
        Self {
            version: info.version,
            page_count: u32::try_from(pages.len()).unwrap_or(u32::MAX),
            encrypted: info.encrypted,
            repaired: info.repaired,
            pages,
        }
    }
}

/// Reads the version, the page count, and the boxes and rotations of the
/// pages.
#[napi(catch_unwind)]
pub fn read_pdf_info_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> Result<PdfInfo> {
    let password = options.unwrap_or_default().password();
    run_sync(&env, &[data], &[], move |sources| {
        pdf::read_pdf_info(sources[0], password.as_ref())
    })
}

/// Reads the version, the page count, and the boxes and rotations of the
/// pages, on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<PdfInfo>")]
pub fn read_pdf_info(
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> AsyncTask<PanicSafe> {
    let password = options.unwrap_or_default().password();
    pdf_task(&[data], Vec::new(), move |sources| {
        pdf::read_pdf_info(sources[0], password.as_ref())
    })
}

/// Document properties without per-page geometry.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct PdfSummary {
    pub version: String,
    pub page_count: f64,
    pub encrypted: bool,
    pub repaired: bool,
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub creation_date: Option<String>,
    pub mod_date: Option<String>,
}

impl crate::runtime::JsOutput for pdf::PdfSummary {
    type Js = PdfSummary;

    fn into_js(self, _env: &Env) -> Result<PdfSummary> {
        Ok(PdfSummary {
            version: self.version,
            page_count: self.page_count as f64,
            encrypted: self.encrypted,
            repaired: self.repaired,
            title: self.title,
            author: self.author,
            subject: self.subject,
            keywords: self.keywords,
            creator: self.creator,
            producer: self.producer,
            creation_date: self.creation_date,
            mod_date: self.mod_date,
        })
    }
}

/// Reads the page count and document properties.
#[napi(catch_unwind)]
pub fn read_pdf_summary_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> Result<PdfSummary> {
    let password = options.unwrap_or_default().password();
    run_sync(&env, &[data], &[], move |sources| {
        pdf::read_pdf_summary(sources[0], password.as_ref())
    })
}

/// Reads the page count and document properties, on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<PdfSummary>")]
pub fn read_pdf_summary(
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> AsyncTask<PanicSafe> {
    let password = options.unwrap_or_default().password();
    pdf_task(&[data], Vec::new(), move |sources| {
        pdf::read_pdf_summary(sources[0], password.as_ref())
    })
}
