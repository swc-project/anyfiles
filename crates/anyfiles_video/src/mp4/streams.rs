//! The streams of the movie: the container values of each track, its
//! timing, sizes, and bit rate, and the `covr` pictures.

use super::boxes::fourcc_string;
use super::fragments::{self, FragmentTrack, Sidx};
use super::metadata::Cover;
use super::movie::Movie;
use super::sample_entry::{SampleEntry, codec_config};
use super::samples::{self, Sample, Samples};
use super::track::Track;
use crate::codec::{self, Framing};
use crate::demux::StreamState;
use crate::info::{Attachment, ChromaSubsampling, FieldOrder, Rational, StreamKind};
use crate::lang;

/// `av_rescale`: `a * b / c` rounded to the nearest, halfway away from 0.
pub(super) fn rescale(a: i64, b: i64, c: i64) -> Option<i64> {
    if c == 0 {
        return None;
    }
    let (a, b, c) = (i128::from(a), i128::from(b), i128::from(c));
    let n = a * b;
    let half = c.abs() / 2;
    let q = if (n >= 0) == (c > 0) {
        (n.abs() + half) / c.abs()
    } else {
        -((n.abs() + half) / c.abs())
    };
    i64::try_from(q).ok()
}

/// `av_d2q`: the closest rational with numerator and denominator at most
/// `max`, by continued fractions.
pub(super) fn d2q(value: f64, max: i64) -> Option<Rational> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let (mut h0, mut h1, mut k0, mut k1) = (0i64, 1i64, 1i64, 0i64);
    let mut x = value;
    for _ in 0..64 {
        let a = x.floor();
        if a > max as f64 {
            break;
        }
        let a = a as i64;
        let h2 = a.checked_mul(h1).and_then(|v| v.checked_add(h0));
        let k2 = a.checked_mul(k1).and_then(|v| v.checked_add(k0));
        let (Some(h2), Some(k2)) = (h2, k2) else {
            break;
        };
        if h2 > max || k2 > max {
            break;
        }
        (h0, h1, k0, k1) = (h1, h2, k1, k2);
        let frac = x - a as f64;
        if frac.abs() < 1e-12 {
            break;
        }
        x = 1.0 / frac;
    }
    Rational::new(h1, k1)
}

/// What the builder of the streams needs.
pub(super) struct Context<'a> {
    pub(super) movie: &'a Movie,
    /// The fragment state of each track, in the order of the tracks.
    pub(super) frags: &'a [FragmentTrack],
    /// Every fragment was read.
    pub(super) all_fragments_read: bool,
    /// The segment indexes.
    pub(super) sidx: &'a [Sidx],
    /// The size of the input.
    pub(super) input_size: Option<u64>,
    /// The options ask for `scan`.
    pub(super) scan: bool,
}

/// The result of a track.
pub(super) struct Built {
    /// The stream.
    pub(super) state: StreamState,
    /// The start of the stream in seconds.
    pub(super) start: Option<f64>,
    /// The end of the stream (start + duration) in seconds.
    pub(super) end: Option<f64>,
    /// The presentation time of the first sample minus its decoding time,
    /// in the time base of the stream.
    pub(super) first_offset: i64,
    /// The first sample.
    pub(super) first: Option<Sample>,
    /// The offset after the last sample data that the tables give.
    pub(super) data_end: u64,
}

/// The samples and the bytes of a run of `count` samples of `size` bytes
/// at `offset` that are in the input. FFmpeg returns the part of a cut
/// sample as a packet.
fn present_run(input: Option<u64>, offset: u64, size: u32, count: u64) -> (u64, u64) {
    let total = u64::from(size).saturating_mul(count);
    let Some(input) = input else {
        return (count, total);
    };
    if offset >= input {
        return (0, 0);
    }
    let end = offset.saturating_add(total);
    let samples = if end <= input || size == 0 {
        count
    } else {
        (input - offset).div_ceil(u64::from(size)).min(count)
    };
    (samples, end.min(input) - offset)
}

/// The size of a PCM frame for the chunk mode of FFmpeg: uncompressed
/// audio whose `stts` has one entry of duration 1. 0 for other tracks.
pub(super) fn chunk_frame_size(track: &Track) -> u32 {
    let audio = track.kind == StreamKind::Audio;
    if audio && track.table.stts.len() == 1 && track.table.stts[0].1 == 1 {
        let size = track.entry.as_ref().map_or(0, |e| e.sample_size);
        size.max(track.table.sample_size).max(1)
    } else {
        0
    }
}

