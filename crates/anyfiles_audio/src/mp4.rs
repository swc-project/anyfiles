//! MPEG-4 audio files (`.m4a`): the sound track of the `moov` box and the
//! iTunes-style metadata in its `ilst` box.

use crate::PictureMode;
use crate::flac::StreamInfo;
use crate::info::{Codec, Context, Stream};
use crate::input::{Reader, Result};
use crate::tags::{ParsedBlock, Picture, PictureType, TagBlockKind, TagKey, push, push_pair};
use crate::text::{genre_name, latin1, utf8, utf16};

/// The maximum size of a box that the parser reads whole, except `ilst`
/// items: `mvhd`, `mdhd`, `hdlr`, and `stsd`.
const SMALL_BOX_MAX: u64 = 1024 * 1024;

/// The maximum number of children of a box that the parser visits.
const MAX_CHILDREN: usize = 100_000;

/// The location of a box.
#[derive(Clone, Copy, Debug)]
struct BoxHeader {
    kind: [u8; 4],
    /// The offset of the box body.
    body: u64,
    /// The offset after the box.
    end: u64,
}

fn box_header(cx: &mut Context<'_, '_>, offset: u64, parent_end: u64) -> Result<Option<BoxHeader>> {
    if offset.saturating_add(8) > parent_end {
        return Ok(None);
    }
    let data = cx.input.peek(offset, 16)?;
    let mut reader = Reader::new(data);
    let (Some(size), Some(kind)) = (reader.u32_be(), reader.array()) else {
        return Ok(None);
    };
    let (size, header_len) = match size {
        0 => (parent_end - offset, 8),
        1 => match reader.u64_be() {
            Some(size) => (size, 16),
            None => return Ok(None),
        },
        size => (u64::from(size), 8),
    };
    // The header must fit in the parent, so that the body starts before
    // the end of the box.
    if size < header_len || offset + header_len > parent_end {
        return Ok(None);
    }
    Ok(Some(BoxHeader {
        kind,
        body: offset + header_len,
        // A box of a truncated file ends at the end of its parent.
        end: offset.saturating_add(size).min(parent_end),
    }))
}

/// Returns the children of the range from `start` to `end`.
fn children(cx: &mut Context<'_, '_>, start: u64, end: u64) -> Result<Vec<BoxHeader>> {
    let mut boxes = Vec::new();
    let mut offset = start;
    while boxes.len() < MAX_CHILDREN
        && let Some(header) = box_header(cx, offset, end)?
    {
        boxes.push(header);
        offset = header.end;
    }
    Ok(boxes)
}

fn find(boxes: &[BoxHeader], kind: &[u8; 4]) -> Option<BoxHeader> {
    boxes.iter().find(|b| &b.kind == kind).copied()
}

fn read_body(cx: &mut Context<'_, '_>, header: &BoxHeader) -> Result<Vec<u8>> {
    Ok(cx
        .input
        .read(header.body, (header.end - header.body).min(SMALL_BOX_MAX))?)
}

/// Iterates over the boxes in a byte slice.
fn inner_boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut reader = Reader::new(data);
    std::iter::from_fn(move || {
        let size = reader.u32_be()? as usize;
        let kind = reader.array()?;
        let body = reader.bytes(size.checked_sub(8)?)?;
        Some((kind, body))
    })
}

/// Parses the time scale and the duration of an `mvhd` or `mdhd` box.
fn media_duration(body: &[u8]) -> Option<(u32, u64)> {
    let mut reader = Reader::new(body);
    let version = reader.u8()?;
    reader.skip(3)?;
    if version == 1 {
        reader.skip(16)?;
        let timescale = reader.u32_be()?;
        Some((timescale, reader.u64_be()?))
    } else {
        reader.skip(8)?;
        let timescale = reader.u32_be()?;
        let duration = reader.u32_be()?;
        Some((
            timescale,
            if duration == u32::MAX {
                u64::MAX
            } else {
                u64::from(duration)
            },
        ))
    }
}

/// The fields of the sample entry of the sound track.
#[derive(Debug, Default)]
struct SampleEntry {
    codec: Option<Codec>,
    sample_rate: Option<u32>,
    channels: Option<u16>,
    bits_per_sample: Option<u16>,
    bitrate: Option<u32>,
    /// The object type of the decoder configuration is MPEG-1 or MPEG-2
    /// audio, which can be any layer.
    mpeg_audio: bool,
}

/// Parses the one-based sample description selected from an `stsd` box.
fn sample_entry(stsd: &[u8], description: u32) -> Option<SampleEntry> {
    let mut entry = SampleEntry::default();
    let index = usize::try_from(description.checked_sub(1)?).ok()?;
    let (kind, body) = inner_boxes(stsd.get(8..)?).nth(index)?;
    let mut reader = Reader::new(body);
    let fields = reader.skip(8).and_then(|()| {
        let version = reader.u16_be()?;
        reader.skip(6)?;
        let channels = reader.u16_be()?;
        let sample_size = reader.u16_be()?;
        reader.skip(4)?;
        let rate = reader.u32_be()? >> 16;
        Some((version, channels, sample_size, rate))
    });
    let (version, channels, mut sample_size, rate) = fields?;
    let mut lpcm_flags = None;
    entry.channels = Some(channels);
    entry.sample_rate = Some(rate).filter(|&r| r > 0);
    let mut children_offset = 28;
    // The ISO AudioSampleEntryV1 (ISO/IEC 14496-12) has its boxes after the
    // common fields, for example an srat box with a rate above 65535 Hz.
    // The QuickTime sound description version 1 has 16 more bytes first.
    let iso_v1 = matches!(&kind, b"ipcm" | b"fpcm") || body.get(32..36) == Some(b"srat".as_slice());
    match version {
        1 if iso_v1 => {}
        1 => children_offset += 16,
        2 => {
            // QuickTime sound description version 2: a 64-bit floating-point
            // sample rate and a 32-bit channel count.
            let mut reader = Reader::new(body.get(32..).unwrap_or(&[]));
            if let (Some(rate), Some(channels)) = (reader.u64_be(), reader.u32_be()) {
                let rate = f64::from_bits(rate);
                if rate.is_finite() && rate >= 1.0 && rate < f64::from(u32::MAX) {
                    entry.sample_rate = Some(rate.round() as u32);
                }
                entry.channels = u16::try_from(channels).ok();
            }
            // The bits of each channel of uncompressed audio, then the
            // format flags of lpcm.
            if let Some(bits) = reader.skip(4).and_then(|()| reader.u32_be()) {
                sample_size = u16::try_from(bits).unwrap_or(0);
            }
            lpcm_flags = reader.u32_be();
            children_offset += 36;
        }
        _ => {}
    }
    entry.codec = match &kind {
        b"mp4a" => Some(Codec::Aac),
        b"alac" => Some(Codec::Alac),
        b"fLaC" => Some(Codec::Flac),
        b"Opus" => Some(Codec::Opus),
        b".mp3" => Some(Codec::Mp3),
        // `raw ` is unsigned 8-bit PCM in QuickTime.
        b"lpcm" | b"sowt" | b"twos" | b"raw " | b"in24" | b"in32" | b"ipcm" => Some(Codec::Pcm),
        b"fl32" | b"fl64" | b"fpcm" => Some(Codec::PcmFloat),
        b"alaw" => Some(Codec::Alaw),
        b"ulaw" => Some(Codec::Ulaw),
        _ => None,
    };
    // The flag kLinearPCMFormatFlagIsFloat (bit 0) of the lpcm format
    // flags marks floating-point samples.
    if &kind == b"lpcm" && lpcm_flags.is_some_and(|f| f & 1 != 0) {
        entry.codec = Some(Codec::PcmFloat);
    }
    // The type of these QuickTime formats sets the sample size. The sample
    // size field of their sample entry can have the placeholder value 16.
    match &kind {
        b"raw " => sample_size = 8,
        b"in24" => sample_size = 24,
        b"in32" | b"fl32" => sample_size = 32,
        b"fl64" => sample_size = 64,
        _ => {}
    }
    if matches!(entry.codec, Some(Codec::Pcm | Codec::PcmFloat)) && sample_size > 0 {
        entry.bits_per_sample = Some(sample_size);
    }
    config_boxes(&mut entry, body.get(children_offset..).unwrap_or(&[]), true);
    Some(entry)
}

/// Reads the codec configuration boxes of a sample entry. QuickTime puts
/// them in a `wave` box, so look in one `wave` box when `wave` is true.
fn config_boxes(entry: &mut SampleEntry, boxes: &[u8], wave: bool) {
    for (child, data) in inner_boxes(boxes) {
        match &child {
            b"wave" if wave => config_boxes(entry, data, false),
            // The sampling rate box of AudioSampleEntryV1: version and
            // flags, then the rate.
            b"srat" => {
                let mut reader = Reader::new(data);
                if let Some(rate) = reader.skip(4).and_then(|()| reader.u32_be()) {
                    entry.sample_rate = Some(rate).filter(|&r| r > 0).or(entry.sample_rate);
                }
            }
            // The PCM configuration of ipcm and fpcm (ISO/IEC 23003-5):
            // version and flags, format flags, and the sample size.
            b"pcmC" => {
                if let Some(&bits) = data.get(5).filter(|&&b| b > 0) {
                    entry.bits_per_sample = Some(u16::from(bits));
                }
            }
            b"esds" => esds(entry, data.get(4..).unwrap_or(&[])),
            b"alac" => {
                // Version and flags, frame length, compatible version, bit
                // depth, three tuning values, channels, maximum run, maximum
                // frame size, average bitrate, sample rate.
                let mut reader = Reader::new(data);
                let fields = reader.skip(9).and_then(|()| {
                    let bits = reader.u8()?;
                    reader.skip(3)?;
                    let channels = reader.u8()?;
                    reader.skip(6)?;
                    Some((bits, channels, reader.u32_be()?, reader.u32_be()?))
                });
                if let Some((bits, channels, avg, rate)) = fields {
                    entry.bits_per_sample = Some(u16::from(bits));
                    entry.channels = Some(u16::from(channels));
                    entry.bitrate = Some(avg).filter(|&b| b > 0);
                    entry.sample_rate = Some(rate).filter(|&r| r > 0).or(entry.sample_rate);
                }
            }
            b"dfLa" => {
                // Version and flags, then FLAC metadata blocks. The first is
                // STREAMINFO.
                if let Some(info) = data.get(8..).and_then(StreamInfo::parse) {
                    entry.sample_rate = Some(info.sample_rate);
                    entry.channels = Some(info.channels);
                    entry.bits_per_sample = Some(info.bits_per_sample);
                }
            }
            b"dOps" => {
                if let Some(&channels) = data.get(1) {
                    entry.channels = Some(u16::from(channels));
                }
                entry.sample_rate = Some(48_000);
            }
            _ => {}
        }
    }
}

