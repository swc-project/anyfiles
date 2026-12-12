//! MPEG-4 audio files (`.m4a`): the sound track of the `moov` box and the
//! iTunes-style metadata in its `ilst` box.

mod fragments;
mod metadata;
mod sample_entry;
#[cfg(test)]
mod tests;

use crate::info::{Codec, Context, Stream};
use crate::input::{Reader, Result};

use self::fragments::{FragmentTotals, fragment_totals, trex_defaults};
use self::metadata::read_metadata;
use self::sample_entry::{SampleEntry, sample_entry};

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
        read_metadata(cx, &moov)?;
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
