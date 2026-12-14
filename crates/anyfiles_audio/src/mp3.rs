//! MPEG audio files: the frame headers, the Xing, Info, VBRI, and LAME
//! headers, and the ID3v2, APE, and ID3v1 tags at the end.

use memchr::{memchr, memchr_iter};

use crate::info::{
    ChannelMode, Codec, Context, DurationMode, FormatDetails, Mp3Details, MpegVersion, Stream,
    VbrHeader, bitrate,
};
use crate::input::{Reader, Result};
use crate::tags::ParsedBlock;
use crate::{ape, id3v1, id3v2};

/// The number of bytes after the ID3v2 tag in which the parser looks for the
/// first frame, in three steps. Most files have the first frame at the
/// start, so the first step is small.
const SYNC_SEARCH_LENS: [u64; 3] = [4 * 1024, 64 * 1024, 256 * 1024];

/// The fields of an MPEG audio frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameHeader {
    pub(crate) version: MpegVersion,
    pub(crate) layer: u8,
    pub(crate) bitrate: u32,
    pub(crate) sample_rate: u32,
    pub(crate) channel_mode: ChannelMode,
    /// The size of the frame in bytes, including the header.
    pub(crate) frame_len: u32,
    /// The number of samples in each channel.
    pub(crate) samples: u32,
    /// The size of the padding of this frame in bytes.
    padding: u32,
}

impl FrameHeader {
    /// Parses a 4-byte frame header. Returns `None` for a header that is not
    /// valid or that uses the free bitrate.
    pub(crate) fn parse(bytes: &[u8]) -> Option<Self> {
        Self::parse_any(bytes).filter(|header| header.bitrate > 0)
    }

    /// Parses a 4-byte frame header. A header with the free bitrate has a
    /// bitrate and a frame size of 0; see [`Self::with_free_len`].
    fn parse_any(bytes: &[u8]) -> Option<Self> {
        let &[b0, b1, b2, b3, ..] = bytes else {
            return None;
        };
        if b0 != 0xff || b1 & 0xe0 != 0xe0 {
            return None;
        }
        let version = match (b1 >> 3) & 0b11 {
            0b00 => MpegVersion::V2_5,
            0b10 => MpegVersion::V2,
            0b11 => MpegVersion::V1,
            _ => return None,
        };
        let layer = match (b1 >> 1) & 0b11 {
            0b01 => 3,
            0b10 => 2,
            0b11 => 1,
            _ => return None,
        };
        let bitrate_index = usize::from(b2 >> 4);
        let rate_index = usize::from((b2 >> 2) & 0b11);
        if bitrate_index == 15 || rate_index == 3 {
            return None;
        }
        // A padding slot has 4 bytes in Layer I and 1 byte in the others.
        let padding = u32::from((b2 >> 1) & 1) * if layer == 1 { 4 } else { 1 };
        let channel_mode = match b3 >> 6 {
            0 => ChannelMode::Stereo,
            1 => ChannelMode::JointStereo,
            2 => ChannelMode::DualChannel,
            _ => ChannelMode::Mono,
        };
        const V1: [[u16; 14]; 3] = [
            [
                32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
            ],
            [
                32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
            ],
            [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ],
        ];
        const V2: [[u16; 14]; 2] = [
            [
                32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
            ],
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ];
        let kbps = match (bitrate_index, version) {
            (0, _) => 0,
            (_, MpegVersion::V1) => V1[usize::from(layer - 1)][bitrate_index - 1],
            _ => V2[usize::from(layer != 1)][bitrate_index - 1],
        };
        let base_rate = [44100, 48000, 32000][rate_index];
        let sample_rate = match version {
            MpegVersion::V1 => base_rate,
            MpegVersion::V2 => base_rate / 2,
            _ => base_rate / 4,
        };
        let bitrate = u32::from(kbps) * 1000;
        let samples = match (layer, version) {
            (1, _) => 384,
            (2, _) | (3, MpegVersion::V1) => 1152,
            _ => 576,
        };
        let frame_len = match (bitrate, layer) {
            (0, _) => 0,
            (_, 1) => 12 * bitrate / sample_rate * 4 + padding,
            _ => samples / 8 * bitrate / sample_rate + padding,
        };
        Some(Self {
            version,
            layer,
            bitrate,
            sample_rate,
            channel_mode,
            frame_len,
            samples,
            padding,
        })
    }

