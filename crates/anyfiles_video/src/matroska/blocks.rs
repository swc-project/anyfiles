//! The Block and SimpleBlock payloads: the block header, the lacing
//! (`matroska_parse_laces`), and the content encodings of the frames and
//! of `CodecPrivate` (`matroska_decode_buffer`): zlib compression and
//! header stripping.

use std::io::Read;

use super::ebml::read_vint;
use super::header::ContentEncoding;

/// The header of a Block or SimpleBlock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BlockHeader {
    /// The track number.
    pub(super) track: u64,
    /// The timestamp relative to the Cluster timestamp.
    pub(super) relative: i16,
    /// The flags byte.
    pub(super) flags: u8,
    /// The length of the header: the track number, the timestamp, and the
    /// flags.
    pub(super) len: u8,
}

impl BlockHeader {
    /// The lacing: 0 none, 1 Xiph, 2 fixed-size, 3 EBML.
    pub(super) fn lacing(&self) -> u8 {
        (self.flags >> 1) & 3
    }
}

/// Parses the header at the start of a Block or SimpleBlock.
pub(super) fn parse_block_header(data: &[u8]) -> Option<BlockHeader> {
    let (track, n) = read_vint(data)?;
    let rest = data.get(n..n + 3)?;
    Some(BlockHeader {
        track,
        relative: i16::from_be_bytes([rest[0], rest[1]]),
        flags: rest[2],
        len: u8::try_from(n + 3).ok()?,
    })
}

/// Splits the data of a block after its header into frames with the
/// lacing of `lacing`. Returns the frame ranges in `data`, or `None` for a
/// lacing that is not valid.
pub(super) fn laces(data: &[u8], lacing: u8) -> Option<Vec<(usize, usize)>> {
    let (mut offset, sizes) = lace_sizes(data, data.len(), lacing)?;
    let mut frames = Vec::with_capacity(sizes.len());
    for size in sizes {
        frames.push((offset, size));
        offset += size;
    }
    Some(frames)
}

/// The most bytes that the lacing header of block data of `len` bytes can
/// take: the lace count, then up to 254 EBML sizes of 8 bytes, or 254 Xiph
/// sizes with one byte for each 255 bytes of frame data.
pub(super) fn max_lace_header(len: u64) -> u64 {
    len.min(2048 + len / 255)
}

/// Reads the lacing header at the start of `head`, the first bytes of block
/// data of `len` bytes, as `matroska_parse_laces`. Returns the length of
/// the header and the frame sizes, or `None` for a lacing that is not valid
/// or a header that is longer than `head`. The frames follow the header.
pub(super) fn lace_sizes(head: &[u8], len: usize, lacing: u8) -> Option<(usize, Vec<usize>)> {
    if lacing == 0 {
        return Some((0, vec![len]));
    }
    if len == 0 {
        return None;
    }
    let count = usize::from(*head.first()?) + 1;
    let mut offset = 1usize;
    let mut sizes: Vec<usize> = Vec::with_capacity(count);
    match lacing {
        1 => {
            let mut total = 0usize;
            for _ in 0..count - 1 {
                let mut size = 0usize;
                loop {
                    let byte = *head.get(offset)?;
                    if len - offset <= total {
                        return None;
                    }
                    offset += 1;
                    total += usize::from(byte);
                    size += usize::from(byte);
                    if byte != 0xFF {
                        break;
                    }
                }
                sizes.push(size);
            }
            sizes.push((len - offset).checked_sub(total)?);
        }
        2 => {
            let rest = len - offset;
            if !rest.is_multiple_of(count) {
                return None;
            }
            sizes.resize(count, rest / count);
        }
        _ => {
            let (first, n) = read_vint(head.get(offset..)?)?;
            let first = usize::try_from(first)
                .ok()
                .filter(|&v| v <= i32::MAX as usize)?;
            offset += n;
            if offset > len {
                return None;
            }
            let mut total = first;
            // With one frame, FFmpeg replaces the first size with the rest.
            if count > 1 {
                sizes.push(first);
            }
            for _ in 1..count - 1 {
                let (raw, n) = read_vint(head.get(offset..)?)?;
                offset += n;
                if offset > len {
                    return None;
                }
                let bias = (1i64 << (7 * n as u32 - 1)) - 1;
                let delta = raw as i64 - bias;
                let previous = *sizes.last()? as i64;
                let size = previous
                    .checked_add(delta)
                    .filter(|&s| (0..=i64::from(i32::MAX)).contains(&s))?
                    as usize;
                total = total.checked_add(size)?;
                sizes.push(size);
            }
            sizes.push((len - offset).checked_sub(total)?);
        }
    }
    Some((offset, sizes))
}

