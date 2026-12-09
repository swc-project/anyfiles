//! The `trak` box: the track header, the media header, the handler, the
//! sample tables, the edit list, the track references, and the user data
//! of a track.

use super::boxes::{Atoms, FourCc, c_string, full};
use super::metadata::{self, Metadata, format_time, mov_language, mov_time};
use super::sample_entry::{EntryContext, SampleEntry, read_stsd};
use crate::info::{Disposition, StreamKind};
use crate::input::Reader;
use crate::tags::{Tags, decode_text};

/// An entry of the sample-to-chunk table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stsc {
    /// The first chunk (1-based).
    pub(super) first: u32,
    /// The samples of each chunk.
    pub(super) count: u32,
    /// The sample description index (1-based).
    pub(super) id: u32,
}

/// An entry of the edit list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Edit {
    /// The duration in the movie time scale.
    pub(super) duration: u64,
    /// The media time, or -1 for an empty edit.
    pub(super) media_time: i64,
}

/// The sample tables of a track.
#[derive(Clone, Debug, Default)]
pub(super) struct SampleTable {
    /// `stts`: (sample count, sample delta).
    pub(super) stts: Vec<(u32, u32)>,
    /// `ctts`: (sample count, sample offset).
    pub(super) ctts: Vec<(u32, i32)>,
    /// `stsc` after the corrections of FFmpeg.
    pub(super) stsc: Vec<Stsc>,
    /// The constant sample size of `stsz`, or 0.
    pub(super) sample_size: u32,
    /// The number of samples of `stsz`.
    pub(super) sample_count: u32,
    /// The sample sizes of `stsz` when they are not constant.
    pub(super) sizes: Vec<u32>,
    /// The sum of the sample sizes of `stsz` (`sc->data_size`).
    pub(super) data_size: u64,
    /// `stco` or `co64`.
    pub(super) chunks: Vec<u64>,
    /// The largest negative composition offset (`sc->dts_shift`).
    pub(super) dts_shift: i64,
}

impl SampleTable {
    /// The number of samples of `stts`.
    pub(super) fn stts_samples(&self) -> u64 {
        self.stts.iter().map(|&(count, _)| u64::from(count)).sum()
    }

    /// The sum of the `stts` durations with the FFmpeg corrections of
    /// huge deltas (`mov_read_stts`).
    pub(super) fn stts_duration(&self) -> i64 {
        let mut duration: i64 = 0;
        let mut current: i64 = 0;
        let mut corrected: i64 = 0;
        for &(count, delta) in &self.stts {
            let count = i64::from(count);
            let mut used = i64::from(delta);
            if delta > u32::MAX - 48000 * 10 {
                let magnitude = delta as i32;
                used = 1;
                corrected = corrected.saturating_add(
                    if magnitude < 0 {
                        i64::from(magnitude)
                    } else {
                        1
                    } * count,
                );
            } else {
                corrected = corrected.saturating_add(i64::from(delta).saturating_mul(count));
            }
            current = current.saturating_add(used.saturating_mul(count));
            if current > corrected {
                let drift = (current - corrected) / count.max(1);
                let correction = if used > drift { drift } else { used - 1 };
                current -= correction.saturating_mul(count);
                used -= correction;
            }
            duration = duration.saturating_add(used.saturating_mul(count));
        }
        duration
    }
}

