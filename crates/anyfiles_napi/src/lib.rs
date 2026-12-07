//! Shared helpers of the Node.js bindings (napi-rs).
//!
//! A Rust panic must not unwind into Node.js. Node.js calls the native code
//! through `extern "C"` functions, and a panic that reaches such a function
//! aborts the whole process. The helpers of this crate catch a panic and
//! change it to a JavaScript error, so that the caller can handle it.
//!
//! - Put `#[napi(catch_unwind)]` on each exported function. napi-rs then
//!   catches a panic of the function and throws a JavaScript error.
//! - Make each `AsyncTask` with [`async_task`], which wraps the task in
//!   [`PanicSafe`]. napi-rs does not catch a panic of a task, because the
//!   task runs on the thread pool. [`PanicSafe`] catches it, and the promise
//!   rejects.
//!
//! A target that aborts on a panic, for example `wasm32-wasip1-threads`,
//! cannot catch a panic. There, a panic still stops the process.

#![deny(unsafe_code)]

use std::panic::{AssertUnwindSafe, catch_unwind};

use napi::ScopedTask;
use napi::bindgen_prelude::{AsyncTask, Env, Error, Result, ToNapiValue, Unknown, panic_to_error};

/// Runs `f` and changes a panic of `f` to an error. The message of the error
/// is the message of the panic, as with `#[napi(catch_unwind)]`.
pub fn catch_panic<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|payload| Err(panic_to_error(payload)))
}

/// A task for an [`AsyncTask`] that changes a panic of the task to a
/// rejected promise. Make it with [`async_task`].
///
/// The wrapper catches a panic in each method of the task: `compute`,
/// `resolve`, `reject`, and `finally`.
///
/// The type of the task is hidden behind a trait object. napi-rs compiles
/// its code that runs a task once for each task type, so all the tasks of a
/// binding share one copy of that code. This makes the native modules
/// smaller.
pub struct PanicSafe(Box<dyn ErasedTask>);

/// The methods of [`Task`] without the associated types.
trait ErasedTask: Send {
    fn compute(&mut self) -> Result<()>;
    fn resolve<'env>(&mut self, env: &'env Env) -> Result<Unknown<'env>>;
    fn reject<'env>(&mut self, env: &'env Env, error: Error) -> Result<Unknown<'env>>;
    fn finally(self: Box<Self>, env: Env) -> Result<()>;
}

/// A [`ScopedTask`] and the output of its `compute`, which `resolve` takes.
struct Erased<T, O> {
    task: T,
    output: Option<O>,
}

// The methods of `Erased` do not catch panics. `PanicSafe` catches them
// around the call through the trait object, so that the code that catches a
// panic is compiled once, not once for each task type.
impl<O, T> ErasedTask for Erased<T, O>
where
    O: Send + 'static,
    T: for<'env> ScopedTask<'env, Output = O> + 'static,
{
    fn compute(&mut self) -> Result<()> {
        self.output = Some(self.task.compute()?);
        Ok(())
    }

    fn resolve<'env>(&mut self, env: &'env Env) -> Result<Unknown<'env>> {
        // napi-rs calls `resolve` only after `compute` returns `Ok`.
        let output = self.output.take().ok_or_else(no_output)?;
        self.task.resolve(env, output)?.into_unknown(env)
    }

    fn reject<'env>(&mut self, env: &'env Env, error: Error) -> Result<Unknown<'env>> {
        self.task.reject(env, error)?.into_unknown(env)
    }

    fn finally(self: Box<Self>, env: Env) -> Result<()> {
        self.task.finally(env)
    }
}

/// The error of `resolve` without the output of `compute`. It is not
/// generic, so that all the task types share it.
#[cold]
#[inline(never)]
fn no_output() -> Error {
    Error::from_reason("The task has no output")
}

impl<'env> ScopedTask<'env> for PanicSafe {
    type Output = ();
    type JsValue = Unknown<'env>;

    fn compute(&mut self) -> Result<()> {
        catch_panic(|| self.0.compute())
    }

    fn resolve(&mut self, env: &'env Env, (): ()) -> Result<Unknown<'env>> {
        catch_panic(|| self.0.resolve(env))
    }

    fn reject(&mut self, env: &'env Env, error: Error) -> Result<Unknown<'env>> {
        catch_panic(|| self.0.reject(env, error))
    }

    fn finally(self, env: Env) -> Result<()> {
        catch_panic(|| self.0.finally(env))
    }
}

/// Makes an [`AsyncTask`] that runs `task` on the thread pool and rejects
/// its promise when `task` panics.
///
/// Give the TypeScript type of the promise in the `#[napi]` attribute of the
/// function, for example
/// `#[napi(catch_unwind, ts_return_type = "Promise<number>")]`. Without it,
/// the generated type is not the type of the `JsValue` of `task`.
pub fn async_task<O, T>(task: T) -> AsyncTask<PanicSafe>
where
    O: Send + 'static,
    T: for<'env> ScopedTask<'env, Output = O> + 'static,
{
    AsyncTask::new(PanicSafe(Box::new(Erased { task, output: None })))
}
