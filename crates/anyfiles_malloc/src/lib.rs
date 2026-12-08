//! Global memory allocator of the anyfiles bindings and benchmarks.
//!
//! This crate sets [mimalloc](https://github.com/microsoft/mimalloc) v3 as the
//! global allocator. On WebAssembly, the default allocator of Rust stays.
//!
//! A crate links this crate only when its code refers to it. Put this line in
//! each binding crate and each benchmark file:
//!
//! ```ignore
//! use anyfiles_malloc as _;
//! ```
//!
//! Do not depend on this crate from a library crate. The binding or the
//! benchmark selects the allocator, not the library.

#![deny(unsafe_code)]

#[cfg(not(target_family = "wasm"))]
#[global_allocator]
static ALLOC: Allocator = Allocator;

/// Forwards each call to [`mimalloc::MiMalloc`] through a function that is
/// not inlined.
///
/// The methods of `MiMalloc` are `#[inline]`. Each of them selects the
/// mimalloc function by the size and the alignment, for example
/// `mi_free_small_nonnull` or `mi_free`. With LTO, Rust inlines this
/// selection into each place that allocates or frees memory. This costs about
/// 20 KiB of each native module. The functions of mimalloc are in C, so Rust
/// cannot inline them. Thus each allocation calls a function in both cases,
/// and this wrapper adds only one direct call.
#[cfg(not(target_family = "wasm"))]
struct Allocator;

// `GlobalAlloc` is an unsafe trait. This is the only unsafe code of the
// crate. Each method calls the same method of `MiMalloc` with the same
// arguments, so it keeps the contract of the trait.
#[cfg(not(target_family = "wasm"))]
#[allow(unsafe_code)]
unsafe impl std::alloc::GlobalAlloc for Allocator {
    #[inline(never)]
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: The caller keeps the contract of `GlobalAlloc::alloc`.
        unsafe { std::alloc::GlobalAlloc::alloc(&mimalloc::MiMalloc, layout) }
    }

    #[inline(never)]
    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: The caller keeps the contract of
        // `GlobalAlloc::alloc_zeroed`.
        unsafe { std::alloc::GlobalAlloc::alloc_zeroed(&mimalloc::MiMalloc, layout) }
    }

    #[inline(never)]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: The caller keeps the contract of `GlobalAlloc::dealloc`.
        // `ptr` comes from this allocator, which is `MiMalloc`.
        unsafe { std::alloc::GlobalAlloc::dealloc(&mimalloc::MiMalloc, ptr, layout) }
    }

    #[inline(never)]
    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        // SAFETY: The caller keeps the contract of `GlobalAlloc::realloc`.
        // `ptr` comes from this allocator, which is `MiMalloc`.
        unsafe { std::alloc::GlobalAlloc::realloc(&mimalloc::MiMalloc, ptr, layout, new_size) }
    }
}
