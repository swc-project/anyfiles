//! Page selection parsing and PDF page transformation bindings.

use anyfiles_napi::PanicSafe;
use anyfiles_pdf as pdf;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::runtime::{
    BindingError, BindingResult, argument, pdf_task, run_sync, sync_result, to_js_error,
};
use crate::types::{AnglesInput, PageOptions, PartInput, to_selection};

/// Parses a page selection that a person typed. Returns the selection
/// encoded as `to_selection` reads it. `index.js` makes the JavaScript
/// values.
#[napi(catch_unwind)]
pub fn parse_page_ranges(env: Env, text: String, page_count: Option<f64>) -> Result<Float64Array> {
    let page_count = match page_count {
        None => None,
        Some(count)
            if count.fract() == 0.0 && (0.0..=pdf::MAX_PAGE_COUNT as f64).contains(&count) =>
        {
            Some(count as usize)
        }
        Some(count) => {
            return Err(to_js_error(
                &env,
                argument(format!(
                    "options.pageCount must be an integer from 0 to {}, not {count}",
                    pdf::MAX_PAGE_COUNT
                )),
            ));
        }
    };
    let items = sync_result(
        &env,
        pdf::parse_page_ranges(&text, page_count).map_err(BindingError::from),
    )?;
    let bound = |value: Option<i64>| value.map_or(f64::NAN, |value| value as f64);
    let mut values = Vec::with_capacity(items.len() * 4);
    for item in items {
        match item {
            pdf::SelectionItem::Index(index) => values.extend([0.0, index as f64, 0.0, 0.0]),
            pdf::SelectionItem::Range(range) => {
                values.extend([1.0, bound(range.start), bound(range.end), bound(range.step)])
            }
        }
    }
    Ok(Float64Array::new(values))
}

/// The task of a function that writes one PDF file.
type WriteTask = AsyncTask<PanicSafe>;

/// The task of `splitPdf`.
type SplitTask = AsyncTask<PanicSafe>;

/// The parts and the options of `mergePdfs` for the crate.
fn merge_args(
    sources: usize,
    parts: &[PartInput],
    options: Option<PageOptions>,
) -> BindingResult<(Vec<pdf::Part>, pdf::MergeOptions, Vec<Option<usize>>)> {
    let parts = parts
        .iter()
        .enumerate()
        .map(|(input, part)| part.to_core(input))
        .collect::<BindingResult<Vec<_>>>()?;
    let options = options.unwrap_or_default().merge()?;
    // The input of the error of a file that cannot be read: the first part
    // of the source.
    let mut inputs = vec![None; sources];
    for (input, part) in parts.iter().enumerate() {
        if let Some(slot) = inputs.get_mut(part.source) {
            slot.get_or_insert(input);
        }
    }
    Ok((parts, options, inputs))
}

/// Copies the pages of the parts, in order, to a new PDF file. `sources`
/// are the distinct PDF files, and each part refers to one of them by its
/// index.
#[napi(catch_unwind)]
pub fn merge_pdfs_sync(
    env: Env,
    sources: Vec<Either<Uint8Array, String>>,
    parts: Vec<PartInput>,
    options: Option<PageOptions>,
) -> Result<Buffer> {
    let (parts, options, inputs) = sync_result(&env, merge_args(sources.len(), &parts, options))?;
    run_sync(&env, &sources, &inputs, move |sources| {
        pdf::merge_pdfs(sources, &parts, &options)
    })
}

/// Copies the pages of the parts, in order, to a new PDF file, on the
/// thread pool. Copies each source buffer once before it returns.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn merge_pdfs(
    env: Env,
    sources: Vec<Either<Uint8Array, String>>,
    parts: Vec<PartInput>,
    options: Option<PageOptions>,
) -> Result<WriteTask> {
    let (parts, options, inputs) = sync_result(&env, merge_args(sources.len(), &parts, options))?;
    Ok(pdf_task(&sources, inputs, move |sources| {
        pdf::merge_pdfs(sources, &parts, &options)
    }))
}

/// Makes a copy of the document with only the selected pages, in the order
/// of the selection.
#[napi(catch_unwind)]
pub fn select_pages_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    pages: Float64Array,
    options: Option<PageOptions>,
) -> Result<Buffer> {
    let options = options.unwrap_or_default();
    let copy = sync_result(&env, options.copy())?;
    let (pages, password) = (to_selection(&pages), options.password());
    run_sync(&env, &[data], &[], move |sources| {
        pdf::select_pages(sources[0], &pages, password.as_ref(), &copy)
    })
}