/// A track of the movie.
#[derive(Clone, Debug)]
pub(super) struct Track {
    /// The track ID of `tkhd`.
    pub(super) id: Option<u32>,
    /// The flags of `tkhd`.
    pub(super) flags: u32,
    /// The product of the `tkhd` and `mvhd` matrices, when it is not the
    /// identity.
    pub(super) display_matrix: Option<[i32; 9]>,
    /// The width of `tkhd` in pixels.
    pub(super) width: u32,
    /// The height of `tkhd` in pixels.
    pub(super) height: u32,
    /// The raw 16.16 width and height of `tkhd`.
    pub(super) raw_size: (u32, u32),
    /// The time scale of `mdhd`, or 0 without `mdhd`.
    pub(super) timescale: u32,
    /// The duration of `mdhd`.
    pub(super) mdhd_duration: u64,
    /// The language of `mdhd`.
    pub(super) language: Option<String>,
    /// The `elng` language tag.
    pub(super) extended_language: Option<String>,
    /// The kind of the stream.
    pub(super) kind: StreamKind,
    /// The handler type.
    pub(super) handler: Option<FourCc>,
    /// The codec that the handler gives (`m1a `).
    pub(super) handler_codec: Option<&'static str>,
    /// The first sample description.
    pub(super) entry: Option<SampleEntry>,
    /// The sample tables.
    pub(super) table: SampleTable,
    /// The edit list.
    pub(super) edits: Vec<Edit>,
    /// The track ID of the `tmcd` track that the track references.
    pub(super) timecode_track: Option<u32>,
    /// The `udta/name` of the track.
    pub(super) name: Option<String>,
    /// The flags of `udta/kind`.
    pub(super) disposition: Disposition,
    /// The tags of the stream.
    pub(super) tags: Tags,
}

impl Track {
    fn new() -> Self {
        Self {
            id: None,
            flags: 0,
            display_matrix: None,
            width: 0,
            height: 0,
            raw_size: (0, 0),
            timescale: 0,
            mdhd_duration: 0,
            language: None,
            extended_language: None,
            kind: StreamKind::Data,
            handler: None,
            handler_codec: None,
            entry: None,
            table: SampleTable::default(),
            edits: Vec::new(),
            timecode_track: None,
            name: None,
            disposition: Disposition::default(),
            tags: Tags::default(),
        }
    }

    /// The time scale of the stream: `mdhd`, else the movie time scale,
    /// else 1 (`fix_timescale`).
    pub(super) fn time_scale(&self, movie: u32) -> u32 {
        if self.timescale > 0 {
            self.timescale
        } else if movie > 0 {
            movie
        } else {
            1
        }
    }
}

/// What the parser of a track needs from the movie.
#[derive(Clone, Copy, Debug)]
pub(super) struct TrackContext {
    /// The major brand is not `qt  `.
    pub(super) isom: bool,
    /// The compatible brands have `qt  `.
    pub(super) qt_compatible: bool,
    /// The `mvhd` matrix.
    pub(super) movie_matrix: [i32; 9],
}

/// Reads a `trak` box. `chapter_tracks` gets the `tref/chap` track IDs
/// (FFmpeg keeps the last list of the file).
pub(super) fn read_trak(
    body: &[u8],
    md: &mut Metadata,
    cx: TrackContext,
    chapter_tracks: &mut Vec<u32>,
) -> Track {
    let mut track = Track::new();
    walk(&mut track, body, md, cx, chapter_tracks, 0);
    track
}

