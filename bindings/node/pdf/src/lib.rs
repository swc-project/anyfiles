//! Node.js binding for the pdf family of `anyformat`.

#![deny(clippy::all)]

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read};

use anyformat::source::errno_name;
use anyformat_napi::{PanicSafe, async_task};
use anyformat_pdf as pdf;
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// The number of leading bytes that `isPdf` and `detectVersion` read. The
/// public API uses it for `isPdfStream` and does not export it.
#[napi]
pub const HEADER_PREFIX_LEN: u32 = anyformat::pdf::HEADER_PREFIX_LEN as u32;

/// Copies the leading bytes of `data` that `isPdf` and `detectVersion` read.
fn header_prefix(data: &[u8]) -> Vec<u8> {
    let len = anyformat::pdf::detect_prefix_len(data).min(data.len());
    data[..len].to_vec()
}

/// Returns `true` when `data` starts with a PDF file header.
#[napi(catch_unwind)]
pub fn is_pdf_sync(data: &[u8]) -> bool {
    anyformat::pdf::detect(data).is_some()
}

pub struct IsPdfTask {
    prefix: Vec<u8>,
}

impl Task for IsPdfTask {
    type Output = bool;
    type JsValue = bool;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyformat::pdf::detect(&self.prefix).is_some())
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output)
    }
}

