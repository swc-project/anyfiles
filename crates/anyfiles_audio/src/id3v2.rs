//! ID3v2.2, ID3v2.3, and ID3v2.4 tags.

use std::borrow::Cow;
use std::io::Read;

use memchr::memmem;

use crate::PictureMode;
use crate::input::{Input, Reader};
use crate::tags::{ParsedBlock, Picture, PictureType, TagBlockKind, TagKey, push, push_pair};
use crate::text::{latin1, trim_end, utf8, utf16, visit_id3_genres};

/// The size of the header of an ID3v2 tag.
pub(crate) const HEADER_LEN: u64 = 10;

/// Returns the size of the ID3v2 tag that starts with `header`, including
/// its header and footer, or `None` when `header` is not an ID3v2 header.
pub(crate) fn tag_len(header: &[u8]) -> Option<u64> {
    let header = header.get(..10)?;
    if !header.starts_with(b"ID3") || header[3] == 0xff || header[4] == 0xff {
        return None;
    }
    let size = synchsafe(&header[6..10])?;
    let footer = if header[3] == 4 && header[5] & 0x10 != 0 {
        10
    } else {
        0
    };
    Some(HEADER_LEN + u64::from(size) + footer)
}

/// Returns the size of the ID3v2.4 tag whose footer is `footer`: a tag
/// appended to the end of a file. The size includes the header and the
/// footer.
pub(crate) fn footer_tag_len(footer: &[u8]) -> Option<u64> {
    let footer = footer.get(..10)?;
    if !footer.starts_with(b"3DI") || footer[3] != 4 || footer[4] == 0xff || footer[5] & 0x10 == 0 {
        return None;
    }
    Some(2 * HEADER_LEN + u64::from(synchsafe(&footer[6..10])?))
}

/// Decodes a 28-bit "synchsafe" integer: 4 bytes with 7 bits each.
fn synchsafe(bytes: &[u8]) -> Option<u32> {
    if bytes.len() != 4 || bytes.iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    Some(bytes.iter().fold(0, |acc, &b| (acc << 7) | u32::from(b)))
}

/// Reverses the unsynchronisation scheme: removes each zero byte after a
/// 0xFF byte.
fn resync(data: &[u8]) -> Cow<'_, [u8]> {
    if data.len() < 32 {
        let escapes = data
            .windows(2)
            .enumerate()
            .filter_map(|(i, pair)| (pair == b"\xff\0").then_some(i));
        return copy_without_escapes(data, escapes);
    }
    copy_without_escapes(data, memmem::find_iter(data, b"\xff\0"))
}

fn copy_without_escapes(data: &[u8], mut escapes: impl Iterator<Item = usize>) -> Cow<'_, [u8]> {
    let Some(first) = escapes.next() else {
        return Cow::Borrowed(data);
    };
    let mut out = Vec::with_capacity(data.len() - 1);
    let mut start = 0;
    for at in std::iter::once(first).chain(escapes) {
        out.extend_from_slice(&data[start..=at]);
        start = at + 2;
    }
    out.extend_from_slice(&data[start..]);
    Cow::Owned(out)
}

/// The options of a tag parser.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParseOptions {
    pub(crate) pictures: PictureMode,
    /// The maximum size of decompressed frame data or retained tag text.
    pub(crate) max_tag_bytes: u64,
}

/// The error of [`parse`]: the decompressed data of the frames of the tag
/// or retained tag text exceeds [`ParseOptions::max_tag_bytes`].
/// Holds the size that exceeded the limit.
#[derive(Debug, PartialEq)]
pub(crate) struct TooLarge(pub(crate) u64);

/// Parses a whole ID3v2 tag, from its header to its end. Returns `None` when
/// `data` is not an ID3v2 tag or its version is not 2, 3, or 4. A frame that
/// is not valid ends the tag; the frames before it are kept.
pub(crate) fn parse(
    data: &[u8],
    options: ParseOptions,
) -> std::result::Result<Option<ParsedBlock>, TooLarge> {
    let mut budget = Budget {
        max: options.max_tag_bytes,
        left: options.max_tag_bytes,
        genre_left: options.max_tag_bytes,
        text_left: options.max_tag_bytes,
        too_large: None,
    };
    let parsed = parse_frames(data, options, &mut budget);
    let too_large = budget.too_large;
    match too_large {
        Some(size) => Err(TooLarge(size)),
        None => Ok(parsed),
    }
}

/// The decompressed bytes that the frames of a tag can still use. All the
/// frames share one budget, so that a small tag cannot fill the memory
/// with many compressed frames.
struct Budget {
    max: u64,
    left: u64,
    /// The budget for the normalized genre strings and their vector entries.
    genre_left: u64,
    /// The budget for ordinary text values and their owned copies.
    text_left: u64,
    /// The size that exceeded a budget.
    too_large: Option<u64>,
}

