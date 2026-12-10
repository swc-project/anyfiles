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
    let appended_id3 = read_appended_id3v2(cx, start, &mut audio_end, &mut trailing)?;
    if audio_end >= start + ape::FOOTER_LEN {
        let data = cx
            .input
            .peek(audio_end - ape::FOOTER_LEN, ape::FOOTER_LEN as usize)?;
        if let Some(footer) = ape::footer(data, audio_end).filter(|f| f.start >= start) {
            if cx.tags() {
                let items = cx.read_tag(footer.items_start, footer.items_len)?;
                trailing.insert(0, ape::parse(&footer, &items, cx.pictures()));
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
pub(crate) mod tests {
    use super::*;
    use crate::id3v2::tests as id3;
    use crate::tags::TagKey;
    use crate::{AudioFormat, PictureMode, ReadInfoOptions, read_info};

    /// MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, joint stereo: 417 bytes per
    /// frame without padding.
    pub(crate) const HEADER: [u8; 4] = [0xff, 0xfb, 0x90, 0x44];

    fn frames(count: usize) -> Vec<u8> {
        let mut frame = HEADER.to_vec();
        frame.resize(417, 0);
        frame.repeat(count)
    }

    /// An Info frame with a frame count, a byte count, and a LAME tag.
    fn info_frame(tag: &[u8; 4], frames: u32, bytes: u32) -> Vec<u8> {
        let mut frame = HEADER.to_vec();
        frame.resize(36, 0);
        frame.extend(tag);
        frame.extend(3u32.to_be_bytes());
        frame.extend(frames.to_be_bytes());
        frame.extend(bytes.to_be_bytes());
        frame.extend(b"LAME3.100");
        frame.extend([0; 12]);
        // Delay 576, padding 1000.
        frame.extend([0x24, 0x03, 0xe8]);
        frame.resize(417, 0);
        frame
    }

    #[test]
    fn parses_headers() {
        let header = FrameHeader::parse(&HEADER).unwrap();
        assert_eq!(header.frame_len, 417);
        assert_eq!(header.bitrate, 128_000);
        assert_eq!(header.sample_rate, 44100);
        assert_eq!(header.samples, 1152);
        // MPEG-2 Layer III, 64 kbit/s, 22.05 kHz, mono, padding.
        let header = FrameHeader::parse(&[0xff, 0xf3, 0x82, 0xc4]).unwrap();
        assert_eq!(header.version, MpegVersion::V2);
        assert_eq!(header.sample_rate, 22050);
        assert_eq!(header.samples, 576);
        assert_eq!(header.frame_len, 72 * 64_000 / 22050 + 1);
        // Layer I.
        let header = FrameHeader::parse(&[0xff, 0xff, 0x10, 0x00]).unwrap();
        assert_eq!(header.frame_len, 12 * 32_000 / 44100 * 4);
        // Free bitrate, bad bitrate, reserved sample rate, reserved version.
        for bytes in [
            [0xff, 0xfb, 0x00, 0],
            [0xff, 0xfb, 0xf0, 0],
            [0xff, 0xfb, 0x9c, 0],
            [0xff, 0xeb, 0x90, 0],
        ] {
            assert_eq!(FrameHeader::parse(&bytes), None);
        }
    }

    #[test]
    fn reads_consecutive_id3v2_tags() {
        let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 0);
        data.extend(id3::tag(3, &[id3::text_frame(3, "TPE1", "Artist")], 10));
        data.extend(frames(100));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Mp3);
        assert_eq!(info.tag_blocks.len(), 2);
        assert_eq!(info.tags[&TagKey::Title], ["Song"]);
        assert_eq!(info.tags[&TagKey::Artist], ["Artist"]);
        assert_eq!(info.duration, Some(2.60625));
    }

    #[test]
    fn limits_decoded_text_values_before_merging_tags() {
        let mut data = id3::tag(4, &[id3::text_frame(4, "TPE1", "A\0B\0C\0D\0E\0F")], 0);
        let max_tag_bytes = data.len() as u64;
        data.extend(frames(2));
        let options = ReadInfoOptions {
            max_tag_bytes,
            ..ReadInfoOptions::default()
        };
        assert!(matches!(
            read_info(&data, &options),
            Err(crate::AudioError::Limit { .. })
        ));

        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        let expected = ["A", "B", "C", "D", "E", "F"];
        assert_eq!(info.tags[&TagKey::Artist], expected);
        assert_eq!(info.tag_blocks[0].entries[0].key, "TPE1");
        assert_eq!(info.tag_blocks[0].entries[0].values, expected);
    }

    #[test]
    fn reads_data_between_the_tag_and_the_first_frame() {
        let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 0);
        let tag_len = data.len();
        // The first frame starts at the last byte of the second probe.
        let frame_start = tag_len + SYNC_SEARCH_LENS[1] as usize - 1;
        data.resize(frame_start, 0);
        data.extend(frames(100));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Mp3);
        assert_eq!(info.duration, Some(2.60625));
        assert_eq!(info.tags[&TagKey::Title], ["Song"]);
        // Without a frame, the format is unknown, even when the tag is
        // larger than the limit.
        data.truncate(frame_start);
        let options = ReadInfoOptions {
            max_tag_bytes: 1,
            ..ReadInfoOptions::default()
        };
        for options in [ReadInfoOptions::default(), options] {
            let err = read_info(&data, &options).unwrap_err();
            assert_eq!(err.code(), "ERR_UNSUPPORTED_FORMAT");
        }
        // A lone frame header at the end, which random data can have, is
        // not enough for a guess.
        let mut lone = data.clone();
        lone.extend(HEADER);
        let err = read_info(&lone, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(err.code(), "ERR_UNSUPPORTED_FORMAT");
        // The format is a guess, so the formats option without mp3 makes
        // the format unknown.
        let options = ReadInfoOptions {
            formats: Some(vec![AudioFormat::Flac]),
            ..ReadInfoOptions::default()
        };
        let err = read_info(&data, &options).unwrap_err();
        assert_eq!(err, crate::AudioError::UnsupportedFormat { format: None });
    }

    #[test]
    fn skips_picture_data() {
        // A cover of 200,000 bytes between two text frames.
        let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
        image.resize(200_000, 7);
        for major in [2, 3, 4] {
            // ID3v2.2 has 3-character frame IDs, and an image format in
            // place of the MIME type.
            let (ids, mut apic) = if major == 2 {
                (["TT2", "PIC", "TP1"], b"\0PNG\x03cover\0".to_vec())
            } else {
                (
                    ["TIT2", "APIC", "TPE1"],
                    b"\x03image/png\0\x03cover\0".to_vec(),
                )
            };
            // Leave enough room for the text budget when testing the
            // exact limit on the encoded picture fields.
            apic.pop();
            apic.extend([b' '; 256]);
            apic.push(0);
            apic.extend(&image);
            let mut data = id3::tag(
                major,
                &[
                    id3::text_frame(major, ids[0], "Song"),
                    id3::frame(major, ids[1], &apic),
                    id3::text_frame(major, ids[2], "Artist"),
                ],
                100,
            );
            data.extend(frames(100));
            let read = |pictures: PictureMode, max_tag_bytes: u64| {
                let options = ReadInfoOptions {
                    pictures,
                    max_tag_bytes,
                    ..ReadInfoOptions::default()
                };
                let mut source = anyfiles::source::CountingSource::new(data.as_slice());
                let info = crate::read_info_source(&mut source, &options).unwrap();
                (info, source.bytes_read())
            };
            let (full, _) = read(PictureMode::Data, 1 << 20);
            let full = full.unwrap();
            assert_eq!(full.pictures[0].data.as_deref(), Some(&image[..]));
            for mode in [PictureMode::None, PictureMode::Info] {
                let (info, bytes_read) = read(mode, 1 << 20);
                let info = info.unwrap();
                assert!(bytes_read < 100_000, "{bytes_read}");
                assert_eq!(info.tags, full.tags);
                let block = &info.tag_blocks[0];
                assert_eq!(block.entries, full.tag_blocks[0].entries);
                if mode == PictureMode::None {
                    assert!(info.pictures.is_empty());
                } else {
                    let picture = &info.pictures[0];
                    let expected = &full.pictures[0];
                    assert_eq!(picture.picture_type, expected.picture_type);
                    assert_eq!(picture.mime_type, expected.mime_type);
                    assert_eq!(picture.description, "cover");
                    assert_eq!(picture.size, 200_000);
                    assert_eq!(picture.data, None);
                }
            }
            // The limit applies to the frames that are read.
            let (info, _) = read(PictureMode::Info, 1000);
            assert_eq!(info.unwrap().tags[&TagKey::Artist], ["Artist"]);
            let (info, _) = read(PictureMode::Info, 10);
            assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");
            // The fields of the picture also count: the text frames with
            // the tag header, and the fields before the image data.
            let text_len = id3::tag(
                major,
                &[
                    id3::text_frame(major, ids[0], "Song"),
                    id3::text_frame(major, ids[2], "Artist"),
                ],
                0,
            )
            .len() as u64;
            let fields_len = (apic.len() - image.len()) as u64;
            let (info, _) = read(PictureMode::Info, text_len + fields_len);
            assert!(info.is_ok());
            let (info, _) = read(PictureMode::Info, text_len + fields_len - 1);
            assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");
            let (info, _) = read(PictureMode::Data, 1000);
            assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");

            let info_mode = ReadInfoOptions {
                pictures: PictureMode::Info,
                ..ReadInfoOptions::default()
            };
            for len in (0..data.len()).step_by(97) {
                let _ = read_info(&data[..len], &info_mode);
            }
        }
    }

    #[test]
    fn counts_frames_after_data_that_is_not_a_frame() {
        // Two files joined together: the ID3v2 tag of the second file is in
        // the middle of the audio.
        let mut data = frames(100);
        data.extend(id3::tag(3, &[id3::text_frame(3, "TIT2", "Two")], 8192));
        data.extend(frames(100));
        let exact = ReadInfoOptions {
            duration: DurationMode::Exact,
            ..ReadInfoOptions::default()
        };
        let info = read_info(&data, &exact).unwrap();
        assert_eq!(info.sample_frames, Some(200 * 1152));
        assert_eq!(info.duration, Some(200.0 * 1152.0 / 44100.0));
        // The bitrate counts only the frames, not the tag.
        let audio = 2 * frames(100).len();
        assert_eq!(
            info.bitrate,
            bitrate(audio as f64 * 8.0 / info.duration.unwrap())
        );

        // The header of a frame that the end of the file cuts.
        data.extend(HEADER);
        let info = read_info(&data, &exact).unwrap();
        assert_eq!(info.sample_frames, Some(200 * 1152));
    }

    #[test]
    fn reads_free_bitrate_streams() {
        // MPEG-1 Layer III, the free bitrate, 44.1 kHz, joint stereo, with
        // 500 bytes in each frame and 501 bytes with padding.
        let mut data = Vec::new();
        for i in 0..100 {
            let padded = i % 3 == 0;
            let mut frame = vec![0xff, 0xfb, if padded { 0x02 } else { 0 }, 0x44];
            frame.resize(if padded { 501 } else { 500 }, 0);
            data.extend(frame);
        }
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Mp3));
        // 500 bytes of 1152 samples at 44.1 kHz.
        assert_eq!(info.bitrate, Some(153_125));
        assert!(!info.duration_exact);
        let exact = ReadInfoOptions {
            duration: DurationMode::Exact,
            ..ReadInfoOptions::default()
        };
        let info = read_info(&data, &exact).unwrap();
        assert_eq!(info.sample_frames, Some(100 * 1152));

        // A Layer I frame with padding whose next header is 4 bytes later:
        // the frame has no data, so it is not a frame.
        let mut data = HEADER.to_vec();
        data.resize(1000, 0);
        data.extend([0xff, 0xff, 0x02, 0x00, 0xff, 0xff, 0x00, 0x00]);
        data.resize(2000, 0);
        for options in [ReadInfoOptions::default(), exact] {
            assert_eq!(
                read_info(&data, &options).unwrap_err().code(),
                "ERR_AUDIO_DECODE"
            );
        }
    }

    #[test]
    fn reads_appended_id3v2_tags() {
        // An ID3v2.4 tag with a footer after the audio, then an ID3v1 tag.
        let mut tag = id3::tag(4, &[id3::text_frame(4, "TIT2", "End")], 0);
        tag[5] |= 0x10;
        let mut footer = tag[..10].to_vec();
        footer[..3].copy_from_slice(b"3DI");
        tag.extend(footer);
        for id3v1 in [false, true] {
            let mut data = frames(100);
            data.extend(&tag);
            if id3v1 {
                data.extend(crate::id3v1::tests::tag("Old", 1, 0));
            }
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.tags[&TagKey::Title], ["End"]);
            assert_eq!(info.tag_blocks[0].kind, crate::TagBlockKind::Id3v2);
            assert_eq!(info.tag_blocks.len(), 1 + usize::from(id3v1));
            // The audio does not include the tag.
            let expected = 41_700.0 * 8.0 / 128_000.0;
            assert!((info.duration.unwrap() - expected).abs() < 1e-9);
        }
    }

    #[test]
    fn estimates_cbr_duration() {
        let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 50);
        data.extend(frames(100));
        data.extend(crate::id3v1::tests::tag("Old", 1, 0));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Mp3);
        assert_eq!(info.codec, Some(Codec::Mp3));
        assert_eq!(info.sample_rate, Some(44100));
        assert_eq!(info.channels, Some(2));
        assert_eq!(info.bitrate, Some(128_000));
        assert!(!info.duration_exact);
        assert_eq!(info.sample_frames, None);
        let expected = 41_700.0 * 8.0 / 128_000.0;
        assert!((info.duration.unwrap() - expected).abs() < 1e-9);
        assert_eq!(info.tags[&TagKey::Title], ["Song"]);
        assert_eq!(info.tags[&TagKey::TrackNumber], ["1"]);
        assert_eq!(info.tag_blocks.len(), 2);

        // The ID3v1 tag has 128 bytes. Without tags, the limit is not used.
        let mut data = frames(100);
        data.extend(crate::id3v1::tests::tag("Old", 1, 0));
        let small = ReadInfoOptions {
            max_tag_bytes: 100,
            ..ReadInfoOptions::default()
        };
        assert_eq!(
            read_info(&data, &small).unwrap_err().code(),
            "ERR_AUDIO_LIMIT"
        );
        let no_tags = ReadInfoOptions {
            tags: false,
            ..small
        };
        assert!(read_info(&data, &no_tags).is_ok());

        let exact = ReadInfoOptions {
            duration: DurationMode::Exact,
            ..ReadInfoOptions::default()
        };
        let info = read_info(&data, &exact).unwrap();
        assert!(info.duration_exact);
        assert_eq!(info.sample_frames, Some(115_200));
    }

    #[test]
    fn reads_xing_and_lame() {
        let mut data = info_frame(b"Xing", 100, 101 * 417);
        data.extend(frames(100));
        data.extend(crate::ape::tests::tag(&[("Album", b"Ape album")]));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert!(info.duration_exact);
        assert_eq!(info.sample_frames, Some(115_200 - 576 - 1000));
        assert_eq!(info.tags[&TagKey::Album], ["Ape album"]);
        let Some(FormatDetails::Mp3(details)) = &info.details else {
            panic!("{:?}", info.details);
        };
        assert_eq!(details.vbr_header, Some(VbrHeader::Xing));
        assert_eq!(details.encoder.as_deref(), Some("LAME3.100"));
        assert_eq!(details.layer, 3);
        let duration = 113_624.0 / 44100.0;
        assert_eq!(info.bitrate, bitrate(41_700.0 * 8.0 / duration));
    }

    #[test]
    fn reads_vbri() {
        let mut frame = HEADER.to_vec();
        frame.resize(36, 0);
        frame.extend(b"VBRI\0\x01\0\0\0\0");
        frame.extend(41_700u32.to_be_bytes());
        frame.extend(100u32.to_be_bytes());
        frame.resize(417, 0);
        frame.extend(frames(100));
        let info = read_info(&frame, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(115_200));
        assert_eq!(info.bitrate, bitrate(41_700.0 * 8.0 * 44100.0 / 115_200.0));
    }

    #[test]
    fn skips_false_syncs() {
        let mut data = vec![0xff, 0xfb, 0x90, 0x44, 0, 0, 0xff];
        data.extend(frames(3));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.bitrate, Some(128_000));
        let error = read_info(&HEADER, &ReadInfoOptions::default());
        assert!(error.is_ok(), "a single frame at the end is valid");
        let mut data = HEADER.to_vec();
        data.resize(500, 0);
        let error = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");
    }
}