/// Returns `true` when `data` starts with a PDF file header, on the thread
/// pool. Copies only the first 1031 bytes, so the caller can change `data`
/// after the call.
#[napi(catch_unwind, ts_return_type = "Promise<boolean>")]
pub fn is_pdf(data: &[u8]) -> AsyncTask<PanicSafe<IsPdfTask>> {
    async_task(IsPdfTask {
        prefix: header_prefix(data),
    })
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`.
///
/// Returns `null` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[napi(catch_unwind)]
pub fn detect_version_sync(data: &[u8]) -> Option<String> {
    anyformat::pdf::detect_version(data).map(|version| version.to_string())
}

pub struct DetectVersionTask {
    prefix: Vec<u8>,
}

impl Task for DetectVersionTask {
    type Output = Option<anyformat::pdf::PdfVersion>;
    type JsValue = Option<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyformat::pdf::detect_version(&self.prefix))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(|version| version.to_string()))
    }
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`, on
/// the thread pool. Copies only the first 1031 bytes, so the caller can
/// change `data` after the call.
///
/// Returns `null` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[napi(catch_unwind, ts_return_type = "Promise<string | null>")]
pub fn detect_version(data: &[u8]) -> AsyncTask<PanicSafe<DetectVersionTask>> {
    async_task(DetectVersionTask {
        prefix: header_prefix(data),
    })
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`. The
/// `code` is the Node.js errno name, for example `ENOENT`, or `ERR_IO` when
/// the error has no such name.
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    file_error(env, error, path, None)
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`, as
/// `io_error` does. `input` is the index of the input of `mergePdfs` whose
/// file cannot be read.
fn file_error(env: &Env, error: io::Error, path: &str, input: Option<usize>) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code.unwrap_or("ERR_IO"))?;
        object.set_named_property("path", path)?;
        if let Some(input) = input {
            object.set_named_property("input", input as f64)?;
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

/// Returns `true` when the file at `path` starts with a PDF file header.
/// Reads only the first 1031 bytes.
#[napi(catch_unwind)]
pub fn is_pdf_file_sync(env: Env, path: String) -> Result<bool> {
    anyformat::pdf::detect_file(&path)
        .map(|format| format.is_some())
        .map_err(|error| io_error(&env, error, &path))
}

pub struct IsPdfFileTask {
    path: String,
}

impl Task for IsPdfFileTask {
    type Output = io::Result<bool>;
    type JsValue = bool;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyformat::pdf::detect_file(&self.path).map(|format| format.is_some()))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output.map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Returns `true` when the file at `path` starts with a PDF file header, on
/// the thread pool. Reads only the first 1031 bytes.
#[napi(catch_unwind, ts_return_type = "Promise<boolean>")]
pub fn is_pdf_file(path: String) -> AsyncTask<PanicSafe<IsPdfFileTask>> {
    async_task(IsPdfFileTask { path })
}

/// Reads the version, for example `"1.7"`, from the PDF header of the file at
/// `path`. Reads only the first 1031 bytes.
///
/// Returns `null` when the first 1024 bytes of the file do not contain a PDF
/// header.
#[napi(catch_unwind)]
pub fn detect_version_file_sync(env: Env, path: String) -> Result<Option<String>> {
    anyformat::pdf::detect_version_file(&path)
        .map(|version| version.map(|version| version.to_string()))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectVersionFileTask {
    path: String,
}

impl Task for DetectVersionFileTask {
    type Output = io::Result<Option<anyformat::pdf::PdfVersion>>;
    type JsValue = Option<String>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyformat::pdf::detect_version_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|version| version.map(|version| version.to_string()))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Reads the version, for example `"1.7"`, from the PDF header of the file at
/// `path`, on the thread pool. Reads only the first 1031 bytes.
///
/// Returns `null` when the first 1024 bytes of the file do not contain a PDF
/// header.
#[napi(catch_unwind, ts_return_type = "Promise<string | null>")]
pub fn detect_version_file(path: String) -> AsyncTask<PanicSafe<DetectVersionFileTask>> {
    async_task(DetectVersionFileTask { path })
}

// ---------------------------------------------------------------------------
// Page functions: errors
// ---------------------------------------------------------------------------

/// An error of a page function: an error of the family crate, a file that
/// cannot be read, or an argument that has a bad value.
pub enum BindingError {
    Pdf(pdf::Error),
    Io {
        error: io::Error,
        path: String,
        /// The index of the input of `mergePdfs` that gave the path.
        input: Option<usize>,
    },
    Argument {
        message: String,
        /// The index of the input of `mergePdfs` that has the bad value.
        input: Option<usize>,
    },
}

impl From<pdf::Error> for BindingError {
    fn from(error: pdf::Error) -> Self {
        Self::Pdf(error)
    }
}

type BindingResult<T> = std::result::Result<T, BindingError>;

fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument {
        message: message.into(),
        input: None,
    }
}

/// Makes a JavaScript `Error` with a `code` property. An error of the crate
/// also has `input` when it belongs to one input of `mergePdfs`, and `page`
/// and `pageCount` when a page index is not in the document.
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let (code, message, input, page) = match error {
        BindingError::Io { error, path, input } => return file_error(env, error, &path, input),
        BindingError::Argument { message, input } => {
            ("ERR_INVALID_ARG_VALUE", message, input, None)
        }
        BindingError::Pdf(error) => {
            let page = match error.kind() {
                pdf::ErrorKind::PageIndex { page, page_count } => Some((*page, *page_count)),
                _ => None,
            };
            (
                error.code(),
                error.message().to_owned(),
                error.input(),
                page,
            )
        }
    };
    let build = || -> Result<Error> {
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code)?;
        if let Some(input) = input {
            object.set_named_property("input", input as f64)?;
        }
        if let Some((page, page_count)) = page {
            object.set_named_property("page", page as f64)?;
            object.set_named_property("pageCount", page_count as f64)?;
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

// ---------------------------------------------------------------------------
// Page functions: arguments
// ---------------------------------------------------------------------------

/// A PDF file from `index.js`: its bytes, or the path of the file.
/// `index.js` checks the strings, makes a `Uint8Array` of an `ArrayBuffer`,
/// and converts a file URL to a path. The `#[napi]` functions spell the type
/// out, because the generated `binding.d.ts` does not know the alias.
type SourceArg = Either<Uint8Array, String>;

/// A password: a string, encoded as the security handler requires, or bytes
/// that are used as is.
type PasswordArg = Either<String, Uint8Array>;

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
fn to_selection(values: &[f64]) -> Vec<pdf::SelectionItem> {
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
    fn password(&self) -> Option<pdf::Password> {
        to_password(&self.password)
    }

    fn write(&self) -> pdf::WriteOptions {
        pdf::WriteOptions {
            object_streams: self.object_streams,
            version: self.version.clone(),
        }
    }

    fn copy(&self) -> BindingResult<pdf::CopyOptions> {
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

    fn merge(&self) -> BindingResult<pdf::MergeOptions> {
        Ok(pdf::MergeOptions {
            copy: self.copy()?,
            base: self.base.map(|base| base as i64),
        })
    }

    fn split(&self) -> BindingResult<pdf::SplitOptions> {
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

    fn mode(&self) -> BindingResult<pdf::RotateMode> {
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
    fn to_core(&self) -> BindingResult<pdf::PageAngles> {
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
    fn to_core(&self, input: usize) -> BindingResult<pdf::Part> {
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

// ---------------------------------------------------------------------------
// Page functions: sources and tasks
// ---------------------------------------------------------------------------

/// A PDF file of a call: bytes, or a path that the call reads.
enum SourceRef<'a> {
    Bytes(&'a [u8]),
    Path(&'a str),
}

fn source_ref(source: &SourceArg) -> SourceRef<'_> {
    match source {
        Either::A(bytes) => SourceRef::Bytes(bytes),
        Either::B(path) => SourceRef::Path(path),
    }
}

/// A PDF file of an asynchronous call. The bytes are a copy, because
/// JavaScript can change or detach the buffer while the task runs.
enum OwnedSource {
    Bytes(Vec<u8>),
    Path(String),
}

impl OwnedSource {
    fn new(source: &SourceArg) -> Self {
        match source {
            Either::A(bytes) => Self::Bytes(bytes.to_vec()),
            Either::B(path) => Self::Path(path.clone()),
        }
    }

    fn as_ref(&self) -> SourceRef<'_> {
        match self {
            Self::Bytes(bytes) => SourceRef::Bytes(bytes),
            Self::Path(path) => SourceRef::Path(path),
        }
    }
}

/// Reads the whole file at `path`, as `std::fs::read` does, and closes it.
/// Gives the errors of Node.js also on WASI: ENOENT for an empty path, and
/// EISDIR for a directory, which WASI opens and then fails to read with
/// EBADF.
fn read_file(path: &str) -> io::Result<Vec<u8>> {
    if path.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "No such file or directory",
        ));
    }
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::IsADirectory,
            "Is a directory",
        ));
    }
    let mut data = Vec::new();
    // The length is a hint: a pipe has no length, and a file can grow.
    let _ = data.try_reserve_exact(usize::try_from(metadata.len()).unwrap_or(0));
    file.read_to_end(&mut data)?;
    Ok(data)
}

/// Reads the path sources. Each file is read completely and closed before
/// the next one is opened; no file is mapped, so a file that another process
/// changes cannot crash the process. `inputs` gives, for each source, the
/// index of the input of `mergePdfs` for an error.
fn read_sources<'a>(
    sources: impl IntoIterator<Item = SourceRef<'a>>,
    inputs: &[Option<usize>],
) -> BindingResult<Vec<Cow<'a, [u8]>>> {
    sources
        .into_iter()
        .enumerate()
        .map(|(index, source)| match source {
            SourceRef::Bytes(bytes) => Ok(Cow::Borrowed(bytes)),
            SourceRef::Path(path) => {
                read_file(path)
                    .map(Cow::Owned)
                    .map_err(|error| BindingError::Io {
                        error,
                        path: path.to_owned(),
                        input: inputs.get(index).copied().flatten(),
                    })
            }
        })
        .collect()
}