impl Budget {
    fn charge_text(&mut self, size: u64) -> std::result::Result<(), TooLarge> {
        self.text_left = self
            .text_left
            .checked_sub(size)
            .ok_or_else(|| TooLarge((self.max - self.text_left).saturating_add(size)))?;
        Ok(())
    }
}

fn parse_frames(data: &[u8], options: ParseOptions, budget: &mut Budget) -> Option<ParsedBlock> {
    tag_len(data)?;
    let major = data[3];
    let flags = data[5];
    if !(2..=4).contains(&major) {
        return None;
    }
    let version = format!("2.{major}");
    let mut parsed = ParsedBlock::new(TagBlockKind::Id3v2, Some(version));
    let size = synchsafe(&data[6..10])? as usize;
    let body = &data[10..data.len().min(10 + size)];
    // ID3v2.2 compression has no defined scheme.
    if major == 2 && flags & 0x40 != 0 {
        return Some(parsed);
    }
    let tag_unsync = flags & 0x80 != 0;
    let body: Cow<'_, [u8]> = if tag_unsync && major < 4 {
        resync(body)
    } else {
        Cow::Borrowed(body)
    };
    let mut pos = 0usize;
    if major >= 3 && flags & 0x40 != 0 {
        let mut reader = Reader::new(&body);
        pos = if major == 3 {
            (reader.u32_be()? as usize).checked_add(4)?
        } else {
            synchsafe(reader.bytes(4)?)? as usize
        };
    }

    let mut state = State {
        major,
        ..State::default()
    };
    let header_len = if major == 2 { 6 } else { 10 };
    // The extended header size can put `pos` near the maximum value.
    while let Some(header) = pos
        .checked_add(header_len)
        .and_then(|end| body.get(pos..end))
    {
        let id_len = if major == 2 { 3 } else { 4 };
        let id = &header[..id_len];
        if !is_frame_id(id) {
            break;
        }
        let size = match major {
            2 => Reader::new(&header[3..6]).u24_be()? as usize,
            3 => Reader::new(&header[4..8]).u32_be()? as usize,
            _ => frame_size_v4(&body, pos)?,
        };
        let start = pos + header_len;
        let Some(frame) = start.checked_add(size).and_then(|end| body.get(start..end)) else {
            break;
        };
        pos = start + size;
        let flags = if major == 2 {
            [0, 0]
        } else {
            [header[8], header[9]]
        };
        let Some(frame) = frame_data(major, flags, tag_unsync, frame, budget) else {
            if budget.too_large.is_some() {
                return None;
            }
            continue;
        };
        let native = std::str::from_utf8(id).ok()?;
        if let Err(TooLarge(size)) =
            state.frame(&mut parsed, native, &frame, options.pictures, budget)
        {
            budget.too_large = Some(size);
            return None;
        }
    }
    state.finish(&mut parsed);
    Some(parsed)
}

/// The size of a tag above which [`read_without_picture_data`] is used.
/// A smaller tag is read in one read.
pub(crate) const SKIP_PICTURES_MIN: u64 = 64 * 1024;

/// The result of [`read_without_picture_data`].
pub(crate) enum Skipped {
    /// A copy of the tag without its picture frames, and the pictures of
    /// these frames without their data.
    Tag(Vec<u8>, Vec<Picture>),
    /// The frames to copy are larger than the limit. Has their size.
    TooLarge(u64),
}

