//! N-API array, value, and error helpers.

use std::io;

use anyfiles::source::errno_name;
use anyfiles_image::ImageError;
use napi::bindgen_prelude::*;

use crate::codec::raw_image_to_js;

// ---------------------------------------------------------------------------
// Array and value helpers
// ---------------------------------------------------------------------------

#[inline(never)]
pub(crate) fn set_unknown(object: &mut Object<'_>, field: &str, value: Unknown<'_>) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
pub(crate) fn set_str(env: &Env, object: &mut Object<'_>, field: &str, value: &str) -> Result<()> {
    let value = js_str(env, value)?;
    set_unknown(object, field, value)
}

#[inline(never)]
pub(crate) fn null_value<'env>(env: &'env Env) -> Result<Unknown<'env>> {
    Null.into_unknown(env)
}

#[inline(never)]
pub(crate) fn js_str<'env>(env: &'env Env, value: &str) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
pub(crate) fn js_f64<'env>(env: &'env Env, value: f64) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline]
pub(crate) fn js_u32<'env>(env: &'env Env, value: u32) -> Result<Unknown<'env>> {
    js_f64(env, f64::from(value))
}

#[inline(never)]
pub(crate) fn js_bool<'env>(env: &'env Env, value: bool) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
pub(crate) fn js_buffer<'env>(env: &'env Env, data: &[u8]) -> Result<Unknown<'env>> {
    Ok(BufferSlice::copy_from(env, data)?.to_unknown())
}

/// Builds a JS array while keeping any N-API error sticky until [`finish`],
/// avoiding per-element error branches and intermediate `Vec<Unknown>` buffers.
pub(crate) struct JsArray<'env> {
    env: &'env Env,
    array: Option<Array<'env>>,
    index: u32,
    err: Option<Error>,
}

impl<'env> JsArray<'env> {
    #[inline(never)]
    pub(crate) fn new(env: &'env Env, len: u32) -> Self {
        match env.create_array(len) {
            Ok(array) => Self {
                env,
                array: Some(array),
                index: 0,
                err: None,
            },
            Err(err) => Self {
                env,
                array: None,
                index: 0,
                err: Some(err),
            },
        }
    }

    #[inline(never)]
    pub(crate) fn push_result(&mut self, value: Result<Unknown<'env>>) {
        if self.err.is_some() {
            return;
        }
        let Some(array) = &mut self.array else {
            return;
        };
        match value.and_then(|v| array.set(self.index, v)) {
            Ok(()) => self.index += 1,
            Err(err) => self.err = Some(err),
        }
    }

    #[inline(never)]
    pub(crate) fn push_f64(&mut self, value: f64) {
        let value = js_f64(self.env, value);
        self.push_result(value);
    }

    #[inline]
    pub(crate) fn push_u32(&mut self, value: u32) {
        self.push_f64(f64::from(value));
    }

    #[inline(never)]
    pub(crate) fn push_bool(&mut self, value: bool) {
        let value = js_bool(self.env, value);
        self.push_result(value);
    }

    #[inline(never)]
    pub(crate) fn push_str(&mut self, value: &str) {
        let value = js_str(self.env, value);
        self.push_result(value);
    }

    #[inline(never)]
    pub(crate) fn push_null(&mut self) {
        let value = null_value(self.env);
        self.push_result(value);
    }

    #[inline(never)]
    pub(crate) fn push_bytes(&mut self, data: &[u8]) {
        let value = js_buffer(self.env, data);
        self.push_result(value);
    }

    #[inline(never)]
    pub(crate) fn push_opt_f64(&mut self, value: Option<f64>) {
        match value {
            Some(value) => self.push_f64(value),
            None => self.push_null(),
        }
    }

    #[inline(never)]
    pub(crate) fn push_opt_bytes(&mut self, data: Option<&[u8]>) {
        match data {
            Some(data) => self.push_bytes(data),
            None => self.push_null(),
        }
    }

    #[inline(never)]
    pub(crate) fn push_opt_raw_image(&mut self, image: Option<&anyfiles_image::RawImage>) {
        match image {
            Some(image) => {
                let value = raw_image_to_js(self.env, image);
                self.push_result(value);
            }
            None => self.push_null(),
        }
    }

