//! Detection of video formats.

use std::io;
use std::path::Path;

use crate::source::{ByteSource, FileSource, MAX_PREFIX_LEN, read_prefix};
use crate::{FourCc, isobmff::FileType, read_fourcc, read_u32_be, riff};

crate::macros::define_formats! {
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
/// The size of an M2TS packet: a 4-byte arrival timestamp and an MPEG-TS
/// packet.
const M2TS_PACKET_SIZE: usize = 4 + MPEG_TS_PACKET_SIZE;
/// Brand prefixes of ISO BMFF files that hold MP4 video.
const MP4_BRAND_PREFIXES: [&[u8]; 8] = [
    b"iso", b"mp4", b"avc", b"dash", b"M4V", b"mmp4", b"f4v", b"MSNV",
];
/// The major brands of M4A and other audio files, which the audio family
/// detects (`audio::detect`).
const AUDIO_BRANDS: [FourCc; 4] = [*b"M4A ", *b"M4B ", *b"M4P ", *b"F4A "];
/// The brands of HEIF and AVIF images, which the image family detects
/// (`image::detect`) in any position of the `ftyp` box.
const IMAGE_BRANDS: [FourCc; 8] = [
    *b"avif", *b"avis", *b"heic", *b"heix", *b"heim", *b"heis", *b"hevc", *b"hevx",
];
/// Major brands of camera files and of CMAF: Sony XAVC, Fujifilm, Canon,
/// and CMAF tracks.
const CAMERA_BRANDS: [FourCc; 5] = [*b"XAVC", *b"XFVC", *b"CAEP", *b"cmfc", *b"cmf2"];
/// The top-level boxes that start a QuickTime file without an `ftyp` box,
/// and that follow the `ftyp` box of a movie file.
const MOVIE_TOP_LEVEL_BOXES: [FourCc; 7] = [
    *b"moov", *b"mdat", *b"wide", *b"free", *b"skip", *b"pnot", *b"uuid",
];
/// The boxes that come first in a `moov` box.
const MOVIE_CHILD_BOXES: [FourCc; 7] = [
    *b"mvhd", *b"trak", *b"udta", *b"cmov", *b"prfl", *b"iods", *b"meta",
];

/// The number of leading bytes that [`detect`] needs for most files: the
/// sync bytes of the first four M2TS packets.
const DETECT_PREFIX_LEN: usize = 4 + M2TS_PACKET_SIZE * 3 + 1;

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value can grow when more bytes are available.
///
/// The value is 581 bytes, or the size of the `ftyp` box and the header of
/// the next box when `data` starts with a longer `ftyp` box, or the size of
/// the EBML header when `data` starts with a longer one. The maximum value is
/// 16 MiB.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    let header_end = match (read_u32_be(data, 0), read_fourcc(data, 4)) {
        (Some(size), Some(box_type)) if &box_type == b"ftyp" => usize::try_from(size)
            .unwrap_or(usize::MAX)
            .saturating_add(8),
        _ => ebml_header_end(data),
    };
    header_end.clamp(DETECT_PREFIX_LEN, MAX_PREFIX_LEN)
}

/// The end of the EBML header when `data` starts with one, or 0.
fn ebml_header_end(data: &[u8]) -> usize {
    let Some(rest) = data.strip_prefix(EBML_MAGIC) else {
        return 0;
    };
    let Some((size, width)) = read_ebml_size(rest) else {
        return 0;
    };
    usize::try_from(size)
        .unwrap_or(usize::MAX)
        .saturating_add(EBML_MAGIC.len() + width)
}

/// Identifies the video format of `source`. Reads only the leading bytes that
/// [`detect_prefix_len`] asks for.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<VideoFormat>> {
    Ok(detect(&read_prefix(source, detect_prefix_len)?))
}