/// Reads the ID3v2 tag of `len` bytes at `offset` without the data of its
/// pictures. Copies each frame other than a picture frame (`APIC`, or `PIC`
/// in ID3v2.2) to a new tag. For each picture frame, reads only the start
/// of the frame when `mode` is [`PictureMode::Info`], and nothing when it is
/// [`PictureMode::None`].
///
/// Returns `None` when the tag has unsynchronisation or is a compressed
/// ID3v2.2 tag, or when an `APIC` frame is compressed or has other format
/// flags. The caller then reads the whole tag.
pub(crate) fn read_without_picture_data(
    input: &mut Input<'_>,
    offset: u64,
    len: u64,
    mode: PictureMode,
    max_tag_bytes: u64,
) -> std::io::Result<Option<Skipped>> {
    let Ok(header) = <[u8; 10]>::try_from(input.peek(offset, 10)?) else {
        return Ok(None);
    };
    let major = header[3];
    let flags = header[5];
    let Some(size) = synchsafe(&header[6..10]) else {
        return Ok(None);
    };
    // In ID3v2.2, the flag 0x40 is compression, which has no defined
    // method.
    if !(2..=4).contains(&major) || flags & 0x80 != 0 || (major == 2 && flags & 0x40 != 0) {
        return Ok(None);
    }
    // ID3v2.2 has 3-byte frame IDs and sizes, and no frame flags.
    let (id_len, header_len, picture_id): (usize, u64, &[u8]) = if major == 2 {
        (3, 6, b"PIC")
    } else {
        (4, 10, b"APIC")
    };
    let body_end = (offset + HEADER_LEN + u64::from(size))
        .min(offset + len)
        .min(input.len());
    let mut out = header.to_vec();
    // The copy has no footer.
    out[5] &= !0x10;
    let mut pos = offset + HEADER_LEN;
    if flags & 0x40 != 0 {
        let Ok(raw) = <[u8; 4]>::try_from(input.peek(pos, 4)?) else {
            return Ok(None);
        };
        let ext_len = if major == 3 {
            u64::from(u32::from_be_bytes(raw)) + 4
        } else {
            match synchsafe(&raw) {
                Some(n) => u64::from(n),
                None => return Ok(None),
            }
        };
        if ext_len > body_end.saturating_sub(pos) {
            return Ok(None);
        }
        if ext_len > max_tag_bytes {
            return Ok(Some(Skipped::TooLarge(ext_len)));
        }
        out.extend(input.read(pos, ext_len)?);
        pos += ext_len;
    }

    let mut pictures = Vec::new();
    // The size of the picture fields that the result keeps: the encoding,
    // the MIME type, the type, and the description. They count for the
    // limit with the copied frames. The picture data does not.
    let mut fields_len = 0u64;
    while pos + header_len <= body_end {
        let frame_header = input.peek(pos, header_len as usize)?;
        if frame_header.len() as u64 != header_len || !is_frame_id(&frame_header[..id_len]) {
            break;
        }
        let id = frame_header[..id_len].to_vec();
        // The format flags of the frame. ID3v2.2 has none.
        let format_flags = frame_header.get(9).copied().unwrap_or(0);
        // The size: 3 bytes in ID3v2.2, and 4 bytes in the later versions.
        let mut raw = [0; 4];
        if major == 2 {
            raw[1..].copy_from_slice(&frame_header[3..6]);
        } else {
            raw.copy_from_slice(&frame_header[4..8]);
        }
        let start = pos + header_len;
        let size = if major <= 3 {
            u64::from(u32::from_be_bytes(raw))
        } else {
            let mut boundary = |size: usize| -> bool {
                let next = start + size as u64;
                if next > body_end {
                    return false;
                }
                let n = (body_end - next).min(4) as usize;
                input
                    .peek(next, n)
                    .is_ok_and(|rest| is_boundary(Some(rest)))
            };
            choose_size_v4(raw, &mut boundary) as u64
        };
        let end = start + size;
        if end > body_end {
            break;
        }
        if id == picture_id {
            if format_flags != 0 {
                return Ok(None);
            }
            if mode == PictureMode::Info {
                let head = input.peek(start, size.min(SKIP_PICTURES_MIN) as usize)?;
                let apic = major > 2;
                let picture = head
                    .split_first()
                    .and_then(|(&encoding, rest)| picture(encoding, rest, apic, PictureMode::Info));
                match picture {
                    // The fields before the data are in `head`.
                    Some(mut picture) if picture.size > 0 || head.len() as u64 == size => {
                        fields_len += head.len() as u64 - picture.size;
                        let kept = out.len() as u64 + fields_len;
                        if kept > max_tag_bytes {
                            return Ok(Some(Skipped::TooLarge(kept)));
                        }
                        picture.size += size - head.len() as u64;
                        pictures.push(picture);
                    }
                    Some(_) => return Ok(None),
                    None => {}
                }
            }
        } else {
            let copy_len = out.len() as u64 + fields_len + header_len + size;
            if copy_len > max_tag_bytes {
                return Ok(Some(Skipped::TooLarge(copy_len)));
            }
            out.extend(input.read(pos, header_len + size)?);
        }
        pos = end;
    }
    let Ok(body_len) = u32::try_from(out.len() - 10) else {
        return Ok(None);
    };
    if body_len >= 1 << 28 {
        return Ok(None);
    }
    for (i, byte) in out[6..10].iter_mut().enumerate() {
        *byte = ((body_len >> (7 * (3 - i))) & 0x7f) as u8;
    }
    Ok(Some(Skipped::Tag(out, pictures)))
}

/// Returns the size of the ID3v2.4 frame at `pos`. The size is a synchsafe
/// integer, but some writers use a plain 32-bit integer. Use the plain value
/// when the synchsafe value does not lead to a frame boundary and the plain
/// value does.
fn frame_size_v4(body: &[u8], pos: usize) -> Option<usize> {
    let raw = body.get(pos + 4..pos + 8)?.try_into().ok()?;
    Some(choose_size_v4(raw, |size| {
        (pos + 10)
            .checked_add(size)
            .is_some_and(|next| is_boundary(body.get(next..)))
    }))
}

