//! The AVI demuxer, after FFmpeg 7.0.2 `libavformat/avidec.c`.
//!
//! The demuxer reads the `hdrl` list (`avih`, and `strh`, `strf`, `strd`,
//! `strn`, and `vprp` of each stream), the `INFO` lists, and the index:
//! the OpenDML `indx` super indexes, else the `idx1` chunk after `movi`.
//! The index gives the frame counts and sizes, and the stream bitrates of
//! `calculate_bitrate`. The first-packet step reads the chunks of `movi`.
//! With `scan`, the demuxer reads the chunk headers of every `movi` list,
//! also in the `RIFF AVIX` parts of an OpenDML file.

use std::io;

use crate::codec::{self, CodecConfig, Framing};
use crate::demux::{Demuxed, Probe, StreamState};
use crate::info::{ContainerDetails, Rational, StreamKind};
use crate::input::{self, Input};
use crate::source::SourceKind;
use crate::tags::{Tags, decode_text};
use crate::timing::{self, PacketTime};
use crate::{ReadVideoInfoOptions, VideoError, VideoFormat, riff_tags};

/// The most streams that a file can have (§5 "Errors and limits").
const MAX_STREAMS: usize = 1024;

/// The most tags in one `INFO` list or stream header.
const MAX_TAGS: usize = 1024;

/// FFmpeg reads only these many stream numbers in chunk IDs (`00`–`99`).
const MAX_CHUNK_STREAMS: usize = 100;

/// FFmpeg treats a header chunk larger than this as the start of the media
/// data.
const MAX_HEADER_CHUNK: u32 = 1_000_000;

/// The most bytes that the demuxer reads to find the next chunk after a
/// damaged chunk header.
const MAX_RESYNC: u64 = 1 << 20;

/// The most nested OpenDML index levels that the demuxer follows.
const MAX_ODML_DEPTH: u32 = 4;

/// The most index entries that the demuxer reads in total.
const MAX_INDEX_ENTRIES: u64 = 1 << 28;

/// The bytes of the index that the demuxer reads at once.
const INDEX_CHUNK: usize = 64 << 10;

/// The key conversion of `avi_metadata_conv`, then `ff_riff_info_conv`,
/// compared without case.
const KEY_CONVERSIONS: [(&str, &str); 22] = [
    ("strn", "title"),
    ("isbj", "subject"),
    ("inam", "title"),
    ("iart", "artist"),
    ("icop", "copyright"),
    ("icmt", "comment"),
    ("ignr", "genre"),
    ("iprd", "product"),
    ("isft", "software"),
    ("IART", "artist"),
    ("ICMT", "comment"),
    ("ICOP", "copyright"),
    ("ICRD", "date"),
    ("IGNR", "genre"),
    ("ILNG", "language"),
    ("INAM", "title"),
    ("IPRD", "album"),
    ("IPRT", "track"),
    ("ITRK", "track"),
    ("ISFT", "encoder"),
    ("ISMP", "timecode"),
    ("ITCH", "encoded_by"),
];

/// The statistics of the index entries of a stream, as FFmpeg keeps them
/// with `av_add_index_entry`.
#[derive(Clone, Copy, Debug, Default)]
struct IndexStats {
    /// The number of entries.
    entries: u64,
    /// The number of packets that FFmpeg reads for the entries: one per
    /// entry, or more for PCM chunks that `avi_read_packet` splits.
    packets: u64,
    /// The sum of the entry sizes.
    bytes: u64,
    /// The position of the first entry.
    first_pos: u64,
    /// The position of the last entry.
    last_pos: u64,
    /// The timestamp of the first entry.
    first_ts: i64,
    /// The timestamp of the last entry.
    last_ts: i64,
}

/// One stream of the `hdrl` list.
#[derive(Clone, Debug)]
struct AviStream {
    /// The stream type of `strh`: `vids`, `auds`, `txts`, `dats`, or
    /// another value.
    kind: [u8; 4],
    /// `fccHandler` of `strh`.
    handler: [u8; 4],
    /// `dwScale`.
    scale: u32,
    /// `dwRate`.
    rate: u32,
    /// `dwStart` in samples or frames.
    start: u64,
    /// `dwLength`.
    length: u32,
    /// `dwSampleSize`, after the corrections of FFmpeg.
    sample_size: u32,
    /// `dwSampleSize` when FFmpeg reads `strh`, which decides whether
    /// `dwLength` is the duration.
    header_sample_size: u32,
    /// `nBlockAlign` of the `WAVEFORMATEX`, which FFmpeg uses for the
    /// packet durations (`dshow_block_align`).
    block_align: u32,
    /// The stream after `strf`. `None` until `strf` is read.
    format: Option<StreamFormat>,
    /// The extra data of `strf` or `strd`.
    extradata: Vec<u8>,
    /// The sample aspect ratio of `vprp`.
    sample_aspect_ratio: Option<Rational>,
    /// The tags of the stream header.
    tags: Tags,
    /// The index statistics.
    index: IndexStats,
    /// The cumulated duration of the index entries (`cum_len`).
    cum_len: i64,
    /// The first packet offset (`dwStart` × the sample size): the value of
    /// `frame_offset` before the first chunk.
    first_offset: i64,
    /// A DV stream of a type-1 DV AVI (`iavs`).
    dv: bool,
}

/// The values of `strf`.
#[derive(Clone, Debug)]
struct StreamFormat {
    /// The kind of the stream.
    kind: StreamKind,
    /// The FFmpeg codec name.
    codec: Option<&'static str>,
    /// The FourCC or the format tag, as the `codec_tag` of FFmpeg.
    codec_tag: u32,
    /// The `BITMAPINFOHEADER` width.
    width: Option<u32>,
    /// The `BITMAPINFOHEADER` height, without its sign.
    height: Option<u32>,
    /// The `WAVEFORMATEX` sample rate.
    sample_rate: Option<u32>,
    /// The `WAVEFORMATEX` channel count.
    channels: Option<u32>,
    /// The `WAVEFORMATEX` bitrate, or the bitrate of `calculate_bitrate`.
    bitrate: Option<u64>,
}

impl AviStream {
    /// The packet duration of a chunk of `len` bytes, as `get_duration`.
    fn duration_of(&self, len: u64) -> i64 {
        if self.sample_size != 0 {
            i64::try_from(len).unwrap_or(i64::MAX)
        } else if self.block_align != 0 {
            i64::try_from(len.div_ceil(u64::from(self.block_align))).unwrap_or(i64::MAX)
        } else {
            1
        }
    }

    /// The number of packets that `avi_read_packet` makes of a chunk of
    /// `len` bytes.
    fn packets_of(&self, len: u64) -> u64 {
        let max = match self.sample_size {
            0 | 1 => return 1,
            size @ 2..32 => 1024 * u64::from(size),
            size => u64::from(size),
        };
        len.div_ceil(max).max(1)
    }

    /// The kind of the stream: from `strf`, else from the `strh` type.
    fn kind(&self) -> StreamKind {
        if let Some(format) = &self.format {
            return format.kind;
        }
        match &self.kind {
            b"vids" => StreamKind::Video,
            b"auds" => StreamKind::Audio,
            b"txts" => StreamKind::Subtitle,
            _ => StreamKind::Data,
        }
    }

    /// Adds an index entry, as `av_add_index_entry` and the callers in
    /// `avidec.c`.
    fn add_entry(&mut self, pos: u64, len: u32) {
        if len > 0x3FFF_FFFF {
            return;
        }
        let ts = self.cum_len;
        let packets = self.packets_of(u64::from(len));
        let index = &mut self.index;
        if index.entries == 0 {
            index.first_pos = pos;
            index.first_ts = ts;
        }
        index.entries += 1;
        index.bytes = index.bytes.saturating_add(u64::from(len));
        index.last_pos = pos;
        index.last_ts = ts;
        index.packets = index.packets.saturating_add(packets);
    }
}