/// Identifies the video format of the file at `path`. Reads only the leading
/// bytes that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<VideoFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Identifies the video format of `data` from its leading bytes.
///
/// 581 bytes are enough for every supported format, except for an ISO BMFF
/// file with a longer `ftyp` box and a WebM or Matroska file with a longer
/// EBML header. [`detect`] reads the whole `ftyp` box and the type of the
/// next box, or the whole EBML header (see [`detect_prefix_len`]). MPEG
/// transport streams need at least two packets to be identified: 377 bytes
/// for 188-byte packets, and 389 bytes for the 192-byte packets of M2TS,
/// which start with a 4-byte arrival timestamp. `detect` checks the sync byte
/// of up to four packets.
pub fn detect(data: &[u8]) -> Option<VideoFormat> {
    if let Some(ftyp) = FileType::parse(data) {
        return detect_isobmff(data, &ftyp);
    }
    if is_quicktime_without_ftyp(data) {
        return Some(VideoFormat::Mov);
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

/// Identifies an ISO BMFF file from its `ftyp` box. The major brand decides
/// first. A file with another major brand, for example a camera brand, is a
/// video file when a compatible brand is a video brand or when a movie box
/// follows the `ftyp` box. Audio (M4A) and image (HEIF, AVIF) brands belong
/// to the other families.
fn detect_isobmff(data: &[u8], ftyp: &FileType<'_>) -> Option<VideoFormat> {
    if AUDIO_BRANDS.contains(&ftyp.major_brand)
        || IMAGE_BRANDS.iter().any(|brand| ftyp.has_brand(brand))
    {
        return None;
    }
    if let Some(format) = video_brand(&ftyp.major_brand) {
        return Some(format);
    }
    if CAMERA_BRANDS.contains(&ftyp.major_brand) {
        return Some(VideoFormat::Mp4);
    }
    if ftyp
        .compatible_brands()
        .any(|brand| video_brand(&brand).is_some())
    {
        return Some(VideoFormat::Mp4);
    }
    // The box after the `ftyp` box.
    let next = usize::try_from(read_u32_be(data, 0)?).ok()?;
    let box_type = read_fourcc(data, next.checked_add(4)?)?;
    MOVIE_TOP_LEVEL_BOXES
        .contains(&box_type)
        .then_some(VideoFormat::Mp4)
}

/// The format of a major brand of a video file, or `None` for other brands.
fn video_brand(brand: &FourCc) -> Option<VideoFormat> {
    if brand == b"qt  " {
        return Some(VideoFormat::Mov);
    }
    if brand.starts_with(b"3gp") || brand.starts_with(b"3g2") {
        return Some(VideoFormat::ThreeGp);
    }
    MP4_BRAND_PREFIXES
        .iter()
        .any(|prefix| brand.starts_with(prefix))
        .then_some(VideoFormat::Mp4)
}

/// Checks for a QuickTime file without an `ftyp` box: the first box is a
/// movie box, a `wide`, `free`, `skip`, or `pnot` box, or the media data.
/// A `moov` box must start with one of its usual child boxes. Another box
/// must be followed by a box of the same kind when the data has its header.
/// A box can have a 64-bit size: the size field is 1, and the size follows
/// the box type.
fn is_quicktime_without_ftyp(data: &[u8]) -> bool {
    let (Some(size), Some(box_type)) = (read_u32_be(data, 0), read_fourcc(data, 4)) else {
        return false;
    };
    if !MOVIE_TOP_LEVEL_BOXES[..6].contains(&box_type) {
        return false;
    }
    // The size of the box and the size of its header.
    let (size, header_len) = if size == 1 && &box_type != b"mdat" {
        // The 64-bit size must cover the header of 16 bytes.
        match data
            .get(8..16)
            .and_then(|size| <[u8; 8]>::try_from(size).ok())
        {
            Some(size) if u64::from_be_bytes(size) >= 16 => (u64::from_be_bytes(size), 16usize),
            _ => return false,
        }
    } else {
        (u64::from(size), 8usize)
    };
    if &box_type == b"moov" {
        // The first child box follows the header.
        return size >= (header_len + 8) as u64
            && read_fourcc(data, header_len + 4)
                .is_some_and(|child| MOVIE_CHILD_BOXES.contains(&child));
    }
    // A size of 1 is a 64-bit size, and a size of 0 extends to the end of
    // the file. Both are valid for `mdat` without the following size check.
    if size < 8 {
        return &box_type == b"mdat" && size <= 1;
    }
    let Ok(next) = usize::try_from(size) else {
        return true;
    };
    match read_fourcc(data, next.saturating_add(4)) {
        Some(next_type) => MOVIE_TOP_LEVEL_BOXES.contains(&next_type) || &next_type == b"ftyp",
        None => next >= data.len(),
    }
}

/// Reads the `DocType` element of the EBML header to tell WebM from
/// Matroska. The header can hold other elements, for example a `Void`
/// element, before the `DocType`.
fn detect_ebml(data: &[u8]) -> VideoFormat {
    match read_ebml_doc_type(data) {
        Some(b"webm") => VideoFormat::Webm,
        _ => VideoFormat::Matroska,
    }
}

/// Walks the elements of the EBML header that starts `data`, and returns the
/// body of the `DocType` element. A header that is cut short ends the walk.
fn read_ebml_doc_type(data: &[u8]) -> Option<&[u8]> {
    let (_, header, _) = read_ebml_element(data)?;
    let mut elements = header;
    while !elements.is_empty() {
        let (id, body, rest) = read_ebml_element(elements)?;
        if id == EBML_DOC_TYPE_ID {
            return Some(body);
        }
        elements = rest;
    }
    None
}

/// Reads an EBML element: its ID, its body, and the bytes after it. The EBML
/// header element, which starts a file, can be cut short: its body then ends
/// where `data` ends.
fn read_ebml_element(data: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let id_width = ebml_vint_width(*data.first()?).filter(|width| *width <= 4)?;
    let id = data.get(..id_width)?;
    let (size, size_width) = read_ebml_size(data.get(id_width..)?)?;
    let body_start = id_width + size_width;
    let body = data.get(body_start..)?;
    let size = usize::try_from(size).ok()?;
    if id == EBML_MAGIC {
        return Some((id, body.get(..size).unwrap_or(body), &[]));
    }
    let (body, rest) = body.split_at_checked(size)?;
    Some((id, body, rest))
}

/// The width of a variable-length integer, from its first byte.
fn ebml_vint_width(first: u8) -> Option<usize> {
    let width = first.leading_zeros() as usize + 1;
    (width <= 8).then_some(width)
}

/// Reads a variable-length element size: the value and the width in bytes.
fn read_ebml_size(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    let width = ebml_vint_width(first)?;
    let mut size = u64::from(first) & (0xff >> width);
    for &byte in data.get(1..width)? {
        size = (size << 8) | u64::from(byte);
    }
    Some((size, width))
}

/// Checks the sync bytes of MPEG-TS packets of 188 bytes, and of M2TS
/// packets of 192 bytes.
fn is_mpeg_ts(data: &[u8]) -> bool {
    has_sync_bytes(data, 0, MPEG_TS_PACKET_SIZE) || has_sync_bytes(data, 4, M2TS_PACKET_SIZE)
}

/// Whether `data` has the sync byte 0x47 at `start` and then every
/// `packet_size` bytes, for at least two and at most four packets.
fn has_sync_bytes(data: &[u8], start: usize, packet_size: usize) -> bool {
    let mut packets = 0;
    for offset in (start..data.len()).step_by(packet_size).take(4) {
        if data.get(offset) != Some(&0x47) {
            return false;
        }
        packets += 1;
    }
    packets >= 2
}

/// Returns the detection samples of the video family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, VideoFormat)> {
    // Two MPEG transport stream packets of 188 bytes and the first byte of a
    // third packet. Only the sync bytes are set.
    let mut ts = [0u8; 188 * 2 + 1];
    ts[0] = 0x47;
    ts[188] = 0x47;
    ts[188 * 2] = 0x47;
    // Two M2TS packets of 192 bytes: a 4-byte timestamp and an MPEG-TS
    // packet.
    let mut m2ts = Vec::new();
    for packet in 0..2u8 {
        m2ts.extend([0, 0, 0, packet, 0x47, 0x1f, 0xff, 0x10 + packet]);
        m2ts.extend([0xff; 184]);
    }

    let cases: &[(&[u8], VideoFormat)] = &[
        (b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypmp42\0\0\0\0mp42", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypqt  \0\0\x02\0qt  ", VideoFormat::Mov),
        (b"\0\0\0\x14ftyp3gp5\0\0\0\0", VideoFormat::ThreeGp),
        (b"\0\0\0\x18ftypXAVC\0\0\0\0XAVCmp42", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypcmfc\0\0\0\0cmfc", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypNIKO\0\0\0\0isom", VideoFormat::Mp4),
        (
            b"\0\0\0\x10ftypabcd\0\0\0\0\0\0\0\x08moov",
            VideoFormat::Mp4,
        ),
        (b"\0\0\0\x10moov\0\0\0\x08mvhd", VideoFormat::Mov),
        (b"\0\0\0\x08wide\0\0\0\x08mdat", VideoFormat::Mov),
        (
            b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01\x42\x82\x84webm",
            VideoFormat::Webm,
        ),
        (
            b"\x1a\x45\xdf\xa3\xa3\x42\x86\x81\x01\x42\x82\x88matroska",
            VideoFormat::Matroska,
        ),
        (b"RIFF\0\0\0\0AVI LIST", VideoFormat::Avi),
        (b"FLV\x01\x05\0\0\0\x09", VideoFormat::Flv),
        (b"\0\0\x01\xba\x44\0\x04", VideoFormat::MpegPs),
        (&ts, VideoFormat::MpegTs),
        (&m2ts, VideoFormat::MpegTs),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::CountingSource;

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
            assert_eq!(detect_source(&mut &data[..]).unwrap(), Some(format));
        }
    }

    #[test]
    fn reads_long_file_type_boxes() {
        // A 600-byte `ftyp` box with an unknown brand, then a `moov` box.
        let mut data = 600u32.to_be_bytes().to_vec();
        data.extend(b"ftypNIKO\0\0\0\0");
        while data.len() < 600 {
            data.extend(b"NIKO");
        }
        data.extend(b"\0\0\0\x08moov");
        data.resize(4096, 0);
        assert_eq!(detect(&data), Some(VideoFormat::Mp4));
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(VideoFormat::Mp4));
        assert_eq!(source.bytes_read(), 608);

        // A video brand first, and an image brand at the end of the box.
        data[16..20].copy_from_slice(b"isom");
        data[596..600].copy_from_slice(b"avif");
        assert_eq!(detect(&data), None);
        assert_eq!(detect_source(&mut data.as_slice()).unwrap(), None);
    }

    /// An EBML header with a `Void` element of `padding` bytes before the
    /// `DocType` element, and the start of a segment.
    fn padded_ebml(doc_type: &[u8], padding: usize) -> Vec<u8> {
        // The ID and size of the `Void` element take 2 bytes (`0xEC`, then a
        // one-byte size) when the padding is below 127 bytes, else 3 bytes.
        let void = if padding < 127 {
            let mut void = vec![0xec, 0x80 | padding as u8];
            void.resize(2 + padding, 0);
            void
        } else {
            let mut void = vec![0xec, 0x40 | (padding >> 8) as u8, padding as u8];
            void.resize(3 + padding, 0);
            void
        };
        let mut header =
            b"\x42\x86\x81\x01\x42\xf7\x81\x01\x42\xf2\x81\x04\x42\xf3\x81\x08".to_vec();
        header.extend(void);
        header.extend(b"\x42\x82");
        header.push(0x80 | doc_type.len() as u8);
        header.extend(doc_type);
        header.extend(b"\x42\x87\x81\x04\x42\x85\x81\x02");
        let mut data = EBML_MAGIC.to_vec();
        // The size of the header, as a two-byte variable-length integer.
        data.extend([0x40 | (header.len() >> 8) as u8, header.len() as u8]);
        data.extend(header);
        data.extend(b"\x18\x53\x80\x67\x01\0\0\0\0\0\0\0");
        data
    }

    #[test]
    fn reads_the_doc_type_after_padding() {
        for padding in [0, 54, 126, 127, 1000] {
            for (doc_type, format) in [
                (&b"webm"[..], VideoFormat::Webm),
                (&b"matroska"[..], VideoFormat::Matroska),
            ] {
                let data = padded_ebml(doc_type, padding);
                assert_eq!(detect(&data), Some(format), "{format} {padding}");
                assert_eq!(
                    crate::detect(&data),
                    Some(crate::Format::Video(format)),
                    "{format} {padding}"
                );
                let mut source = CountingSource::new(data.as_slice());
                assert_eq!(detect_source(&mut source).unwrap(), Some(format));
                assert_eq!(
                    crate::detect_source(&mut CountingSource::new(data.as_slice())).unwrap(),
                    Some(crate::Format::Video(format))
                );
            }
        }
    }

    #[test]
    fn reads_a_long_ebml_header() {
        // The `DocType` element ends after the 581 bytes of a short prefix.
        let data = padded_ebml(b"webm", 2000);
        assert!(data.len() > DETECT_PREFIX_LEN);
        assert_eq!(
            detect(&data[..DETECT_PREFIX_LEN]),
            Some(VideoFormat::Matroska)
        );
        let header_end = data.len() - 12;
        assert_eq!(detect_prefix_len(&data), header_end);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(VideoFormat::Webm));
        assert_eq!(source.bytes_read(), header_end as u64);
    }

    #[test]
    fn detects_quicktime_without_ftyp_with_extended_size_boxes() {
        // A `free` box of 24 bytes, then `moov` and `mdat`. The compact and
        // the extended size forms give the same results.
        let moov = b"\0\0\0\x10moov\0\0\0\x08mvhd";
        let mdat = b"\0\0\0\x08mdat";
        let mut compact = b"\0\0\0\x18free".to_vec();
        compact.resize(24, 0);
        let mut extended = b"\0\0\0\x01free\0\0\0\0\0\0\0\x18".to_vec();
        extended.resize(24, 0);
        for mut data in [compact, extended] {
            data.extend(moov);
            data.extend(mdat);
            assert_eq!(detect(&data), Some(VideoFormat::Mov));
            assert_eq!(
                crate::detect(&data),
                Some(crate::Format::Video(VideoFormat::Mov))
            );
            assert_eq!(
                detect_source(&mut data.as_slice()).unwrap(),
                Some(VideoFormat::Mov)
            );
        }

        // A box that is larger than the data, here 4 GiB and 8 bytes.
        let mut large = b"\0\0\0\x01free\0\0\0\x01\0\0\0\x08".to_vec();
        large.resize(64, 0);
        assert_eq!(detect(&large), Some(VideoFormat::Mov));

        // An extended `moov` box with its usual first child, and without it.
        let moov = b"\0\0\0\x01moov\0\0\0\0\0\0\0\x18\0\0\0\x08mvhd";
        assert_eq!(detect(moov), Some(VideoFormat::Mov));
        let moov = b"\0\0\0\x01moov\0\0\0\0\0\0\0\x18\0\0\0\x08abcd";
        assert_eq!(detect(moov), None);

        // The extended size must cover the header, and the header must be
        // complete.
        let mut data = b"\0\0\0\x01free\0\0\0\0\0\0\0\x08".to_vec();
        data.extend(mdat);
        assert_eq!(detect(&data), None);
        assert_eq!(detect(b"\0\0\0\x01free\0\0\0\0"), None);
        let mut data = b"\0\0\0\x01free\0\0\0\0\0\0\0\x18".to_vec();
        data.resize(24, 0);
        data.extend(b"\0\0\0\x08abcd");
        assert_eq!(detect(&data), None);
    }

    #[test]
    fn reads_four_packets() {
        // Three packets, and a fourth packet with a bad sync byte.
        let mut ts = vec![0u8; 4096];
        for packet in 0..3 {
            ts[packet * MPEG_TS_PACKET_SIZE] = 0x47;
        }
        assert_eq!(detect(&ts[..512]), Some(VideoFormat::MpegTs));
        assert_eq!(detect(&ts), None);
        let mut source = CountingSource::new(ts.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), None);
        assert_eq!(source.bytes_read(), 581);

        // The same for M2TS packets.
        let mut m2ts = vec![0u8; 4096];
        for packet in 0..3 {
            m2ts[4 + packet * M2TS_PACKET_SIZE] = 0x47;
        }
        assert_eq!(detect(&m2ts[..580]), Some(VideoFormat::MpegTs));
        assert_eq!(detect(&m2ts), None);
        m2ts[4 + 3 * M2TS_PACKET_SIZE] = 0x47;
        assert_eq!(detect(&m2ts), Some(VideoFormat::MpegTs));
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"\x47"), None);
        assert_eq!(detect(b"\0\0\0\0\x47"), None);
        assert_eq!(detect(&[0; 1024]), None);
        assert_eq!(detect(b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"), None);
        assert_eq!(detect(b"RIFF\x24\0\0\0WAVEfmt "), None);
        assert_eq!(detect(b"\0\0\0\x18ftypM4B \0\0\0\0M4B mp42"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic"), None);
        assert_eq!(detect(b"\0\0\0\x10ftypabcd\0\0\0\0\0\0\0\x08meta"), None);
        assert_eq!(detect(b"\0\0\0\x10moov\0\0\0\x08abcd"), None);
        assert_eq!(detect(b"\0\0\0\x08free\0\0\0\x08abcd"), None);
        assert_eq!(detect(b"\0\0\0\x04free"), None);
    }
}