/// Chooses between the synchsafe and the plain value of the size `raw` of
/// an ID3v2.4 frame. `is_boundary` tells whether a frame of a size ends at
/// a frame boundary.
fn choose_size_v4(raw: [u8; 4], mut is_boundary: impl FnMut(usize) -> bool) -> usize {
    let plain = u32::from_be_bytes(raw) as usize;
    let Some(synch) = synchsafe(&raw) else {
        return plain;
    };
    let synch = synch as usize;
    if synch != plain && !is_boundary(synch) && is_boundary(plain) {
        return plain;
    }
    synch
}

/// Tells whether `rest`, the bytes of the tag body after a frame, start at
/// a frame boundary: the end of the body, the padding, or a frame ID.
/// `None` is a frame that ends after the body.
fn is_boundary(rest: Option<&[u8]>) -> bool {
    match rest {
        None => false,
        Some([]) | Some([0, ..]) => true,
        Some(rest) => rest.get(..4).is_some_and(is_frame_id),
    }
}

fn is_frame_id(id: &[u8]) -> bool {
    id.iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Removes the extra data of the frame flags and reverses the
/// unsynchronisation and the compression. Returns `None` for an encrypted
/// frame or data that is not valid, and sets `budget.too_large` when the
/// decompressed data is larger than the budget.
fn frame_data<'a>(
    major: u8,
    flags: [u8; 2],
    tag_unsync: bool,
    frame: &'a [u8],
    budget: &mut Budget,
) -> Option<Cow<'a, [u8]>> {
    let format = flags[1];
    let (compressed, encrypted, mut skip, unsync) = match major {
        2 => (false, false, 0, false),
        3 => {
            let compressed = format & 0x80 != 0;
            let encrypted = format & 0x40 != 0;
            let skip = usize::from(compressed) * 4
                + usize::from(encrypted)
                + usize::from(format & 0x20 != 0);
            (compressed, encrypted, skip, false)
        }
        _ => {
            let skip = usize::from(format & 0x40 != 0)
                + usize::from(format & 0x04 != 0)
                + usize::from(format & 0x01 != 0) * 4;
            (
                format & 0x08 != 0,
                format & 0x04 != 0,
                skip,
                tag_unsync || format & 0x02 != 0,
            )
        }
    };
    if encrypted {
        return None;
    }
    skip = skip.min(frame.len());
    let data = &frame[skip..];
    let mut data = if unsync {
        resync(data)
    } else {
        Cow::Borrowed(data)
    };
    if compressed {
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(&data[..])
            .take(budget.left.saturating_add(1))
            .read_to_end(&mut out)
            .ok()?;
        let len = out.len() as u64;
        if len > budget.left {
            budget.too_large = Some(budget.max - budget.left + len);
            return None;
        }
        budget.left -= len;
        data = Cow::Owned(out);
    }
    Some(data)
}

/// Returns the ID3v2.3 name of an ID3v2.2 frame, or `id` itself.
fn normalize_id(id: &str) -> &str {
    match id {
        "TT1" => "TIT1",
        "TT2" => "TIT2",
        "TT3" => "TIT3",
        "TP1" => "TPE1",
        "TP2" => "TPE2",
        "TP3" => "TPE3",
        "TP4" => "TPE4",
        "TAL" => "TALB",
        "TRK" => "TRCK",
        "TPA" => "TPOS",
        "TYE" => "TYER",
        "TDA" => "TDAT",
        "TCO" => "TCON",
        "TCM" => "TCOM",
        "TCR" => "TCOP",
        "TEN" => "TENC",
        "TSS" => "TSSE",
        "TBP" => "TBPM",
        "TRC" => "TSRC",
        "TPB" => "TPUB",
        "TCP" => "TCMP",
        "TXT" => "TEXT",
        "TXX" => "TXXX",
        "COM" => "COMM",
        "ULT" => "USLT",
        "WXX" => "WXXX",
        "PIC" => "APIC",
        _ => id,
    }
}

/// Decodes text of an ID3v2 text encoding: 0 ISO-8859-1, 1 UTF-16 with a
/// byte order mark, 2 UTF-16BE, 3 UTF-8.
fn decode(encoding: u8, data: &[u8]) -> String {
    match encoding {
        1 => utf16(data, false),
        2 => utf16(data, true),
        3 => utf8(data),
        _ => latin1(data),
    }
}

/// Splits `data` at the first terminator of `encoding`: two zero bytes at
/// an even offset for UTF-16, one zero byte otherwise. Returns the text
/// before the terminator and the bytes after it.
fn split_terminated(encoding: u8, data: &[u8]) -> (&[u8], &[u8]) {
    if matches!(encoding, 1 | 2) {
        let mut i = 0;
        while i + 1 < data.len() {
            if data[i] == 0 && data[i + 1] == 0 {
                return (&data[..i], &data[i + 2..]);
            }
            i += 2;
        }
        (data, &[])
    } else {
        match data.iter().position(|&b| b == 0) {
            Some(i) => (&data[..i], &data[i + 1..]),
            None => (data, &[]),
        }
    }
}

