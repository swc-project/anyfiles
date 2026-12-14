//! ID3v2.2, ID3v2.3, and ID3v2.4 tags.

mod frames;
#[cfg(test)]
pub(crate) mod tests;

use std::borrow::Cow;
use std::io::Read;

use memchr::memmem;

use crate::PictureMode;
use crate::input::{Input, Reader};
use crate::tags::{ParsedBlock, Picture, TagBlockKind};

use self::frames::{State, picture};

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

/// Parses a whole ID3v2 tag, from its header to its end, with a new budget.
/// See [`parse_with_budget`].
#[cfg(test)]
pub(crate) fn parse(
    data: &[u8],
    options: ParseOptions,
) -> std::result::Result<Option<ParsedBlock>, TooLarge> {
    parse_with_budget(data, options, &mut Budget::new(options.max_tag_bytes))
}

/// Parses a whole ID3v2 tag, from its header to its end. Returns `None` when
/// `data` is not an ID3v2 tag or its version is not 2, 3, or 4. A frame that
/// is not valid ends the tag; the frames before it are kept. The tags of one
/// file share `budget`, so that the limit covers all of them.
pub(crate) fn parse_with_budget(
    data: &[u8],
    options: ParseOptions,
    budget: &mut Budget,
) -> std::result::Result<Option<ParsedBlock>, TooLarge> {
    budget.too_large = None;
    let parsed = parse_frames(data, options, budget);
    match budget.too_large {
        Some(size) => Err(TooLarge(size)),
        None => Ok(parsed),
    }
}

/// The decompressed bytes that the frames of the tags of a file can still
/// use. All the frames share one budget, so that a small tag cannot fill the
/// memory with many compressed frames, and many tags cannot add up to more
/// than the limit.
pub(crate) struct Budget {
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
    /// Makes a budget of `max` bytes for each kind of storage.
    pub(crate) fn new(max: u64) -> Self {
        Self {
            max,
            left: max,
            genre_left: max,
            text_left: max,
            too_large: None,
        }
    }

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

    let mut state = State::new(major);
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
                        picture.payload_offset = Some(end - picture.size);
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