/// The header values of the file.
#[derive(Clone, Debug, Default)]
struct Header {
    /// The end of the `RIFF` chunk.
    riff_end: u64,
    /// The size that FFmpeg uses as the end of the file (`fsize`).
    fsize: u64,
    /// `dwMicroSecPerFrame` of `avih`.
    frame_period: u32,
    /// `dwTotalFrames` of `avih`.
    total_frames: u32,
    /// The offset of the `movi` list type.
    movi_list: u64,
    /// The end of the `movi` list.
    movi_end: u64,
    /// The streams.
    streams: Vec<AviStream>,
    /// The container tags.
    tags: Tags,
    /// The OpenDML `indx` chunks: their body offsets and sizes.
    odml_indexes: Vec<(u64, u32)>,
    /// The `movi` list was found.
    has_movi: bool,
}

/// Reads the info of an AVI file.
pub(crate) fn demux(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let mut header = read_header(input, options)?;
    let seekable = input.kind() != SourceKind::Forward;
    if seekable {
        read_index(input, &mut header)?;
    }
    let file_size = input.size();
    if seekable && let Some(size) = file_size {
        calculate_bitrates(&mut header, size);
    }
    let mut truncated = file_size.is_some_and(|size| header.riff_end > size);

    let mut demuxed = Demuxed::new(VideoFormat::Avi, ContainerDetails::Other);
    let mut streams: Vec<StreamState> = header
        .streams
        .iter()
        .map(|avi| make_stream(avi, &header, file_size, seekable, options.first_packets))
        .collect();
    // A forward-only input cannot return to the start of `movi` after the
    // first-packet walk, so that walk counts the chunks for `scan` too.
    let mut counted = None;
    if options.first_packets {
        let mut counter = (options.scan && !seekable).then(|| ScanCounter::new(&header));
        let walked = read_first_packets(input, options, &header, &mut streams, counter.as_mut())?;
        if let Some((walk, walk_truncated)) = walked {
            truncated |= walk_truncated;
            counted = counter.map(|counter| (counter, walk));
        }
    }
    let mut scanned = None;
    if options.scan {
        scanned = Some(scan(input, &header, counted)?);
    }
    for (state, avi) in streams.iter_mut().zip(&header.streams) {
        if let (Some(sar), Some(video)) = (avi.sample_aspect_ratio, state.stream.video_mut()) {
            video.sample_aspect_ratio = Some(sar);
        }
    }

    let mut info_duration = None;
    if let Some(scan) = &scanned {
        for ((state, avi), result) in streams.iter_mut().zip(&header.streams).zip(&scan.streams) {
            state.stream.frame_count = Some(result.packets);
            state.stream.size = Some(result.bytes);
            if state.stream.duration_ts.is_none() && !avi.dv && result.duration > 0 {
                state.stream.duration_ts = Some(result.duration);
            }
            if let Some(tb) = state.stream.time_base {
                let end = rescale_us(result.duration, tb);
                info_duration = Some(info_duration.map_or(end, |d: i64| d.max(end)));
            }
        }
    } else {
        info_duration = stream_end_us(&streams);
    }
    if info_duration.is_none() && header.total_frames > 0 && header.frame_period > 0 {
        info_duration = Some(i64::from(header.total_frames) * i64::from(header.frame_period));
    }
    let info = &mut demuxed.info;
    info.size = input.size();
    info.truncated = truncated || scanned.as_ref().is_some_and(|s| s.truncated);
    info.duration = info_duration.map(|us| us as f64 / 1e6);
    info.duration_exact = info.duration.is_some();
    info.start_time = streams
        .iter()
        .any(|s| s.stream.start_time.is_some())
        .then_some(0.0);
    info.tags = convert_tags(&header.tags);
    if let Some(date) = info.tags.get("creation_time") {
        info.creation_time = parse_date(date);
    }
    for state in &mut streams {
        if state.stream.kind() == StreamKind::Video
            && let Some(timecode) = state.codec.video.timecode.clone()
            && info.timecode.is_none()
        {
            info.timecode = Some(timecode);
        }
    }
    demuxed.streams = streams;
    Ok(demuxed)
}

/// The end of the longest stream in microseconds, as FFmpeg
/// `update_stream_timings`: every stream starts at 0.
fn stream_end_us(streams: &[StreamState]) -> Option<i64> {
    streams
        .iter()
        .filter_map(|s| Some(rescale_us(s.stream.duration_ts?, s.stream.time_base?)))
        .max()
}

/// `av_rescale_q(value, time_base, 1/1000000)`, rounded to the nearest.
fn rescale_us(value: i64, time_base: Rational) -> i64 {
    let num = i128::from(value) * i128::from(time_base.numerator) * 1_000_000;
    let den = i128::from(time_base.denominator);
    if den <= 0 {
        return 0;
    }
    let half = den / 2;
    let rounded = if num >= 0 {
        (num + half) / den
    } else {
        (num - half) / den
    };
    i64::try_from(rounded).unwrap_or(i64::MAX)
}

