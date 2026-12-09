//! EBML element headers and values: the element IDs that the demuxer
//! reads, the variable-size integers, and checked readers of element
//! values.

use std::io;

use crate::input::Input;
use crate::tags::decode_text;

/// The element IDs, with the marker bits, as `libavformat/matroska.h`.
pub(super) mod id {
    pub(in crate::matroska) const EBML: u32 = 0x1A45_DFA3;
    pub(in crate::matroska) const DOC_TYPE: u32 = 0x4282;
    pub(in crate::matroska) const DOC_TYPE_VERSION: u32 = 0x4287;
    pub(in crate::matroska) const EBML_MAX_ID_LENGTH: u32 = 0x42F2;
    pub(in crate::matroska) const EBML_MAX_SIZE_LENGTH: u32 = 0x42F3;
    pub(in crate::matroska) const VOID: u32 = 0xEC;
    pub(in crate::matroska) const CRC32: u32 = 0xBF;

    pub(in crate::matroska) const SEGMENT: u32 = 0x1853_8067;
    pub(in crate::matroska) const SEEK_HEAD: u32 = 0x114D_9B74;
    pub(in crate::matroska) const INFO: u32 = 0x1549_A966;
    pub(in crate::matroska) const TRACKS: u32 = 0x1654_AE6B;
    pub(in crate::matroska) const CUES: u32 = 0x1C53_BB6B;
    pub(in crate::matroska) const TAGS: u32 = 0x1254_C367;
    pub(in crate::matroska) const ATTACHMENTS: u32 = 0x1941_A469;
    pub(in crate::matroska) const CHAPTERS: u32 = 0x1043_A770;
    pub(in crate::matroska) const CLUSTER: u32 = 0x1F43_B675;

    pub(in crate::matroska) const SEEK: u32 = 0x4DBB;
    pub(in crate::matroska) const SEEK_ID: u32 = 0x53AB;
    pub(in crate::matroska) const SEEK_POSITION: u32 = 0x53AC;

    pub(in crate::matroska) const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
    pub(in crate::matroska) const DURATION: u32 = 0x4489;
    pub(in crate::matroska) const TITLE: u32 = 0x7BA9;
    pub(in crate::matroska) const MUXING_APP: u32 = 0x4D80;
    pub(in crate::matroska) const WRITING_APP: u32 = 0x5741;
    pub(in crate::matroska) const DATE_UTC: u32 = 0x4461;

    pub(in crate::matroska) const TRACK_ENTRY: u32 = 0xAE;
    pub(in crate::matroska) const TRACK_NUMBER: u32 = 0xD7;
    pub(in crate::matroska) const TRACK_UID: u32 = 0x73C5;
    pub(in crate::matroska) const TRACK_TYPE: u32 = 0x83;
    pub(in crate::matroska) const CODEC_ID: u32 = 0x86;
    pub(in crate::matroska) const CODEC_PRIVATE: u32 = 0x63A2;
    pub(in crate::matroska) const CODEC_DELAY: u32 = 0x56AA;
    pub(in crate::matroska) const NAME: u32 = 0x536E;
    pub(in crate::matroska) const LANGUAGE: u32 = 0x22_B59C;
    pub(in crate::matroska) const LANGUAGE_BCP47: u32 = 0x22_B59D;
    pub(in crate::matroska) const DEFAULT_DURATION: u32 = 0x23_E383;
    pub(in crate::matroska) const TRACK_TIMESTAMP_SCALE: u32 = 0x23_314F;
    pub(in crate::matroska) const FLAG_DEFAULT: u32 = 0x88;
    pub(in crate::matroska) const FLAG_FORCED: u32 = 0x55AA;
    pub(in crate::matroska) const FLAG_HEARING_IMPAIRED: u32 = 0x55AB;
    pub(in crate::matroska) const FLAG_VISUAL_IMPAIRED: u32 = 0x55AC;
    pub(in crate::matroska) const FLAG_TEXT_DESCRIPTIONS: u32 = 0x55AD;
    pub(in crate::matroska) const FLAG_ORIGINAL: u32 = 0x55AE;
    pub(in crate::matroska) const FLAG_COMMENTARY: u32 = 0x55AF;
    pub(in crate::matroska) const MAX_BLOCK_ADDITION_ID: u32 = 0x55EE;
    pub(in crate::matroska) const BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
    pub(in crate::matroska) const BLOCK_ADD_ID_VALUE: u32 = 0x41F0;
    pub(in crate::matroska) const BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
    pub(in crate::matroska) const BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;
    pub(in crate::matroska) const CONTENT_ENCODINGS: u32 = 0x6D80;
    pub(in crate::matroska) const CONTENT_ENCODING: u32 = 0x6240;
    pub(in crate::matroska) const CONTENT_ENCODING_SCOPE: u32 = 0x5032;
    pub(in crate::matroska) const CONTENT_ENCODING_TYPE: u32 = 0x5033;
    pub(in crate::matroska) const CONTENT_COMPRESSION: u32 = 0x5034;
    pub(in crate::matroska) const CONTENT_COMP_ALGO: u32 = 0x4254;
    pub(in crate::matroska) const CONTENT_COMP_SETTINGS: u32 = 0x4255;
    pub(in crate::matroska) const CONTENT_ENCRYPTION: u32 = 0x5035;
    pub(in crate::matroska) const CONTENT_ENC_KEY_ID: u32 = 0x47E2;

