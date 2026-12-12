//! Worker and synchronous entry points for web font operations.
use super::io_error;
use anyfiles_font::{
    self as font,
    operations::{Request, Response, Source},
};
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// An immutable snapshot shared by font operations.
#[napi]
pub struct FontFile {
    inner: font::FontFile,
}

#[napi]
impl FontFile {
    #[napi(getter, catch_unwind)]
    pub fn format(&self) -> &'static str {
        self.inner.format().as_str()
    }

    #[napi(getter, catch_unwind)]
    pub fn face_count(&self) -> u32 {
        self.inner.face_count() as u32
    }
}

type Input<'a> = Either3<ClassInstance<'a, FontFile>, String, Uint8Array>;
type Output = Either3<FontFile, Buffer, String>;

fn source(input: Input<'_>) -> Result<Source> {
    match input {
        Either3::A(file) => Ok(Source::File(file.inner.clone())),
        Either3::B(path) => Ok(Source::Path(path.into())),
        Either3::C(bytes) if bytes.len() > font::MAX_INPUT => {
            Err(Error::from_reason("font exceeds the size limit"))
        }
        Either3::C(bytes) => Ok(Source::Bytes(bytes.as_ref().into())),
    }
}

fn finish(env: &Env, source: &Source, output: font::Result<Response>) -> Result<Output> {
    match output {
        Ok(Response::File(inner)) => Ok(Either3::A(FontFile { inner })),
        Ok(Response::Bytes(bytes)) => Ok(Either3::B(bytes.into())),
        Ok(Response::Records(records)) => Ok(Either3::C(records)),
        Err(error) => {
            let code = match &error {
                font::Error::Io(_) => "ERR_IO",
                font::Error::Value(_) => "ERR_INVALID_ARG_VALUE",
                font::Error::Parse(_) => "ERR_FONT_PARSE",
                font::Error::Unsupported(_) => "ERR_FONT_UNSUPPORTED",
                font::Error::Face(_) => "ERR_FONT_FACE",
                font::Error::Limit => "ERR_FONT_LIMIT",
            };
            if let Source::Path(path) = source
                && let font::Error::Io(err) = error
            {
                return Err(io_error(env, err, &path.to_string_lossy()));
            }
            let mut js = env.create_error(Error::from_reason(error.to_string()))?;
            js.set_named_property("code", code)?;
            Err(Error::from_unknown_without_coercion(js.to_unknown()))
        }
    }
}

struct FontTask {
    source: Source,
    request: String,
}
impl Task for FontTask {
    type Output = font::Result<Response>;
    type JsValue = Output;
    fn compute(&mut self) -> Result<Self::Output> {
        Ok(Request::execute(&self.source, &self.request))
    }
    fn resolve(&mut self, env: Env, out: Self::Output) -> Result<Output> {
        finish(&env, &self.source, out)
    }
}

/// Process the immutable snapshot or local file on a worker.
#[napi(catch_unwind, ts_return_type = "Promise<FontFile | Buffer | string>")]
pub fn process_font(
    #[napi(ts_arg_type = "FontFile | string | Uint8Array")] input: Input<'_>,
    request: String,
) -> Result<AsyncTask<PanicSafe>> {
    Ok(async_task(FontTask {
        source: source(input)?,
        request,
    }))
}

/// Process the immutable snapshot or local file on the calling thread.
#[napi(catch_unwind, ts_return_type = "FontFile | Buffer | string")]
pub fn process_font_sync(
    env: Env,
    #[napi(ts_arg_type = "FontFile | string | Uint8Array")] input: Input<'_>,
    request: String,
) -> Result<Output> {
    let source = source(input)?;
    finish(&env, &source, Request::execute(&source, &request))
}