/// Reads a little-endian `u32` at `offset` of `data`, or 0.
fn le32(data: &[u8], offset: usize) -> u32 {
    data.get(offset..offset + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

/// Reads a little-endian `u16` at `offset` of `data`, or 0.
fn le16(data: &[u8], offset: usize) -> u16 {
    data.get(offset..offset + 2)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u16::from_le_bytes)
}

/// Reads a chunk header at `pos`: the FourCC and the size. `None` at the
/// end of the input.
fn chunk_header(input: &mut Input<'_>, pos: u64) -> io::Result<Option<([u8; 4], u32)>> {
    let data = input.peek(pos, 8)?;
    let (Some(tag), Some(size)) = (data.get(..4), data.get(4..8)) else {
        return Ok(None);
    };
    let tag: [u8; 4] = tag.try_into().unwrap_or_default();
    Ok(Some((tag, le32(size, 0))))
}

/// The offset after a chunk with a body of `size` bytes at `pos`, with the
/// padding byte of an odd size.
fn next_chunk(pos: u64, size: u32) -> u64 {
    pos.saturating_add(8)
        .saturating_add(u64::from(size))
        .saturating_add(u64::from(size & 1))
}

/// Reads the body of a header chunk, at most `max_header_bytes`.
fn header_body(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
    pos: u64,
    size: u32,
) -> input::Result<Vec<u8>> {
    if u64::from(size) > options.max_header_bytes {
        return Err(VideoError::limit(VideoFormat::Avi, "an AVI header chunk is too large").into());
    }
    Ok(input.read(pos, u64::from(size))?)
}

/// Reads the header lists until `movi`, as `avi_read_header`.
fn read_header(input: &mut Input<'_>, options: &ReadVideoInfoOptions) -> input::Result<Header> {
    let riff = input.peek(0, 12)?;
    if riff.len() < 12 || &riff[..4] != b"RIFF" {
        return input::invalid(VideoFormat::Avi, "not a RIFF file");
    }
    let riff_end = 8 + u64::from(le32(riff, 4));
    let mut header = Header {
        riff_end,
        ..Header::default()
    };
    header.fsize = match input.size() {
        Some(size) if size >= riff_end => size,
        _ if riff_end == 8 => u64::MAX,
        _ => riff_end,
    };
    let mut pos = 12u64;
    let mut list_end = 0u64;
    let mut codec_kind: Option<[u8; 4]> = None;
    loop {
        input.tick(8)?;
        let Some((tag, size)) = chunk_header(input, pos)? else {
            return input::invalid(VideoFormat::Avi, "the movi list was not found");
        };
        let body = pos + 8;
        match &tag {
            b"LIST" => {
                list_end = body.saturating_add(u64::from(size));
                let list_type: [u8; 4] = input
                    .peek(body, 4)?
                    .try_into()
                    .map_err(|_| VideoError::decode(VideoFormat::Avi, "truncated LIST"))?;
                match &list_type {
                    b"movi" => {
                        header.movi_list = body;
                        header.movi_end = if size == 0 {
                            header.fsize
                        } else {
                            next_chunk(pos, size)
                        };
                        header.has_movi = true;
                        break;
                    }
                    b"INFO" => {
                        let data = header_body(input, options, body + 4, size.saturating_sub(4))?;
                        read_info(&data, &mut header.tags)?;
                        pos = next_chunk(pos, size);
                    }
                    b"ncdt" => {
                        let data = header_body(input, options, body + 4, size.saturating_sub(4))?;
                        read_nikon(&data, &mut header.tags);
                        pos = next_chunk(pos, size);
                    }
                    _ => pos = body + 4,
                }
                continue;
            }
            b"IDIT" => {
                let data = header_body(input, options, body, size.min(63))?;
                let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                if let Some(date) = idit_date(&data[..end]) {
                    header.tags.set("creation_time", date);
                }
            }
            b"avih" | b"amvh" => {
                let data = header_body(input, options, body, size.min(40))?;
                header.frame_period = le32(&data, 0);
                header.total_frames = le32(&data, 16);
            }
            b"strh" => {
                let data = header_body(input, options, body, size.min(56))?;
                let kind: [u8; 4] = data
                    .get(..4)
                    .and_then(|b| b.try_into().ok())
                    .unwrap_or_default();
                if &kind != b"pads" {
                    if header.streams.len() >= MAX_STREAMS {
                        return Err(
                            VideoError::limit(VideoFormat::Avi, "too many AVI streams").into()
                        );
                    }
                    header.streams.push(read_strh(&data, header.frame_period));
                    codec_kind = Some(kind);
                }
            }
            b"strf" => {
                let kind = codec_kind.unwrap_or_default();
                if let Some(stream) = header.streams.last_mut()
                    && !(size == 0 && matches!(&kind, b"vids" | b"auds"))
                    && stream.format.is_none()
                {
                    let size = if body < list_end {
                        size.min(u32::try_from(list_end - body).unwrap_or(u32::MAX))
                    } else {
                        size
                    };
                    let data = header_body(input, options, body, size)?;
                    read_strf(stream, &kind, &data, header.fsize)?;
                }
            }
            b"strd" => {
                if let Some(stream) = header.streams.last_mut()
                    && stream.extradata.is_empty()
                    && stream
                        .format
                        .as_ref()
                        .is_none_or(|f| f.codec_tag != tag_u32(b"H264"))
                {
                    let size = if body < list_end {
                        size.min(u32::try_from(list_end - body).unwrap_or(u32::MAX))
                    } else {
                        size
                    };
                    if size < 1 << 30 {
                        stream.extradata = header_body(input, options, body, size)?;
                    }
                }
            }
            b"indx" => {
                header.odml_indexes.push((body, size));
            }
            b"vprp" => {
                if let Some(stream) = header.streams.last_mut()
                    && size > 36
                {
                    let data = header_body(input, options, body, 36)?;
                    let aspect_den = i64::from(le16(&data, 20));
                    let aspect_num = i64::from(le16(&data, 22));
                    let active_num = i64::from(le32(&data, 24));
                    let active_den = i64::from(le32(&data, 28));
                    if aspect_num != 0 && aspect_den != 0 && active_num != 0 && active_den != 0 {
                        stream.sample_aspect_ratio =
                            Rational::new(aspect_num * active_den, aspect_den * active_num);
                    }
                }
            }
            b"strn" | b"isbj" | b"inam" | b"iart" | b"icop" | b"icmt" | b"ignr" | b"ipod"
            | b"isof"
                if !header.streams.is_empty() =>
            {
                let data = header_body(input, options, body, size)?;
                if let Some(stream) = header.streams.last_mut() {
                    if stream.tags.len() >= MAX_TAGS {
                        return Err(VideoError::limit(VideoFormat::Avi, "too many tags").into());
                    }
                    stream.tags.set(decode_text(&tag), c_string(&data));
                }
            }
            b"idx1" => {}
            _ => {
                if size > MAX_HEADER_CHUNK {
                    header.movi_list = pos + 4;
                    header.movi_end = header.fsize;
                    header.has_movi = true;
                    break;
                }
            }
        }
        pos = next_chunk(pos, size);
    }
    Ok(header)
}

/// The FourCC as the `u32` of FFmpeg (`MKTAG`).
fn tag_u32(tag: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*tag)
}

/// The text of a tag value: the bytes before the first NUL.
fn c_string(data: &[u8]) -> String {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    decode_text(&data[..end])
}

/// Reads a `strh` chunk.
fn read_strh(data: &[u8], frame_period: u32) -> AviStream {
    let kind: [u8; 4] = data
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .unwrap_or_default();
    let handler: [u8; 4] = data
        .get(4..8)
        .and_then(|b| b.try_into().ok())
        .unwrap_or_default();
    let mut scale = le32(data, 20);
    let mut rate = le32(data, 24);
    if scale == 0 || rate == 0 {
        if frame_period != 0 {
            rate = 1_000_000;
            scale = frame_period;
        } else {
            rate = 25;
            scale = 1;
        }
    }
    let mut start = u64::from(le32(data, 28));
    let length = le32(data, 32);
    if start > 3600 * u64::from(rate) / u64::from(scale) {
        start = 0;
    }
    let mut sample_size = le32(data, 44);
    if i32::try_from(sample_size).is_err() {
        sample_size = 0;
    }
    let dv = matches!(&kind, b"iavs" | b"ivas");
    if &kind == b"vids" {
        sample_size = 0;
    }
    let cum_len = i64::try_from(start * u64::from(sample_size.max(1))).unwrap_or(0);
    AviStream {
        kind,
        handler,
        scale,
        rate,
        start,
        length,
        sample_size,
        header_sample_size: sample_size,
        block_align: 0,
        format: None,
        extradata: Vec::new(),
        sample_aspect_ratio: None,
        tags: Tags::default(),
        index: IndexStats::default(),
        cum_len,
        first_offset: cum_len,
        dv,
    }
}

/// Reads a `strf` chunk: a `BITMAPINFOHEADER` or a `WAVEFORMATEX`.
fn read_strf(stream: &mut AviStream, kind: &[u8; 4], data: &[u8], fsize: u64) -> input::Result<()> {
    if stream.dv {
        stream.format = Some(StreamFormat {
            kind: StreamKind::Video,
            codec: Some("dvvideo"),
            codec_tag: tag_u32(&stream.handler),
            width: None,
            height: None,
            sample_rate: None,
            channels: None,
            bitrate: None,
        });
        return Ok(());
    }
    match kind {
        b"vids" => {
            let size = data.len();
            let bmp_size = le32(data, 0);
            let width = le32(data, 4);
            let height = le32(data, 8) as i32;
            let tag: [u8; 4] = data
                .get(16..20)
                .and_then(|b| b.try_into().ok())
                .unwrap_or_default();
            if matches!(&tag, b"DXSB" | b"DXSA") {
                stream.format = Some(StreamFormat {
                    kind: StreamKind::Subtitle,
                    codec: Some("xsub"),
                    codec_tag: tag_u32(&tag),
                    width: None,
                    height: None,
                    sample_rate: None,
                    channels: None,
                    bitrate: None,
                });
                return Ok(());
            }
            if size > 40 && size < 1 << 30 && (size as u64) < fsize {
                let extra = if bmp_size as usize == size - 1 && bmp_size & 1 == 1 {
                    (bmp_size as usize).saturating_sub(40)
                } else {
                    size - 40
                };
                stream.extradata = data.get(40..40 + extra).unwrap_or_default().to_vec();
            }
            if height == i32::MIN {
                return input::invalid(VideoFormat::Avi, "invalid BITMAPINFOHEADER height");
            }
            let mut codec = riff_tags::bmp_codec(tag);
            let mut codec_tag = tag_u32(&tag);
            if codec == Some("mpeg4") && &stream.handler == b"XVID" {
                codec_tag = tag_u32(b"XVID");
            }
            if codec == Some("avrn")
                && &tag == b"AVRn"
                && stream.extradata.get(28..31) != Some(b"1:1")
            {
                codec = Some("mjpeg");
            }
            stream.format = Some(StreamFormat {
                kind: StreamKind::Video,
                codec,
                codec_tag,
                width: Some(width),
                height: Some(height.unsigned_abs()),
                sample_rate: None,
                channels: None,
                bitrate: None,
            });
        }
        b"auds" => {
            let wav = read_wav_header(data)?;
            stream.block_align = u32::from(wav.block_align);
            stream.extradata = wav.extradata;
            if stream.sample_size != 0
                && wav.block_align != 0
                && stream.sample_size != u32::from(wav.block_align)
            {
                stream.sample_size = u32::from(wav.block_align);
            }
            let codec = wav.codec;
            if &stream.handler == b"Axan" {
                stream.block_align = 0;
            }
            if matches!(codec, Some("aac" | "ftr" | "flac" | "mp2"))
                && stream.block_align <= 4
                && stream.block_align != 0
            {
                stream.block_align = 0;
            }
            if (codec == Some("aac")
                && matches!(
                    (stream.block_align, stream.sample_size),
                    (1024, 1024) | (4096, 4096)
                ))
                || (codec == Some("mp3")
                    && stream.block_align == 1152
                    && stream.sample_size == 1152)
            {
                stream.sample_size = 0;
            }
            let (codec, codec_tag) = if &stream.handler == b"Axan" {
                (Some("xan_dpcm"), 0)
            } else {
                (codec, wav.codec_tag)
            };
            stream.format = Some(StreamFormat {
                kind: StreamKind::Audio,
                codec,
                codec_tag,
                width: None,
                height: None,
                sample_rate: Some(wav.sample_rate),
                channels: Some(u32::from(wav.channels)).filter(|&c| c > 0),
                bitrate: Some(wav.bitrate).filter(|&b| b > 0),
            });
        }
        b"txts" => {
            stream.format = Some(StreamFormat {
                kind: StreamKind::Subtitle,
                codec: None,
                codec_tag: 0,
                width: None,
                height: None,
                sample_rate: None,
                channels: None,
                bitrate: None,
            });
        }
        _ => {
            stream.format = Some(StreamFormat {
                kind: StreamKind::Data,
                codec: None,
                codec_tag: 0,
                width: None,
                height: None,
                sample_rate: None,
                channels: None,
                bitrate: None,
            });
        }
    }
    Ok(())
}