    /// Sets the frame size and the bitrate of a header with the free
    /// bitrate from `base`, the frame size without padding.
    fn with_free_len(self, base: u32) -> Self {
        let bitrate = u64::from(base) * 8 * u64::from(self.sample_rate) / u64::from(self.samples);
        Self {
            bitrate: u32::try_from(bitrate).unwrap_or(u32::MAX),
            frame_len: base + self.padding,
            ..self
        }
    }

    /// Returns true when `other` can be the next frame of the same stream.
    fn matches(&self, other: &Self) -> bool {
        self.version == other.version
            && self.layer == other.layer
            && self.sample_rate == other.sample_rate
    }

    /// The offset of the Xing header in the frame: after the header and the
    /// side information.
    fn xing_offset(&self) -> usize {
        let mono = self.channel_mode == ChannelMode::Mono;
        match (self.version, mono) {
            (MpegVersion::V1, false) => 36,
            (MpegVersion::V1, true) | (_, false) => 21,
            (_, true) => 13,
        }
    }
}

/// The fields of a Xing, Info, or VBRI header.
#[derive(Debug, Default, PartialEq, Eq)]
struct VbrInfo {
    header: Option<VbrHeader>,
    frames: Option<u32>,
    bytes: Option<u32>,
    encoder: Option<String>,
    /// The encoder delay and padding of the LAME tag, in samples.
    gapless: Option<(u32, u32)>,
}

/// Parses the Xing, Info, or VBRI header of the first frame.
fn vbr_info(header: &FrameHeader, frame: &[u8]) -> VbrInfo {
    let offset = header.xing_offset();
    if let Some(tag) = frame.get(offset..offset + 4)
        && (tag == b"Xing" || tag == b"Info")
    {
        return xing(frame, offset, tag == b"Xing").unwrap_or_default();
    }
    if frame.get(36..40) == Some(b"VBRI") {
        // Version, delay, quality, bytes, frames.
        let mut reader = Reader::new(&frame[40..]);
        if let (Some(_), Some(_), Some(_), Some(bytes), Some(frames)) = (
            reader.u16_be(),
            reader.u16_be(),
            reader.u16_be(),
            reader.u32_be(),
            reader.u32_be(),
        ) {
            return VbrInfo {
                header: Some(VbrHeader::Vbri),
                frames: Some(frames),
                bytes: Some(bytes),
                ..VbrInfo::default()
            };
        }
    }
    VbrInfo::default()
}

fn xing(frame: &[u8], offset: usize, vbr: bool) -> Option<VbrInfo> {
    let mut reader = Reader::new(frame.get(offset + 4..)?);
    let flags = reader.u32_be()?;
    let mut info = VbrInfo {
        header: Some(if vbr {
            VbrHeader::Xing
        } else {
            VbrHeader::Info
        }),
        ..VbrInfo::default()
    };
    if flags & 1 != 0 {
        info.frames = Some(reader.u32_be()?);
    }
    if flags & 2 != 0 {
        info.bytes = Some(reader.u32_be()?);
    }
    if flags & 4 != 0 {
        reader.skip(100)?;
    }
    if flags & 8 != 0 {
        reader.skip(4)?;
    }
    // The LAME tag: a 9-byte encoder name, then 12 bytes of other fields,
    // then the encoder delay and padding as two 12-bit values.
    let Some(name) = reader.bytes(9) else {
        return Some(info);
    };
    let name = String::from_utf8_lossy(name);
    let name = name.trim_end_matches(['\0', ' ']);
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        info.encoder = Some(name.to_owned());
        if (name.starts_with("LAME") || name.starts_with("Lavc") || name.starts_with("Lavf"))
            && let Some(bytes) = reader.skip(12).and_then(|()| reader.array::<3>())
        {
            let delay = (u32::from(bytes[0]) << 4) | u32::from(bytes[1] >> 4);
            let padding = (u32::from(bytes[1] & 0x0f) << 8) | u32::from(bytes[2]);
            info.gapless = Some((delay, padding));
        }
    }
    Some(info)
}