    #[inline(never)]
    pub(crate) fn finish(self) -> Result<Unknown<'env>> {
        if let Some(err) = self.err {
            return Err(err);
        }
        let array = self
            .array
            .ok_or_else(|| Error::from_status(Status::GenericFailure))?;
        Ok(array.to_unknown())
    }
}

/// Reads elements from a JS array while keeping the first N-API error sticky
/// until [`finish`], avoiding per-field error branches and unwind drop glue.
pub(crate) struct Args<'env, 'a> {
    array: &'a Array<'env>,
    err: Option<Error>,
}

impl<'env, 'a> Args<'env, 'a> {
    #[inline]
    pub(crate) fn new(array: &'a Array<'env>) -> Self {
        Self { array, err: None }
    }

    #[inline(never)]
    fn fail(&mut self, err: Error) {
        if self.err.is_none() {
            self.err = Some(err);
        }
    }

    #[inline]
    fn capture<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }

    #[inline(never)]
    fn elem(&mut self, index: u32) -> Option<Unknown<'env>> {
        if self.err.is_some() {
            return None;
        }
        let value = self.capture(self.array.get::<Unknown<'env>>(index))??;
        match self.capture(value.get_type())? {
            ValueType::Null | ValueType::Undefined => None,
            _ => Some(value),
        }
    }

    #[inline(never)]
    pub(crate) fn opt_bytes(&mut self, index: u32) -> Option<&'env [u8]> {
        let value = self.elem(index)?;
        self.capture(<&'env [u8]>::from_unknown(value))
    }

    #[inline(never)]
    pub(crate) fn req_bytes(&mut self, index: u32) -> &'env [u8] {
        match self.opt_bytes(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::ObjectExpected));
                &[]
            }
        }
    }

    #[inline(never)]
    pub(crate) fn req_str(&mut self, index: u32) -> String {
        let bytes = self.req_bytes(index);
        if self.err.is_some() {
            return String::new();
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => {
                self.fail(Error::from_status(Status::StringExpected));
                String::new()
            }
        }
    }

    #[inline(never)]
    pub(crate) fn opt_bool(&mut self, index: u32) -> Option<bool> {
        let value = self.elem(index)?;
        self.capture(bool::from_unknown(value))
    }

    #[inline(never)]
    pub(crate) fn req_bool(&mut self, index: u32) -> bool {
        match self.opt_bool(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::BooleanExpected));
                false
            }
        }
    }

    #[inline(never)]
    pub(crate) fn opt_f64(&mut self, index: u32) -> Option<f64> {
        let value = self.elem(index)?;
        self.capture(f64::from_unknown(value))
    }

    #[inline(never)]
    pub(crate) fn req_f64(&mut self, index: u32) -> f64 {
        match self.opt_f64(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::NumberExpected));
                0.0
            }
        }
    }

    #[inline(never)]
    pub(crate) fn opt_u32(&mut self, index: u32) -> Option<u32> {
        self.opt_f64(index).map(|value| value as u32)
    }

    #[inline(never)]
    pub(crate) fn req_u32(&mut self, index: u32) -> u32 {
        match self.opt_u32(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::NumberExpected));
                0
            }
        }
    }

    #[inline(never)]
    pub(crate) fn opt_u8(&mut self, index: u32) -> Option<u8> {
        self.opt_u32(index).map(|value| value as u8)
    }

    #[inline(never)]
    pub(crate) fn opt_array(&mut self, index: u32) -> Option<Array<'env>> {
        let value = self.elem(index)?;
        self.capture(Array::from_unknown(value))
    }

    #[inline(never)]
    pub(crate) fn req_array(&mut self, index: u32) -> Option<Array<'env>> {
        let value = self.opt_array(index);
        if value.is_none() {
            self.fail(Error::from_status(Status::ArrayExpected));
        }
        value
    }

    #[inline(never)]
    fn req_enum_idx(&mut self, len: usize, index: u32) -> usize {
        let idx = self.req_u32(index) as usize;
        if idx < len {
            idx
        } else {
            self.fail(Error::from_status(Status::InvalidArg));
            0
        }
    }

    #[inline(never)]
    fn opt_enum_idx(&mut self, len: usize, index: u32) -> Option<usize> {
        let code = self.opt_u32(index)? as usize;
        if code < len {
            Some(code)
        } else {
            self.fail(Error::from_status(Status::InvalidArg));
            None
        }
    }

    #[inline]
    pub(crate) fn req_enum<T: Copy>(&mut self, all: &[T], index: u32) -> T {
        all[self.req_enum_idx(all.len(), index)]
    }

    #[inline]
    pub(crate) fn opt_enum<T: Copy>(&mut self, all: &[T], index: u32) -> Option<T> {
        self.opt_enum_idx(all.len(), index).map(|idx| all[idx])
    }

    #[inline(never)]
    pub(crate) fn check(self) -> Result<()> {
        match self.err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    #[inline]
    pub(crate) fn finish<T>(self, value: T) -> Result<T> {
        self.check()?;
        Ok(value)
    }
}