/// The values of a `WAVEFORMATEX`.
#[derive(Clone, Debug, Default)]
struct WavHeader {
    /// The FFmpeg codec name.
    codec: Option<&'static str>,
    /// The format tag, or the tag of the `WAVEFORMATEXTENSIBLE` subformat.
    codec_tag: u32,
    /// `nChannels`.
    channels: u16,
    /// `nSamplesPerSec`.
    sample_rate: u32,
    /// `nAvgBytesPerSec` × 8.
    bitrate: u64,
    /// `nBlockAlign`.
    block_align: u16,
    /// The bytes after the structure (`cbSize`).
    extradata: Vec<u8>,
}

/// The base GUIDs whose first 4 bytes are a format tag.
const BASE_GUIDS: [[u8; 12]; 3] = [
    [
        0x21, 0x07, 0xD3, 0x11, 0x86, 0x44, 0xC8, 0xC1, 0xCA, 0x00, 0x00, 0x00,
    ],
    [
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA,
    ],
    [
        0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71,
    ],
];

/// `ff_codec_wav_guids`.
const WAV_GUIDS: [([u8; 16], &str); 7] = [
    (
        [
            0x2C, 0x80, 0x6D, 0xE0, 0x46, 0xDB, 0xCF, 0x11, 0xB4, 0xD1, 0x00, 0x80, 0x5F, 0x6C,
            0xBB, 0xEA,
        ],
        "ac3",
    ),
    (
        [
            0xBF, 0xAA, 0x23, 0xE9, 0x58, 0xCB, 0x71, 0x44, 0xA1, 0x19, 0xFF, 0xFA, 0x01, 0xE4,
            0xCE, 0x62,
        ],
        "atrac3p",
    ),
    (
        [
            0xD2, 0x42, 0xE1, 0x47, 0xBA, 0x36, 0x8D, 0x4D, 0x88, 0xFC, 0x61, 0x65, 0x4F, 0x8C,
            0x83, 0x6C,
        ],
        "atrac9",
    ),
    (
        [
            0xAF, 0x87, 0xFB, 0xA7, 0x02, 0x2D, 0xFB, 0x42, 0xA4, 0xD4, 0x05, 0xCD, 0x93, 0x84,
            0x3B, 0xDD,
        ],
        "eac3",
    ),
    (
        [
            0x2B, 0x80, 0x6D, 0xE0, 0x46, 0xDB, 0xCF, 0x11, 0xB4, 0xD1, 0x00, 0x80, 0x5F, 0x6C,
            0xBB, 0xEA,
        ],
        "mp2",
    ),
    (
        [
            0x82, 0xEC, 0x1F, 0x6A, 0xCA, 0xDB, 0x19, 0x45, 0xBD, 0xE7, 0x56, 0xD3, 0xB3, 0xEF,
            0x98, 0x1D,
        ],
        "adpcm_agm",
    ),
    (
        [
            0x3A, 0xC1, 0xFA, 0x38, 0x81, 0x1D, 0x43, 0x61, 0xA4, 0x0D, 0xCE, 0x53, 0xCA, 0x60,
            0x7C, 0xD1,
        ],
        "dfpwm",
    ),
];

/// Reads a `WAVEFORMATEX` or `WAVEFORMATEXTENSIBLE`, as
/// `ff_get_wav_header`.
fn read_wav_header(data: &[u8]) -> input::Result<WavHeader> {
    let size = data.len();
    if size < 14 {
        return input::invalid(VideoFormat::Avi, "the WAVEFORMATEX is too short");
    }
    let id = le16(data, 0);
    let mut wav = WavHeader::default();
    let mut bits = 8u16;
    if id != 0x0165 {
        wav.channels = le16(data, 2);
        wav.sample_rate = le32(data, 4);
        wav.bitrate = u64::from(le32(data, 8)) * 8;
        wav.block_align = le16(data, 12);
    }
    if size > 14 {
        bits = le16(data, 14);
    }
    if id != 0xFFFE {
        wav.codec_tag = u32::from(id);
        wav.codec = riff_tags::wav_codec(u32::from(id), bits);
    }
    if size >= 18 && id != 0x0165 {
        let cb_size = usize::from(le16(data, 16)).min(size - 18);
        let mut extra_start = 18;
        let mut cb = cb_size;
        if cb >= 22 && id == 0xFFFE {
            let valid_bits = le16(data, 18);
            if valid_bits != 0 {
                bits = valid_bits;
            }
            let guid: [u8; 16] = data
                .get(24..40)
                .and_then(|b| b.try_into().ok())
                .unwrap_or_default();
            if BASE_GUIDS.iter().any(|base| guid[4..] == base[..]) {
                wav.codec_tag = le32(&guid, 0);
                wav.codec = riff_tags::wav_codec(wav.codec_tag, bits);
            } else {
                wav.codec = WAV_GUIDS.iter().find(|(g, _)| *g == guid).map(|(_, c)| *c);
            }
            extra_start += 22;
            cb -= 22;
        }
        if cb > 0 {
            wav.extradata = data
                .get(extra_start..extra_start + cb)
                .unwrap_or_default()
                .to_vec();
        }
    } else if id == 0x0165 && size >= 32 {
        let extra = data.get(4..).unwrap_or_default();
        let streams = usize::from(le16(extra, 4));
        wav.sample_rate = le32(extra, 12);
        wav.bitrate = 0;
        if extra.len() < 8 + streams * 20 {
            return input::invalid(VideoFormat::Avi, "invalid XMA2 header");
        }
        wav.channels = (0..streams)
            .map(|i| u16::from(extra.get(8 + i * 20 + 17).copied().unwrap_or(0)))
            .sum();
        wav.extradata = extra.to_vec();
    }
    if wav.sample_rate == 0 || wav.sample_rate > i32::MAX as u32 {
        return input::invalid(VideoFormat::Avi, "invalid sample rate");
    }
    if wav.codec == Some("aac_latm") {
        wav.channels = 0;
    }
    Ok(wav)
}