    pub(in crate::matroska) const VIDEO: u32 = 0xE0;
    pub(in crate::matroska) const PIXEL_WIDTH: u32 = 0xB0;
    pub(in crate::matroska) const PIXEL_HEIGHT: u32 = 0xBA;
    pub(in crate::matroska) const DISPLAY_WIDTH: u32 = 0x54B0;
    pub(in crate::matroska) const DISPLAY_HEIGHT: u32 = 0x54BA;
    pub(in crate::matroska) const DISPLAY_UNIT: u32 = 0x54B2;
    pub(in crate::matroska) const FLAG_INTERLACED: u32 = 0x9A;
    pub(in crate::matroska) const FIELD_ORDER: u32 = 0x9D;
    pub(in crate::matroska) const STEREO_MODE: u32 = 0x53B8;
    pub(in crate::matroska) const ALPHA_MODE: u32 = 0x53C0;
    pub(in crate::matroska) const FRAME_RATE: u32 = 0x23_83E3;
    pub(in crate::matroska) const COLOUR: u32 = 0x55B0;
    pub(in crate::matroska) const MATRIX_COEFFICIENTS: u32 = 0x55B1;
    pub(in crate::matroska) const RANGE: u32 = 0x55B9;
    pub(in crate::matroska) const TRANSFER_CHARACTERISTICS: u32 = 0x55BA;
    pub(in crate::matroska) const PRIMARIES: u32 = 0x55BB;
    pub(in crate::matroska) const MAX_CLL: u32 = 0x55BC;
    pub(in crate::matroska) const MAX_FALL: u32 = 0x55BD;
    pub(in crate::matroska) const MASTERING_METADATA: u32 = 0x55D0;
    pub(in crate::matroska) const PRIMARY_R_X: u32 = 0x55D1;
    pub(in crate::matroska) const LUMINANCE_MAX: u32 = 0x55D9;
    pub(in crate::matroska) const LUMINANCE_MIN: u32 = 0x55DA;
    pub(in crate::matroska) const PROJECTION: u32 = 0x7670;
    pub(in crate::matroska) const PROJECTION_TYPE: u32 = 0x7671;
    pub(in crate::matroska) const PROJECTION_PRIVATE: u32 = 0x7672;
    pub(in crate::matroska) const PROJECTION_POSE_YAW: u32 = 0x7673;
    pub(in crate::matroska) const PROJECTION_POSE_PITCH: u32 = 0x7674;
    pub(in crate::matroska) const PROJECTION_POSE_ROLL: u32 = 0x7675;

    pub(in crate::matroska) const AUDIO: u32 = 0xE1;
    pub(in crate::matroska) const SAMPLING_FREQUENCY: u32 = 0xB5;
    pub(in crate::matroska) const OUTPUT_SAMPLING_FREQUENCY: u32 = 0x78B5;
    pub(in crate::matroska) const CHANNELS: u32 = 0x9F;
    pub(in crate::matroska) const BIT_DEPTH: u32 = 0x6264;

    pub(in crate::matroska) const ATTACHED_FILE: u32 = 0x61A7;
    pub(in crate::matroska) const FILE_DESCRIPTION: u32 = 0x467E;
    pub(in crate::matroska) const FILE_NAME: u32 = 0x466E;
    pub(in crate::matroska) const FILE_MEDIA_TYPE: u32 = 0x4660;
    pub(in crate::matroska) const FILE_DATA: u32 = 0x465C;
    pub(in crate::matroska) const FILE_UID: u32 = 0x46AE;

    pub(in crate::matroska) const EDITION_ENTRY: u32 = 0x45B9;
    pub(in crate::matroska) const CHAPTER_ATOM: u32 = 0xB6;
    pub(in crate::matroska) const CHAPTER_UID: u32 = 0x73C4;
    pub(in crate::matroska) const CHAPTER_TIME_START: u32 = 0x91;
    pub(in crate::matroska) const CHAPTER_TIME_END: u32 = 0x92;
    pub(in crate::matroska) const CHAPTER_DISPLAY: u32 = 0x80;
    pub(in crate::matroska) const CHAP_STRING: u32 = 0x85;