/// Makes a copy of the document with only the selected pages, on the
/// thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn select_pages(
    env: Env,
    data: Either<Uint8Array, String>,
    pages: Float64Array,
    options: Option<PageOptions>,
) -> Result<WriteTask> {
    let options = options.unwrap_or_default();
    let copy = sync_result(&env, options.copy())?;
    let (pages, password) = (to_selection(&pages), options.password());
    Ok(pdf_task(&[data], Vec::new(), move |sources| {
        pdf::select_pages(sources[0], &pages, password.as_ref(), &copy)
    }))
}

/// Makes a copy of the document with pages selected by one-based text, in the order
/// of the selection.
#[napi(catch_unwind)]
pub fn select_page_ranges_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    text: String,
    options: Option<PageOptions>,
) -> Result<Buffer> {
    let options = options.unwrap_or_default();
    let copy = sync_result(&env, options.copy())?;
    let password = options.password();
    run_sync(&env, &[data], &[], move |sources| {
        pdf::select_page_ranges(sources[0], &text, password.as_ref(), &copy)
    })
}

/// Makes a copy of the document with pages selected by one-based text, on the
/// thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn select_page_ranges(
    env: Env,
    data: Either<Uint8Array, String>,
    text: String,
    options: Option<PageOptions>,
) -> Result<WriteTask> {
    let options = options.unwrap_or_default();
    let copy = sync_result(&env, options.copy())?;
    let password = options.password();
    Ok(pdf_task(&[data], Vec::new(), move |sources| {
        pdf::select_page_ranges(sources[0], &text, password.as_ref(), &copy)
    }))
}

/// Removes the selected pages.
#[napi(catch_unwind)]
pub fn remove_pages_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    pages: Float64Array,
    options: Option<PageOptions>,
) -> Result<Buffer> {
    let options = options.unwrap_or_default();
    let (pages, password, write) = (to_selection(&pages), options.password(), options.write());
    run_sync(&env, &[data], &[], move |sources| {
        pdf::remove_pages(sources[0], &pages, password.as_ref(), &write)
    })
}

/// Removes the selected pages, on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn remove_pages(
    data: Either<Uint8Array, String>,
    pages: Float64Array,
    options: Option<PageOptions>,
) -> WriteTask {
    let options = options.unwrap_or_default();
    let (pages, password, write) = (to_selection(&pages), options.password(), options.write());
    pdf_task(&[data], Vec::new(), move |sources| {
        pdf::remove_pages(sources[0], &pages, password.as_ref(), &write)
    })
}

/// Splits a PDF file into new PDF files.
#[napi(catch_unwind)]
pub fn split_pdf_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> Result<Vec<Buffer>> {
    let options = options.unwrap_or_default();
    let split = sync_result(&env, options.split())?;
    let password = options.password();
    run_sync(&env, &[data], &[], move |sources| {
        pdf::split_pdf(sources[0], password.as_ref(), &split)
    })
}

/// Splits a PDF file into new PDF files, on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer[]>")]
pub fn split_pdf(
    env: Env,
    data: Either<Uint8Array, String>,
    options: Option<PageOptions>,
) -> Result<SplitTask> {
    let options = options.unwrap_or_default();
    let split = sync_result(&env, options.split())?;
    let password = options.password();
    Ok(pdf_task(&[data], Vec::new(), move |sources| {
        pdf::split_pdf(sources[0], password.as_ref(), &split)
    }))
}

/// The arguments of `rotatePages` for the crate.
fn rotate_args(
    angles: &AnglesInput,
    options: Option<PageOptions>,
) -> BindingResult<(
    pdf::PageAngles,
    pdf::RotateMode,
    Option<pdf::Password>,
    pdf::WriteOptions,
)> {
    let options = options.unwrap_or_default();
    Ok((
        angles.to_core()?,
        options.mode()?,
        options.password(),
        options.write(),
    ))
}

/// Rotates pages clockwise.
#[napi(catch_unwind)]
pub fn rotate_pages_sync(
    env: Env,
    data: Either<Uint8Array, String>,
    angles: AnglesInput,
    options: Option<PageOptions>,
) -> Result<Buffer> {
    let (angles, mode, password, write) = sync_result(&env, rotate_args(&angles, options))?;
    run_sync(&env, &[data], &[], move |sources| {
        pdf::rotate_pages(sources[0], &angles, mode, password.as_ref(), &write)
    })
}

/// Rotates pages clockwise, on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn rotate_pages(
    env: Env,
    data: Either<Uint8Array, String>,
    angles: AnglesInput,
    options: Option<PageOptions>,
) -> Result<WriteTask> {
    let (angles, mode, password, write) = sync_result(&env, rotate_args(&angles, options))?;
    Ok(pdf_task(&[data], Vec::new(), move |sources| {
        pdf::rotate_pages(sources[0], &angles, mode, password.as_ref(), &write)
    }))
}