/// The table of a track has the boxes that FFmpeg needs to build an
/// index (the sanity check of `mov_read_trak`).
pub(super) fn has_index(track: &Track) -> bool {
    let t = &track.table;
    let broken = (!t.chunks.is_empty()
        && (t.stts.is_empty() || t.stsc.is_empty() || (t.sample_size == 0 && t.sample_count == 0)))
        || (t.chunks.is_empty() && t.sample_count > 0);
    !broken && !t.chunks.is_empty()
}

/// The stream kind and codec of a track after the rules of §5: `wvtt` is
/// a subtitle stream, and a chapter text track is a `bin_data` data
/// stream, as `mov_read_chapters` makes it.
pub(super) fn kind_and_codec(track: &Track, chapter: bool) -> (StreamKind, Option<&'static str>) {
    let entry = track.entry.as_ref();
    let mut kind = track.kind;
    let mut codec = entry.and_then(|e| e.codec).or(track.handler_codec);
    if entry.is_some_and(|e| &e.format == b"wvtt") {
        kind = StreamKind::Subtitle;
    }
    if chapter && kind != StreamKind::Video {
        kind = StreamKind::Data;
        codec = Some("bin_data");
    }
    (kind, codec)
}

/// Builds the stream of track `index`.
pub(super) fn build_track(cx: &Context<'_>, index: usize) -> Built {
    let movie = cx.movie;
    let track = &movie.tracks[index];
    let frag = &cx.frags[index];
    let entry = track.entry.as_ref();
    let chapter = track
        .id
        .is_some_and(|id| movie.chapter_tracks.contains(&id));
    let (kind, codec) = kind_and_codec(track, chapter);
    let mut state = StreamState::new(kind);
    let timescale = track.time_scale(movie.timescale);
    {
        let s = &mut state.stream;
        s.id = track.id.map(u64::from);
        s.codec = codec.map(str::to_owned);
        s.codec_tag = entry.map(|e| fourcc_string(e.format));
        s.time_base = Rational::new(1, i64::from(timescale));
        s.language = track
            .language
            .as_deref()
            .map(|code| lang::bibliographic(code).unwrap_or(code).to_owned());
        s.language_tag = track.extended_language.clone();
        s.title = track.name.clone();
        s.disposition = track.disposition;
        s.disposition.default = track.flags & 1 != 0;
        if chapter && kind == StreamKind::Video {
            s.disposition.attached_picture = true;
            s.disposition.timed_thumbnails = true;
        }
        s.disposition.non_diegetic = entry.is_some_and(|e| e.non_diegetic);
        s.encrypted = entry.is_some_and(|e| e.encrypted);
        s.tags = track.tags.clone();
    }

    // The samples of `moov`.
    let indexed = has_index(track);
    let chunk_size = chunk_frame_size(track);
    let table = &track.table;
    let mut index_bytes: u64 = 0;
    let mut data_end: u64 = 0;
    let mut first = None;
    let mut present = frag.present;
    let mut scan_pts = Vec::new();
    if indexed {
        first = Samples::new(table, chunk_size).next();
        let constant = if chunk_size > 0 {
            chunk_size
        } else {
            table.sample_size
        };
        if constant > 0 {
            // Every sample has the same size: count by chunk, so that a
            // huge sample count costs nothing.
            for (offset, count) in samples::chunk_runs(table, chunk_size > 0) {
                let bytes = count.saturating_mul(u64::from(constant));
                index_bytes = index_bytes.saturating_add(bytes);
                data_end = data_end.max(offset.saturating_add(bytes));
                if cx.scan {
                    let (n, b) = present_run(cx.input_size, offset, constant, count);
                    present.0 += n;
                    present.1 += b;
                }
            }
        } else {
            for sample in Samples::new(table, 0) {
                index_bytes = index_bytes.saturating_add(u64::from(sample.size));
                data_end = data_end.max(sample.offset.saturating_add(u64::from(sample.size)));
                if cx.scan {
                    let (n, b) = present_run(cx.input_size, sample.offset, sample.size, 1);
                    present.0 += n;
                    present.1 += b;
                }
            }
        }
        if cx.scan && kind == StreamKind::Video {
            scan_pts.extend(
                Samples::new(table, 0)
                    .take(fragments::MAX_SCAN_PTS)
                    .map(|s| s.dts.saturating_add(i64::from(s.cts))),
            );
        }
    }
    if first.is_none() {
        first = frag.first.first().map(|f| Sample {
            offset: f.offset,
            size: f.size,
            dts: f.dts,
            duration: f.duration,
            cts: f.cts,
        });
    }
    data_end = data_end.max(frag.data_end);
    if cx.scan {
        for &(offset, size, count) in &frag.pending {
            let (n, b) = present_run(cx.input_size, offset, size, count);
            present.0 += n;
            present.1 += b;
        }
        if kind == StreamKind::Video {
            scan_pts.extend_from_slice(&frag.pts);
        }
    }

    // The duration and the start (`mov_read_stts`, `mov_fix_index`,
    // `mov_read_trun`, `mov_read_sidx`).
    let stts_duration = table.stts_duration();
    let mut duration: Option<i64> = (track.timescale > 0).then_some(track.mdhd_duration as i64);
    if stts_duration > 0 {
        duration = duration.map(|d| d.min(stts_duration));
    }
    let stts_samples = table.stts_samples();
    // The bit rate of `mov_build_index`, before the edit list.
    let mut bitrate = None;
    if indexed && chunk_size == 0 {
        bitrate = duration.filter(|&d| d > 0).and_then(|d| {
            (i128::from(index_bytes) * 8 * i128::from(timescale) / i128::from(d))
                .try_into()
                .ok()
        });
    }
    let mut start: Option<i64> = None;
    let edits = &track.edits;
    if !edits.is_empty() && indexed && movie.stored_timescale != 0 {
        let mut total: i64 = 0;
        let mut empty: i64 = 0;
        let mut non_empty = false;
        for edit in edits {
            let mut d = rescale(
                i64::try_from(edit.duration).unwrap_or(i64::MAX),
                i64::from(timescale),
                i64::from(movie.stored_timescale),
            )
            .unwrap_or(0);
            if (d as i128) + i128::from(edit.media_time) > i128::from(i64::MAX) {
                d = 0;
            }
            total = total.saturating_add(d);
            if !non_empty && edit.media_time == -1 {
                empty = empty.saturating_add(d);
            } else {
                non_empty = true;
            }
        }
        start = Some(empty);
        duration = duration.map(|d| d.min(total.saturating_add(table.dts_shift)));
    } else if let Some(sample) = first {
        let shift = if indexed && kind != StreamKind::Video {
            -table.dts_shift
        } else {
            0
        };
        let dts = if indexed { 0 } else { sample.dts };
        start = Some(dts + i64::from(sample.cts) + shift);
    }
    if let Some(end) = frag.track_end
        && frag.samples > 0
        && duration.is_none_or(|d| d < end)
    {
        duration = Some(end);
    }
    // The last `sidx` of the track that was read: `mov_read_sidx` sets the
    // duration again for each one, and the walk stops after a `sidx` that
    // covers the file.
    if let Some(sidx) = track
        .id
        .and_then(|id| cx.sidx.iter().rfind(|s| s.track_id == id))
        && let Some(end) = rescale(
            sidx.end_time,
            i64::from(timescale),
            i64::from(sidx.timescale),
        )
    {
        duration = Some(duration.map_or(end, |d| d.max(end)));
    }

    let fragmented = movie.fragmented;
    let s = &mut state.stream;
    s.start_pts = start;
    s.duration_ts = duration;
    s.frame_count = if cx.scan {
        Some(present.0)
    } else if fragmented {
        cx.all_fragments_read.then_some(stts_samples + frag.samples)
    } else {
        Some(stts_samples)
    };
    s.size = if cx.scan {
        Some(present.1)
    } else if fragmented {
        cx.all_fragments_read
            .then_some(table.data_size + frag.bytes)
    } else {
        Some(if chunk_size > 0 {
            index_bytes
        } else {
            table.data_size
        })
    };
    if !movie.trex.is_empty() {
        bitrate = duration.filter(|&d| d > 0).and_then(|d| {
            rescale(
                i64::try_from(table.data_size + frag.bytes).unwrap_or(i64::MAX),
                i64::from(timescale) * 8,
                d,
            )
            .and_then(|b| u64::try_from(b).ok())
        });
    }
    if bitrate.is_none() && table.data_size == 0 && frag.bytes == 0 {
        bitrate = entry
            .and_then(|e| e.esds_bitrate.filter(|&b| b > 0).or(e.btrt_bitrate))
            .map(u64::from);
    }
    if bitrate.is_none() && chunk_size > 0 {
        bitrate = entry
            .filter(|e| e.codec.is_some_and(|c| c.starts_with("pcm_")))
            .map(|e| {
                u64::from(e.sample_rate)
                    * u64::from(e.channels)
                    * u64::from(e.bits_per_coded_sample)
            });
    }
    s.bitrate = bitrate;

    let end = match (start, duration) {
        (Some(start), Some(duration)) if duration > 0 => {
            Some((start as f64 + duration as f64) / f64::from(timescale))
        }
        (None, Some(duration)) if duration > 0 => Some(duration as f64 / f64::from(timescale)),
        _ => None,
    };

    // The frame rates.
    if kind == StreamKind::Video && !s.disposition.attached_picture {
        let durations = &frag.durations;
        state.timing.demuxer_frame_rate = durations.average_rate(timescale);
        state.timing.demuxer_base_rate = durations.base_rate(timescale);
        let mut count = u64::from(table.sample_count);
        if table.sample_size > 0
            && let Some(size) = cx.input_size
        {
            count = count.min(size / u64::from(table.sample_size));
        }
        state.timing.container_vfr = durations.variable_frame_rate(timescale, count + frag.samples);
        if cx.scan {
            state.timing.scan_pts = crate::timing::ScanPts::from_pts(&mut scan_pts);
        }
    }

    if let Some(entry) = entry {
        apply_entry(&mut state, track, entry, codec);
    }
    Built {
        state,
        start: start.map(|s| s as f64 / f64::from(timescale)),
        end,
        first_offset: start.zip(first).map_or(0, |(s, f)| s - f.dts),
        first,
        data_end,
    }
}

