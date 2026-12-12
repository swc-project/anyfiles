//! Shared error conversion, source loading, and sync/async task runners.

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Read};

use anyfiles::source::errno_name;
use anyfiles_napi::{PanicSafe, async_task};
use anyfiles_pdf as pdf;
use napi::bindgen_prelude::*;

use crate::info::PdfInfo;
use crate::types::SourceArg;

/// Makes a JavaScript `Error` for an I/O error on the file at `path`. The
/// `code` is the Node.js errno name, for example `ENOENT`, or `ERR_IO` when
/// the error has no such name.
pub(crate) fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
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

pub(crate) type BindingResult<T> = std::result::Result<T, BindingError>;

pub(crate) fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument {
        message: message.into(),
        input: None,
    }
}

/// Makes a JavaScript `Error` with a `code` property. An error of the crate
/// also has `input` when it belongs to one input of `mergePdfs`, and `page`
/// and `pageCount` when a page index is not in the document.
pub(crate) fn to_js_error(env: &Env, error: BindingError) -> Error {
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
pub(crate) fn run_sync<T: JsOutput>(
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
pub(crate) fn pdf_task<T: JsOutput>(
    sources: &[SourceArg],
    inputs: Vec<Option<usize>>,
    job: impl FnOnce(&[&[u8]]) -> pdf::Result<T> + Send + 'static,
) -> AsyncTask<PanicSafe> {
    async_task(PdfTask {
        sources: sources.iter().map(OwnedSource::new).collect(),
        inputs,
        job: Some(Box::new(job)),
    })
}

pub(crate) fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}