/// Reads the subchunks of an `INFO` list, as `ff_read_riff_info`.
fn read_info(data: &[u8], tags: &mut Tags) -> input::Result<()> {
    let mut pos = 0usize;
    let mut count = 0;
    while pos + 8 <= data.len() {
        let code: [u8; 4] = data[pos..pos + 4].try_into().unwrap_or_default();
        let size = le32(data, pos + 4) as usize;
        pos += 8;
        let padded = size.saturating_add(size & 1);
        let Some(value) = data.get(pos..pos.saturating_add(size).min(data.len())) else {
            break;
        };
        if size > data.len() - pos {
            break;
        }
        pos = pos.saturating_add(padded);
        if code == [0; 4] {
            continue;
        }
        count += 1;
        if count > MAX_TAGS {
            return Err(VideoError::limit(VideoFormat::Avi, "too many INFO tags").into());
        }
        tags.set(decode_text(&code), c_string(value));
    }
    Ok(())
}

/// Reads the Nikon `ncdt` list, as `avi_read_nikon`.
fn read_nikon(data: &[u8], tags: &mut Tags) {
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let code = &data[pos..pos + 4];
        let size = le32(data, pos + 4) as usize;
        pos += 8;
        let end = pos.saturating_add(size).min(data.len());
        if code == b"nctg" {
            let mut p = pos;
            while p + 4 <= end {
                let tag = le16(data, p);
                let len = usize::from(le16(data, p + 2)).min(end - (p + 4));
                p += 4;
                let value = &data[p..p + len.min(63)];
                let mut text = c_string(value);
                let name = match tag {
                    0x03 => Some("maker"),
                    0x04 => Some("model"),
                    0x13 => {
                        if text.as_bytes().get(4) == Some(&b':')
                            && text.as_bytes().get(7) == Some(&b':')
                        {
                            text.replace_range(4..5, "-");
                            text.replace_range(7..8, "-");
                        }
                        Some("creation_time")
                    }
                    _ => None,
                };
                if let Some(name) = name {
                    tags.set(name, text);
                }
                p += len;
            }
        }
        pos = end;
    }
}

/// The month names of `avi_metadata_creation_time`.
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Converts an `IDIT` date, as `avi_metadata_creation_time`: the standard
/// AVI form `Mon Mar 10 15:04:43 2003` becomes `2003-03-10 15:04:43`, and
/// `YYYY/MM/DD...` becomes `YYYY-MM-DD...`.
fn idit_date(date: &[u8]) -> Option<String> {
    let text = decode_text(date);
    let words: Vec<&str> = text.split_ascii_whitespace().collect();
    if let [weekday, month, day, time, year, ..] = words[..]
        && weekday.len() <= 3
        && month.len() <= 3
        && time.len() <= 8
        && let Some(month) = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(month))
        && let Ok(day) = day.parse::<u32>()
        && day < 100
    {
        let digits: String = year
            .chars()
            .take(4)
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(year) = digits.parse::<u32>() {
            return Some(format!("{year:04}-{:02}-{day:02} {time}", month + 1));
        }
    }
    let bytes = text.as_bytes();
    if bytes.get(4) == Some(&b'/') && bytes.get(7) == Some(&b'/') {
        let mut out = text.clone();
        out.replace_range(4..5, "-");
        out.replace_range(7..8, "-");
        return Some(out);
    }
    None
}

/// Parses a `creation_time` tag of the form `YYYY-MM-DD[ HH:MM:SS]` as
/// milliseconds since the Unix epoch.
fn parse_date(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())
            .flatten()
    };
    let year = number(0..4)?;
    let month = number(5..7)?;
    let day = number(8..10)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, minute, second) = if text.len() >= 19 {
        (number(11..13)?, number(14..16)?, number(17..19)?)
    } else {
        (0, 0, 0)
    };
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let millis = ((days * 24 + hour) * 60 + minute) * 60 + second;
    let millis = millis * 1000;
    (millis != 0).then_some(millis)
}

/// The days since 1970-01-01 of a date of the proleptic Gregorian
/// calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Converts the keys of a dictionary as `ff_metadata_conv_ctx` with
/// `avi_metadata_conv`, then `ff_riff_info_conv`.
fn convert_tags(tags: &Tags) -> Tags {
    let mut out = Tags::default();
    for (key, value) in tags.iter() {
        let key = convert_key(key);
        out.set(key, value);
    }
    out
}

/// Converts one key: the first pass with the AVI table, the second with
/// the RIFF `INFO` table.
fn convert_key(key: &str) -> &str {
    let (avi, info) = KEY_CONVERSIONS.split_at(9);
    let key = avi
        .iter()
        .find(|(native, _)| native.eq_ignore_ascii_case(key))
        .map_or(key, |(_, generic)| generic);
    info.iter()
        .find(|(native, _)| native.eq_ignore_ascii_case(key))
        .map_or(key, |(_, generic)| generic)
}

/// Reads the index: the OpenDML `indx` chunks, else the `idx1` chunk and
/// the `INFO` lists after `movi`, as `avi_load_index`.
fn read_index(input: &mut Input<'_>, header: &mut Header) -> input::Result<()> {
    let mut loaded = false;
    let mut budget = MAX_INDEX_ENTRIES;
    let indexes = std::mem::take(&mut header.odml_indexes);
    let before: Vec<(IndexStats, i64)> = header
        .streams
        .iter()
        .map(|s| (s.index, s.cum_len))
        .collect();
    for &(pos, _) in &indexes {
        let mut visited = Vec::new();
        if read_odml_index(input, header, pos, 0, &mut budget, &mut visited)?.is_some() {
            loaded = true;
        }
    }
    header.odml_indexes = indexes;
    if loaded || !header.has_movi {
        return Ok(());
    }
    // The entries of a broken OpenDML index give way to `idx1`: FFmpeg
    // replaces index entries that have the same timestamp.
    for (stream, (index, cum_len)) in header.streams.iter_mut().zip(before) {
        stream.index = index;
        stream.cum_len = cum_len;
    }
    let mut pos = header.movi_end;
    let mut found = false;
    let mut steps = 0u32;
    loop {
        steps += 1;
        if steps > 4096 {
            break;
        }
        let Some((tag, size)) = chunk_header(input, pos)? else {
            break;
        };
        if input.size().is_some_and(|s| pos + 8 > s) {
            break;
        }
        match &tag {
            b"idx1" => {
                if read_idx1(input, header, pos + 8, size, &mut budget)? {
                    found = true;
                }
            }
            b"LIST" => {
                if input.peek(pos + 8, 4)? == b"INFO" {
                    let len = size.saturating_sub(4).min(1 << 24);
                    let data = input.read(pos + 12, u64::from(len))?;
                    read_info(&data, &mut header.tags)?;
                }
            }
            _ if found => break,
            _ => {}
        }
        pos = next_chunk(pos, size);
    }
    Ok(())
}

