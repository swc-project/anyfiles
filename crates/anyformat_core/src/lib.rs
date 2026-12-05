//! Shared building blocks for the `anyformat` crates.
//!
//! This crate holds container-level helpers that more than one format family
//! needs. For example, ISO BMFF (`ftyp`) is used by images (AVIF, HEIC), audio
//! (M4A), and video (MP4, MOV). RIFF is used by images (WebP), audio (WAV), and
//! video (AVI). The `source` module reads the leading bytes of a file without
//! reading the whole file.

#![deny(unsafe_code)]

pub mod isobmff;
mod macros;
pub mod riff;
pub mod source;

/// A four-character code, such as an ISO BMFF brand or a RIFF form type.
pub type FourCc = [u8; 4];

/// Reads a big-endian `u32` at `offset`, or returns `None` when `data` is too
/// short.
#[inline]
pub fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// Reads a little-endian `u32` at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
pub fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Reads a little-endian `u16` at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
pub fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

/// Reads a four-character code at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
pub fn read_fourcc(data: &[u8], offset: usize) -> Option<FourCc> {
    data.get(offset..offset.checked_add(4)?)?.try_into().ok()
}