/// Walks the boxes of a track in file order, as `mov_read_default`.
fn walk(
    track: &mut Track,
    body: &[u8],
    md: &mut Metadata,
    cx: TrackContext,
    chapter_tracks: &mut Vec<u32>,
    depth: u32,
) {
    if depth > 10 {
        return;
    }
    for atom in Atoms::new(body) {
        let body = atom.body;
        match &atom.kind {
            b"mdia" | b"minf" | b"stbl" | b"edts" | b"dinf" => {
                walk(track, body, md, cx, chapter_tracks, depth + 1);
            }
            b"tkhd" => read_tkhd(track, body, cx),
            b"mdhd" => read_mdhd(track, body),
            b"hdlr" => read_hdlr(track, body, cx.isom),
            b"elng" => {
                if let Some((_, _, rest)) = full(body) {
                    let tag = decode_text(c_string(rest));
                    track.extended_language = crate::lang::normalize_bcp47(&tag);
                }
            }
            b"stsd" => {
                if track.entry.is_none() {
                    let ecx = EntryContext {
                        isom: cx.isom,
                        qt_compatible: cx.qt_compatible,
                        timescale: track.timescale,
                        // `walk` reads the body of `trak` at depth 0;
                        // FFmpeg parses the boxes in it at atom depth 3.
                        depth: depth + 3,
                    };
                    let mut kind = track.kind;
                    track.entry = read_stsd(body, &mut kind, track.handler_codec, ecx);
                    track.kind = kind;
                    if let Some(entry) = &track.entry {
                        if let Some(vendor) = entry.vendor {
                            track
                                .tags
                                .insert("vendor_id", super::boxes::fourcc_string(vendor));
                        }
                        if let Some(encoder) = &entry.encoder {
                            track.tags.insert("encoder", encoder.clone());
                        }
                        if let Some(reel) = &entry.reel_name {
                            track.tags.insert("reel_name", reel.clone());
                        }
                    }
                }
            }
            b"stts" => read_stts(track, body),
            b"ctts" => read_ctts(track, body),
            b"stsc" => read_stsc(track, body),
            b"stsz" | b"stz2" => read_stsz(track, body, &atom.kind),
            b"stco" | b"co64" => read_stco(track, body, &atom.kind),
            b"elst" => read_elst(track, body),
            b"tref" => {
                for child in Atoms::new(body) {
                    match &child.kind {
                        b"tmcd" => track.timecode_track = Reader::new(child.body).u32_be(),
                        b"chap" => {
                            *chapter_tracks = child
                                .body
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .take(metadata::MAX_ENTRIES)
                                .map(|&c| u32::from_be_bytes(c))
                                .collect();
                        }
                        _ => {}
                    }
                }
            }
            b"udta" => {
                for child in Atoms::new(body) {
                    match &child.kind {
                        b"name" => track.name = Some(read_name(child.body)),
                        b"kind" => read_kind(track, child.body),
                        _ => {}
                    }
                }
                metadata::read_udta(md, body);
            }
            b"meta" => metadata::read_meta(md, body, true),
            _ => {}
        }
    }
}

/// Reads the `name` of a track: a QuickTime text item (length, language,
/// text) or the raw text that FFmpeg writes in MP4 files.
fn read_name(body: &[u8]) -> String {
    let mut r = Reader::new(body);
    if let (Some(len), Some(_)) = (r.u16_be(), r.u16_be())
        && usize::from(len) + 4 == body.len()
    {
        return decode_text(c_string(r.rest()));
    }
    decode_text(c_string(body))
}