/// Decodes a list of terminated strings. Skips the empty strings, so that
/// a run of terminators makes no values.
fn text_values(encoding: u8, mut data: &[u8]) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        while !data.is_empty() {
            let (value, rest) = split_terminated(encoding, data);
            data = rest;
            let value = decode(encoding, value);
            if !trim_end(&value).is_empty() {
                return Some(value);
            }
        }
        None
    })
}

/// Charges for the bytes and String slots before retaining each value.
fn bounded_text_values(
    encoding: u8,
    data: &[u8],
    copies: u64,
    budget: &mut Budget,
) -> std::result::Result<Vec<String>, TooLarge> {
    let mut values = Vec::new();
    for value in text_values(encoding, data) {
        let size = value.capacity() as u64 + size_of::<String>() as u64;
        budget.charge_text(size.saturating_mul(copies))?;
        values.push(value);
    }
    Ok(values)
}

/// The frames that need the other frames of the tag.
#[derive(Default)]
struct State {
    major: u8,
    has_date: bool,
    year: Option<String>,
    day_month: Option<String>,
    has_encoder: bool,
    encoded_by: Option<String>,
}

impl State {
    /// Parses a frame. `native` is the frame ID of the file, and the
    /// entries use it; the mapping uses the ID3v2.3 name.
    fn frame(
        &mut self,
        parsed: &mut ParsedBlock,
        native: &str,
        data: &[u8],
        pictures: PictureMode,
        budget: &mut Budget,
    ) -> std::result::Result<(), TooLarge> {
        let id = normalize_id(native);
        let Some((&encoding, rest)) = data.split_first() else {
            return Ok(());
        };
        match id {
            "TXXX" => {
                let (description, value) = split_terminated(encoding, rest);
                let values = bounded_text_values(encoding, value, 1, budget)?;
                if !values.is_empty() {
                    let key = format!("{native}:{}", decode(encoding, description));
                    // The native entry and its lookup index both own the key.
                    budget.charge_text(2 * (key.capacity() as u64 + size_of::<String>() as u64))?;
                    parsed.push_entry(&key, values);
                }
            }
            "TCON" => {
                let mut values = Vec::new();
                for value in text_values(encoding, rest) {
                    visit_id3_genres(&value, |name| add_genre(parsed, budget, name))?;
                    values.push(value);
                }
                parsed.push_entry(native, values);
            }
            _ if id.starts_with('T') => {
                // The native block, normalized block and merged tags can
                // each own the value.
                let values = bounded_text_values(encoding, rest, 3, budget)?;
                self.text(parsed, id, &values);
                parsed.push_entry(native, values);
            }
            "COMM" | "USLT" => {
                // Encoding, language, description, text.
                let Some(rest) = rest.get(3..) else {
                    return Ok(());
                };
                let (description, text) = split_terminated(encoding, rest);
                let description = decode(encoding, description);
                let text = decode(encoding, text);
                let key = if description.is_empty() {
                    native.to_owned()
                } else {
                    format!("{native}:{description}")
                };
                if id == "USLT" {
                    push(&mut parsed.tags, TagKey::Lyrics, &text);
                } else if !description.starts_with("iTun") {
                    push(&mut parsed.tags, TagKey::Comment, &text);
                }
                parsed.push_entry(&key, [text]);
            }
            "WXXX" => {
                let (description, url) = split_terminated(encoding, rest);
                let key = format!("{native}:{}", decode(encoding, description));
                parsed.push_entry(&key, [latin1(split_terminated(0, url).0)]);
            }
            _ if id.starts_with('W') => {
                parsed.push_entry(native, [latin1(split_terminated(0, data).0)]);
            }
            "APIC" if pictures != PictureMode::None => {
                if let Some(picture) = picture(encoding, rest, self.major > 2, pictures) {
                    parsed.pictures.push(picture);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, parsed: &mut ParsedBlock, id: &str, values: &[String]) {
        let tags = &mut parsed.tags;
        for value in values {
            match id {
                "TIT2" => push(tags, TagKey::Title, value),
                "TPE1" => push(tags, TagKey::Artist, value),
                "TALB" => push(tags, TagKey::Album, value),
                "TPE2" => push(tags, TagKey::AlbumArtist, value),
                "TRCK" => push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value),
                "TPOS" => push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value),
                "TDRC" => {
                    self.has_date = true;
                    push(tags, TagKey::Date, value);
                }
                "TYER" => {
                    self.year.get_or_insert_with(|| value.clone());
                }
                "TDAT" => {
                    self.day_month.get_or_insert_with(|| value.clone());
                }
                "TCOM" => push(tags, TagKey::Composer, value),
                "TCMP" => push(tags, TagKey::Compilation, value),
                "TBPM" => push(tags, TagKey::Bpm, value),
                "TSRC" => push(tags, TagKey::Isrc, value),
                "TCOP" => push(tags, TagKey::Copyright, value),
                "TPUB" => push(tags, TagKey::Publisher, value),
                "TSSE" => {
                    self.has_encoder = true;
                    push(tags, TagKey::Encoder, value);
                }
                "TENC" => {
                    self.encoded_by.get_or_insert_with(|| value.clone());
                }
                _ => {}
            }
        }
    }

    /// Adds the values that depend on more than one frame.
    fn finish(self, parsed: &mut ParsedBlock) {
        if !self.has_date
            && let Some(year) = self.year
        {
            // TDAT has the form DDMM.
            let date = match self.day_month {
                Some(dm) if dm.len() == 4 && dm.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("{}-{}-{}", year.trim(), &dm[2..], &dm[..2])
                }
                _ => year,
            };
            push(&mut parsed.tags, TagKey::Date, &date);
        }
        if !self.has_encoder
            && let Some(encoded_by) = self.encoded_by
        {
            push(&mut parsed.tags, TagKey::Encoder, &encoded_by);
        }
    }
}

