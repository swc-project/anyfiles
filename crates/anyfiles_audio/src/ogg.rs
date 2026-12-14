//! Ogg files with Vorbis, Opus, FLAC, or Speex: the header packets of the
//! first logical stream, and the granule position of its last page.

use memchr::memrchr_iter;

use crate::PictureMode;
use crate::info::{Codec, Context, Stream, bitrate};
use crate::input::{Reader, Result};
use crate::tags::{ParsedBlock, Picture, TagBlockKind};
use crate::{flac, vorbis};

/// The size of an Ogg page header without its segment table.
const PAGE_HEADER_LEN: usize = 27;

/// The number of bytes at the end of the file in which to look for the last
/// page, first and then on a second try.
const TAIL_LENS: [u64; 2] = [64 * 1024, 1024 * 1024];

/// The header of an Ogg page.
#[derive(Debug)]
struct Page {
    header_type: u8,
    granule: u64,
    serial: u32,
    /// The lacing values.
    segments: Vec<u8>,
    /// The offset of the page body.
    body: u64,
}

impl Page {
    /// The offset after the page.
    fn end(&self) -> u64 {
        self.body + self.segments.iter().map(|&s| u64::from(s)).sum::<u64>()
    }
}

fn parse_page_header(data: &[u8]) -> Option<(u8, u64, u32, usize)> {
    let mut reader = Reader::new(data);
    if reader.bytes(4)? != b"OggS" || reader.u8()? != 0 {
        return None;
    }
    let header_type = reader.u8()?;
    let granule = reader.u64_le()?;
    let serial = reader.u32_le()?;
    // The sequence number and the checksum.
    reader.skip(8)?;
    let segment_count = usize::from(reader.u8()?);
    Some((header_type, granule, serial, segment_count))
}

fn read_page(cx: &mut Context<'_, '_>, offset: u64) -> Result<Option<Page>> {
    let data = cx.input.peek(offset, PAGE_HEADER_LEN + 255)?;
    let Some((header_type, granule, serial, count)) = parse_page_header(data) else {
        return Ok(None);
    };
    let Some(segments) = data.get(PAGE_HEADER_LEN..PAGE_HEADER_LEN + count) else {
        return Ok(None);
    };
    Ok(Some(Page {
        header_type,
        granule,
        serial,
        segments: segments.to_vec(),
        body: offset + (PAGE_HEADER_LEN + count) as u64,
    }))
}

/// The maximum size of the identification header packet. The header is
/// short in each codec: at most 276 bytes for Opus.
const FIRST_PACKET_MAX: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PacketMode {
    Skip,
    Full,
    PictureInfo,
}

struct Packet {
    bytes: Vec<u8>,
    len: u64,
    mode: PacketMode,
    prefix_complete: bool,
}

impl Packet {
    fn new(mode: PacketMode) -> Self {
        Self {
            bytes: Vec::new(),
            len: 0,
            mode,
            prefix_complete: false,
        }
    }

    fn picture(&self, pictures: PictureMode) -> Option<Picture> {
        let block = self.bytes.get(4..)?;
        if self.mode == PacketMode::Full {
            return vorbis::picture_block(block, pictures);
        }
        let header = vorbis::picture_header(block)?;
        let end = header.data_offset as u64 + u64::from(header.data_len);
        if end > self.len.checked_sub(4)? {
            return None;
        }
        let prefix = block.get(header.data_offset..)?;
        let prefix = &prefix[..prefix.len().min(header.data_len as usize)];
        let mut picture = Picture::new(
            header.picture_type,
            header.mime_type,
            header.description,
            prefix,
            false,
        );
        picture.size = u64::from(header.data_len);
        Some(picture)
    }
}

/// Checks the picture fields and any image bytes that MIME detection needs.
/// The packet starts with a four-byte FLAC metadata block header.
fn has_picture_prefix(packet: &[u8]) -> bool {
    let mut reader = Reader::new(packet);
    let prefix = (|| {
        reader.skip(8)?;
        let mime_len = reader.u32_be()? as usize;
        reader.skip(mime_len)?;
        let description_len = reader.u32_be()? as usize;
        reader.skip(description_len)?;
        reader.skip(16)?;
        let data_len = reader.u32_be()? as usize;
        Some((reader.rest(), data_len))
    })();
    prefix
        .is_some_and(|(data, len)| data.len() >= len.min(anyfiles::image::detect_prefix_len(data)))
}