/// Reads a `tkhd` box (`mov_read_tkhd`).
fn read_tkhd(track: &mut Track, body: &[u8], cx: TrackContext) {
    if track.id.is_some() {
        return;
    }
    let Some((version, flags, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    r.skip(if version == 1 { 16 } else { 8 });
    let Some(id) = r.u32_be() else {
        return;
    };
    track.id = Some(id);
    track.flags = flags;
    r.skip(4 + if version == 1 { 8 } else { 4 } + 8 + 8);
    let mut matrix = [0i32; 9];
    for value in &mut matrix {
        *value = r.i32_be().unwrap_or(0);
    }
    let width = r.u32_be().unwrap_or(0);
    let height = r.u32_be().unwrap_or(0);
    track.raw_size = (width, height);
    track.width = width >> 16;
    track.height = height >> 16;
    // The product of the track and movie matrices, as FFmpeg computes it.
    let shifts = [16, 16, 30];
    let mut product = [0i32; 9];
    for i in 0..3 {
        for j in 0..3 {
            let mut sum: i32 = 0;
            for (e, shift) in shifts.iter().enumerate() {
                let term =
                    (i64::from(matrix[i * 3 + e]) * i64::from(cx.movie_matrix[e * 3 + j])) >> shift;
                sum = sum.wrapping_add(term as i32);
            }
            product[i * 3 + j] = sum;
        }
    }
    let identity = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];
    if product != identity {
        track.display_matrix = Some(product);
    }
}

/// Reads an `mdhd` box (`mov_read_mdhd`).
fn read_mdhd(track: &mut Track, body: &[u8]) {
    if track.timescale != 0 {
        return;
    }
    let Some((version, _, rest)) = full(body) else {
        return;
    };
    if version > 1 {
        return;
    }
    let mut r = Reader::new(rest);
    let created = if version == 1 {
        let created = r.u64_be();
        r.skip(8);
        created
    } else {
        let created = r.u32_be().map(u64::from);
        r.skip(4);
        created
    };
    if let Some(time) = created.and_then(|t| mov_time(version, t)) {
        track.tags.insert("creation_time", format_time(time));
    }
    let timescale = r.u32_be().unwrap_or(0);
    track.timescale = if (timescale as i32) <= 0 {
        1
    } else {
        timescale
    };
    let duration = if version == 1 {
        r.u64_be().unwrap_or(0)
    } else {
        u64::from(r.u32_be().unwrap_or(0))
    };
    let all_ones = if version == 1 {
        duration == u64::MAX
    } else {
        duration == u64::from(u32::MAX)
    };
    track.mdhd_duration = if all_ones || duration > i64::MAX as u64 {
        0
    } else {
        duration
    };
    if let Some(language) = r.u16_be().and_then(mov_language) {
        track.tags.insert("language", language.clone());
        track.language = Some(language);
    }
}

/// Reads an `hdlr` box of a track (`mov_read_hdlr`).
fn read_hdlr(track: &mut Track, body: &[u8], isom: bool) {
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let (Some(_), Some(subtype)) = (r.array::<4>(), r.array::<4>()) else {
        return;
    };
    match &subtype {
        b"vide" => track.kind = StreamKind::Video,
        b"soun" => track.kind = StreamKind::Audio,
        b"m1a " => track.handler_codec = Some("mp2"),
        b"subp" | b"clcp" => track.kind = StreamKind::Subtitle,
        _ => {}
    }
    if track.handler.is_none() {
        track.handler = Some(subtype);
    }
    if r.skip(12).is_none() {
        return;
    }
    let name = r.rest();
    let title = c_string(name);
    if title.is_empty() {
        return;
    }
    let skip = usize::from(!isom && usize::from(title[0]) + 1 == name.len());
    let title = title.get(skip..).unwrap_or(&[]);
    track.tags.insert("handler_name", decode_text(title));
}

/// Reads an `stts` box.
fn read_stts(track: &mut Track, body: &[u8]) {
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let count = r.u32_be().unwrap_or(0) as usize;
    let count = count.min(r.remaining() / 8);
    track.table.stts = (0..count)
        .filter_map(|_| Some((r.u32_be()?, r.u32_be()?)))
        .collect();
}

/// Reads a `ctts` box (`mov_read_ctts`).
fn read_ctts(track: &mut Track, body: &[u8]) {
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let entries = r.u32_be().unwrap_or(0) as usize;
    let count = entries.min(r.remaining() / 8);
    let mut ctts: Vec<(u32, i32)> = Vec::with_capacity(count);
    let mut shift: i64 = 0;
    for i in 0..count {
        let (Some(n), Some(offset)) = (r.i32_be(), r.i32_be()) else {
            break;
        };
        if n <= 0 {
            continue;
        }
        match ctts.last_mut() {
            Some(last) if last.1 == offset && last.0.checked_add(n as u32).is_some() => {
                last.0 += n as u32
            }
            _ => ctts.push((n as u32, offset)),
        }
        if i64::from(offset).abs() > 1 << 28 && offset < 0 && i + 2 < entries {
            track.table.ctts.clear();
            return;
        }
        if i + 2 < entries && offset < 0 {
            let offset = if offset == i32::MIN {
                offset + 1
            } else {
                offset
            };
            shift = shift.max(-i64::from(offset));
        }
    }
    track.table.ctts = ctts;
    track.table.dts_shift = shift;
}

/// Reads an `stsc` box with the corrections of `mov_read_stsc`.
fn read_stsc(track: &mut Track, body: &[u8]) {
    if !track.table.stsc.is_empty() {
        return;
    }
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let count = r.u32_be().unwrap_or(0) as u64;
    if count * 12 + 4 > rest.len() as u64 || count == 0 {
        return;
    }
    let mut stsc: Vec<Stsc> = (0..count)
        .filter_map(|_| {
            Some(Stsc {
                first: r.u32_be()?,
                count: r.u32_be()?,
                id: r.u32_be()?,
            })
        })
        .collect();
    let mut len = stsc.len();
    let mut i = len;
    while i > 0 {
        i -= 1;
        let first_min = i as u64 + 1;
        let next_first = (i + 1 < len).then(|| stsc[i + 1].first);
        let prev_first = (i > 0).then(|| stsc[i - 1].first);
        let entry = stsc[i];
        let invalid = next_first.is_some_and(|n| entry.first >= n)
            || prev_first.is_some_and(|p| entry.first <= p)
            || u64::from(entry.first) < first_min
            || entry.count < 1
            || entry.id < 1;
        if !invalid {
            continue;
        }
        if i + 1 >= len {
            if entry.count == 0 && i > 0 {
                len -= 1;
                continue;
            }
            let mut first = u64::from(entry.first).max(first_min);
            if let Some(p) = prev_first
                && first <= u64::from(p)
            {
                first = (u64::from(p) + 1).min(i32::MAX as u64);
            }
            stsc[i] = Stsc {
                first: first as u32,
                count: entry.count.max(1),
                id: entry.id.max(1),
            };
            continue;
        }
        let next = stsc[i + 1];
        stsc[i] = Stsc {
            first: next.first.saturating_sub(1),
            count: next.count,
            id: next.id,
        };
    }
    stsc.truncate(len);
    track.table.stsc = stsc;
}

/// Reads an `stsz` or `stz2` box (`mov_read_stsz`).
fn read_stsz(track: &mut Track, body: &[u8], kind: &FourCc) {
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let (sample_size, field) = if kind == b"stsz" {
        (r.u32_be().unwrap_or(0), 32)
    } else {
        r.skip(3);
        (0, u32::from(r.u8().unwrap_or(0)))
    };
    let entries = r.u32_be().unwrap_or(0);
    let table = &mut track.table;
    table.sample_size = sample_size;
    table.sample_count = entries;
    if sample_size != 0 {
        table.data_size = u64::from(sample_size) * u64::from(entries);
        return;
    }
    if !matches!(field, 4 | 8 | 16 | 32) || entries == 0 {
        table.sample_count = if matches!(field, 4 | 8 | 16 | 32) {
            entries
        } else {
            0
        };
        return;
    }
    let bytes = r.rest();
    let needed = (u64::from(entries) * u64::from(field)).div_ceil(8);
    if needed > bytes.len() as u64 {
        // FFmpeg keeps no sizes for a truncated box.
        table.sample_count = 0;
        return;
    }
    let mut bits = crate::input::BitReader::new(bytes);
    table.sizes = (0..entries).map_while(|_| bits.u32(field)).collect();
    table.sample_count = table.sizes.len() as u32;
    table.data_size = table.sizes.iter().map(|&s| u64::from(s)).sum();
}

/// Reads an `stco` or `co64` box.
fn read_stco(track: &mut Track, body: &[u8], kind: &FourCc) {
    if !track.table.chunks.is_empty() {
        return;
    }
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let count = r.u32_be().unwrap_or(0) as usize;
    let width = if kind == b"stco" { 4 } else { 8 };
    let count = count.min(r.remaining() / width);
    track.table.chunks = (0..count)
        .filter_map(|_| {
            if width == 4 {
                r.u32_be().map(u64::from)
            } else {
                r.u64_be().map(|v| if (v as i64) < 0 { 0 } else { v })
            }
        })
        .collect();
}

/// Reads an `elst` box (`mov_read_elst`).
fn read_elst(track: &mut Track, body: &[u8]) {
    let Some((version, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    r.skip(4);
    let size = if version == 1 { 20 } else { 12 };
    let count = r.remaining() / size;
    track.edits = (0..count.min(metadata::MAX_ENTRIES * 64))
        .filter_map(|_| {
            let (duration, media_time) = if version == 1 {
                (r.u64_be()?, r.i64_be()?)
            } else {
                (u64::from(r.u32_be()?), i64::from(r.i32_be()?))
            };
            r.skip(4)?;
            Some(Edit {
                duration,
                media_time,
            })
        })
        .collect();
}

/// Reads a `kind` box (`mov_read_kind`): the DASH role scheme sets the
/// disposition flags.
fn read_kind(track: &mut Track, body: &[u8]) {
    let Some((0, 0, rest)) = full(body) else {
        return;
    };
    let Some(scheme_end) = rest.iter().position(|&b| b == 0) else {
        return;
    };
    let scheme = &rest[..scheme_end];
    let value_bytes = &rest[scheme_end + 1..];
    let Some(value_end) = value_bytes.iter().position(|&b| b == 0) else {
        return;
    };
    let value = &value_bytes[..value_end];
    if !scheme.starts_with(b"urn:mpeg:dash:role:2011") {
        return;
    }
    let d = &mut track.disposition;
    if value.starts_with(b"caption") {
        d.hearing_impaired = true;
        d.captions = true;
    }
    if value.starts_with(b"commentary") {
        d.comment = true;
    }
    if value.starts_with(b"description") {
        d.visual_impaired = true;
        d.descriptions = true;
    }
    if value.starts_with(b"dub") {
        d.dub = true;
    }
    if value.starts_with(b"forced-subtitle") {
        d.forced = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> TrackContext {
        TrackContext {
            isom: true,
            qt_compatible: false,
            movie_matrix: [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30],
        }
    }

    #[test]
    fn fixes_stsc() {
        let mut track = Track::new();
        // Entries 1 and 1 (not increasing), then 3.
        let mut body = vec![0, 0, 0, 0, 0, 0, 0, 3];
        for (first, count, id) in [(1u32, 2u32, 1u32), (1, 3, 1), (3, 1, 1)] {
            body.extend_from_slice(&first.to_be_bytes());
            body.extend_from_slice(&count.to_be_bytes());
            body.extend_from_slice(&id.to_be_bytes());
        }
        read_stsc(&mut track, &body);
        let firsts: Vec<u32> = track.table.stsc.iter().map(|e| e.first).collect();
        assert_eq!(firsts, [1, 2, 3]);
    }

    #[test]
    fn reads_handlers_and_kinds() {
        let mut track = Track::new();
        let mut body = vec![0u8; 4];
        body.extend_from_slice(b"mhlrsoun");
        body.extend_from_slice(&[0; 12]);
        body.extend_from_slice(b"\x0cSoundHandler");
        read_hdlr(&mut track, &body, false);
        assert_eq!(track.kind, StreamKind::Audio);
        assert_eq!(track.tags.get("handler_name"), Some("SoundHandler"));
        read_kind(&mut track, b"\0\0\0\0urn:mpeg:dash:role:2011\0commentary\0");
        assert!(track.disposition.comment);
        assert_eq!(read_name(b"\0\x03\0\0abc"), "abc");
        assert_eq!(read_name(b"Main"), "Main");
    }

    #[test]
    fn multiplies_matrices() {
        let mut track = Track::new();
        let mut body = vec![0u8; 4 + 8 + 4 + 4 + 4 + 8 + 8];
        for v in [0i32, 1 << 16, 0, -(1 << 16), 0, 0, 0, 0, 1 << 30] {
            body.extend_from_slice(&v.to_be_bytes());
        }
        body.extend_from_slice(&(160u32 << 16).to_be_bytes());
        body.extend_from_slice(&(120u32 << 16).to_be_bytes());
        body[12..16].copy_from_slice(&7u32.to_be_bytes());
        read_tkhd(&mut track, &body, cx());
        assert_eq!(track.id, Some(7));
        assert_eq!(
            track.display_matrix,
            Some([0, 1 << 16, 0, -(1 << 16), 0, 0, 0, 0, 1 << 30])
        );
        assert_eq!((track.width, track.height), (160, 120));
    }
}