/// Accounts for each normalized genre before allocating its string.
fn add_genre(
    parsed: &mut ParsedBlock,
    budget: &mut Budget,
    name: &str,
) -> std::result::Result<(), TooLarge> {
    let name = trim_end(name);
    if !name.is_empty() {
        let size = name.len() as u64 + size_of::<String>() as u64;
        let Some(left) = budget.genre_left.checked_sub(size) else {
            return Err(TooLarge(
                (budget.max - budget.genre_left).saturating_add(size),
            ));
        };
        budget.genre_left = left;
        push(&mut parsed.tags, TagKey::Genre, name);
    }
    Ok(())
}

/// Parses the data of an `APIC` frame after its encoding byte. `apic` is
/// false for an ID3v2.2 `PIC` frame, which has a 3-byte image format in
/// place of a MIME type.
fn picture(encoding: u8, data: &[u8], apic: bool, mode: PictureMode) -> Option<Picture> {
    let (mime_type, rest) = if apic {
        let (mime, rest) = split_terminated(0, data);
        (latin1(mime), rest)
    } else {
        (latin1(data.get(..3)?), data.get(3..)?)
    };
    let (&picture_type, rest) = rest.split_first()?;
    let (description, image) = split_terminated(encoding, rest);
    Some(Picture::new(
        PictureType::from_number(u32::from(picture_type)),
        mime_type,
        crate::text::trim_end(&decode(encoding, description)).to_owned(),
        image,
        mode == PictureMode::Data,
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const OPTIONS: ParseOptions = ParseOptions {
        pictures: PictureMode::Data,
        max_tag_bytes: 1 << 20,
    };

    fn synchsafe_bytes(n: usize) -> [u8; 4] {
        [3, 2, 1, 0].map(|i| ((n >> (7 * i)) & 0x7f) as u8)
    }

    /// Makes an ID3v2 frame of version `major`.
    pub(crate) fn frame(major: u8, id: &str, data: &[u8]) -> Vec<u8> {
        let mut out = id.as_bytes().to_vec();
        match major {
            2 => out.extend(&(data.len() as u32).to_be_bytes()[1..]),
            3 => out.extend((data.len() as u32).to_be_bytes()),
            _ => out.extend(synchsafe_bytes(data.len())),
        }
        if major != 2 {
            out.extend([0, 0]);
        }
        out.extend(data);
        out
    }

    /// Makes a text frame with UTF-8 or ISO-8859-1 text.
    pub(crate) fn text_frame(major: u8, id: &str, text: &str) -> Vec<u8> {
        let encoding = if major == 4 { 3 } else { 0 };
        let mut data = vec![encoding];
        data.extend(text.as_bytes());
        frame(major, id, &data)
    }

    /// Makes a tag of version `major` with `frames` and `padding` bytes of
    /// padding.
    pub(crate) fn tag(major: u8, frames: &[Vec<u8>], padding: usize) -> Vec<u8> {
        let body: Vec<u8> = frames.concat();
        let mut out = vec![b'I', b'D', b'3', major, 0, 0];
        out.extend(synchsafe_bytes(body.len() + padding));
        out.extend(body);
        out.resize(out.len() + padding, 0);
        out
    }

    #[test]
    fn reads_tag_len() {
        assert_eq!(tag_len(b"ID3\x04\0\0\0\0\x01\x00"), Some(138));
        assert_eq!(tag_len(b"ID3\x04\0\x10\0\0\0\x00"), Some(20));
        assert_eq!(tag_len(b"ID3\x04\0\0\0\0\x80\0"), None);
        assert_eq!(tag_len(b"ID3"), None);
    }

    #[test]
    fn removes_only_the_zero_immediately_after_each_ff() {
        let mut data = vec![b'x'; 31];
        data.extend(b"\xff\0\0\xff\xff\0\xff\0\xff");
        data.extend([b'x'; 64]);
        data.extend(b"\xff\0");
        for start in [0, 1, 30, 31, 32] {
            for end in start..=data.len() {
                let input = &data[start..end];
                let expected: Vec<_> = input
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &b)| (b != 0 || i == 0 || input[i - 1] != 0xff).then_some(b))
                    .collect();
                assert_eq!(resync(input), expected, "{start}..{end}");
            }
        }
    }

    #[test]
    fn bounds_genre_normalization_across_frames() {
        let data = tag(
            4,
            &[
                text_frame(4, "TCON", "(17)(13)"),
                text_frame(4, "TCON", "(4)Eurodisco"),
            ],
            0,
        );
        let size = (3 * size_of::<String>() + "RockPopEurodisco".len()) as u64;
        let options = ParseOptions {
            max_tag_bytes: size,
            ..OPTIONS
        };
        let block = parse(&data, options).unwrap().unwrap();
        assert_eq!(block.tags[&TagKey::Genre], ["Rock", "Pop", "Eurodisco"]);
        assert_eq!(block.block.entries[0].values, ["(17)(13)", "(4)Eurodisco"]);
        let options = ParseOptions {
            max_tag_bytes: size - 1,
            ..options
        };
        assert_eq!(parse(&data, options).unwrap_err(), TooLarge(size));
    }

    #[test]
    fn parses_v24() {
        let mut apic = vec![3];
        apic.extend(b"image/png\0\x03cover\0PNGDATA");
        let mut comm = vec![3];
        comm.extend(b"eng\0nice");
        let mut itunes = vec![3];
        itunes.extend(b"engiTunNORM\0 0000");
        let mut txxx = vec![3];
        txxx.extend(b"REPLAYGAIN_TRACK_GAIN\0-6.5 dB");
        let data = tag(
            4,
            &[
                text_frame(4, "TIT2", "Title"),
                text_frame(4, "TPE1", "A\0B"),
                text_frame(4, "TRCK", "3/12"),
                text_frame(4, "TCON", "17"),
                text_frame(4, "TDRC", "2024-05-01"),
                frame(4, "COMM", &comm),
                frame(4, "COMM", &itunes),
                frame(4, "TXXX", &txxx),
                frame(4, "APIC", &apic),
            ],
            100,
        );
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        let tags = &parsed.tags;
        assert_eq!(parsed.block.version.as_deref(), Some("2.4"));
        assert_eq!(tags[&TagKey::Title], ["Title"]);
        assert_eq!(tags[&TagKey::Artist], ["A", "B"]);
        assert_eq!(tags[&TagKey::TrackNumber], ["3"]);
        assert_eq!(tags[&TagKey::TrackTotal], ["12"]);
        assert_eq!(tags[&TagKey::Genre], ["Rock"]);
        assert_eq!(tags[&TagKey::Date], ["2024-05-01"]);
        assert_eq!(tags[&TagKey::Comment], ["nice"]);
        let keys: Vec<&str> = parsed
            .block
            .entries
            .iter()
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                "TIT2",
                "TPE1",
                "TRCK",
                "TCON",
                "TDRC",
                "COMM",
                "COMM:iTunNORM",
                "TXXX:REPLAYGAIN_TRACK_GAIN"
            ]
        );
        assert_eq!(parsed.block.entries[3].values, ["17"]);
        let picture = &parsed.pictures[0];
        assert_eq!(picture.picture_type, PictureType::FrontCover);
        assert_eq!(picture.mime_type, "image/png");
        assert_eq!(picture.description, "cover");
        assert_eq!(picture.data.as_deref(), Some(&b"PNGDATA"[..]));
    }

    #[test]
    fn parses_v23_with_utf16_and_unsync() {
        // UTF-16 with a byte order mark.
        let mut title = vec![1, 0xff, 0xfe];
        title.extend("Tï".encode_utf16().flat_map(u16::to_le_bytes));
        let mut body = [
            frame(3, "TIT2", &title),
            text_frame(3, "TYER", "1999"),
            text_frame(3, "TDAT", "3112"),
            text_frame(3, "TCON", "(13)"),
            text_frame(3, "TENC", "Someone"),
            frame(3, "TALB", &[0, 0xff]),
        ]
        .concat();
        // Insert a zero byte after each 0xFF byte, and set the flag.
        let mut unsync = Vec::new();
        for &b in &body {
            unsync.push(b);
            if b == 0xff {
                unsync.push(0);
            }
        }
        body = unsync;
        let mut data = tag(3, &[body], 0);
        data[5] = 0x80;
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        let tags = &parsed.tags;
        assert_eq!(tags[&TagKey::Title], ["Tï"]);
        assert_eq!(tags[&TagKey::Date], ["1999-12-31"]);
        assert_eq!(tags[&TagKey::Genre], ["Pop"]);
        assert_eq!(tags[&TagKey::Encoder], ["Someone"]);
        assert_eq!(tags[&TagKey::Album], ["ÿ"]);
    }

    #[test]
    fn parses_v22() {
        let mut pic = vec![0];
        pic.extend(b"JPG\x03\0\xff\xd8\xff\xe0");
        let data = tag(2, &[text_frame(2, "TT2", "Old"), frame(2, "PIC", &pic)], 0);
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        assert_eq!(parsed.tags[&TagKey::Title], ["Old"]);
        assert_eq!(parsed.block.entries[0].key, "TT2");
        assert_eq!(parsed.pictures[0].mime_type, "image/jpeg");
        assert_eq!(parsed.pictures[0].size, 4);
    }

    #[test]
    fn reads_plain_frame_sizes_in_v24() {
        // A 200-byte title with a plain 32-bit size, as some writers make.
        let title = "x".repeat(199);
        let mut first = text_frame(4, "TIT2", &title);
        first[4..8].copy_from_slice(&200u32.to_be_bytes());
        let data = tag(4, &[first, text_frame(4, "TALB", "Album")], 0);
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        assert_eq!(parsed.tags[&TagKey::Title], [title]);
        assert_eq!(parsed.tags[&TagKey::Album], ["Album"]);
    }

    #[test]
    fn reads_compressed_frames() {
        let text = b"\0Compressed title";
        let mut compressed = Vec::new();
        {
            use std::io::Write;
            let mut encoder =
                flate2::write::ZlibEncoder::new(&mut compressed, flate2::Compression::fast());
            encoder.write_all(text).unwrap();
            encoder.finish().unwrap();
        }
        // ID3v2.4: compression and a data length indicator.
        let mut data = synchsafe_bytes(text.len()).to_vec();
        data.extend(&compressed);
        let mut f = frame(4, "TIT2", &data);
        f[9] = 0x08 | 0x01;
        let data = tag(4, &[f.clone()], 0);
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        assert_eq!(parsed.tags[&TagKey::Title], ["Compressed title"]);

        // The decompressed data is larger than the limit.
        let small = ParseOptions {
            max_tag_bytes: 10,
            ..OPTIONS
        };
        assert_eq!(parse(&data, small).unwrap_err(), TooLarge(11));
        // Use a non-text frame to isolate the decompression budget.
        f[..4].copy_from_slice(b"PRIV");
        let data = tag(4, &[f.clone()], 0);
        let exact = ParseOptions {
            max_tag_bytes: text.len() as u64,
            ..OPTIONS
        };
        assert!(parse(&data, exact).is_ok());

        // The frames of a tag share the limit.
        // The error has the size of all the frames, so that the caller can
        // compare it with the limit.
        let data = tag(4, &[f.clone(), f], 0);
        assert_eq!(
            parse(&data, exact).unwrap_err(),
            TooLarge(text.len() as u64 + 1)
        );
        let both = ParseOptions {
            max_tag_bytes: text.len() as u64 * 2,
            ..OPTIONS
        };
        assert!(parse(&data, both).is_ok());
    }

    #[test]
    fn skips_pictures_when_asked() {
        let mut apic = vec![0];
        apic.extend(b"image/jpeg\0\x03\0DATA");
        let data = tag(3, &[frame(3, "APIC", &apic)], 0);
        let info = ParseOptions {
            pictures: PictureMode::Info,
            ..OPTIONS
        };
        assert_eq!(parse(&data, info).unwrap().unwrap().pictures[0].data, None);
        let none = ParseOptions {
            pictures: PictureMode::None,
            ..OPTIONS
        };
        assert!(parse(&data, none).unwrap().unwrap().pictures.is_empty());
    }

    #[test]
    fn skips_empty_list_values() {
        let mut body = vec![3];
        body.extend(b"A\0\0\0B\0");
        body.extend([0; 1000]);
        let parsed = parse(&tag(4, &[frame(4, "TPE1", &body)], 0), OPTIONS)
            .unwrap()
            .unwrap();
        assert_eq!(parsed.tags[&TagKey::Artist], ["A", "B"]);
        assert_eq!(parsed.block.entries[0].values, ["A", "B"]);
    }

    #[test]
    fn survives_large_extended_header_sizes() {
        let mut data = b"ID3\x03\x00\x40\0\0\0\x0a".to_vec();
        data.extend([0xff, 0xff, 0xff, 0xf0, 0, 0, 0, 0, 0, 0]);
        let parsed = parse(&data, OPTIONS).unwrap().unwrap();
        assert!(parsed.block.entries.is_empty());
    }

    #[test]
    fn survives_truncation() {
        let data = tag(
            4,
            &[
                text_frame(4, "TIT2", "Title"),
                text_frame(4, "TALB", "Album"),
            ],
            0,
        );
        for len in 0..data.len() {
            let _ = parse(&data[..len], OPTIONS);
        }
    }
}