/// Reads an OpenDML index chunk body at `pos`, as `read_odml_index`.
/// Returns `None` when the index is not valid.
fn read_odml_index(
    input: &mut Input<'_>,
    header: &mut Header,
    pos: u64,
    depth: u32,
    budget: &mut u64,
    visited: &mut Vec<u64>,
) -> input::Result<Option<()>> {
    if depth > MAX_ODML_DEPTH || visited.contains(&pos) || visited.len() > 1 << 16 {
        return Ok(None);
    }
    visited.push(pos);
    let head = input.peek(pos, 24)?.to_vec();
    if head.len() < 24 {
        return Ok(None);
    }
    let longs_per_entry = le16(&head, 0);
    let sub_type = head[2];
    let index_type = head[3];
    let entries = le32(&head, 4);
    let chunk_id = &head[8..12];
    let mut base = u64::from(le32(&head, 12)) | (u64::from(le32(&head, 16)) << 32);
    let stream_id = match (chunk_id[0], chunk_id[1]) {
        (a @ b'0'..=b'9', b @ b'0'..=b'9') => usize::from(a - b'0') * 10 + usize::from(b - b'0'),
        _ => return Ok(None),
    };
    if stream_id >= header.streams.len()
        || sub_type != 0
        || i32::try_from(entries).is_err()
        || index_type > 1
        || (index_type == 1 && longs_per_entry != 2)
    {
        return Ok(None);
    }
    let fsize = header.fsize;
    if base >= fsize {
        let low = base & 0xFFFF_FFFF;
        if base >> 32 == low && low < fsize && fsize <= 0xFFFF_FFFF {
            base = low;
        } else {
            return Ok(None);
        }
    }
    let entry_size = if index_type == 1 { 8u64 } else { 16 };
    let mut offset = pos + 24;
    let mut remaining = u64::from(entries);
    let mut last_pos = None;
    while remaining > 0 {
        let count = remaining.min(INDEX_CHUNK as u64 / entry_size);
        let data = input.read(offset, count * entry_size)?;
        input.tick(data.len() as u64)?;
        let complete = data.len() as u64 / entry_size;
        for i in 0..complete as usize {
            let e = i * entry_size as usize;
            if *budget == 0 {
                return Ok(None);
            }
            *budget -= 1;
            if index_type == 1 {
                let entry_pos = (u64::from(le32(&data, e)) + base).wrapping_sub(8);
                let len = le32(&data, e + 4) & 0x7FFF_FFFF;
                let stream = &mut header.streams[stream_id];
                if last_pos != Some(entry_pos) && len != 0 {
                    stream.add_entry(entry_pos, len);
                }
                stream.cum_len = stream
                    .cum_len
                    .saturating_add(stream.duration_of(u64::from(len)));
                last_pos = Some(entry_pos);
            } else {
                let sub = u64::from(le32(&data, e)) | (u64::from(le32(&data, e + 4)) << 32);
                if sub > i64::MAX as u64 - 8 {
                    return Ok(None);
                }
                if read_odml_index(input, header, sub + 8, depth + 1, budget, visited)?.is_none() {
                    return Ok(None);
                }
            }
        }
        if complete < count {
            return Ok(None);
        }
        remaining -= count;
        offset += count * entry_size;
    }
    Ok(Some(()))
}

/// Reads the `idx1` chunk body at `pos`, as `avi_read_idx1`. Returns
/// `false` when the chunk has no entries.
fn read_idx1(
    input: &mut Input<'_>,
    header: &mut Header,
    pos: u64,
    size: u32,
    budget: &mut u64,
) -> input::Result<bool> {
    let entries = u64::from(size / 16);
    if entries == 0 {
        return Ok(false);
    }
    let first_packet_pos = first_chunk(input, header)?.unwrap_or(0);
    let mut data_offset: i64 = 0;
    let mut first_packet = true;
    let mut last_idx: Option<i64> = None;
    let mut offset = pos;
    let mut remaining = entries;
    while remaining > 0 {
        let count = remaining.min(INDEX_CHUNK as u64 / 16);
        let data = input.read(offset, count * 16)?;
        input.tick(data.len() as u64)?;
        for entry in data.as_chunks::<16>().0 {
            if *budget == 0 {
                return Ok(true);
            }
            *budget -= 1;
            let tag = &entry[..4];
            let len = le32(entry, 12);
            let mut entry_pos = i64::from(le32(entry, 8));
            let index = usize::from(tag[0].wrapping_sub(b'0')) * 10
                + usize::from(tag[1].wrapping_sub(b'0'));
            if index >= header.streams.len() || !tag[0].is_ascii_digit() || !tag[1].is_ascii_digit()
            {
                continue;
            }
            if &tag[2..4] == b"pc" {
                continue;
            }
            if first_packet && first_packet_pos != 0 {
                let movi = header.movi_list as i64;
                if movi + 4 != entry_pos || entry_pos + 500 > first_packet_pos as i64 {
                    data_offset = first_packet_pos as i64 - entry_pos;
                }
                first_packet = false;
            }
            entry_pos = entry_pos.saturating_add(data_offset);
            let stream = &mut header.streams[index];
            if last_idx != Some(entry_pos) && len != 0 {
                stream.add_entry(u64::try_from(entry_pos).unwrap_or(0), len);
                last_idx = Some(entry_pos);
            }
            stream.cum_len = stream
                .cum_len
                .saturating_add(stream.duration_of(u64::from(len)));
        }
        let read = data.len() as u64 / 16;
        if read < count {
            break;
        }
        remaining -= count;
        offset += count * 16;
    }
    Ok(true)
}

/// The position of the first stream chunk of `movi`, as `avi_sync` with
/// `exit_early`.
fn first_chunk(input: &mut Input<'_>, header: &Header) -> io::Result<Option<u64>> {
    let mut pos = header.movi_list + 4;
    for _ in 0..64 {
        let Some((tag, size)) = chunk_header(input, pos)? else {
            return Ok(None);
        };
        match chunk_kind(&tag, header.streams.len()) {
            ChunkKind::Stream(_) | ChunkKind::Palette(_) => return Ok(Some(pos)),
            ChunkKind::List | ChunkKind::Riff => pos += 12,
            ChunkKind::Skip => pos = next_chunk(pos, size),
            ChunkKind::Unknown => return Ok(None),
        }
    }
    Ok(None)
}

/// What a chunk of `movi` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChunkKind {
    /// A data chunk of a stream (`00dc`, `01wb`, ...).
    Stream(usize),
    /// A palette change of a stream (`00pc`).
    Palette(usize),
    /// A list to enter (`LIST rec `, `LIST movi`).
    List,
    /// A `RIFF AVIX` part to enter.
    Riff,
    /// A chunk to skip: `JUNK`, `idx1`, `indx`, `ix##`, `##ix`, or a chunk
    /// of a stream that does not exist.
    Skip,
    /// Not a chunk header: the data needs a resync.
    Unknown,
}

/// The stream number of the first two bytes of a chunk ID.
fn stream_number(id: &[u8]) -> Option<usize> {
    match id {
        [a @ b'0'..=b'9', b @ b'0'..=b'9', ..] => {
            Some(usize::from(a - b'0') * 10 + usize::from(b - b'0'))
        }
        _ => None,
    }
}

/// Classifies a chunk ID of `movi`.
fn chunk_kind(tag: &[u8; 4], streams: usize) -> ChunkKind {
    match tag {
        b"LIST" => return ChunkKind::List,
        b"RIFF" => return ChunkKind::Riff,
        b"JUNK" | b"idx1" | b"indx" => return ChunkKind::Skip,
        _ => {}
    }
    if &tag[..2] == b"ix" && stream_number(&tag[2..]).is_some() {
        return ChunkKind::Skip;
    }
    let Some(n) = stream_number(tag) else {
        return ChunkKind::Unknown;
    };
    if !tag[2].is_ascii() || !tag[3].is_ascii() || tag[2] < 0x20 || tag[3] < 0x20 {
        return ChunkKind::Unknown;
    }
    if n >= streams.min(MAX_CHUNK_STREAMS) || &tag[2..] == b"ix" {
        return ChunkKind::Skip;
    }
    if &tag[2..] == b"pc" {
        return ChunkKind::Palette(n);
    }
    ChunkKind::Stream(n)
}

/// Finds the next chunk header after damaged data at `pos`, as the byte
/// search of `avi_sync`. Returns `None` when none is found within
/// [`MAX_RESYNC`] bytes.
fn resync(input: &mut Input<'_>, pos: u64, streams: usize, fsize: u64) -> io::Result<Option<u64>> {
    let mut start = pos;
    let end = pos.saturating_add(MAX_RESYNC);
    while start < end {
        let data = input.peek(start, 4096 + 8)?.to_vec();
        input.tick(data.len() as u64)?;
        if data.len() < 8 {
            return Ok(None);
        }
        for i in 0..data.len() - 7 {
            let tag: [u8; 4] = data[i..i + 4].try_into().unwrap_or_default();
            let size = le32(&data, i + 4);
            let at = start + i as u64;
            if at.saturating_add(u64::from(size)) > fsize {
                continue;
            }
            if matches!(
                chunk_kind(&tag, streams),
                ChunkKind::Stream(_) | ChunkKind::List
            ) {
                return Ok(Some(at));
            }
        }
        start += (data.len() - 7) as u64;
    }
    Ok(None)
}

/// The cursor of a walk over the chunks of `movi`.
struct ChunkWalk {
    pos: u64,
    fsize: u64,
    streams: usize,
    /// The walk has ended. A forward-only input may no longer have the
    /// data at `pos`, for example after a resync that found nothing.
    done: bool,
}

