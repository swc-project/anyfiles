//! High-performance video format processing.

#![deny(unsafe_code)]

use anyformat_core::{isobmff::FileType, riff};

anyformat_core::define_formats! {
    /// A video format that [`detect`] can identify.
    pub enum VideoFormat {
        /// MPEG-4 Part 14.
        Mp4 => ("mp4", "video/mp4", ["mp4", "m4v"]),
        /// QuickTime File Format.
        Mov => ("mov", "video/quicktime", ["mov", "qt"]),
        /// 3GPP and 3GPP2 multimedia files.
        ThreeGp => ("3gp", "video/3gpp", ["3gp", "3g2"]),
        /// WebM.
        Webm => ("webm", "video/webm", ["webm"]),
        /// Matroska.
        Matroska => ("mkv", "video/x-matroska", ["mkv"]),
        /// Audio Video Interleave.
        Avi => ("avi", "video/x-msvideo", ["avi"]),
        /// Flash Video.
        Flv => ("flv", "video/x-flv", ["flv"]),
        /// MPEG transport stream.
        MpegTs => ("ts", "video/mp2t", ["ts", "m2ts", "mts"]),
        /// MPEG program stream.
        MpegPs => ("mpg", "video/mpeg", ["mpg", "mpeg"]),
    }
}

const EBML_MAGIC: &[u8] = b"\x1a\x45\xdf\xa3";
const EBML_DOC_TYPE_ID: &[u8] = b"\x42\x82";
const MPEG_TS_PACKET_SIZE: usize = 188;
/// Brand prefixes of ISO BMFF files that hold MP4 video.
const MP4_BRAND_PREFIXES: [&[u8]; 8] = [
    b"iso", b"mp4", b"avc", b"dash", b"M4V", b"mmp4", b"f4v", b"MSNV",
];

/// Identifies the video format of `data` from its leading bytes.
///
/// 512 bytes are enough for every supported format. MPEG transport streams
/// need at least two packets (377 bytes) to be identified.
pub fn detect(data: &[u8]) -> Option<VideoFormat> {
    if let Some(ftyp) = FileType::parse(data) {
        return detect_isobmff(&ftyp);
    }
    if data.starts_with(EBML_MAGIC) {
        return Some(detect_ebml(data));
    }
    if riff::form_type(data) == Some(*b"AVI ") {
        return Some(VideoFormat::Avi);
    }
    if data.starts_with(b"FLV\x01") {
        return Some(VideoFormat::Flv);
    }
    if data.starts_with(b"\0\0\x01\xba") {
        return Some(VideoFormat::MpegPs);
    }
    if is_mpeg_ts(data) {
        return Some(VideoFormat::MpegTs);
    }
    None
}

fn detect_isobmff(ftyp: &FileType<'_>) -> Option<VideoFormat> {
    let brand = &ftyp.major_brand;
    if brand == b"qt  " {
        return Some(VideoFormat::Mov);
    }
    if brand.starts_with(b"3gp") || brand.starts_with(b"3g2") {
        return Some(VideoFormat::ThreeGp);
    }
    if MP4_BRAND_PREFIXES
        .iter()
        .any(|prefix| brand.starts_with(prefix))
    {
        return Some(VideoFormat::Mp4);
    }
    None
}

/// Reads the EBML `DocType` element to tell WebM from Matroska.
fn detect_ebml(data: &[u8]) -> VideoFormat {
    let header = &data[..data.len().min(64)];
    let doc_type = header
        .windows(EBML_DOC_TYPE_ID.len())
        .position(|window| window == EBML_DOC_TYPE_ID)
        .and_then(|pos| read_ebml_string(&header[pos + EBML_DOC_TYPE_ID.len()..]));
    match doc_type {
        Some(b"webm") => VideoFormat::Webm,
        _ => VideoFormat::Matroska,
    }
}

/// Reads a string element body that starts with a variable-length size.
fn read_ebml_string(data: &[u8]) -> Option<&[u8]> {
    let first = *data.first()?;
    let width = first.leading_zeros() as usize + 1;
    if width > 8 {
        return None;
    }
    let mut size = u64::from(first) & (0xff >> width);
    for &byte in data.get(1..width)? {
        size = (size << 8) | u64::from(byte);
    }
    let size = usize::try_from(size).ok()?;
    data.get(width..width.checked_add(size)?)
}

fn is_mpeg_ts(data: &[u8]) -> bool {
    let mut packets = 0;
    for offset in (0..data.len()).step_by(MPEG_TS_PACKET_SIZE).take(4) {
        if data[offset] != 0x47 {
            return false;
        }
        packets += 1;
    }
    packets >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("detect_cases.rs");

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
        }
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"\x47"), None);
        assert_eq!(detect(b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"), None);
        assert_eq!(detect(b"RIFF\x24\0\0\0WAVEfmt "), None);
    }
}