/// Sets the container values of the sample description and calls the
/// codec configuration.
fn apply_entry(state: &mut StreamState, track: &Track, entry: &SampleEntry, codec: Option<&str>) {
    let s = &mut state.stream;
    if let Some(video) = s.video_mut() {
        if entry.width > 0 && entry.height > 0 {
            video.width = Some(entry.width);
            video.height = Some(entry.height);
        }
        // The sample aspect ratio: the `tkhd` matrix scale, then `pasp`,
        // then the `tkhd` size (`mov_read_tkhd`, `mov_read_trak`).
        let mut sar = None;
        if let Some(m) = track.display_matrix
            && track.raw_size.0 != 0
            && track.raw_size.1 != 0
        {
            let d0 = f64::from(m[0]).hypot(f64::from(m[3]));
            let d1 = f64::from(m[1]).hypot(f64::from(m[4]));
            let limit = f64::from(1u32 << 24);
            if d0 > 1.0 && d1 > 1.0 && d0 < limit && d1 < limit && (d0 / d1 - 1.0).abs() > 0.01 {
                sar = d2q(d0 / d1, i64::from(i32::MAX));
            }
        }
        if entry.sample_aspect_ratio.is_some() {
            sar = entry.sample_aspect_ratio;
        }
        if sar.is_none()
            && entry.width > 0
            && entry.height > 0
            && track.width > 0
            && track.height > 0
            && (entry.width != track.width || entry.height != track.height)
        {
            sar = d2q(
                f64::from(entry.height) * f64::from(track.width)
                    / (f64::from(entry.width) * f64::from(track.height)),
                i64::from(i32::MAX),
            );
        }
        video.sample_aspect_ratio = sar;
        if let Some(m) = track.display_matrix {
            let (rotation, mirrored) = rotation(&m);
            video.rotation = rotation;
            video.mirrored = mirrored;
        }
        if let Some(color) = entry.color {
            video.color_primaries = color.primaries;
            video.color_transfer = color.transfer;
            video.color_space = color.matrix;
            video.color_range = color.range;
        }
        if let Some(order) = entry.field_order {
            video.field_order = Some(order);
            video.interlaced = Some(order != FieldOrder::Progressive);
        }
        video.mastering_display = entry.mastering_display;
        video.content_light_level = entry.content_light_level;
        video.stereo3d = entry.stereo3d.clone();
        video.spherical = entry.spherical.clone();
        if matches!(codec, Some("h263" | "h261" | "flv1")) {
            video.bit_depth = Some(8);
            video.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
        }
    }
    if let Some(audio) = s.audio_mut() {
        if entry.sample_rate > 0 {
            audio.sample_rate = Some(entry.sample_rate);
        }
        match &entry.channel_layout {
            Some((channels, name)) if *channels > 0 => {
                audio.channels = Some(*channels);
                audio.channel_layout = name.clone();
            }
            _ if entry.channels > 0 => {
                audio.channels = Some(entry.channels);
                audio.channel_layout = codec::audio::default_channel_layout(entry.channels);
            }
            _ => {}
        }
    }
    let (config, nal_length) = codec_config(entry);
    let c = &mut state.codec;
    c.config = config;
    if let Some(n) = nal_length {
        c.framing = Framing::LengthPrefixed(n);
    }
    c.sample_entry = Some(entry.original);
    c.dolby_vision_config = entry.dolby_vision.clone();
    c.audio.object_type_indication = entry.object_type;
    codec::apply_config(&mut state.stream, &mut state.codec);
}

