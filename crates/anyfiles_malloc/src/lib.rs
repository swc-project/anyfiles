//! Global memory allocator of the anyfiles bindings and benchmarks.
//!
//! This crate sets [mimalloc](https://github.com/microsoft/mimalloc) as the
//! global allocator, with the same settings as swc-next. On WebAssembly, the
//! default allocator of Rust stays.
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
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;