/// The work of a call on its sources.
type Job<T> = Box<dyn FnOnce(&[&[u8]]) -> pdf::Result<T> + Send>;

fn run<T>(
    sources: BindingResult<Vec<Cow<'_, [u8]>>>,
    job: impl FnOnce(&[&[u8]]) -> pdf::Result<T>,
) -> BindingResult<T> {
    let sources = sources?;
    let slices: Vec<&[u8]> = sources.iter().map(|source| source.as_ref()).collect();
    Ok(job(&slices)?)
}

/// A result of a page function that becomes a JavaScript value.
pub trait JsOutput: Send + Sized + 'static {
    type Js: ToNapiValue + TypeName;
    fn into_js(self, env: &Env) -> Result<Self::Js>;
}

/// Copies `data` into a buffer that V8 owns, as the image package does: V8
/// counts its memory, and a worker can receive it.
fn js_buffer(env: &Env, data: &[u8]) -> Result<Buffer> {
    BufferSlice::copy_from(env, data)?.into_buffer(env)
}

impl JsOutput for Vec<u8> {
    type Js = Buffer;

    fn into_js(self, env: &Env) -> Result<Buffer> {
        js_buffer(env, &self)
    }
}

impl JsOutput for Vec<Vec<u8>> {
    type Js = Vec<Buffer>;

