//! Parallel jobs on the rayon thread pool.
//!
//! rayon compiles its parallel iterators and `rayon::join` for each item and
//! closure type, a few KiB each time. The jobs here are trait objects, so
//! all callers share one copy of that code. Each job is a large unit of
//! work, so its allocation and its indirect call cost little.

use std::any::Any;

use rayon::prelude::*;

/// The state that the jobs on one worker share, for example scratch
/// buffers or a cache. Each worker starts with `None`. See [`local`].
pub(crate) type Local = Option<Box<dyn Any + Send>>;

/// A job of [`run_jobs`].
pub(crate) type Job<'a> = Box<dyn FnOnce(&mut Local) + Send + 'a>;

/// Runs the jobs, in parallel when there is more than one job.
pub(crate) fn run_jobs(jobs: Vec<Job<'_>>) {
    if jobs.len() > 1 {
        jobs.into_par_iter()
            .for_each_init(|| None, |local, job| job(local));
    } else {
        let mut local = None;
        jobs.into_iter().for_each(|job| job(&mut local));
    }
}

/// Returns the state of the worker as a `T`. Makes it with `init` when the
/// worker has no state of this type yet.
pub(crate) fn local<T: Any + Send>(local: &mut Local, init: impl FnOnce() -> T) -> &mut T {
    if !local.as_ref().is_some_and(|state| state.is::<T>()) {
        *local = Some(Box::new(init()));
    }
    match local.as_mut().and_then(|state| state.downcast_mut()) {
        Some(state) => state,
        None => unreachable!("the state has the type T"),
    }
}

/// Runs `a` and `b` in parallel, as `rayon::join` does, and returns their
/// results.
pub(crate) fn join<A: Send, B: Send>(
    a: impl FnOnce() -> A + Send,
    b: impl FnOnce() -> B + Send,
) -> (A, B) {
    let (mut result_a, mut result_b) = (None, None);
    run_jobs(vec![
        Box::new(|_| result_a = Some(a())),
        Box::new(|_| result_b = Some(b())),
    ]);
    match (result_a, result_b) {
        (Some(a), Some(b)) => (a, b),
        // `run_jobs` runs each job or panics.
        _ => unreachable!("a job did not run"),
    }
}