/// A chunk of a stream that the walk found.
#[derive(Clone, Copy)]
struct StreamChunk {
    stream: usize,
    pos: u64,
    size: u32,
}

impl ChunkWalk {
    fn new(header: &Header) -> Self {
        Self {
            pos: header.movi_list + 4,
            fsize: header.fsize,
            streams: header.streams.len(),
            done: false,
        }
    }

    /// Returns the next chunk of a stream, or `None` at the end. Sets
    /// `truncated` when a chunk ends after the end of the input.
    fn next(
        &mut self,
        input: &mut Input<'_>,
        truncated: &mut bool,
    ) -> io::Result<Option<StreamChunk>> {
        if self.done {
            return Ok(None);
        }
        let chunk = self.find(input, truncated)?;
        self.done = chunk.is_none();
        Ok(chunk)
    }

    /// Finds the next chunk of a stream for `next`.
    fn find(
        &mut self,
        input: &mut Input<'_>,
        truncated: &mut bool,
    ) -> io::Result<Option<StreamChunk>> {
        loop {
            input.tick(8)?;
            let Some((tag, size)) = chunk_header(input, self.pos)? else {
                return Ok(None);
            };
            let pos = self.pos;
            match chunk_kind(&tag, self.streams) {
                ChunkKind::List | ChunkKind::Riff => self.pos += 12,
                ChunkKind::Skip | ChunkKind::Palette(_) => self.pos = next_chunk(pos, size),
                ChunkKind::Stream(stream) => {
                    if pos.saturating_add(8 + u64::from(size)) > self.fsize {
                        *truncated = true;
                    }
                    self.pos = next_chunk(pos, size);
                    return Ok(Some(StreamChunk { stream, pos, size }));
                }
                ChunkKind::Unknown => match resync(input, pos + 1, self.streams, self.fsize)? {
                    Some(next) => self.pos = next,
                    None => return Ok(None),
                },
            }
            if let Some(size) = input.size()
                && self.pos >= size
            {
                return Ok(None);
            }
        }
    }
}

/// Makes the stream state of an AVI stream from the header and the index.
fn make_stream(
    avi: &AviStream,
    header: &Header,
    file_size: Option<u64>,
    seekable: bool,
    first_packets: bool,
) -> StreamState {
    let kind = avi.kind();
    let mut state = StreamState::new(kind);
    let stream = &mut state.stream;
    let format = avi.format.as_ref();
    stream.codec = format.and_then(|f| f.codec).map(str::to_owned);
    stream.codec_tag = format
        .map(|f| f.codec_tag)
        .filter(|&tag| tag != 0)
        .map(|tag| riff_tags::fourcc_string(tag.to_le_bytes()));
    stream.time_base = Rational::new(i64::from(avi.scale), i64::from(avi.rate));
    stream.start_pts = Some(0);
    stream.start_time = Some(0.0);
    if avi.header_sample_size == 0 && !avi.dv {
        let mut duration = i64::from(avi.length);
        if let Some(size) = file_size
            && duration > 0
            && header.riff_end > size
        {
            duration = rescale_round(duration, size, header.riff_end);
        }
        stream.duration_ts = Some(duration);
    }
    if seekable && avi.index.entries > 0 {
        stream.frame_count = Some(avi.index.packets);
        stream.size = Some(avi.index.bytes);
    }
    stream.bitrate = format.and_then(|f| f.bitrate);
    stream.tags = convert_tags(&avi.tags);
    stream.title = stream.tags.get("title").map(str::to_owned);
    match kind {
        StreamKind::Video => {
            if let Some(video) = stream.video_mut() {
                video.width = format.and_then(|f| f.width).filter(|&w| w > 0);
                video.height = format.and_then(|f| f.height).filter(|&h| h > 0);
            }
            if !avi.dv {
                let rate = Rational::new(i64::from(avi.rate), i64::from(avi.scale));
                state.timing.demuxer_frame_rate = rate;
                // Without the first packets, the base rate comes from the
                // stream header too: FFmpeg measures the same rate for a
                // stream whose chunks all take one frame.
                if !first_packets {
                    state.timing.demuxer_base_rate = rate;
                }
            }
            state.timing.container_vfr = timing::avi_vfr(avi.rate, avi.scale);
        }
        StreamKind::Audio => {
            if let Some(audio) = stream.audio_mut() {
                audio.sample_rate = format.and_then(|f| f.sample_rate);
                audio.channels = format.and_then(|f| f.channels);
            }
        }
        _ => {}
    }
    let codec = state.stream.codec.as_deref().unwrap_or("");
    let extradata = avi.extradata.clone();
    let (config, framing) = match codec {
        "h264" | "hevc" => {
            let framing = match extradata.first() {
                Some(1) => {
                    let length = if codec == "h264" {
                        extradata.get(4)
                    } else {
                        extradata.get(21)
                    };
                    Framing::LengthPrefixed(length.map_or(4, |b| (b & 3) + 1))
                }
                _ => Framing::AnnexB,
            };
            let config = if extradata.is_empty() {
                CodecConfig::None
            } else if codec == "h264" {
                CodecConfig::Avc(extradata)
            } else {
                CodecConfig::Hevc(extradata)
            };
            (config, framing)
        }
        "mpeg4" if !extradata.is_empty() => (CodecConfig::Mpeg4Visual(extradata), Framing::Raw),
        "aac" if !extradata.is_empty() => (CodecConfig::Aac(extradata), Framing::Raw),
        _ if kind == StreamKind::Video && !extradata.is_empty() => {
            (CodecConfig::Other(extradata), Framing::Raw)
        }
        _ => (CodecConfig::None, Framing::Raw),
    };
    state.codec.config = config;
    state.codec.framing = framing;
    codec::apply_config(&mut state.stream, &mut state.codec);
    state
}

/// `av_rescale(value, num, den)`, rounded to the nearest.
fn rescale_round(value: i64, num: u64, den: u64) -> i64 {
    if den == 0 {
        return value;
    }
    let product = i128::from(value) * i128::from(num);
    let den = i128::from(den);
    i64::try_from((product + den / 2) / den).unwrap_or(i64::MAX)
}

/// `calculate_bitrate`: the bitrate of each stream without one, from the
/// index, when the index covers the file.
fn calculate_bitrates(header: &mut Header, file_size: u64) {
    let mut lensum: u64 = 0;
    let mut maxpos: u64 = 0;
    for stream in &header.streams {
        if stream.index.entries == 0 {
            continue;
        }
        lensum = lensum.saturating_add(stream.index.bytes);
        maxpos = maxpos.max(stream.index.last_pos);
    }
    // av_rescale(io_fsize, 9, 10) rounds to the nearest.
    if u128::from(maxpos) < (u128::from(file_size) * 9 + 5) / 10 {
        return;
    }
    let (lensum, maxpos) = (u128::from(lensum), u128::from(maxpos));
    if lensum * 9 / 10 > maxpos || lensum < maxpos * 9 / 10 {
        return;
    }
    for stream in &mut header.streams {
        let Some(format) = stream.format.as_mut() else {
            continue;
        };
        if stream.index.entries < 2 || format.bitrate.is_some_and(|b| b > 0) {
            continue;
        }
        let Some(time_base) = Rational::new(i64::from(stream.scale), i64::from(stream.rate)) else {
            continue;
        };
        let duration = i128::from(stream.index.last_ts) - i128::from(stream.index.first_ts);
        let den = duration * i128::from(time_base.numerator);
        if den <= 0 {
            continue;
        }
        let num = i128::from(stream.index.bytes) * 8 * i128::from(time_base.denominator) + den / 2;
        let bitrate = num / den;
        if bitrate > 0 && bitrate <= i128::from(i64::MAX) {
            format.bitrate = Some(bitrate as u64);
        }
    }
}