/// The largest frame size without padding with the free bitrate. The
/// largest bitrate of Layer III, 640 kbit/s, at 8 kHz gives 5760 bytes.
const MAX_FREE_LEN: usize = 8 * 1024;

fn first_sync_byte(data: &[u8]) -> Option<usize> {
    // Most files start at the frame header, so bypass SIMD dispatch.
    if data.first() == Some(&0xff) {
        Some(0)
    } else {
        memchr(0xff, data)
    }
}

/// Returns the frame size without padding of the free-bitrate frame
/// `header` at `at`: the distance to the next header of the same stream,
/// without the padding of the frame.
fn free_len(data: &[u8], at: usize, header: &FrameHeader) -> Option<u32> {
    let start = at + 4;
    let end = data.len().min(start + MAX_FREE_LEN);
    let next = memchr_iter(0xff, &data[start..end])
        .map(|i| start + i)
        .find(|&i| {
            FrameHeader::parse_any(&data[i..]).is_some_and(|next| {
                next.bitrate == 0
                    && header.matches(&next)
                    && next.channel_mode == header.channel_mode
            })
        })?;
    u32::try_from(next - at)
        .ok()?
        .checked_sub(header.padding)
        .filter(|&len| len > 0)
}

/// Finds the first frame: a valid header followed by a header of the same
/// stream, or by the end of the audio. When `guess` is true, the format is
/// a guess, so a header at the end, which random data often has, is not
/// enough.
fn find_first_frame(
    data: &[u8],
    data_offset: u64,
    audio_end: u64,
    guess: bool,
) -> Option<(usize, FrameHeader)> {
    let mut pos = 0;
    while let Some(i) = first_sync_byte(data.get(pos..)?) {
        let at = pos + i;
        pos = at + 1;
        let Some(header) = FrameHeader::parse_any(&data[at..]) else {
            continue;
        };
        if header.bitrate == 0 {
            // The free bitrate: the next header gives the frame size.
            if let Some(base) = free_len(data, at, &header) {
                return Some((at, header.with_free_len(base)));
            }
            continue;
        }
        let next = at + header.frame_len as usize;
        if data_offset + next as u64 >= audio_end {
            if guess {
                continue;
            }
            return Some((at, header));
        }
        if let Some(next_header) = data.get(next..).and_then(FrameHeader::parse)
            && header.matches(&next_header)
        {
            return Some((at, header));
        }
    }
    None
}

/// Reads an ID3v2.4 tag that ends at `audio_end`, with a footer, and moves
/// `audio_end` to its start. Puts its block first in `trailing`. Returns
/// true when there is such a tag.
fn read_appended_id3v2(
    cx: &mut Context<'_, '_>,
    start: u64,
    audio_end: &mut u64,
    trailing: &mut Vec<ParsedBlock>,
) -> Result<bool> {
    if *audio_end < start + 20 {
        return Ok(false);
    }
    let footer = cx.input.peek(*audio_end - 10, 10)?;
    let Some(len) = id3v2::footer_tag_len(footer) else {
        return Ok(false);
    };
    let Some(tag_start) = audio_end.checked_sub(len).filter(|&s| s >= start) else {
        return Ok(false);
    };
    // The header must give the same size.
    if id3v2::tag_len(cx.input.peek(tag_start, 10)?) != Some(len) {
        return Ok(false);
    }
    let before = cx.blocks.len();
    cx.read_id3v2(tag_start, len)?;
    let blocks: Vec<ParsedBlock> = cx.blocks.drain(before..).collect();
    trailing.splice(0..0, blocks);
    *audio_end = tag_start;
    Ok(true)
}

pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    // The tags at the end: [audio][ID3v2][APE][ID3v1], where the ID3v2 tag
    // can also come after the APE tag.
    let mut audio_end = cx.input.len();
    let mut trailing = Vec::new();
    let tags = cx.tags();
    if audio_end >= start + id3v1::LEN {
        let tag = cx.input.peek(audio_end - id3v1::LEN, id3v1::LEN as usize)?;
        if id3v1::is_tag(tag) {
            let parsed = if tags { id3v1::parse(tag) } else { None };
            if let Some(parsed) = parsed {
                cx.check_limit(id3v1::LEN)?;
                trailing.push(parsed);
            }
            audio_end -= id3v1::LEN;
        }
    }
    // An ID3v2.4 tag with a footer can be appended after the audio, before
    // or after an APE tag.
    // An APE tag before this tag is read after it, so the file-order index of
    // the pictures of this tag is not known yet: keep their data until
    // `read_info` selects the picture.
    let leading_unread = std::mem::replace(&mut cx.leading_unread, true);
    let appended_id3 = read_appended_id3v2(cx, start, &mut audio_end, &mut trailing);
    cx.leading_unread = leading_unread;
    let appended_id3 = appended_id3?;
    if audio_end >= start + ape::FOOTER_LEN {
        let data = cx
            .input
            .peek(audio_end - ape::FOOTER_LEN, ape::FOOTER_LEN as usize)?;
        if let Some(footer) = ape::footer(data, audio_end).filter(|f| f.start >= start) {
            if cx.tags() {
                let items = cx.read_tag(footer.items_start, footer.items_len)?;
                let max = cx.options.max_tag_bytes;
                match ape::parse(&footer, &items, cx.pictures(), max) {
                    Ok(parsed) => trailing.insert(0, parsed),
                    Err(ape::TooLarge(size)) => cx.check_limit(size)?,
                }
            }
            audio_end = footer.start;
        }
    }
    if !appended_id3 {
        read_appended_id3v2(cx, start, &mut audio_end, &mut trailing)?;
    }

    let mut found = None;
    for search_len in SYNC_SEARCH_LENS {
        let search_len = search_len.min(audio_end.saturating_sub(start));
        let data = cx.input.read(start, search_len)?;
        found = find_first_frame(&data, start, audio_end, cx.guess);
        if found.is_some() || start + search_len >= audio_end {
            break;
        }
    }
    let Some((offset, header)) = found else {
        return cx.invalid("no MPEG audio frame was found");
    };
    let first = start + offset as u64;
    let frame = cx.input.read(first, u64::from(header.frame_len))?;
    let vbr = vbr_info(&header, &frame);

    let mut stream = Stream {
        codec: match header.layer {
            3 => Some(Codec::Mp3),
            2 => Some(Codec::Mp2),
            _ => None,
        },
        sample_rate: Some(header.sample_rate),
        channels: Some(if header.channel_mode == ChannelMode::Mono {
            1
        } else {
            2
        }),
        details: Some(FormatDetails::Mp3(Mp3Details {
            mpeg_version: header.version,
            layer: header.layer,
            channel_mode: header.channel_mode,
            vbr_header: vbr.header,
            encoder: vbr.encoder.clone(),
        })),
        ..Stream::default()
    };

    // A Xing, Info, or VBRI frame has no audio.
    let audio_start = if vbr.header.is_some() {
        first + u64::from(header.frame_len)
    } else {
        first
    };
    let audio_bytes = audio_end.saturating_sub(audio_start);
    let samples = u64::from(header.samples);
    if let Some(frames) = vbr.frames.filter(|&n| n > 0) {
        let mut total = u64::from(frames) * samples;
        if let Some((delay, padding)) = vbr.gapless {
            total = total.saturating_sub(u64::from(delay) + u64::from(padding));
        }
        stream.set_sample_frames(total);
        let bytes = vbr.bytes.map_or(audio_bytes, |b| {
            // The byte count of a Xing header includes the Xing frame.
            u64::from(b).saturating_sub(
                u64::from(header.frame_len) * u64::from(vbr.header != Some(VbrHeader::Vbri)),
            )
        });
        stream.set_bitrate_from_size(bytes);
    } else if cx.options.duration == DurationMode::Exact {
        let (frames, frame_bytes) = count_frames(cx, &header, audio_start, audio_end)?;
        stream.set_sample_frames(frames * samples);
        stream.set_bitrate_from_size(frame_bytes);
    } else {
        stream.bitrate = Some(header.bitrate);
        stream.set_estimated_duration(audio_bytes as f64 * 8.0 / f64::from(header.bitrate));
    }
    if stream.bitrate.is_none() {
        stream.bitrate = bitrate(f64::from(header.bitrate));
    }
    cx.blocks.extend(trailing);
    Ok(stream)
}

