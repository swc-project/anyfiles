//! Shared parallelism helpers backed by a single `rayon::join` instantiation.
//!
//! Each distinct closure type passed directly to `rayon::join` or Rayon's
//! parallel iterators monomorphizes `rayon_core::join::join_context`,
//! `StackJob`, and iterator plumbing in the final binary. Routing all parallel
//! work in this crate through one non-generic `join_dyn` keeps that machinery
//! compiled once.

/// Runs `left` and `right` in parallel using a single monomorphization of
/// `rayon::join`.
#[inline(never)]
fn join_dyn(left: &mut (dyn FnMut() + Send), right: &mut (dyn FnMut() + Send)) {
    rayon::join(left, right);
}

/// Runs `a` and `b` in parallel.
pub(crate) fn join_unit<A, B>(a: A, b: B)
where
    A: FnOnce() + Send,
    B: FnOnce() + Send,
{
    let mut a = Some(a);
    let mut b = Some(b);
    let mut run_a = || {
        if let Some(f) = a.take() {
            f();
        }
    };
    let mut run_b = || {
        if let Some(f) = b.take() {
            f();
        }
    };
    join_dyn(&mut run_a, &mut run_b);
}

/// Runs `a` and `b` in parallel and returns both results.
pub(crate) fn join<A, B, RA, RB>(a: A, b: B) -> (RA, RB)
where
    A: FnOnce() -> RA + Send,
    B: FnOnce() -> RB + Send,
    RA: Send,
    RB: Send,
{
    let mut ra = None;
    let mut rb = None;
    join_unit(|| ra = Some(a()), || rb = Some(b()));
    (ra.unwrap(), rb.unwrap())
}

/// Target upper bound on the number of parallel tasks to split work into.
pub(crate) fn max_tasks() -> usize {
    let threads = rayon::current_num_threads();
    if threads <= 1 {
        1
    } else {
        threads.saturating_mul(2)
    }
}
