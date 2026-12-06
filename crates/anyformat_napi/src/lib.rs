//! Shared helpers of the Node.js bindings (napi-rs).
//!
//! A Rust panic must not unwind into Node.js. Node.js calls the native code
//! through `extern "C"` functions, and a panic that reaches such a function
//! aborts the whole process. The helpers of this crate catch a panic and
//! change it to a JavaScript error, so that the caller can handle it.
//!
//! - Put `#[napi(catch_unwind)]` on each exported function. napi-rs then
//!   catches a panic of the function and throws a JavaScript error.
//! - Wrap each task of an `AsyncTask` in [`PanicSafe`] with [`async_task`].
//!   napi-rs does not catch a panic of a task, because the task runs on the
//!   thread pool. [`PanicSafe`] catches it, and the promise rejects.
//!
//! A target that aborts on a panic, for example `wasm32-wasip1-threads`,
//! cannot catch a panic. There, a panic still stops the process.

#![deny(unsafe_code)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use napi::bindgen_prelude::{AsyncTask, Env, Error, Result, Task, panic_to_error};

/// Runs `f` and changes a panic of `f` to an error. The message of the error
/// is the message of the panic, as with `#[napi(catch_unwind)]`.
pub fn catch_panic<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| Err(panic_to_error(payload)))
}

/// A [`Task`] that changes a panic of the task to a rejected promise.
///
/// The wrapper catches a panic in each method of the task: `compute`,
/// `resolve`, `reject`, and `finally`.
pub struct PanicSafe<T>(T);

impl<T: Task> Task for PanicSafe<T> {
    type Output = T::Output;
    type JsValue = T::JsValue;

    fn compute(&mut self) -> Result<Self::Output> {
        catch_panic(|| self.0.compute())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        catch_panic(|| self.0.resolve(env, output))
    }

    fn reject(&mut self, env: Env, error: Error) -> Result<Self::JsValue> {
        catch_panic(|| self.0.reject(env, error))
    }

    fn finally(self, env: Env) -> Result<()> {
        catch_panic(|| self.0.finally(env))
    }
}

/// Makes an [`AsyncTask`] that runs `task` on the thread pool and rejects
/// its promise when `task` panics.
pub fn async_task<T: Task>(task: T) -> AsyncTask<PanicSafe<T>> {
    AsyncTask::new(PanicSafe(task))
}