/// Reads the header packets of the logical stream `serial`. For each
/// packet, `want` gets the index and the first byte of the packet, and
/// returns how much of it to keep, or `None` to stop. Returns the kept packets and the offset after the page
/// where the last packet ends. Stops early at the end
/// of the file or at a page that is not valid.
///
/// The tag limit applies to each kept packet after the first: they are
/// comment and picture packets. The first packet is the identification
/// header.
fn read_packets(
    cx: &mut Context<'_, '_>,
    start: u64,
    serial: u32,
    mut want: impl FnMut(usize, u8) -> Option<PacketMode>,
) -> Result<(Vec<Packet>, u64)> {
    let mut packets = Vec::new();
    let mut packets_end = start;
    // The current packet, when it is kept.
    let mut current: Option<Packet> = None;
    let mut index = 0;
    let mut in_packet = false;
    let mut offset = start;
    'pages: while let Some(page) = read_page(cx, offset)? {
        offset = page.end();
        if page.serial != serial {
            continue;
        }
        let mut pos = page.body;
        for &len in &page.segments {
            let segment = pos;
            pos += u64::from(len);
            if !in_packet {
                let first = cx.input.peek(segment, 1)?.first().copied().unwrap_or(0);
                let Some(mode) = (if len == 0 {
                    Some(PacketMode::Skip)
                } else {
                    want(index, first)
                }) else {
                    break 'pages;
                };
                current = (mode != PacketMode::Skip).then(|| Packet::new(mode));
                in_packet = true;
            }
            if let Some(packet) = &mut current {
                packet.len += u64::from(len);
                if index == 0 {
                    if packet.len > FIRST_PACKET_MAX as u64 {
                        break 'pages;
                    }
                } else {
                    cx.check_limit(packet.len)?;
                }
                // A packet that the end of the file cuts is not complete.
                if pos > cx.input.len() {
                    break 'pages;
                }
                if !packet.prefix_complete {
                    let data = cx.input.peek(segment, usize::from(len))?;
                    if data.len() < usize::from(len) {
                        break 'pages;
                    }
                    packet.bytes.extend_from_slice(data);
                    packet.prefix_complete =
                        packet.mode == PacketMode::PictureInfo && has_picture_prefix(&packet.bytes);
                }
            }
            if len < 255 {
                packets.extend(current.take());
                index += 1;
                in_packet = false;
                packets_end = offset;
            }
        }
        if page.header_type & 0x04 != 0 {
            break;
        }
    }
    Ok((packets, packets_end))
}

/// The start of the identification header of each audio codec.
const AUDIO_HEADERS: [&[u8]; 4] = [b"\x01vorbis", b"OpusHead", b"\x7fFLAC", b"Speex   "];

/// Returns the serial number of the first audio stream in the
/// beginning-of-stream pages at `start`, and whether the first link has
/// more than one stream other than Skeleton. A file can have other streams
/// before the audio stream, for example Skeleton or Theora.
fn audio_serial(cx: &mut Context<'_, '_>, start: u64) -> Result<(Option<u32>, bool)> {
    let mut serial = None;
    let mut streams = 0;
    let mut offset = start;
    while let Some(page) = read_page(cx, offset)? {
        if page.header_type & 0x02 == 0 {
            break;
        }
        let head = cx.input.peek(page.body, 8)?;
        // A Skeleton stream has only header packets.
        if !head.starts_with(b"fishead\0") {
            streams += 1;
        }
        if serial.is_none() && AUDIO_HEADERS.iter().any(|h| head.starts_with(h)) {
            serial = Some(page.serial);
        }
        offset = page.end();
    }
    Ok((serial, streams > 1))
}