/// How the frames of a track are encoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum FrameEncoding {
    /// The frames are stored as they are.
    #[default]
    None,
    /// zlib compression.
    Zlib,
    /// The frames lack these leading bytes.
    HeaderStrip(Vec<u8>),
    /// A compression that the reader cannot undo (bzlib or LZO), or
    /// encryption: the frames cannot be parsed.
    Opaque,
}

/// The largest decompressed frame or `CodecPrivate`.
const MAX_DECOMPRESSED: u64 = 64 << 20;

/// The encoding of the frames of a track, as FFmpeg
/// `matroska_parse_content_encodings` decides it. FFmpeg ignores a track
/// with more than one encoding.
pub(super) fn frame_encoding(encodings: &[ContentEncoding]) -> FrameEncoding {
    let [encoding] = encodings else {
        return FrameEncoding::None;
    };
    if encoding.kind != 0 {
        return FrameEncoding::Opaque;
    }
    if encoding.scope & 1 == 0 {
        return FrameEncoding::None;
    }
    match encoding.algo {
        0 => FrameEncoding::Zlib,
        3 if encoding.settings.is_empty() => FrameEncoding::None,
        3 => FrameEncoding::HeaderStrip(encoding.settings.clone()),
        _ => FrameEncoding::Opaque,
    }
}

/// Decodes a frame. Returns `None` when it cannot be decoded.
pub(super) fn decode_frame(encoding: &FrameEncoding, data: &[u8]) -> Option<Vec<u8>> {
    match encoding {
        FrameEncoding::None => Some(data.to_vec()),
        FrameEncoding::Zlib => inflate(data),
        FrameEncoding::HeaderStrip(header) => Some([header.as_slice(), data].concat()),
        FrameEncoding::Opaque => None,
    }
}

/// Decodes the `CodecPrivate` of a track when its encoding has scope 2.
/// FFmpeg drops a `CodecPrivate` that it cannot decode.
pub(super) fn decode_private(encodings: &[ContentEncoding], private: Vec<u8>) -> Vec<u8> {
    let [encoding] = encodings else {
        return private;
    };
    if encoding.kind != 0 || encoding.scope & 2 == 0 || private.is_empty() {
        return private;
    }
    match encoding.algo {
        0 => inflate(&private).unwrap_or_default(),
        3 => [encoding.settings.as_slice(), &private].concat(),
        // FFmpeg decodes bzlib and LZO; this reader keeps the data.
        _ => private,
    }
}

