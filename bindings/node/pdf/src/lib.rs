//! Node.js binding for the pdf family of `anyfiles`.

#![deny(clippy::all)]

use anyfiles_malloc as _;

pub mod detect;
pub mod info;
pub mod pages;
mod runtime;
pub mod types;