/// Returns the granule position of the last page of the stream `serial`,
/// and the serial number of the last page of the file.
fn last_granule(cx: &mut Context<'_, '_>, serial: u32) -> Result<(Option<u64>, Option<u32>)> {
    let len = cx.input.len();
    let mut last_serial = None;
    for tail in TAIL_LENS {
        let start = len.saturating_sub(tail);
        let data = cx.input.read(start, len - start)?;
        // Only offsets with room for a complete page header can match.
        let candidates = &data[..data.len().saturating_sub(PAGE_HEADER_LEN - 1)];
        for i in memrchr_iter(b'O', candidates) {
            if let Some((_, granule, page_serial, count)) = parse_page_header(&data[i..]) {
                last_serial.get_or_insert(page_serial);
                // The granule position of a page counts the audio of its
                // body, so the page must be complete.
                let body_len = data
                    .get(i + PAGE_HEADER_LEN..i + PAGE_HEADER_LEN + count)
                    .map(|lacing| lacing.iter().map(|&s| usize::from(s)).sum::<usize>());
                let complete =
                    body_len.is_some_and(|body| data.len() - i >= PAGE_HEADER_LEN + count + body);
                if complete && page_serial == serial && granule != u64::MAX {
                    return Ok((Some(granule), last_serial));
                }
            }
        }
        if start == 0 {
            break;
        }
    }
    Ok((None, last_serial))
}

/// The audio stream of one link of a chained file. A link is a group of
/// streams that begin together; the links follow each other.
#[derive(Debug)]
struct Link {
    /// The offset of the first beginning-of-stream page of the link.
    start: u64,
    serial: u32,
    sample_rate: u32,
    pre_skip: u64,
    /// The granule position of the last page of the stream.
    granule: u64,
    /// The size of the audio pages of the stream: the pages after the
    /// header pages, which are the pages before the first page with a
    /// granule position.
    audio_bytes: u64,
    in_headers: bool,
}

impl Link {
    fn sample_frames(&self) -> u64 {
        self.granule.saturating_sub(self.pre_skip)
    }
}

/// Sets the duration from the stored frame counts in the chain.
fn set_chain_duration(stream: &mut Stream, links: &[Link]) {
    if links
        .iter()
        .all(|link| Some(link.sample_rate) == stream.sample_rate)
        && let Some(frames) = links
            .iter()
            .map(Link::sample_frames)
            .try_fold(0u64, u64::checked_add)
    {
        stream.set_sample_frames(frames);
    } else {
        let seconds = links
            .iter()
            .map(|link| link.sample_frames() as f64 / f64::from(link.sample_rate))
            .sum();
        stream.set_exact_duration(seconds);
    }
}

/// Returns the sample rate and the pre-skip of an identification header.
fn link_header(header: &[u8]) -> Option<(u32, u64)> {
    let le32 = |at: usize| -> Option<u32> {
        Some(u32::from_le_bytes(header.get(at..at + 4)?.try_into().ok()?))
    };
    let (rate, pre_skip) = if header.starts_with(b"\x01vorbis") {
        (le32(12)?, 0)
    } else if header.starts_with(b"OpusHead") {
        let pre_skip = u16::from_le_bytes(header.get(10..12)?.try_into().ok()?);
        (48_000, u64::from(pre_skip))
    } else if header.starts_with(b"\x7fFLAC") {
        (flac::StreamInfo::parse(header.get(17..)?)?.sample_rate, 0)
    } else if header.starts_with(b"Speex   ") {
        (le32(36)?, 0)
    } else {
        return None;
    };
    (rate > 0).then_some((rate, pre_skip))
}

/// Reads the page headers from `start` to the end, and returns the audio
/// stream of each link. Reads the whole file, so use it only for a file
/// that is chained or has more than one stream.
fn chain_links(cx: &mut Context<'_, '_>, start: u64) -> Result<Vec<Link>> {
    let mut links: Vec<Link> = Vec::new();
    let mut offset = start;
    let mut in_group = false;
    let mut group_start = start;
    let mut group_has_audio = false;
    while let Some(page) = read_page(cx, offset)? {
        let page_start = offset;
        let size = page.end() - offset;
        offset = page.end();
        if page.header_type & 0x02 != 0 {
            // A beginning-of-stream page. The first one after other pages
            // starts a new link.
            if !in_group {
                in_group = true;
                group_start = page_start;
                group_has_audio = false;
            }
            if !group_has_audio
                && let Some((sample_rate, pre_skip)) = link_header(cx.input.peek(page.body, 64)?)
            {
                links.push(Link {
                    start: group_start,
                    serial: page.serial,
                    sample_rate,
                    pre_skip,
                    granule: 0,
                    audio_bytes: 0,
                    in_headers: true,
                });
                group_has_audio = true;
            }
            continue;
        }
        in_group = false;
        let Some(link) = links.last_mut().filter(|l| l.serial == page.serial) else {
            continue;
        };
        // The header pages have the granule position 0. A page in which
        // no packet ends has none (all bits set).
        if link.in_headers && (page.granule == 0 || page.granule == u64::MAX) {
            continue;
        }
        link.in_headers = false;
        link.audio_bytes += size;
        if page.granule != u64::MAX {
            link.granule = page.granule;
        }
    }
    Ok(links)
}