/// Inflates zlib data, up to [`MAX_DECOMPRESSED`] bytes.
fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(MAX_DECOMPRESSED)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_block_headers() {
        let header = parse_block_header(&[0x81, 0xFF, 0xF9, 0x86]).unwrap();
        assert_eq!(header.track, 1);
        assert_eq!(header.relative, -7);
        assert_eq!(header.lacing(), 3);
        assert_eq!(header.len, 4);
        assert_eq!(parse_block_header(&[0x81, 0x00]), None);
        assert_eq!(parse_block_header(&[0x40, 0x02, 0, 0, 0]).unwrap().track, 2);
    }

    #[test]
    fn splits_laces() {
        // No lacing.
        assert_eq!(laces(b"abc", 0), Some(vec![(0, 3)]));
        // Xiph: 3 frames of 2, 256, and 1 bytes.
        let mut xiph = vec![2, 2, 0xFF, 1];
        xiph.extend(std::iter::repeat_n(0u8, 2 + 256 + 1));
        assert_eq!(laces(&xiph, 1), Some(vec![(4, 2), (6, 256), (262, 1)]));
        assert_eq!(laces(&[2, 0xFF, 0xFF], 1), None);
        // Fixed: 2 frames of 3 bytes.
        assert_eq!(laces(&[1, 0, 0, 0, 0, 0, 0], 2), Some(vec![(1, 3), (4, 3)]));
        assert_eq!(laces(&[1, 0, 0, 0], 2), None);
        // EBML: 3 frames of 2, 3 (+1), and 1 bytes.
        let ebml = [2, 0x82, 0xC0, 0, 0, 0, 0, 0, 0];
        assert_eq!(laces(&ebml, 3), Some(vec![(3, 2), (5, 3), (8, 1)]));
        assert_eq!(laces(&[2, 0x82, 0x80, 0], 3), None);
        assert_eq!(laces(&[], 1), None);
    }

    #[test]
    fn reads_lacing_headers() {
        // Only the header is needed: Xiph 2, 256, and 1 bytes after 4.
        assert_eq!(
            lace_sizes(&[2, 2, 0xFF, 1], 263, 1),
            Some((4, vec![2, 256, 1]))
        );
        // The header is longer than the bytes given.
        assert_eq!(lace_sizes(&[2, 2, 0xFF], 263, 1), None);
        // EBML: 2, 3, and 1 bytes after 3.
        assert_eq!(lace_sizes(&[2, 0x82, 0xC0], 9, 3), Some((3, vec![2, 3, 1])));
        assert_eq!(lace_sizes(&[1], 7, 2), Some((1, vec![3, 3])));
        assert_eq!(lace_sizes(&[], 5, 0), Some((0, vec![5])));
        assert_eq!(lace_sizes(&[], 0, 1), None);
        assert_eq!(max_lace_header(100), 100);
        assert_eq!(max_lace_header(255 << 20), 2048 + (1 << 20));
    }

    #[test]
    fn decodes_frames() {
        let encoding = |algo, scope, settings: &[u8]| ContentEncoding {
            scope,
            kind: 0,
            algo,
            settings: settings.to_vec(),
            key_id: Vec::new(),
        };
        let strip = [encoding(3, 1, &[0, 0, 1])];
        let decoded = decode_frame(&frame_encoding(&strip), &[0x65, 0x88]).unwrap();
        assert_eq!(decoded, [0, 0, 1, 0x65, 0x88]);

        let mut compressor =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        compressor.write_all(b"OpusHead").unwrap();
        let compressed = compressor.finish().unwrap();
        let zlib = [encoding(0, 3, &[])];
        assert_eq!(frame_encoding(&zlib), FrameEncoding::Zlib);
        assert_eq!(
            decode_frame(&FrameEncoding::Zlib, &compressed).unwrap(),
            b"OpusHead"
        );
        assert_eq!(decode_private(&zlib, compressed), b"OpusHead");
        assert_eq!(decode_private(&zlib, b"bad".to_vec()), b"");
        assert_eq!(decode_frame(&FrameEncoding::Zlib, b"bad"), None);

        let encrypted = [ContentEncoding {
            kind: 1,
            ..encoding(0, 1, &[])
        }];
        assert_eq!(frame_encoding(&encrypted), FrameEncoding::Opaque);
        assert_eq!(
            frame_encoding(&[encoding(3, 1, &[]), encoding(3, 1, &[])]),
            FrameEncoding::None
        );
        assert_eq!(
            frame_encoding(&[encoding(1, 1, &[])]),
            FrameEncoding::Opaque
        );
    }
}