/// Reads the first chunks of `movi` and gives them to the first-packet
/// step, and to `counter` when it is given. Returns the walk at the chunk
/// after the last one that it read, and whether a chunk ends after the end
/// of the input, or `None` when `movi` cannot be read.
fn read_first_packets(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
    header: &Header,
    streams: &mut [StreamState],
    mut counter: Option<&mut ScanCounter>,
) -> input::Result<Option<(ChunkWalk, bool)>> {
    if !header.has_movi || !input.can_read(header.movi_list + 4) {
        return Ok(None);
    }
    let mut probe = Probe::new(VideoFormat::Avi, options, streams);
    let mut walk = ChunkWalk::new(header);
    let mut offsets: Vec<i64> = header.streams.iter().map(|s| s.first_offset).collect();
    let mut truncated = false;
    while !probe.done() {
        let Some(chunk) = walk.next(input, &mut truncated)? else {
            break;
        };
        if let Some(counter) = counter.as_deref_mut() {
            counter.add(input, header, &chunk);
        }
        let Some(avi) = header.streams.get(chunk.stream) else {
            continue;
        };
        let offset = offsets[chunk.stream];
        probe.count(8 + u64::from(chunk.size));
        if chunk.size == 0 {
            offsets[chunk.stream] = offset.saturating_add(avi.duration_of(0));
            continue;
        }
        let dts = if avi.sample_size != 0 {
            offset / i64::from(avi.sample_size)
        } else {
            offset
        };
        offsets[chunk.stream] = offset.saturating_add(avi.duration_of(u64::from(chunk.size)));
        if !probe.wants(chunk.stream) {
            continue;
        }
        let data = input.read(chunk.pos + 8, u64::from(chunk.size))?;
        let time = PacketTime {
            dts: Some(dts),
            ..PacketTime::default()
        };
        probe.feed(streams, chunk.stream, &data, time);
    }
    Ok(Some((walk, truncated)))
}

/// The result of `scan` for one stream.
#[derive(Clone, Copy, Debug, Default)]
struct ScannedStream {
    packets: u64,
    bytes: u64,
    /// The duration in time-base units.
    duration: i64,
}

/// The result of `scan`.
#[derive(Clone, Debug, Default)]
struct Scanned {
    streams: Vec<ScannedStream>,
    truncated: bool,
}

/// The `scan` statistics of the chunks that a walk has read.
struct ScanCounter {
    result: Scanned,
    /// The DTS after the last chunk of each stream.
    offsets: Vec<i64>,
    /// The last chunk, which is counted with the next one or at the end:
    /// a forward-only input may learn its size only when a read reaches
    /// the end inside this chunk.
    pending: Option<StreamChunk>,
}

impl ScanCounter {
    fn new(header: &Header) -> Self {
        Self {
            result: Scanned {
                streams: vec![ScannedStream::default(); header.streams.len()],
                truncated: false,
            },
            offsets: header.streams.iter().map(|s| s.first_offset).collect(),
            pending: None,
        }
    }

    /// Adds a chunk, and counts the chunk before it.
    fn add(&mut self, input: &Input<'_>, header: &Header, chunk: &StreamChunk) {
        if let Some(last) = self.pending.replace(*chunk) {
            self.count(input, header, &last);
        }
    }

    /// Counts a chunk, up to the end of the input when it is known.
    fn count(&mut self, input: &Input<'_>, header: &Header, chunk: &StreamChunk) {
        let (Some(avi), Some(scanned), Some(offset)) = (
            header.streams.get(chunk.stream),
            self.result.streams.get_mut(chunk.stream),
            self.offsets.get_mut(chunk.stream),
        ) else {
            return;
        };
        let mut size = u64::from(chunk.size);
        if let Some(file_size) = input.size() {
            let available = file_size.saturating_sub(chunk.pos + 8);
            if available < size {
                self.result.truncated = true;
                size = available;
            }
        }
        *offset = offset.saturating_add(avi.duration_of(size));
        if size == 0 {
            return;
        }
        scanned.packets += avi.packets_of(size);
        scanned.bytes += size;
    }

    /// Counts the last chunk and returns the result with the duration of
    /// each stream.
    fn finish(mut self, input: &Input<'_>, header: &Header) -> Scanned {
        if let Some(last) = self.pending.take() {
            self.count(input, header, &last);
        }
        for ((scanned, avi), offset) in self
            .result
            .streams
            .iter_mut()
            .zip(&header.streams)
            .zip(self.offsets)
        {
            let end = if avi.sample_size != 0 {
                offset / i64::from(avi.sample_size)
            } else {
                offset
            };
            scanned.duration = end.saturating_sub(i64::try_from(avi.start).unwrap_or(0));
        }
        self.result
    }
}

/// Reads the chunk headers of every `movi` list, after the chunks that
/// `counted` has counted when it is given.
fn scan(
    input: &mut Input<'_>,
    header: &Header,
    counted: Option<(ScanCounter, ChunkWalk)>,
) -> input::Result<Scanned> {
    let (mut counter, mut walk) = match counted {
        Some(counted) => counted,
        None => {
            if !header.has_movi || !input.can_read(header.movi_list + 4) {
                return Ok(ScanCounter::new(header).result);
            }
            (ScanCounter::new(header), ChunkWalk::new(header))
        }
    };
    walk.fsize = input.size().map_or(header.fsize, |s| s.max(header.fsize));
    while let Some(chunk) = walk.next(input, &mut counter.result.truncated)? {
        counter.add(input, header, &chunk);
    }
    Ok(counter.finish(input, header))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_keys() {
        assert_eq!(convert_key("ISFT"), "software");
        assert_eq!(convert_key("INAM"), "title");
        assert_eq!(convert_key("strn"), "title");
        assert_eq!(convert_key("ICRD"), "date");
        assert_eq!(convert_key("ITCH"), "encoded_by");
        assert_eq!(convert_key("IENG"), "IENG");
    }

    #[test]
    fn converts_dates() {
        assert_eq!(
            idit_date(b"Mon Mar 10 15:04:43 2003").as_deref(),
            Some("2003-03-10 15:04:43")
        );
        assert_eq!(
            idit_date(b"2005/01/02 10:00:00").as_deref(),
            Some("2005-01-02 10:00:00")
        );
        assert_eq!(idit_date(b"garbage"), None);
        assert_eq!(parse_date("2003-03-10 15:04:43"), Some(1_047_308_683_000));
        assert_eq!(parse_date("1970-01-01"), None);
        assert_eq!(parse_date("2003-13-10"), None);
    }

    #[test]
    fn reads_wav_headers() {
        // WAVEFORMATEX of MP3, 44100 Hz stereo, 8000 bytes/s.
        let mut data = vec![
            0x55, 0, 2, 0, 0x44, 0xac, 0, 0, 0x40, 0x1f, 0, 0, 1, 0, 0, 0, 12, 0,
        ];
        data.extend([1, 0, 2, 0, 0, 0, 0x80, 4, 1, 0, 0x71, 5]);
        let wav = read_wav_header(&data).unwrap();
        assert_eq!(wav.codec, Some("mp3"));
        assert_eq!(wav.sample_rate, 44100);
        assert_eq!(wav.channels, 2);
        assert_eq!(wav.bitrate, 64000);
        assert_eq!(wav.extradata.len(), 12);
        assert!(read_wav_header(&data[..10]).is_err());
        // A zero sample rate is not valid.
        let mut zero = data.clone();
        zero[4..8].fill(0);
        assert!(read_wav_header(&zero).is_err());
    }

    #[test]
    fn classifies_chunks() {
        assert_eq!(chunk_kind(b"00dc", 2), ChunkKind::Stream(0));
        assert_eq!(chunk_kind(b"01wb", 2), ChunkKind::Stream(1));
        assert_eq!(chunk_kind(b"02wb", 2), ChunkKind::Skip);
        assert_eq!(chunk_kind(b"00pc", 2), ChunkKind::Palette(0));
        assert_eq!(chunk_kind(b"ix00", 2), ChunkKind::Skip);
        assert_eq!(chunk_kind(b"00ix", 2), ChunkKind::Skip);
        assert_eq!(chunk_kind(b"LIST", 2), ChunkKind::List);
        assert_eq!(chunk_kind(b"\0\0\0\0", 2), ChunkKind::Unknown);
    }
}