/// Reads an MPEG-4 descriptor: a tag, a length of up to 4 bytes of 7 bits,
/// and the body.
fn descriptor<'a>(reader: &mut Reader<'a>) -> Option<(u8, &'a [u8])> {
    let tag = reader.u8()?;
    let mut len = 0usize;
    for _ in 0..4 {
        let b = reader.u8()?;
        len = (len << 7) | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some((tag, reader.bytes(len)?))
}

/// Parses an `esds` box body after its version and flags.
fn esds(entry: &mut SampleEntry, data: &[u8]) {
    let mut reader = Reader::new(data);
    let Some((0x03, es)) = descriptor(&mut reader) else {
        return;
    };
    let mut reader = Reader::new(es);
    let Some(flags) = reader.skip(2).and_then(|()| reader.u8()) else {
        return;
    };
    let skipped = (|| {
        if flags & 0x80 != 0 {
            reader.skip(2)?;
        }
        if flags & 0x40 != 0 {
            let len = reader.u8()?;
            reader.skip(usize::from(len))?;
        }
        if flags & 0x20 != 0 {
            reader.skip(2)?;
        }
        Some(())
    })();
    if skipped.is_none() {
        return;
    }
    while let Some((tag, body)) = descriptor(&mut reader) {
        if tag != 0x04 {
            continue;
        }
        let mut config = Reader::new(body);
        let Some(object_type) = config.u8() else {
            return;
        };
        if matches!(object_type, 0x69 | 0x6b) {
            entry.codec = Some(Codec::Mp3);
            entry.mpeg_audio = true;
        }
        // Stream type, buffer size, maximum bitrate.
        if let Some(avg) = config.skip(8).and_then(|()| config.u32_be()) {
            entry.bitrate = Some(avg).filter(|&b| b > 0);
        }
        if let Some((0x05, asc)) = descriptor(&mut config) {
            audio_specific_config(entry, asc);
        }
        return;
    }
}

/// Reads bits from a byte slice, the most significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    /// The number of bits after the position.
    fn remaining(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            let byte = self.data.get(self.pos / 8)?;
            value = (value << 1) | u32::from((byte >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Some(value)
    }

    /// Reads a sampling frequency index and, for index 15, the frequency.
    fn sample_rate(&mut self) -> Option<u32> {
        match self.read(4)? {
            15 => self.read(24),
            index => [
                96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000,
                7350,
            ]
            .get(index as usize)
            .copied(),
        }
    }
}

/// Reads the sample rate and the channels of an AAC AudioSpecificConfig.
fn audio_specific_config(entry: &mut SampleEntry, data: &[u8]) {
    let mut bits = Bits { data, pos: 0 };
    let parsed = (|| {
        let mut object_type = bits.read(5)?;
        if object_type == 31 {
            object_type = 32 + bits.read(6)?;
        }
        let mut rate = bits.sample_rate()?;
        let mut channels = bits.read(4)?;
        // Parametric Stereo makes two output channels from one channel.
        let mut ps = false;
        // Explicit hierarchical SBR or PS signaling (object types 5 and
        // 29): the extension sampling frequency is the output sample rate.
        if matches!(object_type, 5 | 29) {
            rate = bits.sample_rate()?;
            ps = object_type == 29;
        } else if (1..=4).contains(&object_type) && channels != 0 {
            // The GASpecificConfig: the frame length flag, the core coder
            // flag and delay, and the extension flag. Then an optional
            // backward-compatible extension. A configuration that ends
            // early has no extension.
            let extension = (|| {
                bits.read(1)?;
                if bits.read(1)? == 1 {
                    bits.read(14)?;
                }
                if bits.read(1)? == 1 {
                    // extensionFlag3
                    bits.read(1)?;
                }
                if bits.remaining() < 16 || bits.read(11)? != 0x2b7 || bits.read(5)? != 5 {
                    return None;
                }
                // SBR, with its output rate, then maybe the PS extension.
                if bits.read(1)? == 0 {
                    return None;
                }
                let rate = bits.sample_rate()?;
                let ps = bits.remaining() >= 12 && bits.read(11)? == 0x548 && bits.read(1)? == 1;
                Some((rate, ps))
            })();
            if let Some((extension_rate, extension_ps)) = extension {
                rate = extension_rate;
                ps = extension_ps;
            }
        }
        if ps && channels == 1 {
            channels = 2;
        }
        Some((rate, channels))
    })();
    if let Some((rate, channels)) = parsed {
        // The rate field of the sample entry has 16 bits, so a writer
        // stores a smaller rate there for 88.2 kHz and 96 kHz. With
        // implicit SBR signaling, the sample entry has the output rate and
        // the configuration has the lower core rate. Thus the higher rate
        // is correct in both cases.
        if rate > 0 && entry.sample_rate.is_none_or(|current| rate > current) {
            entry.sample_rate = Some(rate);
        }
        match channels {
            1..=6 => entry.channels = Some(channels as u16),
            7 => entry.channels = Some(8),
            _ => {}
        }
    }
}

/// One entry of an `elst` box.
#[derive(Debug)]
struct Edit {
    /// The duration of the edit in the time scale of the movie.
    duration: u64,
    /// The start of the edit in the time scale of the media, or -1 for an
    /// empty edit.
    media_time: i64,
    /// The media rate as a 16.16 fixed-point number.
    rate: i32,
}

fn parse_elst(body: &[u8]) -> Vec<Edit> {
    let mut reader = Reader::new(body);
    let (Some(version), Some(()), Some(count)) = (reader.u8(), reader.skip(3), reader.u32_be())
    else {
        return Vec::new();
    };
    let mut edits = Vec::new();
    for _ in 0..count {
        let edit = if version == 1 {
            reader
                .u64_be()
                .zip(reader.u64_be())
                .map(|(d, t)| (d, t as i64))
        } else {
            reader
                .u32_be()
                .zip(reader.u32_be())
                .map(|(d, t)| (u64::from(d), i64::from(t as i32)))
        };
        let (Some((duration, media_time)), Some(rate)) = (edit, reader.u32_be()) else {
            break;
        };
        edits.push(Edit {
            duration,
            media_time,
            rate: rate as i32,
        });
    }
    edits
}

/// Returns the number of media time units that the edit list presents. An
/// AAC encoder adds priming samples at the start and padding at the end,
/// and the edit list removes them.
fn edited_units(edits: &[Edit], movie_timescale: u32, media_timescale: u32, units: u64) -> u64 {
    let mut total = 0u64;
    let mut has_media = false;
    for edit in edits {
        // An empty edit adds a delay, not media.
        if edit.media_time < 0 {
            continue;
        }
        // Edits that change the speed are not about gapless playback.
        if edit.rate != 0x1_0000 {
            return units;
        }
        has_media = true;
        let available = units.saturating_sub(edit.media_time as u64);
        // A duration of 0 selects the rest of the media.
        let edit_units = if edit.duration == 0 || movie_timescale == 0 {
            available
        } else {
            let movie_timescale = u128::from(movie_timescale);
            let scaled = (u128::from(edit.duration) * u128::from(media_timescale)
                + movie_timescale / 2)
                / movie_timescale;
            u64::try_from(scaled).unwrap_or(u64::MAX).min(available)
        };
        total = total.saturating_add(edit_units);
    }
    if has_media { total } else { units }
}

/// Returns the track ID of a `tkhd` box.
fn track_id(body: &[u8]) -> Option<u32> {
    let mut reader = Reader::new(body);
    let version = reader.u8()?;
    reader.skip(if version == 1 { 3 + 16 } else { 3 + 8 })?;
    reader.u32_be()
}

/// The default duration and size of the samples of a track in the
/// fragments of a fragmented file.
#[derive(Clone, Copy, Debug, Default)]
struct SampleDefaults {
    duration: u32,
    size: u32,
}

/// The totals of the samples of a track in the fragments of a fragmented
/// file.
#[derive(Clone, Copy, Debug)]
struct FragmentTotals {
    /// The sum of the sample durations, in the time scale of the media.
    units: u64,
    /// The sum of the sample sizes.
    bytes: u64,
    /// False when a `trun` box ends before its last sample.
    complete: bool,
}

impl Default for FragmentTotals {
    fn default() -> Self {
        Self {
            units: 0,
            bytes: 0,
            complete: true,
        }
    }
}

impl FragmentTotals {
    fn add(&mut self, other: FragmentTotals) {
        self.units = self.units.saturating_add(other.units);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.complete &= other.complete;
    }
}

/// Returns the default sample duration and size of the track `id` in the
/// `trex` boxes of an `mvex` box.
fn trex_defaults(cx: &mut Context<'_, '_>, mvex: &BoxHeader, id: u32) -> Result<SampleDefaults> {
    for trex in children(cx, mvex.body, mvex.end)? {
        if &trex.kind != b"trex" {
            continue;
        }
        let body = read_body(cx, &trex)?;
        let mut reader = Reader::new(&body);
        if reader.skip(4).and_then(|()| reader.u32_be()) == Some(id) {
            // The sample description index, the duration, and the size.
            reader.skip(4);
            let duration = reader.u32_be().unwrap_or(0);
            let size = reader.u32_be().unwrap_or(0);
            return Ok(SampleDefaults { duration, size });
        }
    }
    Ok(SampleDefaults::default())
}

/// Sums the samples of the track `id` in a `moof` box of a fragmented
/// file.
fn fragment_totals(
    cx: &mut Context<'_, '_>,
    moof: &BoxHeader,
    id: u32,
    trex: SampleDefaults,
) -> Result<FragmentTotals> {
    let mut total = FragmentTotals::default();
    for traf in children(cx, moof.body, moof.end)? {
        if &traf.kind != b"traf" {
            continue;
        }
        let boxes = children(cx, traf.body, traf.end)?;
        let Some(tfhd) = find(&boxes, b"tfhd") else {
            continue;
        };
        let tfhd = read_body(cx, &tfhd)?;
        let mut reader = Reader::new(&tfhd);
        let (Some(flags), Some(track)) = (reader.u32_be(), reader.u32_be()) else {
            continue;
        };
        if track != id {
            continue;
        }
        // The optional fields: the base data offset, the sample
        // description index, the default sample duration, and the default
        // sample size.
        let mut defaults = trex;
        let skip = if flags & 0x01 != 0 { 8 } else { 0 } + if flags & 0x02 != 0 { 4 } else { 0 };
        reader.skip(skip);
        if flags & 0x08 != 0
            && let Some(duration) = reader.u32_be()
        {
            defaults.duration = duration;
        }
        if flags & 0x10 != 0
            && let Some(size) = reader.u32_be()
        {
            defaults.size = size;
        }
        for trun in boxes.iter().filter(|b| &b.kind == b"trun") {
            total.add(trun_totals(cx, trun, defaults)?);
        }
    }
    Ok(total)
}

/// Sums the sample durations and sizes of a `trun` box. Reads the table of
/// samples in parts, because a long fragment can have a large table.
fn trun_totals(
    cx: &mut Context<'_, '_>,
    trun: &BoxHeader,
    defaults: SampleDefaults,
) -> Result<FragmentTotals> {
    let mut reader = Reader::new(cx.input.peek(trun.body, 8)?);
    let (Some(flags), Some(count)) = (reader.u32_be(), reader.u32_be()) else {
        return Ok(FragmentTotals {
            complete: false,
            ..FragmentTotals::default()
        });
    };
    let count = u64::from(count);
    // Each sample has a duration, a size, flags, and a composition time
    // offset when the flags say so.
    let has_duration = flags & 0x100 != 0;
    let has_size = flags & 0x200 != 0;
    let sample_len = 4 * u64::from((flags & 0xf00).count_ones());
    if sample_len == 0 {
        return Ok(FragmentTotals {
            units: count * u64::from(defaults.duration),
            bytes: count * u64::from(defaults.size),
            complete: true,
        });
    }
    // The data offset and the flags of the first sample come before the
    // table.
    let skip = if flags & 0x01 != 0 { 4 } else { 0 } + if flags & 0x04 != 0 { 4 } else { 0 };
    let start = trun.body + 8 + skip;
    let end = start
        .saturating_add(count.saturating_mul(sample_len))
        .min(trun.end);
    let part = 64 * 1024 / sample_len * sample_len;
    let mut total = FragmentTotals::default();
    let mut samples = 0u64;
    let mut offset = start;
    while offset < end {
        let len = (end - offset).min(part);
        let data = cx.input.read(offset, len)?;
        for sample in data.chunks_exact(sample_len as usize) {
            let field = |at: usize| {
                u32::from_be_bytes([sample[at], sample[at + 1], sample[at + 2], sample[at + 3]])
            };
            let duration = if has_duration {
                field(0)
            } else {
                defaults.duration
            };
            let size = if has_size {
                field(if has_duration { 4 } else { 0 })
            } else {
                defaults.size
            };
            total.units = total.units.saturating_add(u64::from(duration));
            total.bytes = total.bytes.saturating_add(u64::from(size));
            samples += 1;
        }
        if (data.len() as u64) < len {
            break;
        }
        offset += len;
    }
    total.complete = samples == count;
    Ok(total)
}

/// Returns true when the movie at `start` has a sound track and no video
/// track. A file whose brand is not an audio brand, for example `isom`, is
/// an audio file only when this is true.
pub(crate) fn has_only_audio(cx: &mut Context<'_, '_>, start: u64) -> Result<bool> {
    let len = cx.input.len();
    let top = children(cx, start, len)?;
    let Some(moov) = find(&top, b"moov") else {
        return Ok(false);
    };
    let mut has_sound = false;
    for trak in children(cx, moov.body, moov.end)?
        .iter()
        .filter(|b| &b.kind == b"trak")
    {
        let trak = children(cx, trak.body, trak.end)?;
        let Some(mdia) = find(&trak, b"mdia") else {
            continue;
        };
        let Some(hdlr) = find(&children(cx, mdia.body, mdia.end)?, b"hdlr") else {
            continue;
        };
        match read_body(cx, &hdlr)?.get(8..12) {
            Some(b"soun") => has_sound = true,
            Some(b"vide") => return Ok(false),
            _ => {}
        }
    }
    Ok(has_sound)
}

/// Reads the boxes from `start`, after an ID3v2 tag when there is one.
pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let len = cx.input.len();
    let top = children(cx, start, len)?;
    let Some(moov) = find(&top, b"moov") else {
        return cx.invalid("the file has no moov box");
    };
    let moov = children(cx, moov.body, moov.end)?;

    let mut entry = SampleEntry::default();
    let mut duration = None;
    let mut edits = Vec::new();
    let mut id = None;
    let mut has_sound = false;
    let mut stbl = Vec::new();
    for trak in moov.iter().filter(|b| &b.kind == b"trak") {
        let trak = children(cx, trak.body, trak.end)?;
        let Some(mdia) = find(&trak, b"mdia") else {
            continue;
        };
        let mdia = children(cx, mdia.body, mdia.end)?;
        let Some(hdlr) = find(&mdia, b"hdlr") else {
            continue;
        };
        if read_body(cx, &hdlr)?.get(8..12) != Some(b"soun") {
            continue;
        }
        has_sound = true;
        if let Some(tkhd) = find(&trak, b"tkhd") {
            id = track_id(&read_body(cx, &tkhd)?);
        }
        if let Some(edts) = find(&trak, b"edts")
            && let Some(elst) = find(&children(cx, edts.body, edts.end)?, b"elst")
        {
            edits = parse_elst(&read_body(cx, &elst)?);
        }
        if let Some(mdhd) = find(&mdia, b"mdhd") {
            duration = media_duration(&read_body(cx, &mdhd)?);
        }
        if let Some(minf) = find(&mdia, b"minf")
            && let Some(b) = find(&children(cx, minf.body, minf.end)?, b"stbl")
        {
            stbl = children(cx, b.body, b.end)?;
        }
        // A sound track without a complete sample description has an
        // invalid stream header.
        let stsd = match find(&stbl, b"stsd") {
            Some(stsd) => {
                let description = first_chunk_description(cx, &stbl)?;
                sample_entry(&read_body(cx, &stsd)?, description)
            }
            None => None,
        };
        let Some(stsd) = stsd else {
            return cx.invalid("the sound track has no sample description");
        };
        entry = stsd;
        break;
    }
    if !has_sound {
        return cx.invalid("the file has no sound track");
    }
    if entry.mpeg_audio
        && let Some(offset) = first_chunk(cx, &stbl)?
    {
        // The layer bits of the MPEG audio frame header of the first sample.
        let head = cx.input.peek(offset, 2)?;
        if let [0xff, b] = *head
            && b & 0xe0 == 0xe0
        {
            entry.codec = match (b >> 1) & 3 {
                1 => Some(Codec::Mp3),
                2 => Some(Codec::Mp2),
                _ => None,
            };
        }
    }
    let movie = match find(&moov, b"mvhd") {
        Some(mvhd) => media_duration(&read_body(cx, &mvhd)?),
        None => None,
    };
    // In a fragmented file, the media header has only the duration of the
    // samples in the movie box. The fragments have the other samples.
    let mut fragments = None;
    if let Some(mvex) = find(&moov, b"mvex")
        && let Some(id) = id
        && duration.is_some()
    {
        fragments = Some((id, trex_defaults(cx, &mvex, id)?));
    }
    // Go through the top-level boxes to the end of the file for the size of
    // the mdat boxes and the fragments. A fragmented file can have more
    // boxes than `children` lists, so do not keep them.
    let mut mdat_len = 0u64;
    let mut fragment_total = FragmentTotals::default();
    let mut offset = start;
    while let Some(header) = box_header(cx, offset, len)? {
        match &header.kind {
            b"mdat" => mdat_len = mdat_len.saturating_add(header.end - header.body),
            b"moof" => {
                if let Some((id, trex)) = fragments {
                    fragment_total.add(fragment_totals(cx, &header, id, trex)?);
                }
            }
            _ => {}
        }
        offset = header.end;
    }
    if fragments.is_some()
        && let Some((_, units)) = &mut duration
    {
        if *units == u64::MAX {
            *units = 0;
        }
        *units = units.saturating_add(fragment_total.units);
    }
    let has_duration =
        |d: &Option<(u32, u64)>| matches!(d, Some((t, n)) if *t > 0 && *n > 0 && *n != u64::MAX);
    if has_duration(&duration)
        && let Some((timescale, units)) = &mut duration
    {
        let movie_timescale = movie.map_or(0, |(t, _)| t);
        *units = edited_units(&edits, movie_timescale, *timescale, *units);
    } else {
        duration = movie;
    }

    let mut stream = Stream {
        codec: entry.codec,
        sample_rate: entry.sample_rate,
        channels: entry.channels,
        bits_per_sample: entry.bits_per_sample,
        bitrate: entry.bitrate,
        ..Stream::default()
    };
    if let Some((timescale, units)) = duration.filter(|_| has_duration(&duration)) {
        let seconds = units as f64 / f64::from(timescale);
        match stream.sample_rate {
            // A truncated fragment does not have all of its samples.
            _ if !fragment_total.complete => stream.set_estimated_duration(seconds),
            Some(rate) if rate == timescale => stream.set_sample_frames(units),
            Some(rate) if rate > 0 => {
                stream.set_sample_frames((seconds * f64::from(rate)).round() as u64);
            }
            _ => stream.set_estimated_duration(seconds),
        }
    }
    // The size of the audio data. The mdat boxes of a movie with other
    // tracks also have the samples of those tracks, so count the samples of
    // the sound track in the sample table and in the fragments.
    // Count them only when the bitrate comes from the size: the decoder
    // configuration of AAC usually has the bitrate, and the sample table
    // of a long file is large.
    let tracks = moov.iter().filter(|b| &b.kind == b"trak").count();
    let uses_size = stream.bitrate.is_none() || stream.codec == Some(Codec::Alac);
    let audio_len = if !uses_size {
        0
    } else if tracks > 1 {
        sample_bytes(cx, &stbl)?.saturating_add(fragment_total.bytes)
    } else {
        mdat_len
    };
    if stream.codec == Some(Codec::Alac) && audio_len > 0 {
        // Encoders such as FFmpeg write the PCM bitrate to the average
        // bitrate field of the ALAC configuration. Use it only when the
        // file has no audio data to count.
        let nominal = stream.bitrate.take();
        stream.set_bitrate_from_size(audio_len);
        stream.bitrate = stream.bitrate.or(nominal);
    } else {
        stream.set_bitrate_from_size(audio_len);
    }

    if cx.tags() {
        // iTunes writes its metadata in udta. QuickTime, and FFmpeg for
        // keyed metadata, write a meta box in moov. Read both.
        let mut metas = Vec::new();
        if let Some(udta) = find(&moov, b"udta") {
            metas.extend(find(&children(cx, udta.body, udta.end)?, b"meta"));
        }
        metas.extend(find(&moov, b"meta"));
        for meta in metas {
            // The ISO meta box is a full box; the QuickTime meta box is not.
            let is_full_box = cx.input.peek(meta.body + 4, 4)? != b"hdlr";
            let start = meta.body + if is_full_box { 4 } else { 0 };
            let boxes = children(cx, start, meta.end)?;
            if let Some(ilst) = find(&boxes, b"ilst") {
                let keys = match find(&boxes, b"keys") {
                    Some(keys) => {
                        cx.check_limit(keys.end - keys.body)?;
                        parse_keys(&read_body(cx, &keys)?)
                    }
                    None => Vec::new(),
                };
                let block = read_ilst(cx, &ilst, &keys)?;
                cx.blocks.push(block);
            }
        }
    }
    Ok(stream)
}

/// Returns the sample description of chunk 1. A track without an initial
/// sample-to-chunk mapping uses its first description.
fn first_chunk_description(cx: &mut Context<'_, '_>, stbl: &[BoxHeader]) -> Result<u32> {
    let Some(stsc) = find(stbl, b"stsc").filter(|b| b.end - b.body >= 20) else {
        return Ok(1);
    };
    let mut reader = Reader::new(cx.input.peek(stsc.body, 20)?);
    let description = reader.skip(4).and_then(|()| {
        let entries = reader.u32_be()?;
        let first_chunk = reader.u32_be()?;
        let samples_per_chunk = reader.u32_be()?;
        let description = reader.u32_be()?;
        (entries > 0 && first_chunk == 1 && samples_per_chunk > 0 && description > 0)
            .then_some(description)
    });
    Ok(description.unwrap_or(1))
}

/// Returns the offset of the first chunk that the `stco` or `co64` box of a
/// sample table lists.
fn first_chunk(cx: &mut Context<'_, '_>, stbl: &[BoxHeader]) -> Result<Option<u64>> {
    let (header, wide) = match (find(stbl, b"stco"), find(stbl, b"co64")) {
        (Some(b), _) => (b, false),
        (None, Some(b)) => (b, true),
        (None, None) => return Ok(None),
    };
    // Version and flags, the entry count, then the offsets.
    let mut reader = Reader::new(cx.input.peek(header.body, 16)?);
    let count = reader.skip(4).and_then(|()| reader.u32_be());
    if count.is_none_or(|c| c == 0) {
        return Ok(None);
    }
    Ok(if wide {
        reader.u64_be()
    } else {
        reader.u32_be().map(u64::from)
    })
}

/// Returns the size of the samples that the `stsz` box of a sample table
/// lists, or 0 when the table has no `stsz` box.
fn sample_bytes(cx: &mut Context<'_, '_>, stbl: &[BoxHeader]) -> Result<u64> {
    let Some(stsz) = find(stbl, b"stsz") else {
        return Ok(0);
    };
    // Version and flags, the size of every sample (0 when the sizes are
    // different), and the sample count.
    let mut reader = Reader::new(cx.input.peek(stsz.body, 12)?);
    let Some((size, count)) = reader
        .skip(4)
        .and_then(|()| Some((reader.u32_be()?, reader.u32_be()?)))
    else {
        return Ok(0);
    };
    if size > 0 {
        return Ok(u64::from(size) * u64::from(count));
    }
    // Read the variable sample sizes in parts from the input buffer. The
    // box end is bounded by the input length.
    const PART: u64 = 64 * 1024;
    let mut total = 0u64;
    let mut offset = stsz.body + 12;
    let end = offset.saturating_add(4 * u64::from(count)).min(stsz.end);
    while offset < end {
        let len = (end - offset).min(PART);
        let data = cx.input.peek(offset, len as usize)?;
        // Each part has at most 16,384 sizes, so the sum of either
        // 16-bit half fits in u32. The compiler can vectorize both sums.
        let mut high = 0u32;
        let mut low = 0u32;
        for &[a, b, c, d] in data.as_chunks::<4>().0 {
            high += u32::from(u16::from_be_bytes([a, b]));
            low += u32::from(u16::from_be_bytes([c, d]));
        }
        total += (u64::from(high) << 16) + u64::from(low);
        if (data.len() as u64) < len {
            break;
        }
        offset += len;
    }
    Ok(total)
}

/// Parses a QuickTime `keys` box: the names of the items of keyed
/// metadata. The type of an `ilst` item is the index of its name, from 1.
fn parse_keys(body: &[u8]) -> Vec<String> {
    let mut reader = Reader::new(body);
    let Some(count) = reader.skip(4).and_then(|()| reader.u32_be()) else {
        return Vec::new();
    };
    // Each entry has a size, a namespace, and the name.
    std::iter::from_fn(|| {
        let size = reader.u32_be()? as usize;
        reader.skip(4)?;
        Some(utf8(reader.bytes(size.checked_sub(8)?)?))
    })
    .take(count as usize)
    .collect()
}

/// Reads an `ilst` box. `keys` has the names of keyed metadata, or is
/// empty.
fn read_ilst(cx: &mut Context<'_, '_>, ilst: &BoxHeader, keys: &[String]) -> Result<ParsedBlock> {
    let mut parsed = ParsedBlock::new(TagBlockKind::Mp4Ilst, None);
    // The tag limit applies to the whole block: the bytes of the values and
    // the free-form names that the reader keeps. A picture has its own
    // limit.
    let mut used = 0u64;
    for item in children(cx, ilst.body, ilst.end)? {
        let boxes = children(cx, item.body, item.end)?;
        // The key, and whether it is a name of keyed metadata.
        let (key, keyed) = if &item.kind == b"----" {
            let mut text = |cx: &mut Context<'_, '_>, kind: &[u8; 4]| -> Result<String> {
                Ok(match find(&boxes, kind) {
                    Some(b) => {
                        used = used.saturating_add(b.end - b.body);
                        cx.check_limit(used)?;
                        utf8(read_body(cx, &b)?.get(4..).unwrap_or(&[]))
                    }
                    None => String::new(),
                })
            };
            let mean = text(cx, b"mean")?;
            let name = text(cx, b"name")?;
            (format!("----:{mean}:{name}"), false)
        } else if let Some(name) = (u32::from_be_bytes(item.kind) as usize)
            .checked_sub(1)
            .and_then(|i| keys.get(i))
        {
            (name.clone(), true)
        } else {
            (latin1(&item.kind), false)
        };
        for data in boxes.iter().filter(|b| &b.kind == b"data") {
            let value_start = data.body + 8;
            let value_len = data.end.saturating_sub(value_start);
            let head = cx.input.peek(data.body, 8)?;
            let Some(type_code) = Reader::new(head).u32_be().map(|t| t & 0x00ff_ffff) else {
                continue;
            };
            if &item.kind == b"covr" || matches!(type_code, 13 | 14 | 27) {
                if cx.pictures() != PictureMode::None {
                    let picture = read_cover(cx, type_code, value_start, value_len)?;
                    parsed.pictures.push(picture);
                }
                continue;
            }
            used = used.saturating_add(value_len);
            cx.check_limit(used)?;
            let value = cx.read_tag(value_start, value_len)?;
            if let Some(text) = decode_value(&item.kind, type_code, &value) {
                if keyed {
                    map_keyed(&mut parsed, &key, &text);
                } else {
                    map(&mut parsed, &key, &text);
                }
                parsed.push_entry(&key, [text]);
            }
        }
    }
    Ok(parsed)
}

fn read_cover(cx: &mut Context<'_, '_>, type_code: u32, offset: u64, len: u64) -> Result<Picture> {
    let mime_type = match type_code {
        13 => "image/jpeg",
        14 => "image/png",
        27 => "image/bmp",
        _ => "",
    }
    .to_owned();
    let mode = cx.pictures();
    let data = if mode == PictureMode::Data {
        cx.read_tag(offset, len)?
    } else {
        cx.input.peek(offset, len.min(32) as usize)?.to_vec()
    };
    let mut picture = Picture::new(
        PictureType::FrontCover,
        mime_type,
        String::new(),
        &data,
        mode == PictureMode::Data,
    );
    picture.size = len;
    Ok(picture)
}

/// Decodes the value of a `data` box as text.
fn decode_value(kind: &[u8; 4], type_code: u32, value: &[u8]) -> Option<String> {
    match (kind, type_code) {
        (b"trkn" | b"disk", _) => {
            let mut reader = Reader::new(value);
            reader.skip(2)?;
            let number = reader.u16_be()?;
            let total = reader.u16_be().unwrap_or(0);
            Some(if total > 0 {
                format!("{number}/{total}")
            } else {
                number.to_string()
            })
        }
        (b"gnre", _) => {
            let number = Reader::new(value).u16_be()?;
            genre_name(u32::from(number).checked_sub(1)?).map(str::to_owned)
        }
        (_, 1) => Some(utf8(value)),
        (_, 2) => Some(utf16(value, true)),
        (_, 21) => {
            let n: i64 = match value.len() {
                1 => i64::from(value[0] as i8),
                2 => i64::from(i16::from_be_bytes(value.try_into().ok()?)),
                4 => i64::from(i32::from_be_bytes(value.try_into().ok()?)),
                8 => i64::from_be_bytes(value.try_into().ok()?),
                _ => return None,
            };
            Some(n.to_string())
        }
        (_, 0 | 22) => {
            let n: u64 = match value.len() {
                1 => u64::from(value[0]),
                2 => u64::from(u16::from_be_bytes(value.try_into().ok()?)),
                4 => u64::from(u32::from_be_bytes(value.try_into().ok()?)),
                8 => u64::from_be_bytes(value.try_into().ok()?),
                _ => return None,
            };
            Some(n.to_string())
        }
        _ => None,
    }
}

/// Maps a name of keyed metadata, with or without the prefix
/// `com.apple.quicktime.`, to a normalized key.
fn map_keyed(parsed: &mut ParsedBlock, name: &str, value: &str) {
    let tags = &mut parsed.tags;
    let name = name.strip_prefix("com.apple.quicktime.").unwrap_or(name);
    let tag_key = match name.to_ascii_lowercase().as_str() {
        "title" => TagKey::Title,
        "artist" => TagKey::Artist,
        "album" => TagKey::Album,
        "album_artist" | "albumartist" => TagKey::AlbumArtist,
        "track" => {
            push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            return;
        }
        "disc" => {
            push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            return;
        }
        "date" | "year" | "creationdate" => TagKey::Date,
        "genre" => TagKey::Genre,
        "composer" => TagKey::Composer,
        "comment" | "description" => TagKey::Comment,
        "copyright" => TagKey::Copyright,
        "publisher" => TagKey::Publisher,
        "encoder" | "software" => TagKey::Encoder,
        _ => return,
    };
    push(tags, tag_key, value);
}

fn map(parsed: &mut ParsedBlock, key: &str, value: &str) {
    let tags = &mut parsed.tags;
    let tag_key = match key {
        "\u{a9}nam" => TagKey::Title,
        "\u{a9}ART" => TagKey::Artist,
        "\u{a9}alb" => TagKey::Album,
        "aART" => TagKey::AlbumArtist,
        "trkn" => {
            push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            return;
        }
        "disk" => {
            push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            return;
        }
        "\u{a9}day" => TagKey::Date,
        "\u{a9}gen" | "gnre" => TagKey::Genre,
        "\u{a9}wrt" => TagKey::Composer,
        "\u{a9}cmt" => TagKey::Comment,
        "\u{a9}lyr" => TagKey::Lyrics,
        "cpil" => TagKey::Compilation,
        "tmpo" => TagKey::Bpm,
        "cprt" => TagKey::Copyright,
        "\u{a9}too" => TagKey::Encoder,
        "\u{a9}pub" => TagKey::Publisher,
        _ => match key
            .strip_prefix("----:com.apple.iTunes:")
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("ISRC") => TagKey::Isrc,
            Some("LABEL" | "PUBLISHER") => TagKey::Publisher,
            _ => return,
        },
    };
    push(tags, tag_key, value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioFormat, ReadInfoOptions, read_info};

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend(kind);
        out.extend(body);
        out
    }

    fn data_box(type_code: u32, value: &[u8]) -> Vec<u8> {
        let mut body = type_code.to_be_bytes().to_vec();
        body.extend([0; 4]);
        body.extend(value);
        mp4_box(b"data", &body)
    }

    fn mdhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut body = vec![0; 12];
        body.extend(timescale.to_be_bytes());
        body.extend(duration.to_be_bytes());
        body.extend([0; 4]);
        mp4_box(b"mdhd", &body)
    }

    fn mp4a() -> Vec<u8> {
        let mut entry = vec![0; 8];
        entry.extend([0; 8]);
        entry.extend(2u16.to_be_bytes());
        entry.extend(16u16.to_be_bytes());
        entry.extend([0; 4]);
        entry.extend((44100u32 << 16).to_be_bytes());
        // An ES descriptor with a decoder config: AAC, 128 kbit/s average,
        // and an AudioSpecificConfig of AAC LC, 44.1 kHz, 2 channels.
        let mut config = vec![0x40, 0x15, 0, 0, 0];
        config.extend(160_000u32.to_be_bytes());
        config.extend(128_000u32.to_be_bytes());
        config.extend([0x05, 0x80, 0x80, 0x80, 0x02, 0x12, 0x10]);
        let mut es = vec![0, 1, 0, 0x04, config.len() as u8];
        es.extend(config);
        let mut esds = vec![0; 4];
        esds.extend([0x03, es.len() as u8]);
        esds.extend(es);
        entry.extend(mp4_box(b"esds", &esds));
        mp4_box(b"mp4a", &entry)
    }

    fn file(items: &[Vec<u8>], full_meta: bool) -> Vec<u8> {
        file_with_entry(mp4a(), items, full_meta)
    }

    fn file_with_entry(entry: Vec<u8>, items: &[Vec<u8>], full_meta: bool) -> Vec<u8> {
        file_with(entry, &[], &[], items, full_meta)
    }

    /// Makes a file with a sound track that has `entry` and the boxes
    /// `stbl_extra` in its sample table, after the tracks `other_tracks`.
    fn file_with(
        entry: Vec<u8>,
        stbl_extra: &[u8],
        other_tracks: &[u8],
        items: &[Vec<u8>],
        full_meta: bool,
    ) -> Vec<u8> {
        let mut stsd = vec![0; 4];
        stsd.extend((inner_boxes(&entry).count() as u32).to_be_bytes());
        stsd.extend(entry);
        let stbl = mp4_box(b"stbl", &[&mp4_box(b"stsd", &stsd), stbl_extra].concat());
        let minf = mp4_box(b"minf", &stbl);
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"soun");
        hdlr.extend([0; 12]);
        let mdia = mp4_box(
            b"mdia",
            &[mdhd(44100, 441_000), mp4_box(b"hdlr", &hdlr), minf].concat(),
        );
        let trak = mp4_box(b"trak", &mdia);
        let ilst = mp4_box(b"ilst", &items.concat());
        let mut meta = if full_meta { vec![0; 4] } else { Vec::new() };
        let mut meta_hdlr = vec![0; 8];
        meta_hdlr.extend(b"mdir");
        meta_hdlr.extend([0; 12]);
        meta.extend(mp4_box(b"hdlr", &meta_hdlr));
        meta.extend(ilst);
        let udta = mp4_box(b"udta", &mp4_box(b"meta", &meta));
        let moov = mp4_box(b"moov", &[other_tracks, &trak, &udta].concat());
        let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
        data.extend(mp4_box(b"mdat", &[0; 1000]));
        data.extend(moov);
        data
    }

    fn items() -> Vec<Vec<u8>> {
        let mut freeform = mp4_box(b"mean", b"\0\0\0\0com.apple.iTunes");
        freeform.extend(mp4_box(b"name", b"\0\0\0\0ISRC"));
        freeform.extend(data_box(1, b"USRC17607839"));
        vec![
            mp4_box(b"\xa9nam", &data_box(1, b"M4A song")),
            mp4_box(b"\xa9ART", &data_box(1, b"Artist")),
            mp4_box(b"trkn", &data_box(0, &[0, 0, 0, 5, 0, 12, 0, 0])),
            mp4_box(b"gnre", &data_box(0, &[0, 18])),
            mp4_box(b"cpil", &data_box(21, &[1])),
            mp4_box(b"tmpo", &data_box(21, &[0, 120])),
            mp4_box(b"covr", &data_box(13, b"\xff\xd8\xff\xe0JPEG")),
            mp4_box(b"----", &freeform),
        ]
    }

    #[test]
    fn reads_files() {
        for full_meta in [true, false] {
            let data = file(&items(), full_meta);
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.format, AudioFormat::M4a);
            assert_eq!(info.codec, Some(Codec::Aac));
            assert_eq!(info.sample_rate, Some(44100));
            assert_eq!(info.channels, Some(2));
            assert_eq!(info.sample_frames, Some(441_000));
            assert_eq!(info.duration, Some(10.0));
            assert_eq!(info.bitrate, Some(128_000));
            let tags = &info.tags;
            assert_eq!(tags[&TagKey::Title], ["M4A song"]);
            assert_eq!(tags[&TagKey::TrackNumber], ["5"]);
            assert_eq!(tags[&TagKey::TrackTotal], ["12"]);
            assert_eq!(tags[&TagKey::Genre], ["Rock"]);
            assert_eq!(tags[&TagKey::Compilation], ["1"]);
            assert_eq!(tags[&TagKey::Bpm], ["120"]);
            assert_eq!(tags[&TagKey::Isrc], ["USRC17607839"]);
            let keys: Vec<&str> = info.tag_blocks[0]
                .entries
                .iter()
                .map(|e| e.key.as_str())
                .collect();
            assert_eq!(
                keys,
                [
                    "©nam",
                    "©ART",
                    "trkn",
                    "gnre",
                    "cpil",
                    "tmpo",
                    "----:com.apple.iTunes:ISRC"
                ]
            );
            assert_eq!(info.tag_blocks[0].entries[2].values, ["5/12"]);
            assert_eq!(info.pictures[0].mime_type, "image/jpeg");
            assert_eq!(info.pictures[0].size, 8);
        }
    }

    #[test]
    fn reads_keyed_metadata() {
        // A QuickTime meta box in moov with an mdta handler, a keys box,
        // and items whose types are the indexes of the keys. An iTunes
        // item can also be in the list.
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"mdta");
        hdlr.extend([0; 12]);
        let mut keys = vec![0, 0, 0, 0, 0, 0, 0, 3];
        for name in ["com.apple.quicktime.title", "artist", "com.example.mood"] {
            keys.extend((name.len() as u32 + 8).to_be_bytes());
            keys.extend(b"mdta");
            keys.extend(name.as_bytes());
        }
        let ilst = [
            mp4_box(&1u32.to_be_bytes(), &data_box(1, b"Keyed song")),
            mp4_box(&2u32.to_be_bytes(), &data_box(1, b"Keyed artist")),
            mp4_box(&3u32.to_be_bytes(), &data_box(1, b"calm")),
            mp4_box(b"\xa9alb", &data_box(1, b"Album")),
        ]
        .concat();
        let meta = mp4_box(
            b"meta",
            &[
                mp4_box(b"hdlr", &hdlr),
                mp4_box(b"keys", &keys),
                mp4_box(b"ilst", &ilst),
            ]
            .concat(),
        );
        // The file also has an iTunes block in udta.
        let itunes = [mp4_box(b"\xa9too", &data_box(1, b"Encoder"))];
        let data = file_with(mp4a(), &[], &meta, &itunes, false);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.tags[&TagKey::Title], ["Keyed song"]);
        assert_eq!(info.tags[&TagKey::Artist], ["Keyed artist"]);
        assert_eq!(info.tags[&TagKey::Album], ["Album"]);
        assert_eq!(info.tags[&TagKey::Encoder], ["Encoder"]);
        assert_eq!(info.tag_blocks.len(), 2);
        let keys: Vec<&str> = info.tag_blocks[1]
            .entries
            .iter()
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                "com.apple.quicktime.title",
                "artist",
                "com.example.mood",
                "\u{a9}alb"
            ]
        );
    }

    #[test]
    fn limits_the_size_of_the_tag_block() {
        let items = [
            mp4_box(b"\xa9nam", &data_box(1, b"0123456789")),
            mp4_box(b"\xa9ART", &data_box(1, b"0123456789")),
        ];
        let data = file(&items, true);
        let options = |max_tag_bytes| ReadInfoOptions {
            max_tag_bytes,
            ..ReadInfoOptions::default()
        };
        // Each value fits in the limit, but the two values do not.
        let err = read_info(&data, &options(15)).unwrap_err();
        assert_eq!(err.code(), "ERR_AUDIO_LIMIT");
        assert!(read_info(&data, &options(20)).is_ok());
        // The free-form names count too.
        let mut freeform = mp4_box(b"mean", &[b"\0\0\0\0".as_slice(), &[b'x'; 20]].concat());
        freeform.extend(mp4_box(b"name", b"\0\0\0\0ISRC"));
        freeform.extend(data_box(1, b"1"));
        let data = file(&[mp4_box(b"----", &freeform)], true);
        let err = read_info(&data, &options(20)).unwrap_err();
        assert_eq!(err.code(), "ERR_AUDIO_LIMIT");
    }

    /// An ALAC sample entry with the PCM bitrate in the average bitrate
    /// field of its configuration: 16 bits, 2 channels.
    fn alac() -> Vec<u8> {
        let mut config = vec![0; 9];
        config.push(16);
        config.extend([0; 3]);
        config.push(2);
        config.extend([0; 6]);
        config.extend(1_411_200u32.to_be_bytes());
        config.extend(44_100u32.to_be_bytes());
        let mut entry = vec![0; 16];
        entry.extend(2u16.to_be_bytes());
        entry.extend(16u16.to_be_bytes());
        entry.extend([0; 4]);
        entry.extend((44100u32 << 16).to_be_bytes());
        entry.extend(mp4_box(b"alac", &config));
        mp4_box(b"alac", &entry)
    }

    #[test]
    fn counts_the_alac_bitrate() {
        let data = file_with_entry(alac(), &[], true);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Alac));
        assert_eq!(info.bits_per_sample, Some(16));
        // 1000 bytes of audio data in 10 seconds.
        assert_eq!(info.bitrate, Some(800));
    }

    #[test]
    fn reads_the_configuration_in_a_quicktime_wave_box() {
        // A QuickTime sound description version 1 with the ALAC
        // configuration in a wave box: 24 bits, 2 channels.
        let config = &alac()[36..];
        assert_eq!(&config[4..8], b"alac");
        let mut config = config.to_vec();
        config[8 + 9] = 24;
        let mut body = vec![0; 8];
        body.extend(1u16.to_be_bytes());
        body.extend([0; 6]);
        body.extend(2u16.to_be_bytes());
        body.extend(16u16.to_be_bytes());
        body.extend([0; 4]);
        body.extend((44100u32 << 16).to_be_bytes());
        body.extend([0; 16]);
        let wave = [
            mp4_box(b"frma", b"alac"),
            config,
            vec![0, 0, 0, 8, 0, 0, 0, 0],
        ]
        .concat();
        body.extend(mp4_box(b"wave", &wave));
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(mp4_box(b"alac", &body));
        let entry = sample_entry(&stsd, 1).unwrap();
        assert_eq!(entry.codec, Some(Codec::Alac));
        assert_eq!(entry.bits_per_sample, Some(24));
        assert_eq!(entry.channels, Some(2));
        assert_eq!(entry.sample_rate, Some(44_100));
    }

    #[test]
    fn reads_the_first_chunks_sample_description() {
        let pcm = |rate: u32, channels: u16, bits: u16| {
            let mut body = [0; 28];
            body[16..18].copy_from_slice(&channels.to_be_bytes());
            body[18..20].copy_from_slice(&bits.to_be_bytes());
            body[24..28].copy_from_slice(&(rate << 16).to_be_bytes());
            mp4_box(b"sowt", &body)
        };
        let descriptions = [pcm(44_100, 1, 16), pcm(48_000, 2, 24)].concat();
        for (index, rate, channels, bits) in [(1u32, 44_100, 1, 16), (2, 48_000, 2, 24)] {
            let mut body = vec![0; 4];
            for field in [1, 1, rate, index] {
                body.extend(field.to_be_bytes());
            }
            let data = file_with(
                descriptions.clone(),
                &mp4_box(b"stsc", &body),
                &[],
                &[],
                true,
            );
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.duration, Some(10.0));
            assert_eq!(info.sample_rate, Some(rate));
            assert_eq!(info.channels, Some(channels));
            assert_eq!(info.bits_per_sample, Some(bits));
            assert_eq!(info.sample_frames, Some(u64::from(rate) * 10));
        }
    }

    #[test]
    fn counts_the_samples_of_the_sound_track() {
        // A video track before the sound track. The mdat box has the
        // samples of both tracks.
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"vide");
        hdlr.extend([0; 12]);
        let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
        let stsz = |size: u32, sizes: &[u32]| {
            let mut body = vec![0; 4];
            body.extend(size.to_be_bytes());
            body.extend(if size > 0 { 10 } else { sizes.len() as u32 }.to_be_bytes());
            for s in sizes {
                body.extend(s.to_be_bytes());
            }
            mp4_box(b"stsz", &body)
        };
        // 500 bytes of audio samples in 10 seconds: 400 bit/s.
        for table in [stsz(50, &[]), stsz(0, &[100, 200, 200])] {
            let data = file_with(alac(), &table, &video, &[], true);
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.codec, Some(Codec::Alac));
            assert_eq!(info.bitrate, Some(400));
        }
        // Without a sample size table, use the nominal bitrate.
        let data = file_with(alac(), &[], &video, &[], true);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.bitrate, Some(1_411_200));
    }

    #[test]
    fn sums_full_width_sample_sizes_across_parts() {
        let sizes = [0x8123_4567, 0xfedc_ba98, u32::MAX, 7];
        let repeats = 4097;
        let count = sizes.len() as u32 * repeats;
        let mut data = vec![0; 8];
        data.extend((count + 1).to_be_bytes());
        for _ in 0..repeats {
            for size in sizes {
                data.extend(size.to_be_bytes());
            }
        }
        // The final sample size is incomplete.
        data.extend([0xff; 3]);
        let stsz = BoxHeader {
            kind: *b"stsz",
            body: 0,
            end: data.len() as u64,
        };
        let mut source = data.as_slice();
        let mut input = crate::input::Input::new(&mut source);
        let mut cx = Context {
            input: &mut input,
            options: &ReadInfoOptions::default(),
            format: AudioFormat::M4a,
            guess: false,
            blocks: Vec::new(),
        };
        let expected = sizes.into_iter().map(u64::from).sum::<u64>() * u64::from(repeats);
        assert_eq!(sample_bytes(&mut cx, &[stsz]).unwrap(), expected);
    }

    #[test]
    fn skips_the_sample_table_when_the_bitrate_is_known() {
        // An AAC track with a bitrate in its decoder configuration, after a
        // video track. The sample size table has 100,000 entries.
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"vide");
        hdlr.extend([0; 12]);
        let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
        let mut stsz = vec![0; 8];
        stsz.extend(100_000u32.to_be_bytes());
        stsz.resize(stsz.len() + 400_000, 1);
        let data = file_with(mp4a(), &mp4_box(b"stsz", &stsz), &video, &[], true);
        let mut source = anyfiles::source::CountingSource::new(data.as_slice());
        let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(info.bitrate, Some(128_000));
        assert!(source.bytes_read() < 100_000, "{}", source.bytes_read());
    }

    #[test]
    fn reads_the_mpeg_audio_layer() {
        // An mp4a entry with the object type of MPEG-1 audio.
        let mut entry = mp4a();
        let at = entry.windows(2).position(|w| w == [0x40, 0x15]).unwrap();
        entry[at] = 0x6b;
        let mut stco = vec![0; 4];
        stco.extend(1u32.to_be_bytes());
        // The body of the mdat box, after the ftyp box.
        stco.extend(36u32.to_be_bytes());
        let stco = mp4_box(b"stco", &stco);
        for (second, codec) in [
            (0xfd, Some(Codec::Mp2)),
            (0xfb, Some(Codec::Mp3)),
            (0xff, None),
        ] {
            let mut data = file_with(entry.clone(), &stco, &[], &[], true);
            assert_eq!(&data[32..36], b"mdat");
            data[36..38].copy_from_slice(&[0xff, second]);
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.codec, codec);
        }
        // Without a chunk offset, the reader cannot see the layer.
        let data = file_with(entry, &[], &[], &[], true);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Mp3));
    }

    #[test]
    fn reads_pcm_sample_entries() {
        let entry = |kind: &[u8; 4], sample_size: u16, children: &[u8]| {
            let mut body = vec![0; 16];
            body.extend(2u16.to_be_bytes());
            body.extend(sample_size.to_be_bytes());
            body.extend([0; 4]);
            body.extend((48_000u32 << 16).to_be_bytes());
            body.extend(children);
            let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
            stsd.extend(mp4_box(kind, &body));
            sample_entry(&stsd, 1).unwrap()
        };
        let twos = entry(b"twos", 16, &[]);
        assert_eq!(twos.codec, Some(Codec::Pcm));
        assert_eq!(twos.bits_per_sample, Some(16));
        let raw = entry(b"raw ", 8, &[]);
        assert_eq!(raw.codec, Some(Codec::Pcm));
        assert_eq!(raw.bits_per_sample, Some(8));
        // The sample size of pcmC replaces the one of the sample entry.
        let ipcm = entry(b"ipcm", 16, &mp4_box(b"pcmC", &[0, 0, 0, 0, 1, 24]));
        assert_eq!(ipcm.codec, Some(Codec::Pcm));
        assert_eq!(ipcm.bits_per_sample, Some(24));
        assert_eq!(ipcm.sample_rate, Some(48_000));
        // The QuickTime types set the sample size.
        let in24 = entry(b"in24", 16, &[]);
        assert_eq!(in24.codec, Some(Codec::Pcm));
        assert_eq!(in24.bits_per_sample, Some(24));
        assert_eq!(entry(b"in32", 16, &[]).bits_per_sample, Some(32));
        let fl64 = entry(b"fl64", 16, &[]);
        assert_eq!(fl64.codec, Some(Codec::PcmFloat));
        assert_eq!(fl64.bits_per_sample, Some(64));
        let fpcm = entry(b"fpcm", 32, &[]);
        assert_eq!(fpcm.codec, Some(Codec::PcmFloat));
        assert_eq!(fpcm.bits_per_sample, Some(32));
        // AAC has no bit depth.
        assert_eq!(entry(b"mp4a", 16, &[]).bits_per_sample, None);
        // An AudioSampleEntryV1 at 192 kHz: the rate is in an srat box.
        let v1 = |kind: &[u8; 4]| {
            let mut body = vec![0; 8];
            body.extend(1u16.to_be_bytes());
            body.extend([0; 6]);
            body.extend(2u16.to_be_bytes());
            body.extend(32u16.to_be_bytes());
            body.extend([0; 4]);
            body.extend((48_000u32 << 16).to_be_bytes());
            body.extend(mp4_box(
                b"srat",
                &[[0; 4], 192_000u32.to_be_bytes()].concat(),
            ));
            body.extend(mp4_box(b"pcmC", &[0, 0, 0, 0, 1, 32]));
            let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
            stsd.extend(mp4_box(kind, &body));
            sample_entry(&stsd, 1).unwrap()
        };
        for (kind, codec) in [(b"fpcm", Codec::PcmFloat), (b"ipcm", Codec::Pcm)] {
            let entry = v1(kind);
            assert_eq!(entry.codec, Some(codec));
            assert_eq!(entry.sample_rate, Some(192_000));
            assert_eq!(entry.bits_per_sample, Some(32));
        }
        // A version 2 lpcm entry: the bits of each channel and the format
        // flags come after the sample rate and the channel count.
        let lpcm = |bits: u32, flags: u32| {
            let mut body = vec![0; 8];
            body.extend(2u16.to_be_bytes());
            body.extend([0; 6]);
            body.extend(3u16.to_be_bytes());
            body.extend(16u16.to_be_bytes());
            body.extend([0xff, 0xfe, 0, 0]);
            body.extend(0x0001_0000u32.to_be_bytes());
            body.extend(72u32.to_be_bytes());
            body.extend(192_000f64.to_bits().to_be_bytes());
            body.extend(6u32.to_be_bytes());
            body.extend(0x7f00_0000u32.to_be_bytes());
            body.extend(bits.to_be_bytes());
            body.extend(flags.to_be_bytes());
            body.extend([0; 8]);
            let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
            stsd.extend(mp4_box(b"lpcm", &body));
            sample_entry(&stsd, 1).unwrap()
        };
        let float = lpcm(32, 0x09);
        assert_eq!(float.codec, Some(Codec::PcmFloat));
        assert_eq!(float.bits_per_sample, Some(32));
        assert_eq!(float.sample_rate, Some(192_000));
        assert_eq!(float.channels, Some(6));
        let int = lpcm(24, 0x0c);
        assert_eq!(int.codec, Some(Codec::Pcm));
        assert_eq!(int.bits_per_sample, Some(24));
    }

    #[test]
    fn parses_audio_specific_config() {
        let mut entry = SampleEntry::default();
        // AAC LC, sample rate index 12 (7350 Hz), 1 channel.
        audio_specific_config(&mut entry, &[0x16, 0x08]);
        assert_eq!(entry.sample_rate, Some(7350));
        assert_eq!(entry.channels, Some(1));

        // AAC LC at 96 kHz. The sample entry has 48 kHz.
        let mut entry = SampleEntry {
            sample_rate: Some(48_000),
            ..SampleEntry::default()
        };
        audio_specific_config(&mut entry, &[0x10, 0x08]);
        assert_eq!(entry.sample_rate, Some(96_000));

        // HE-AAC with explicit signaling: SBR, 24 kHz core, 1 channel, and
        // an extension rate of 48 kHz.
        let mut entry = SampleEntry::default();
        audio_specific_config(&mut entry, &[0x2b, 0x09, 0x80]);
        assert_eq!(entry.sample_rate, Some(48_000));

        // HE-AAC with implicit signaling: the configuration has the core
        // rate, and the sample entry has the output rate.
        let mut entry = SampleEntry {
            sample_rate: Some(44_100),
            ..SampleEntry::default()
        };
        audio_specific_config(&mut entry, &[0x13, 0x90]);
        assert_eq!(entry.sample_rate, Some(44_100));

        // HE-AAC v2: Parametric Stereo makes two channels from one.
        let config = |fields: &[(u32, u32)]| {
            let mut bytes = Vec::new();
            let mut pos = 0;
            for &(value, n) in fields {
                for i in (0..n).rev() {
                    if pos % 8 == 0 {
                        bytes.push(0);
                    }
                    *bytes.last_mut().unwrap() |= (((value >> i) & 1) as u8) << (7 - pos % 8);
                    pos += 1;
                }
            }
            bytes
        };
        // Explicit hierarchical signaling: object type 29, 22.05 kHz, 1
        // channel, an extension rate of 44.1 kHz, then AAC LC.
        let explicit = config(&[(29, 5), (7, 4), (1, 4), (4, 4), (2, 5), (0, 3)]);
        // Backward-compatible signaling: AAC LC at 22.05 kHz, 1 channel,
        // the GASpecificConfig, the SBR extension at 44.1 kHz, and the PS
        // extension.
        let compatible = config(&[
            (2, 5),
            (7, 4),
            (1, 4),
            (0, 3),
            (0x2b7, 11),
            (5, 5),
            (1, 1),
            (4, 4),
            (0x548, 11),
            (1, 1),
        ]);
        for data in [explicit, compatible] {
            let mut entry = SampleEntry::default();
            audio_specific_config(&mut entry, &data);
            assert_eq!(entry.channels, Some(2), "{data:x?}");
            assert_eq!(entry.sample_rate, Some(44_100), "{data:x?}");
        }
        // Without the PS extension, the stream has one channel.
        let sbr = config(&[
            (2, 5),
            (7, 4),
            (1, 4),
            (0, 3),
            (0x2b7, 11),
            (5, 5),
            (1, 1),
            (4, 4),
        ]);
        let mut entry = SampleEntry::default();
        audio_specific_config(&mut entry, &sbr);
        assert_eq!(entry.channels, Some(1));
        assert_eq!(entry.sample_rate, Some(44_100));
    }

    fn edit(duration: u64, media_time: i64) -> Edit {
        Edit {
            duration,
            media_time,
            rate: 0x1_0000,
        }
    }

    #[test]
    fn applies_edit_lists() {
        // AAC priming of 1024 samples, and the movie time scale of the
        // media.
        assert_eq!(
            edited_units(&[edit(48_000, 1024)], 48_000, 48_000, 49_024),
            48_000
        );
        // A movie time scale of 1000.
        assert_eq!(
            edited_units(&[edit(1000, 1024)], 1000, 48_000, 50_000),
            48_000
        );
        // An empty edit, then the rest of the media.
        assert_eq!(
            edited_units(&[edit(500, -1), edit(0, 2112)], 1000, 44_100, 46_212),
            44_100
        );
        // The edit cannot present more than the media has.
        assert_eq!(
            edited_units(&[edit(2000, 1024)], 1000, 48_000, 49_024),
            48_000
        );
        // No edit list, and an edit at another speed.
        assert_eq!(edited_units(&[], 1000, 48_000, 49_024), 49_024);
        let slow = Edit {
            rate: 0x8000,
            ..edit(1000, 0)
        };
        assert_eq!(edited_units(&[slow], 1000, 48_000, 49_024), 49_024);

        let mut elst = vec![0, 0, 0, 0, 0, 0, 0, 2];
        for (duration, media_time) in [(500u32, -1i32), (1000, 1024)] {
            elst.extend(duration.to_be_bytes());
            elst.extend(media_time.to_be_bytes());
            elst.extend(0x1_0000u32.to_be_bytes());
        }
        let edits = parse_elst(&elst);
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].media_time, -1);
        assert_eq!(edits[1].duration, 1000);
        assert_eq!(edits[1].media_time, 1024);
    }

    /// Makes a fragmented file with one sound track (ID 1) and a video
    /// track (ID 2): 1024 samples of each track in the moof boxes.
    fn fragmented_file() -> Vec<u8> {
        fragmented_file_with(0, 0)
    }

    /// A fragmented file, then `extra` fragments of 40 samples with
    /// `extra_len` bytes of audio data each.
    fn fragmented_file_with(extra: usize, extra_len: usize) -> Vec<u8> {
        fragmented_movie(mp4a(), &[], extra, extra_len)
    }

    /// A trun with the sample durations and a size of 100 for each sample,
    /// or a trun with the default duration of trex or of tfhd.
    fn traf(id: u32, tfhd_duration: Option<u32>, durations: Option<&[u32]>, count: u32) -> Vec<u8> {
        let mut tfhd = vec![0, 0, 0, if tfhd_duration.is_some() { 0x0a } else { 0 }];
        tfhd.extend(id.to_be_bytes());
        if let Some(duration) = tfhd_duration {
            tfhd.extend(1u32.to_be_bytes());
            tfhd.extend(duration.to_be_bytes());
        }
        let flags: u32 = if durations.is_some() { 0x301 } else { 0x001 };
        let mut trun = flags.to_be_bytes().to_vec();
        trun.extend(count.to_be_bytes());
        trun.extend(0u32.to_be_bytes());
        for duration in durations.unwrap_or(&[]) {
            trun.extend(duration.to_be_bytes());
            trun.extend(100u32.to_be_bytes());
        }
        mp4_box(
            b"traf",
            &[mp4_box(b"tfhd", &tfhd), mp4_box(b"trun", &trun)].concat(),
        )
    }

    /// Makes a fragmented file with a sound track that has `entry`, after
    /// the tracks `other_tracks`. The trex box of the sound track has a
    /// default sample size of 10.
    fn fragmented_movie(
        entry: Vec<u8>,
        other_tracks: &[u8],
        extra: usize,
        extra_len: usize,
    ) -> Vec<u8> {
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(entry);
        let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"soun");
        hdlr.extend([0; 12]);
        let mdia = mp4_box(
            b"mdia",
            &[
                mdhd(44100, 0),
                mp4_box(b"hdlr", &hdlr),
                mp4_box(b"minf", &stbl),
            ]
            .concat(),
        );
        let mut tkhd = vec![0; 12];
        tkhd.extend(1u32.to_be_bytes());
        tkhd.extend([0; 68]);
        let trak = mp4_box(b"trak", &[mp4_box(b"tkhd", &tkhd), mdia].concat());
        let mut mvex = Vec::new();
        for (id, duration, size) in [(2u32, 512u32, 20u32), (1, 1024, 10)] {
            let mut trex = vec![0; 4];
            trex.extend(id.to_be_bytes());
            trex.extend(1u32.to_be_bytes());
            trex.extend(duration.to_be_bytes());
            trex.extend(size.to_be_bytes());
            trex.extend([0; 4]);
            mvex.extend(mp4_box(b"trex", &trex));
        }
        let moov = mp4_box(
            b"moov",
            &[other_tracks, &trak, &mp4_box(b"mvex", &mvex)].concat(),
        );
        let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A iso6");
        data.extend(moov);
        let moofs = [
            [
                traf(1, None, Some(&[1024, 1024, 512]), 3),
                traf(2, None, None, 50),
            ]
            .concat(),
            traf(1, None, None, 40).to_vec(),
            traf(1, Some(2048), None, 2),
        ];
        for moof in moofs {
            data.extend(mp4_box(b"moof", &moof));
            data.extend(mp4_box(b"mdat", &[0; 100]));
        }
        let moof = mp4_box(b"moof", &traf(1, None, None, 40));
        let mdat = mp4_box(b"mdat", &vec![0; extra_len]);
        for _ in 0..extra {
            data.extend(&moof);
            data.extend(&mdat);
        }
        data
    }

    #[test]
    fn reads_fragmented_files() {
        let data = fragmented_file();
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(2560 + 40 * 1024 + 2 * 2048));
        assert_eq!(info.sample_rate, Some(44100));
        for len in 0..data.len() {
            let _ = read_info(&data[..len], &ReadInfoOptions::default());
        }

        // The reader reads the headers of the fragments, not their data.
        let data = fragmented_file_with(200, 40_000);
        let mut source = anyfiles::source::CountingSource::new(data.as_slice());
        let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(
            info.sample_frames,
            Some(2560 + 40 * 1024 + 2 * 2048 + 200 * 40 * 1024)
        );
        assert!(
            source.bytes_read() < data.len() as u64 / 4,
            "{}",
            source.bytes_read()
        );

        // More top-level boxes than `children` lists: 60,000 fragments,
        // each a moof box and an mdat box.
        let data = fragmented_file_with(60_000, 1);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(
            info.sample_frames,
            Some(2560 + 40 * 1024 + 2 * 2048 + 60_000 * 40 * 1024)
        );
    }

    #[test]
    fn reads_long_fragments() {
        // A trun with 150,000 samples: a table of 1.2 MB.
        let count = 150_000u32;
        let mut data = fragmented_file();
        let durations = vec![1024; count as usize];
        data.extend(mp4_box(b"moof", &traf(1, None, Some(&durations), count)));
        data.extend(mp4_box(b"mdat", &[0; 100]));
        let frames = 2560 + 40 * 1024 + 2 * 2048 + u64::from(count) * 1024;
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(frames));
        assert!(info.duration_exact);

        // A file that ends in the table has only an estimate.
        data.truncate(data.len() - 108 - 1000);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, None);
        assert!(!info.duration_exact);
        let duration = info.duration.unwrap();
        assert!(duration > 3000.0 && duration < frames as f64 / 44100.0);
    }

    #[test]
    fn counts_the_samples_of_the_sound_track_in_fragments() {
        // A video track before the sound track.
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"vide");
        hdlr.extend([0; 12]);
        let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
        let data = fragmented_movie(alac(), &video, 0, 0);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Alac));
        // Three samples of 100 bytes, then 42 samples of the default size
        // of trex, 10 bytes.
        let frames = 2560 + 40 * 1024 + 2 * 2048;
        assert_eq!(info.sample_frames, Some(frames));
        let bitrate = (720.0 * 8.0 * 44100.0 / frames as f64).round() as u32;
        assert_eq!(info.bitrate, Some(bitrate));
    }

    #[test]
    fn reads_files_with_another_brand() {
        // FFmpeg can write an audio file with the brand isom.
        let mut data = file(&items(), true);
        data[8..12].copy_from_slice(b"isom");
        assert_eq!(anyfiles::audio::detect(&data), None);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::M4a);
        assert_eq!(info.duration, Some(10.0));
        assert_eq!(info.tags[&TagKey::Title], ["M4A song"]);
        // A file with a video track is not an audio file.
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"vide");
        hdlr.extend([0; 12]);
        let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
        let mut data = file_with(mp4a(), &[], &video, &[], true);
        data[8..12].copy_from_slice(b"isom");
        let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(err, crate::AudioError::UnsupportedFormat { format: None });
    }

    #[test]
    fn reads_files_after_an_id3v2_tag() {
        let mut data = crate::id3v2::tests::tag(4, &[], 100);
        data.extend(file(&items(), true));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::M4a);
        assert_eq!(info.duration, Some(10.0));
        assert_eq!(info.tags[&TagKey::Title], ["M4A song"]);
    }

    #[test]
    fn rejects_box_headers_past_the_parent() {
        // A box with a 64-bit size whose header goes past the end of its
        // parent, then more data.
        let mut mvhd = 1u32.to_be_bytes().to_vec();
        mvhd.extend(b"mvhd");
        mvhd.extend(100u64.to_be_bytes());
        let mut moov = 20u32.to_be_bytes().to_vec();
        moov.extend(b"moov");
        moov.extend(&mvhd);
        let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
        data.extend(moov);
        data.extend([0; 100]);
        // The reader finds no sound track in the moov box.
        let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(err.code(), "ERR_AUDIO_DECODE");
    }

    #[test]
    fn rejects_files_without_a_sound_track() {
        // A complete movie header, and no track.
        let mut mvhd = vec![0; 12];
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend([0; 80]);
        let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
        data.extend(mp4_box(b"moov", &mp4_box(b"mvhd", &mvhd)));
        data.extend(mp4_box(b"mdat", &[0; 100]));
        let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(err.code(), "ERR_AUDIO_DECODE");
        assert!(err.to_string().contains("no sound track"), "{err}");
    }

    #[test]
    fn rejects_sound_tracks_without_a_sample_entry() {
        // The sample description ends after its entry count, or in the
        // fields of its entry.
        let mut cut = mp4a();
        cut.truncate(20);
        cut[..4].copy_from_slice(&20u32.to_be_bytes());
        for entry in [Vec::new(), cut] {
            let data = file_with_entry(entry, &[], true);
            assert_eq!(
                read_info(&data, &ReadInfoOptions::default())
                    .unwrap_err()
                    .code(),
                "ERR_AUDIO_DECODE"
            );
        }
    }

    #[test]
    fn survives_truncation() {
        let data = file(&items(), true);
        for len in 0..data.len() {
            let _ = read_info(&data[..len], &ReadInfoOptions::default());
        }
        // The ftyp and mdat boxes, without the moov box.
        let mut data = file(&items(), true);
        data.truncate(1036);
        assert_eq!(
            read_info(&data, &ReadInfoOptions::default())
                .unwrap_err()
                .code(),
            "ERR_AUDIO_DECODE"
        );
    }
}