    pub(in crate::matroska) const TAG: u32 = 0x7373;
    pub(in crate::matroska) const TARGETS: u32 = 0x63C0;
    pub(in crate::matroska) const TARGET_TYPE: u32 = 0x63CA;
    pub(in crate::matroska) const TAG_TRACK_UID: u32 = 0x63C5;
    pub(in crate::matroska) const TAG_CHAPTER_UID: u32 = 0x63C4;
    pub(in crate::matroska) const TAG_ATTACHMENT_UID: u32 = 0x63C6;
    pub(in crate::matroska) const SIMPLE_TAG: u32 = 0x67C8;
    pub(in crate::matroska) const TAG_NAME: u32 = 0x45A3;
    pub(in crate::matroska) const TAG_STRING: u32 = 0x4487;
    pub(in crate::matroska) const TAG_LANGUAGE: u32 = 0x447A;
    pub(in crate::matroska) const TAG_DEFAULT: u32 = 0x4484;
    pub(in crate::matroska) const TAG_DEFAULT_BUG: u32 = 0x44B4;

    pub(in crate::matroska) const CUE_POINT: u32 = 0xBB;
    pub(in crate::matroska) const CUE_TRACK_POSITIONS: u32 = 0xB7;
    pub(in crate::matroska) const CUE_CLUSTER_POSITION: u32 = 0xF1;

    pub(in crate::matroska) const CLUSTER_TIMESTAMP: u32 = 0xE7;
    pub(in crate::matroska) const SIMPLE_BLOCK: u32 = 0xA3;
    pub(in crate::matroska) const BLOCK_GROUP: u32 = 0xA0;
    pub(in crate::matroska) const BLOCK: u32 = 0xA1;
    pub(in crate::matroska) const BLOCK_DURATION: u32 = 0x9B;
    pub(in crate::matroska) const REFERENCE_BLOCK: u32 = 0xFB;
    pub(in crate::matroska) const BLOCK_ADDITIONS: u32 = 0x75A1;
    pub(in crate::matroska) const BLOCK_MORE: u32 = 0xA6;
    pub(in crate::matroska) const BLOCK_ADD_ID: u32 = 0xEE;
    pub(in crate::matroska) const BLOCK_ADDITIONAL: u32 = 0xA5;
}

/// Returns `true` for the ID of an element that can only be a child of the
/// Segment (or the EBML header of the next segment). It ends a Cluster of
/// unknown size.
pub(super) fn is_top_level(element: u32) -> bool {
    matches!(
        element,
        id::EBML
            | id::SEGMENT
            | id::SEEK_HEAD
            | id::INFO
            | id::TRACKS
            | id::CUES
            | id::TAGS
            | id::ATTACHMENTS
            | id::CHAPTERS
            | id::CLUSTER
    )
}

/// The header of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    /// The element ID with its marker bits.
    pub(super) id: u32,
    /// The length of the ID and the size fields.
    pub(super) len: u8,
    /// The size of the element data. `None` for an unknown size.
    pub(super) size: Option<u64>,
}

/// Reads an element ID: 1 to 4 bytes, with the marker bits. Returns the ID
/// and its length.
pub(super) fn read_id(data: &[u8]) -> Option<(u32, usize)> {
    let first = *data.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || first == 0xFF {
        return None;
    }
    let bytes = data.get(..len)?;
    let value = bytes.iter().fold(0u32, |v, &b| (v << 8) | u32::from(b));
    Some((value, len))
}

/// Reads a variable-size integer: 1 to 8 bytes, without the marker bit.
/// Returns the value and its length.
pub(super) fn read_vint(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    let bytes = data.get(..len)?;
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let value = bytes
        .iter()
        .skip(1)
        .fold(u64::from(first & mask), |v, &b| (v << 8) | u64::from(b));
    Some((value, len))
}

/// Reads an element size. Returns `None` in the first field for an
/// unknown size (all value bits set), and the length of the field.
pub(super) fn read_size(data: &[u8]) -> Option<(Option<u64>, usize)> {
    let (value, len) = read_vint(data)?;
    let all_ones = (1u64 << (7 * len as u32)) - 1;
    Some(((value != all_ones).then_some(value), len))
}

/// Reads an element header from the start of `data`.
pub(super) fn parse_header(data: &[u8]) -> Option<Header> {
    let (id, id_len) = read_id(data)?;
    let (size, size_len) = read_size(data.get(id_len..)?)?;
    Some(Header {
        id,
        len: u8::try_from(id_len + size_len).ok()?,
        size,
    })
}