/// The rotation, clockwise in degrees (0, 90, 180, or 270), and the
/// mirroring of a display matrix (`av_display_rotation_get`).
pub(super) fn rotation(m: &[i32; 9]) -> (u16, bool) {
    let conv = |v: i32| f64::from(v) / 65536.0;
    let scale0 = conv(m[0]).hypot(conv(m[3]));
    let scale1 = conv(m[1]).hypot(conv(m[4]));
    let mirrored = i64::from(m[0]) * i64::from(m[4]) - i64::from(m[1]) * i64::from(m[3]) < 0;
    if scale0 == 0.0 || scale1 == 0.0 {
        return (0, mirrored);
    }
    let degrees = (conv(m[1]) / scale1)
        .atan2(conv(m[0]) / scale0)
        .to_degrees();
    let quarter = (degrees / 90.0).round() as i64;
    (quarter.rem_euclid(4) as u16 * 90, mirrored)
}

/// Builds the stream of a `covr` picture (`ff_add_attached_pic`).
pub(super) fn build_cover(cover: &Cover) -> StreamState {
    let mut state = StreamState::new(StreamKind::Video);
    let s = &mut state.stream;
    s.codec = Some(cover.codec.to_owned());
    s.time_base = Rational::new(1, 90000);
    s.disposition.attached_picture = true;
    let mime_type = match cover.codec {
        "png" => "image/png",
        "bmp" => "image/bmp",
        _ => "image/jpeg",
    };
    s.attachment = Some(Attachment {
        file_name: None,
        mime_type: mime_type.to_owned(),
        description: None,
        size: cover.size,
        data: cover.data.clone(),
    });
    if let Some(video) = s.video_mut() {
        video.width = cover.width;
        video.height = cover.height;
        video.pixel_format = cover.pixel_format.map(str::to_owned);
    }
    state.timing.demuxer_base_rate = Rational::new(90000, 1);
    state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescales() {
        assert_eq!(rescale(1000, 12800, 1000), Some(12800));
        assert_eq!(rescale(1, 3, 2), Some(2));
        assert_eq!(rescale(-1, 3, 2), Some(-2));
        assert_eq!(rescale(1, 1, 0), None);
        assert_eq!(d2q(4.0 / 3.0, 1 << 30), Rational::new(4, 3));
        assert_eq!(d2q(1.5, 100), Rational::new(3, 2));
    }

    #[test]
    fn rotates() {
        let one = 1 << 16;
        assert_eq!(
            rotation(&[0, one, 0, -one, 0, 0, 0, 0, 1 << 30]),
            (90, false)
        );
        assert_eq!(
            rotation(&[0, -one, 0, one, 0, 0, 0, 0, 1 << 30]),
            (270, false)
        );
        assert_eq!(
            rotation(&[-one, 0, 0, 0, -one, 0, 0, 0, 1 << 30]),
            (180, false)
        );
        assert_eq!(
            rotation(&[-one, 0, 0, 0, one, 0, 0, 0, 1 << 30]),
            (180, true)
        );
    }
}