/// Returns the filter of [`read_packets`] that goes through the header
/// packets of a stream and keeps the ones that the options need: the
/// identification header, and the comment and picture packets when the
/// options ask for tags.
fn header_packets(
    tags: bool,
    pictures: PictureMode,
) -> impl FnMut(usize, u8) -> Option<PacketMode> {
    let mut is_flac = false;
    let mut last_block = false;
    let mut header_count = 1;
    move |index, first| {
        if index == 0 {
            is_flac = first == 0x7f;
            header_count = match first {
                // Vorbis: identification, comment, and setup headers.
                0x01 => 3,
                // Opus and Speex: identification and comment headers.
                b'O' | b'S' => 2,
                _ => 1,
            };
            return Some(PacketMode::Full);
        }
        if is_flac {
            // Ogg FLAC: one metadata block in each packet, up to the block
            // with the last-block flag.
            if last_block {
                return None;
            }
            last_block = first & 0x80 != 0;
            return Some(match (tags, first & 0x7f, pictures) {
                (true, 4, _) | (true, 6, PictureMode::Data) => PacketMode::Full,
                (true, 6, PictureMode::Info) => PacketMode::PictureInfo,
                _ => PacketMode::Skip,
            });
        }
        // Keep the comment header when the options ask for tags.
        (index < header_count).then_some(if tags && index == 1 {
            PacketMode::Full
        } else {
            PacketMode::Skip
        })
    }
}

/// Returns the tag block of the header packets of a stream: its comment
/// header, and the picture blocks of Ogg FLAC.
fn tag_block(packets: &[Packet], pictures: PictureMode) -> Option<ParsedBlock> {
    let first = &packets.first()?.bytes;
    let second = packets.get(1).map(|packet| packet.bytes.as_slice());
    let mut flac_pictures = Vec::new();
    let comment = if first.starts_with(b"\x01vorbis") {
        second.and_then(|p| p.strip_prefix(b"\x03vorbis"))
    } else if first.starts_with(b"OpusHead") {
        second.and_then(|p| p.strip_prefix(b"OpusTags"))
    } else if first.starts_with(b"\x7fFLAC") {
        for packet in &packets[1..] {
            if packet.bytes.first().map(|b| b & 0x7f) == Some(6)
                && let Some(picture) = packet.picture(pictures)
            {
                flac_pictures.push(picture);
            }
        }
        // The VORBIS_COMMENT metadata block.
        packets[1..]
            .iter()
            .find(|p| p.bytes.first().map(|b| b & 0x7f) == Some(4))
            .and_then(|p| p.bytes.get(4..))
    } else if first.starts_with(b"Speex   ") {
        second
    } else {
        None
    };
    if comment.is_none() && flac_pictures.is_empty() {
        return None;
    }
    let mut block = match comment {
        Some(comment) => vorbis::parse(comment, pictures),
        None => ParsedBlock::new(TagBlockKind::VorbisComment, None),
    };
    block.pictures.extend(flac_pictures);
    Some(block)
}

pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let tags = cx.tags();
    let pictures = cx.pictures();
    let (Some(serial), multiplexed) = audio_serial(cx, start)? else {
        return cx.invalid("the file has no Vorbis, Opus, FLAC, or Speex stream");
    };
    // Go through all the header packets, so that the bitrate does not
    // count them. Skip the packets that the options do not need.
    let (packets, headers_end) = read_packets(cx, start, serial, header_packets(tags, pictures))?;
    let Some(first) = packets.first().map(|packet| packet.bytes.as_slice()) else {
        return cx.invalid("the identification header is not complete");
    };
    let mut stream = Stream::default();
    let mut pre_skip = 0;
    if first.starts_with(b"\x01vorbis") {
        if first.len() < 30 {
            return cx.invalid("the Vorbis identification header is too short");
        }
        let mut reader = Reader::new(first.get(11..).unwrap_or(&[]));
        stream.codec = Some(Codec::Vorbis);
        stream.channels = reader.u8().map(u16::from);
        stream.sample_rate = reader.u32_le();
        // The maximum and nominal bitrates.
        let nominal = reader.skip(4).and_then(|()| reader.u32_le());
        stream.bitrate = nominal.and_then(|b| bitrate(f64::from(b as i32)));
    } else if first.starts_with(b"OpusHead") {
        // The channel mapping table follows a mapping family other than 0.
        let min_len = match first.get(18) {
            Some(0) => 19,
            Some(_) => 21 + usize::from(first[9]),
            None => usize::MAX,
        };
        if first.len() < min_len {
            return cx.invalid("the Opus identification header is too short");
        }
        let mut reader = Reader::new(first.get(9..).unwrap_or(&[]));
        stream.codec = Some(Codec::Opus);
        stream.channels = reader.u8().map(u16::from);
        pre_skip = reader.u16_le().map_or(0, u64::from);
        // Opus always decodes at 48 kHz.
        stream.sample_rate = Some(48_000);
    } else if first.starts_with(b"\x7fFLAC") {
        let Some(info) = first.get(17..).and_then(flac::StreamInfo::parse) else {
            return cx.invalid("the FLAC header packet is too short");
        };
        info.apply(&mut stream);
        stream.sample_frames = None;
        stream.duration = None;
        stream.duration_exact = false;
    } else if first.starts_with(b"Speex   ") {
        if first.len() < 80 {
            return cx.invalid("the Speex header is too short");
        }
        let mut reader = Reader::new(first.get(36..).unwrap_or(&[]));
        stream.codec = Some(Codec::Speex);
        stream.sample_rate = reader.u32_le();
        stream.channels = reader
            .skip(8)
            .and_then(|()| reader.u32_le())
            .and_then(|c| u16::try_from(c).ok());
    }
    if stream.codec.is_some()
        && (stream.sample_rate.is_none_or(|r| r == 0) || stream.channels.is_none_or(|c| c == 0))
    {
        return cx.invalid("the identification header has no valid sample rate or channels");
    }

    if tags && let Some(block) = tag_block(&packets, pictures) {
        cx.blocks.push(block);
    }

    let mut links = Vec::new();
    if stream.codec.is_some() {
        let (granule, last_serial) = last_granule(cx, serial)?;
        // The last page of a chained file is in another stream. In a file
        // with more than one stream, for example video, the pages of the
        // other streams are not audio data, and the last page of the audio
        // stream can be far from the end.
        if multiplexed || last_serial.is_some_and(|s| s != serial) {
            links = chain_links(cx, start)?;
        }
        if tags {
            // The tag block of each later link. The normalized tags come
            // only from the first link.
            for link in links.iter().skip(1) {
                let (packets, _) =
                    read_packets(cx, link.start, link.serial, header_packets(tags, pictures))?;
                if let Some(mut block) = tag_block(&packets, pictures) {
                    block.tags.clear();
                    cx.blocks.push(block);
                }
            }
        }
        if !links.is_empty() {
            set_chain_duration(&mut stream, &links);
        } else if let Some(granule) = granule {
            stream.set_sample_frames(granule.saturating_sub(pre_skip));
        }
    }
    if stream.duration.is_some() {
        // The average bitrate of the audio pages: the pages after the
        // headers. The header pages of the other links can have pictures
        // too, and the other streams are not audio.
        let audio_bytes = if links.is_empty() {
            cx.input.len().saturating_sub(headers_end)
        } else {
            links.iter().map(|l| l.audio_bytes).sum()
        };
        let nominal = stream.bitrate.take();
        stream.set_bitrate_from_size(audio_bytes);
        stream.bitrate = stream.bitrate.or(nominal);
    }
    Ok(stream)
}

#[cfg(test)]
mod tests;