/// Reads the element header at `offset` of the input. Returns `None` at the
/// end of the input or for bytes that are not an element header.
pub(super) fn read_header(input: &mut Input<'_>, offset: u64) -> io::Result<Option<Header>> {
    let data = input.peek(offset, 12)?;
    Ok(parse_header(data))
}

/// The children of a master element in memory: `(id, data)` pairs. A child
/// that is larger than the rest of the parent (a cut element) or that has
/// an unknown size gets the rest of the parent, and is the last child.
pub(super) struct Children<'a> {
    rest: &'a [u8],
}

/// Iterates over the children of the master element data `data`.
pub(super) fn children(data: &[u8]) -> Children<'_> {
    Children { rest: data }
}

impl<'a> Iterator for Children<'a> {
    type Item = (u32, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let Some(header) = parse_header(self.rest) else {
            self.rest = &[];
            return None;
        };
        let body = self.rest.get(usize::from(header.len)..).unwrap_or(&[]);
        let size = header
            .size
            .and_then(|size| usize::try_from(size).ok())
            .filter(|&size| size <= body.len());
        match size {
            Some(size) => {
                let (data, rest) = body.split_at(size);
                self.rest = rest;
                Some((header.id, data))
            }
            None => {
                self.rest = &[];
                Some((header.id, body))
            }
        }
    }
}

/// Reads an unsigned integer element. `None` for more than 8 bytes; 0 for
/// an empty element.
pub(super) fn uint(data: &[u8]) -> Option<u64> {
    if data.len() > 8 {
        return None;
    }
    Some(data.iter().fold(0u64, |v, &b| (v << 8) | u64::from(b)))
}

/// Reads a float element: 4 or 8 bytes, or 0 for an empty element. `None`
/// for other sizes.
pub(super) fn float(data: &[u8]) -> Option<f64> {
    match data.len() {
        0 => Some(0.0),
        4 => Some(f64::from(f32::from_be_bytes(data.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

/// Reads a string element as FFmpeg does: up to the first NUL byte, as
/// UTF-8, or as Latin-1 when it is not valid UTF-8.
pub(super) fn string(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    decode_text(data.get(..end).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ids_and_sizes() {
        assert_eq!(read_id(&[0x1A, 0x45, 0xDF, 0xA3]), Some((id::EBML, 4)));
        assert_eq!(read_id(&[0xA3]), Some((id::SIMPLE_BLOCK, 1)));
        assert_eq!(read_id(&[0x08, 0, 0, 0, 0]), None);
        assert_eq!(read_id(&[0xFF]), None);
        assert_eq!(read_id(&[0x1A, 0x45]), None);
        assert_eq!(read_size(&[0x81]), Some((Some(1), 1)));
        assert_eq!(read_size(&[0x40, 0x02]), Some((Some(2), 2)));
        assert_eq!(read_size(&[0xFF]), Some((None, 1)));
        assert_eq!(
            read_size(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]),
            Some((None, 8))
        );
        assert_eq!(
            read_size(&[0x01, 0, 0, 0, 0, 0, 0x01, 0x00]),
            Some((Some(256), 8))
        );
        assert_eq!(read_size(&[0x00]), None);
        assert_eq!(read_size(&[]), None);
        assert_eq!(
            parse_header(&[
                0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF
            ]),
            Some(Header {
                id: id::SEGMENT,
                len: 12,
                size: None
            })
        );
    }

    #[test]
    fn reads_values() {
        assert_eq!(uint(&[]), Some(0));
        assert_eq!(uint(&[0x0F, 0x42, 0x40]), Some(1_000_000));
        assert_eq!(uint(&[0; 9]), None);
        assert_eq!(float(&[0x44, 0x7C, 0x00, 0x00]), Some(1008.0));
        assert_eq!(float(&1008.5f64.to_be_bytes()), Some(1008.5));
        assert_eq!(float(&[0, 0]), None);
        assert_eq!(string(b"eng\0xx"), "eng");
        assert_eq!(string(b"caf\xe9"), "café");
    }

    #[test]
    fn iterates_children() {
        // Two children, then one cut child.
        let data = [0xD7, 0x81, 0x01, 0x83, 0x81, 0x02, 0x86, 0x85, b'V', b'_'];
        let list: Vec<_> = children(&data).collect();
        assert_eq!(
            list,
            [
                (id::TRACK_NUMBER, &[1][..]),
                (id::TRACK_TYPE, &[2][..]),
                (id::CODEC_ID, &b"V_"[..])
            ]
        );
        assert_eq!(children(&[0x00, 0x81]).count(), 0);
    }
}