    fn into_js(self, env: &Env) -> Result<Vec<Buffer>> {
        self.iter().map(|data| js_buffer(env, data)).collect()
    }
}

impl JsOutput for pdf::PdfInfo {
    type Js = PdfInfo;

    fn into_js(self, _env: &Env) -> Result<PdfInfo> {
        Ok(PdfInfo::from(self))
    }
}

/// Runs `job` on the sources on the JavaScript thread.
fn run_sync<T: JsOutput>(
    env: &Env,
    sources: &[SourceArg],
    inputs: &[Option<usize>],
    job: impl FnOnce(&[&[u8]]) -> pdf::Result<T>,
) -> Result<T::Js> {
    run(read_sources(sources.iter().map(source_ref), inputs), job)
        .map_err(|error| to_js_error(env, error))?
        .into_js(env)
}

/// A page function on the thread pool.
pub struct PdfTask<T> {
    sources: Vec<OwnedSource>,
    inputs: Vec<Option<usize>>,
    job: Option<Job<T>>,
}

impl<T: JsOutput> Task for PdfTask<T> {
    type Output = BindingResult<T>;
    type JsValue = T::Js;

    fn compute(&mut self) -> Result<Self::Output> {
        let job = self
            .job
            .take()
            .ok_or_else(|| Error::from_reason("the task ran twice"))?;
        let sources = read_sources(self.sources.iter().map(OwnedSource::as_ref), &self.inputs);
        Ok(run(sources, job))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map_err(|error| to_js_error(&env, error))?
            .into_js(&env)
    }
}

/// Makes a task that runs `job` on the thread pool. Copies the bytes of
/// each source now, on the JavaScript thread.
fn pdf_task<T: JsOutput>(
    sources: &[SourceArg],
    inputs: Vec<Option<usize>>,
    job: impl FnOnce(&[&[u8]]) -> pdf::Result<T> + Send + 'static,
) -> AsyncTask<PanicSafe<PdfTask<T>>> {
    async_task(PdfTask {
        sources: sources.iter().map(OwnedSource::new).collect(),
        inputs,
        job: Some(Box::new(job)),
    })
}

fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

// ---------------------------------------------------------------------------
// readPdfInfo
// ---------------------------------------------------------------------------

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
) -> AsyncTask<PanicSafe<PdfTask<pdf::PdfInfo>>> {
    let password = options.unwrap_or_default().password();
    pdf_task(&[data], Vec::new(), move |sources| {
        pdf::read_pdf_info(sources[0], password.as_ref())
    })
}

// ---------------------------------------------------------------------------
// parsePageRanges
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Functions that write a PDF file
// ---------------------------------------------------------------------------

/// The task of a function that writes one PDF file.
type WriteTask = AsyncTask<PanicSafe<PdfTask<Vec<u8>>>>;

/// The task of `splitPdf`.
type SplitTask = AsyncTask<PanicSafe<PdfTask<Vec<Vec<u8>>>>>;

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
