//! High-performance office document processing.
//!
//! This crate holds the processing code of the office document family, starting with
//! the clean-room Open Packaging Conventions (OPC) and Office Open XML (OOXML) layer
//! in [`ooxml`]. The `anyfiles` crate detects office document formats (`anyfiles::office`).

#![deny(unsafe_code)]

pub mod ooxml;
pub mod xlsx;