#[inline(never)]
pub(crate) fn arg_req_bytes<'env>(args: &Array<'env>, index: u32) -> Result<&'env [u8]> {
    let mut r = Args::new(args);
    let v = r.req_bytes(index);
    r.finish(v)
}

#[inline(never)]
pub(crate) fn arg_req_str(args: &Array<'_>, index: u32) -> Result<String> {
    let mut r = Args::new(args);
    let v = r.req_str(index);
    r.finish(v)
}

#[inline(never)]
pub(crate) fn arg_opt_array<'env>(args: &Array<'env>, index: u32) -> Result<Option<Array<'env>>> {
    let mut r = Args::new(args);
    let v = r.opt_array(index);
    r.finish(v)
}

#[inline(never)]
pub(crate) fn arg_req_array<'env>(args: &Array<'env>, index: u32) -> Result<Array<'env>> {
    let mut r = Args::new(args);
    let v = r.req_array(index);
    r.check()?;
    Ok(v.unwrap())
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

pub(crate) enum BindingError {
    Image(ImageError),
    Napi(Error),
}

impl From<ImageError> for BindingError {
    fn from(error: ImageError) -> Self {
        Self::Image(error)
    }
}

impl From<Error> for BindingError {
    fn from(error: Error) -> Self {
        Self::Napi(error)
    }
}

pub(crate) type BindingResult<T> = std::result::Result<T, BindingError>;

pub(crate) fn dimensions_object<'env>(
    env: &'env Env,
    dimensions: anyfiles_image::Dimensions,
) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    let width = js_u32(env, dimensions.width)?;
    let height = js_u32(env, dimensions.height)?;
    set_unknown(&mut object, "width", width)?;
    set_unknown(&mut object, "height", height)?;
    Ok(object.to_unknown())
}

/// Makes a JavaScript `Error` with a `code` property, and the `format`,
/// `input`, `index`, `expected`, `actual`, `quality`, and `qualityMin`
/// properties when they apply.
#[cold]
#[inline(never)]
pub(crate) fn to_js_error(env: &Env, error: BindingError) -> Error {
    let error = match error {
        BindingError::Napi(error) => return error,
        BindingError::Image(error) => error,
    };
    let build = || -> Result<Error> {
        let mut object = env.create_error(Error::from_reason(error.to_string()))?;
        set_str(env, &mut object, "code", error.code())?;
        if let Some(format) = error.format() {
            set_str(env, &mut object, "format", format.as_str())?;
        }
        if let Some(input) = error.input() {
            set_str(env, &mut object, "input", input.as_str())?;
        }
        if let Some(index) = error.index() {
            let index = js_f64(env, index as f64)?;
            set_unknown(&mut object, "index", index)?;
        }
        match error.without_input() {
            ImageError::SizeMismatch { expected, actual } => {
                let expected = dimensions_object(env, *expected)?;
                let actual = dimensions_object(env, *actual)?;
                set_unknown(&mut object, "expected", expected)?;
                set_unknown(&mut object, "actual", actual)?;
            }
            ImageError::Quality { quality, min } => {
                let quality = js_f64(env, *quality)?;
                let min = js_f64(env, *min)?;
                set_unknown(&mut object, "quality", quality)?;
                set_unknown(&mut object, "qualityMin", min)?;
            }
            _ => {}
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

pub(crate) fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`.
#[cold]
#[inline(never)]
pub(crate) fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        set_str(env, &mut object, "code", code.unwrap_or("ERR_IO"))?;
        set_str(env, &mut object, "path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}