/// Counts the complete frames from `start` to `end`, and returns their
/// number and their size. Skips the data that is not a frame, for example a
/// tag in a file that was joined from two files.
fn count_frames(
    cx: &mut Context<'_, '_>,
    first: &FrameHeader,
    start: u64,
    end: u64,
) -> Result<(u64, u64)> {
    // The frame size without padding of a stream with the free bitrate.
    let free_base = first.frame_len - first.padding;
    let mut pos = start;
    let mut frames = 0;
    let mut bytes = 0;
    while pos + 4 <= end {
        if let Some(len) = frame_len_at(cx, first, free_base, pos)? {
            // A frame that the end of the audio cuts is not counted.
            if pos + len > end {
                break;
            }
            frames += 1;
            bytes += len;
            pos += len;
            continue;
        }
        match next_frame(cx, first, free_base, pos + 1, end)? {
            Some(next) => pos = next,
            None => break,
        }
    }
    Ok((frames, bytes))
}

/// Returns the size of the frame at `pos` when it is a frame of the stream
/// of `first`.
fn frame_len_at(
    cx: &mut Context<'_, '_>,
    first: &FrameHeader,
    free_base: u32,
    pos: u64,
) -> Result<Option<u64>> {
    let Some(mut header) = FrameHeader::parse_any(cx.input.peek(pos, 4)?) else {
        return Ok(None);
    };
    if !first.matches(&header) {
        return Ok(None);
    }
    if header.bitrate == 0 {
        header = header.with_free_len(free_base);
    }
    Ok(Some(u64::from(header.frame_len)))
}

/// Finds the first frame from `from`: a header of the stream of `first`
/// followed by another header of the stream, or by `end`.
fn next_frame(
    cx: &mut Context<'_, '_>,
    first: &FrameHeader,
    free_base: u32,
    from: u64,
    end: u64,
) -> Result<Option<u64>> {
    let mut at = from;
    while at + 4 <= end {
        let chunk = cx.input.peek(at, 4096)?;
        let Some(i) = first_sync_byte(chunk) else {
            if chunk.is_empty() {
                break;
            }
            at += chunk.len() as u64;
            continue;
        };
        at += i as u64;
        if let Some(len) = frame_len_at(cx, first, free_base, at)? {
            let next = at + len;
            if next + 4 > end || frame_len_at(cx, first, free_base, next)?.is_some() {
                return Ok(Some(at));
            }
        }
        at += 1;
    }
    Ok(None)
}

#[cfg(test)]
pub(crate) mod tests;
