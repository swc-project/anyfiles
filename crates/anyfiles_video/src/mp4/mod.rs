//! The ISO BMFF demuxer: MP4, M4A, MOV (with or without `ftyp`), 3GP,
//! fragmented MP4, and init segments, after the MOV demuxer of FFmpeg 7.0
//! (`libavformat/mov.c`).
//!
//! - [`boxes`]: box headers and the walk over child boxes.
//! - [`movie`], [`track`], [`sample_entry`]: the `moov` box.
//! - [`metadata`]: `udta`, `meta`, `ilst`, `chpl`, and `covr`.
//! - [`fragments`]: `moof`, `sidx`, and `mfra`.
//! - [`samples`]: the samples of the sample tables.
//! - [`streams`]: the streams and their timing.
//! - [`extras`]: the timecode and the chapter titles.
//! - [`codec_tags`]: the FFmpeg codec tag tables.

mod boxes;
mod codec_tags;
mod extras;
mod fragments;
mod metadata;
mod movie;
mod sample_entry;
mod samples;
mod streams;
mod track;

use self::boxes::{FourCc, Header, c_string, read_header};
use self::extras::PendingChapter;
use self::fragments::{FragmentTrack, KEPT_SAMPLES, Sidx};
use self::metadata::{MAX_ENTRIES, Metadata};
use self::movie::Movie;
use self::samples::{Sample, Samples};
use crate::demux::{Demuxed, Probe, StreamState};
use crate::info::{Chapter, ContainerDetails, Mp4Details, Rational, StreamKind};
use crate::input::{self, Input};
use crate::source::SourceKind;
use crate::tags::{Tags, decode_text};
use crate::timing::{self, Mp4Durations, PacketTime, WindowState};
use crate::{ReadVideoInfoOptions, VideoError, VideoFormat};

/// The brands of HEIF and AVIF still images and image collections.
const IMAGE_BRANDS: [FourCc; 13] = [
    *b"heic", *b"heix", *b"heim", *b"heis", *b"hevc", *b"hevx", *b"mif1", *b"mif2", *b"msf1",
    *b"avif", *b"avis", *b"miaf", *b"avci",
];

/// The tail of the file that the backward search for the last `moof` box
/// reads.
const TAIL_SEARCH: u64 = 4 << 20;

/// The largest sample that the first-packet step reads.
const MAX_SAMPLE_READ: u64 = 16 << 20;

/// The largest chapter sample that is read.
const MAX_CHAPTER_READ: u64 = 64 << 10;

/// The `ftyp` box.
#[derive(Clone, Debug)]
struct Ftyp {
    major: FourCc,
    minor: u32,
    compatible: Vec<u8>,
}

impl Ftyp {
    fn brands(&self) -> impl Iterator<Item = FourCc> + '_ {
        std::iter::once(self.major).chain(self.compatible.as_chunks::<4>().0.iter().copied())
    }
}

/// Where the walk over the top-level boxes stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// At the first `mdat` box after the `moov` box, before its data.
    AtMdat,
    /// At the end of the file.
    Never,
}

/// The state of the walk over the top-level boxes.
struct Walk {
    offset: u64,
    ftyp: Option<Ftyp>,
    md: Metadata,
    movie: Option<Movie>,
    moov_offset: Option<u64>,
    first_mdat: Option<u64>,
    frags: Vec<FragmentTrack>,
    pending: Vec<(u64, Vec<u8>)>,
    moofs: u64,
    sidx: Vec<Sidx>,
    complete: bool,
    has_meta: bool,
    ended: bool,
    truncated: bool,
    scan: bool,
    max_header: u64,
    /// The format that the sniffing of the leading bytes found. The
    /// errors before the `ftyp` box is read use it.
    sniffed: VideoFormat,
}

impl Walk {
    fn new(options: &ReadVideoInfoOptions, sniffed: VideoFormat) -> Self {
        Self {
            offset: 0,
            ftyp: None,
            md: Metadata {
                attachment_data: options.attachment_data,
                ..Metadata::default()
            },
            movie: None,
            moov_offset: None,
            first_mdat: None,
            frags: Vec::new(),
            pending: Vec::new(),
            moofs: 0,
            sidx: Vec::new(),
            complete: false,
            has_meta: false,
            ended: false,
            truncated: false,
            scan: options.scan,
            max_header: options.max_header_bytes,
            sniffed,
        }
    }

    /// The format of the file from its brand. Before the `ftyp` box is
    /// read, and for a file without `ftyp`, the format of the sniffing.
    fn format(&self) -> VideoFormat {
        match &self.ftyp {
            None => self.sniffed,
            Some(ftyp) if &ftyp.major == b"qt  " => VideoFormat::Mov,
            Some(ftyp) if ftyp.major.starts_with(b"3gp") || ftyp.major.starts_with(b"3g2") => {
                VideoFormat::ThreeGp
            }
            Some(_) => VideoFormat::Mp4,
        }
    }

    /// Reads the body of a box into memory, up to `max_header_bytes`.
    fn read_body(&self, input: &mut Input<'_>, h: &Header) -> input::Result<Vec<u8>> {
        let start = h.body_offset();
        let len = match (h.size, input.size()) {
            (Some(size), _) => size - h.header,
            (None, Some(total)) => total.saturating_sub(start),
            (None, None) => self.max_header.saturating_add(1),
        };
        if len > self.max_header {
            return Err(limit(
                self.format(),
                "a box is larger than max_header_bytes",
            ));
        }
        let data = input.read(start, len)?;
        input.tick(data.len() as u64)?;
        Ok(data)
    }

    /// Walks the top-level boxes from `self.offset`.
    fn run(&mut self, input: &mut Input<'_>, stop: Stop) -> input::Result<()> {
        loop {
            input.tick(16)?;
            let Some(h) = read_header(input, self.offset)? else {
                self.ended = true;
                return Ok(());
            };
            if let (Some(end), Some(size)) = (h.end(), input.size())
                && end > size
            {
                self.truncated = true;
            }
            match &h.kind {
                b"ftyp" => {
                    if self.ftyp.is_none() && self.movie.is_none() {
                        let body = self.read_body(input, &h)?;
                        self.read_ftyp(&body);
                    }
                }
                b"moov" => {
                    if self.movie.is_none() {
                        let body = self.read_body(input, &h)?;
                        self.read_moov(&body, input.size())?;
                        self.moov_offset = Some(h.offset);
                    }
                }
                b"mdat" => {
                    if self.first_mdat.is_none() {
                        self.first_mdat = Some(h.offset);
                    }
                    if stop == Stop::AtMdat && self.movie.is_some() {
                        // Go on after the box later: the reads of the
                        // samples in it can move a forward-only input
                        // past its header.
                        match h.end() {
                            Some(end) if end > h.offset => self.offset = end,
                            _ => self.ended = true,
                        }
                        return Ok(());
                    }
                }
                b"moof" => {
                    let body = self.read_body(input, &h)?;
                    self.add_moof(h.offset, body, input.size());
                }
                b"sidx" => {
                    let body = self.read_body(input, &h)?;
                    let end = h.end().unwrap_or(u64::MAX);
                    self.add_sidx(input, &body, end)?;
                }
                b"udta" => {
                    let body = self.read_body(input, &h)?;
                    metadata::read_udta(&mut self.md, &body);
                }
                b"meta" => {
                    self.has_meta = true;
                    let body = self.read_body(input, &h)?;
                    metadata::read_meta(&mut self.md, &body, false);
                }
                _ => {}
            }
            if self.md.over_limit {
                return Err(limit(self.format(), "more than 1024 tags or pictures"));
            }
            match h.end() {
                Some(end) if end > h.offset => self.offset = end,
                _ => {
                    self.ended = true;
                    return Ok(());
                }
            }
        }
    }

    /// Reads the `ftyp` box (`mov_read_ftyp`).
    fn read_ftyp(&mut self, body: &[u8]) {
        let mut r = input::Reader::new(body);
        let (Some(major), Some(minor)) = (r.array::<4>(), r.u32_be()) else {
            return;
        };
        let compatible = r.rest().to_vec();
        self.md.isom = &major != b"qt  ";
        let tags = &mut self.md.tags;
        tags.insert("major_brand", decode_text(c_string(&major)));
        tags.insert("minor_version", minor.to_string());
        tags.insert("compatible_brands", decode_text(c_string(&compatible)));
        self.ftyp = Some(Ftyp {
            major,
            minor,
            compatible,
        });
    }

    /// Reads the `moov` box and starts the fragment state of each track.
    fn read_moov(&mut self, body: &[u8], size: Option<u64>) -> input::Result<()> {
        let qt_compatible = self
            .ftyp
            .as_ref()
            .is_some_and(|f| c_string(&f.compatible).windows(4).any(|w| w == b"qt  "));
        let movie = movie::read_moov(body, &mut self.md, qt_compatible)
            .map_err(|message| limit(self.format(), message))?;
        self.frags = movie
            .tracks
            .iter()
            .map(|t| {
                let mut durations = Mp4Durations::default();
                if t.kind == StreamKind::Video {
                    durations.set_stts(&t.table.stts);
                    durations.set_ctts(&t.table.ctts);
                }
                let end = t.table.stts_duration();
                FragmentTrack::new(t.id.unwrap_or(0), durations, (end != 0).then_some(end))
            })
            .collect();
        self.movie = Some(movie);
        for (offset, body) in std::mem::take(&mut self.pending) {
            self.add_moof(offset, body, size);
        }
        Ok(())
    }

    /// Reads a `moof` box.
    fn add_moof(&mut self, offset: u64, body: Vec<u8>, size: Option<u64>) {
        let Some(movie) = &self.movie else {
            if self.pending.len() < MAX_ENTRIES {
                self.pending.push((offset, body));
            }
            return;
        };
        let scan = fragments::Scan {
            enabled: self.scan,
            size,
        };
        fragments::read_moof(&body, offset, &movie.trex, &mut self.frags, scan);
        self.moofs += 1;
    }

    /// Reads a `sidx` box and checks whether it covers the file
    /// (`mov_read_sidx`).
    fn add_sidx(&mut self, input: &mut Input<'_>, body: &[u8], end: u64) -> input::Result<()> {
        let Some(sidx) = fragments::read_sidx(body, end) else {
            return Ok(());
        };
        let known = self
            .movie
            .as_ref()
            .is_some_and(|m| m.tracks.iter().any(|t| t.id == Some(sidx.track_id)));
        if !known || self.sidx.len() >= MAX_ENTRIES {
            return Ok(());
        }
        self.sidx.push(sidx);
        if sidx.hierarchical {
            return Ok(());
        }
        if let Some(size) = input.size() {
            let covers = sidx.end_offset == size
                || mfra_size(input, size)?.is_some_and(|mfra| sidx.end_offset == size - mfra);
            if covers {
                self.complete = true;
            }
        }
        Ok(())
    }
}

/// The size of the `mfra` box at the end of the file, from the `mfro` box
/// in the last 4 bytes.
fn mfra_size(input: &mut Input<'_>, size: u64) -> input::Result<Option<u64>> {
    if size < 4 || !can_read_range(input, size - 4, 4) {
        return Ok(None);
    }
    let bytes = input.peek(size - 4, 4)?;
    let mfra = input::Reader::new(bytes).u32_be().map(u64::from);
    Ok(mfra.filter(|&m| m >= 8 && m <= size))
}

/// Returns `true` when every byte of the range can be read. Only a
/// forward-only input can return `false`. Its blocks have at least 4096
/// bytes, so a check every 4096 bytes sees each block.
fn can_read_range(input: &Input<'_>, offset: u64, len: u64) -> bool {
    if input.kind() != SourceKind::Forward {
        return true;
    }
    let end = offset.saturating_add(len.max(1) - 1);
    let mut pos = offset;
    loop {
        if !input.can_read(pos) {
            return false;
        }
        if pos >= end {
            return true;
        }
        pos = pos.saturating_add(4096).min(end);
    }
}

/// A limit error.
fn limit(format: VideoFormat, message: &str) -> input::Failure {
    VideoError::limit(format, message).into()
}

/// The error for a file without a `moov` box: not a movie (for example a
/// HEIF image), or a movie whose `moov` box is missing.
fn no_moov(walk: &Walk, prefix: &[u8]) -> input::Failure {
    let image = walk
        .ftyp
        .as_ref()
        .is_some_and(|f| f.brands().any(|b| IMAGE_BRANDS.contains(&b)))
        || walk.has_meta;
    let movie_like = walk.first_mdat.is_some() || walk.moofs > 0 || !walk.pending.is_empty();
    let detected = anyfiles::detect(prefix);
    let video = matches!(detected, Some(anyfiles::Format::Video(_)));
    if (image && !movie_like) || (!movie_like && !video) {
        let detected = detected.filter(|d| !matches!(d, anyfiles::Format::Video(_)));
        return VideoError::UnsupportedFormat {
            format: None,
            detected,
        }
        .into();
    }
    VideoError::decode(walk.format(), "moov box not found").into()
}

/// A read of sample data.
#[derive(Clone, Copy, Debug)]
enum Purpose {
    /// The first sample of track `n`.
    First(usize),
    /// The first sample of the `tmcd` track `n`.
    Timecode(usize),
    /// Sample `i` of the chapter track `n`.
    Chapter(usize, usize),
}

/// The sample data that the demuxer reads.
struct Fetched {
    purpose: Purpose,
    sample: Sample,
    data: Vec<u8>,
}

/// The first sample of track `index`: from `moov`, else from the first
/// fragment.
fn first_sample(walk: &Walk, movie: &Movie, index: usize) -> Option<Sample> {
    let track = movie.tracks.get(index)?;
    if streams::has_index(track) {
        return Samples::new(&track.table, streams::chunk_frame_size(track)).next();
    }
    walk.frags.get(index)?.first.first().map(|f| Sample {
        offset: f.offset,
        size: f.size,
        dts: f.dts,
        duration: f.duration,
        cts: f.cts,
    })
}

/// Reads the sample data that the first-packet step, the timecode, and the
/// chapter titles need, in file order, so that a forward-only input works.
/// The first samples share one budget of `probe_size` bytes, as the
/// first-packet step counts them (`avformat_find_stream_info` stops at
/// `probesize` bytes for all streams together).
fn prefetch(
    input: &mut Input<'_>,
    walk: &Walk,
    options: &ReadVideoInfoOptions,
) -> input::Result<Vec<Fetched>> {
    let Some(movie) = &walk.movie else {
        return Ok(Vec::new());
    };
    let mut plan: Vec<(Purpose, Sample, u64)> = Vec::new();
    for (index, track) in movie.tracks.iter().enumerate() {
        let chapter = track
            .id
            .is_some_and(|id| movie.chapter_tracks.contains(&id));
        let (kind, _) = streams::kind_and_codec(track, chapter);
        let is_tmcd = track.entry.as_ref().is_some_and(|e| &e.format == b"tmcd");
        // The data of an encrypted stream says nothing to the codec
        // parsers.
        let encrypted = track.entry.as_ref().is_some_and(|e| e.encrypted);
        if options.first_packets
            && matches!(kind, StreamKind::Video | StreamKind::Audio)
            && !chapter
            && !encrypted
            && let Some(sample) = first_sample(walk, movie, index)
        {
            let len = u64::from(sample.size).min(MAX_SAMPLE_READ);
            plan.push((Purpose::First(index), sample, len));
        }
        if options.first_packets
            && is_tmcd
            && let Some(sample) = first_sample(walk, movie, index)
        {
            plan.push((Purpose::Timecode(index), sample, 4));
        }
        if options.chapters && chapter && kind != StreamKind::Video && streams::has_index(track) {
            for (i, sample) in Samples::new(&track.table, 0).enumerate() {
                if i >= MAX_ENTRIES {
                    return Err(limit(walk.format(), "more than 1024 chapters"));
                }
                let len = u64::from(sample.size).min(MAX_CHAPTER_READ);
                plan.push((Purpose::Chapter(index, i), sample, len));
            }
        }
    }
    plan.sort_by_key(|(_, sample, _)| sample.offset);
    let mut budget = options.probe_size;
    let mut fetched = Vec::with_capacity(plan.len());
    for (purpose, sample, mut len) in plan {
        let first = matches!(purpose, Purpose::First(_));
        if first {
            // The step stops when the budget is spent: the later first
            // samples are not read.
            len = len.min(budget);
        }
        if len == 0 || !can_read_range(input, sample.offset, len) {
            continue;
        }
        if let Some(size) = input.size()
            && sample.offset >= size
        {
            continue;
        }
        let data = input.read(sample.offset, len)?;
        input.tick(data.len() as u64)?;
        if first {
            budget = budget.saturating_sub(data.len() as u64);
        }
        fetched.push(Fetched {
            purpose,
            sample,
            data,
        });
    }
    Ok(fetched)
}

/// The `repeat_pict` that the FFmpeg parser gives for a progressive frame
/// of the codecs that the MOV demuxer parses, or `None` without a parser.
fn repeat_pict(codec: Option<&str>) -> Option<i32> {
    match codec? {
        "h264" | "mpeg1video" | "vc1" => Some(1),
        "vp8" | "vp9" | "av1" | "evc" => Some(0),
        _ => None,
    }
}

/// The packet time of a sample.
fn packet_time(sample: &Sample, codec: Option<&str>) -> PacketTime {
    PacketTime {
        dts: Some(sample.dts),
        pts: Some(sample.dts.saturating_add(i64::from(sample.cts))),
        duration: Some(i64::from(sample.duration)),
        repeat_pict: repeat_pict(codec),
        size: sample.size,
    }
}

/// The track ID and the decoding time after the last sample of each track
/// of a fragment.
type TrackEnds = Vec<(u32, i64)>;

/// The end of each track in the last fragment, from the `mfra` box, else
/// from a backward search for the last `moof` box: the track ID and the
/// decoding time after its last sample. Also tells whether the result is
/// exact.
fn last_fragment_end(
    input: &mut Input<'_>,
    movie: &Movie,
    size: u64,
    max_header: u64,
) -> input::Result<Option<(TrackEnds, bool)>> {
    // mfra.
    if let Some(mfra) = mfra_size(input, size)? {
        let start = size - mfra;
        if can_read_range(input, start, mfra)
            && let Some(h) = read_header(input, start)?
            && &h.kind == b"mfra"
            && h.size == Some(mfra)
            && mfra <= max_header
        {
            let body = input.read(h.body_offset(), mfra - h.header)?;
            let mut ends = Vec::new();
            let mut last = fragments::read_mfra(&body);
            last.truncate(MAX_ENTRIES);
            for (track_id, time, offset) in last {
                if !can_read_range(input, offset, 16) {
                    continue;
                }
                let Some(h) = read_header(input, offset)? else {
                    continue;
                };
                let Some(len) = h.size.map(|s| s - h.header) else {
                    continue;
                };
                if &h.kind != b"moof"
                    || len > max_header
                    || !can_read_range(input, h.body_offset(), len)
                {
                    continue;
                }
                let body = input.read(h.body_offset(), len)?;
                ends.extend(
                    fragments::moof_ends(&body, &movie.trex, Some((track_id, time)))
                        .into_iter()
                        .filter(|(id, _)| *id == track_id),
                );
            }
            if !ends.is_empty() {
                return Ok(Some((ends, true)));
            }
        }
    }
    // The backward search in the last 4 MiB.
    let tail = size.min(TAIL_SEARCH);
    let start = size - tail;
    if !can_read_range(input, start, tail) {
        return Ok(None);
    }
    let data = input.read(start, tail)?;
    input.tick(data.len() as u64)?;
    let mut pos = data.len();
    while pos >= 8 {
        pos -= 1;
        if data.get(pos..pos + 4) != Some(b"moof") || pos < 4 {
            continue;
        }
        let box_start = pos - 4;
        let Some(len) = input::Reader::new(&data[box_start..]).u32_be() else {
            continue;
        };
        let offset = start + box_start as u64;
        let len = u64::from(len);
        if len < 16
            || offset + len > size
            || data.get(pos + 8..pos + 12) != Some(b"mfhd")
            || len > max_header
        {
            continue;
        }
        let body = input.read(offset + 8, len - 8)?;
        let ends = fragments::moof_ends(&body, &movie.trex, None);
        if !ends.is_empty() {
            return Ok(Some((ends, false)));
        }
    }
    Ok(None)
}

/// Reads the info of an ISO BMFF file.
pub(crate) fn demux(
    input: &mut Input<'_>,
    format: VideoFormat,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let prefix = input.peek(0, 4096)?.to_vec();
    let mut walk = Walk::new(options, format);
    walk.run(input, Stop::AtMdat)?;
    let Some(fragmented) = walk.movie.as_ref().map(|m| m.fragmented) else {
        return Err(no_moov(&walk, &prefix));
    };
    let format = walk.format();
    let local = input.kind() == SourceKind::Local;
    let read_all = if fragmented {
        options.scan || (local && !walk.complete)
    } else {
        local
    };
    let fetched = prefetch(input, &walk, options)?;
    if !walk.ended && read_all {
        walk.run(input, Stop::Never)?;
    }
    let all_fragments_read = !fragmented || walk.ended;
    let size = match input.size() {
        Some(size) => size,
        None => input.find_size()?,
    };
    let Walk {
        ftyp,
        md,
        movie,
        moov_offset,
        first_mdat,
        frags,
        sidx,
        truncated,
        complete,
        ..
    } = walk;
    let Some(movie) = movie else {
        return Err(VideoError::decode(format, "moov box not found").into());
    };

    // The streams of the tracks.
    let cx = streams::Context {
        movie: &movie,
        frags: &frags,
        all_fragments_read,
        sidx: &sidx,
        input_size: Some(size),
        scan: options.scan,
    };
    let mut built: Vec<streams::Built> = (0..movie.tracks.len())
        .map(|index| streams::build_track(&cx, index))
        .collect();
    let truncated = truncated || built.iter().any(|b| b.data_end > size);

    // The duration of the file: as `update_stream_timings` of FFmpeg, the
    // largest end minus the smallest start of the streams.
    let start_time = built
        .iter()
        .filter_map(|b| b.start)
        .fold(None, |min: Option<f64>, v| {
            Some(min.map_or(v, |m| m.min(v)))
        });
    let span = |ends: &mut dyn Iterator<Item = f64>| {
        ends.fold(None, |max: Option<f64>, v| {
            Some(max.map_or(v, |m| m.max(v)))
        })
        .map(|end| end - start_time.unwrap_or(0.0))
        .filter(|&d| d > 0.0)
    };
    let mut duration_exact = true;
    let duration = if fragmented {
        if let Some(d) = movie.fragment_duration.filter(|&d| d > 0) {
            Some(d as f64 / f64::from(movie.timescale))
        } else if all_fragments_read
            || complete
            || (!sidx.is_empty() && input.kind() == SourceKind::Forward)
        {
            // A `sidx` that covers the file gives the duration. A seekable
            // input without one goes on to the last fragment, as FFmpeg
            // reads every fragment of a seekable input then; a forward-only
            // input keeps the `sidx` of the fragments that were read, as
            // FFmpeg on a pipe.
            span(&mut built.iter().filter_map(|b| b.end))
        } else {
            let ends = last_fragment_end(input, &movie, size, options.max_header_bytes)?;
            match ends {
                Some((ends, exact)) => {
                    duration_exact = exact;
                    span(&mut ends.iter().filter_map(|&(id, end)| {
                        let index = movie.tracks.iter().position(|t| t.id == Some(id))?;
                        let track = &movie.tracks[index];
                        let end = end.saturating_add(built[index].first_offset);
                        Some(end as f64 / f64::from(track.time_scale(movie.timescale)))
                    }))
                }
                None => None,
            }
        }
    } else if movie.duration > 0 {
        Some(movie.duration as f64 / f64::from(movie.timescale))
    } else {
        span(&mut built.iter().filter_map(|b| b.end))
    };
    if options.scan {
        duration_exact = true;
    }

    // The streams in FFmpeg order: the tracks, with each `covr` picture
    // after the tracks that come before it in the file.
    let mut order: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let mut covers = md.covers.iter().enumerate().peekable();
    for index in 0..built.len() {
        order.push((Some(index), None));
        while let Some((c, _)) = covers.next_if(|(_, cover)| cover.position <= index + 1) {
            order.push((None, Some(c)));
        }
    }
    for (c, _) in covers {
        order.push((None, Some(c)));
    }
    let mut states: Vec<StreamState> = Vec::with_capacity(order.len());
    let mut track_of_stream: Vec<Option<usize>> = Vec::with_capacity(order.len());
    let mut firsts: Vec<Option<Sample>> = Vec::with_capacity(order.len());
    for (track, cover) in &order {
        if let Some(index) = track {
            let b = &mut built[*index];
            let state = std::mem::replace(&mut b.state, StreamState::new(StreamKind::Data));
            states.push(state);
            track_of_stream.push(Some(*index));
            firsts.push(b.first);
        } else if let Some(c) = cover {
            let mut state = streams::build_cover(&md.covers[*c]);
            let s = &mut state.stream;
            s.start_pts = Some((start_time.unwrap_or(0.0) * 90000.0).round() as i64);
            s.duration_ts = duration.map(|d| (d * 90000.0).round() as i64);
            states.push(state);
            track_of_stream.push(None);
            firsts.push(None);
        }
    }
    let stream_of_track = |index: usize| track_of_stream.iter().position(|t| *t == Some(index));

    // The first packets.
    let mut probe = Probe::new(format, options, &states);
    let mut fed = vec![false; states.len()];
    let mut timecodes: Vec<(usize, String)> = Vec::new();
    let mut chapter_texts: Vec<(usize, usize, Option<String>)> = Vec::new();
    for f in &fetched {
        match f.purpose {
            Purpose::First(track) => {
                let Some(i) = stream_of_track(track) else {
                    continue;
                };
                if probe.done() || !probe.wants(i) {
                    continue;
                }
                let codec = states[i].stream.codec.clone();
                fed[i] = probe.wants_timing(i);
                probe.count(f.data.len() as u64);
                probe.feed(
                    &mut states,
                    i,
                    &f.data,
                    packet_time(&f.sample, codec.as_deref()),
                );
            }
            Purpose::Timecode(track) => {
                if let Some(entry) = movie.tracks[track].entry.as_ref().and_then(|e| e.timecode)
                    && let Some(text) = extras::timecode(&entry, &f.data)
                {
                    timecodes.push((track, text));
                }
            }
            Purpose::Chapter(track, i) => {
                chapter_texts.push((
                    track,
                    i,
                    extras::chapter_title(&f.data, f.sample.size as usize),
                ));
            }
        }
    }
    // The analysis window of the video streams from the sample tables.
    if options.first_packets {
        for (i, state) in states.iter_mut().enumerate() {
            let Some(track_index) = track_of_stream[i] else {
                continue;
            };
            if state.stream.kind() != StreamKind::Video
                || state.stream.disposition.attached_picture
                || !timing::needs_window(&state.timing)
            {
                continue;
            }
            let track = &movie.tracks[track_index];
            let codec = state.stream.codec.clone();
            let samples: Vec<Sample> = if streams::has_index(track) {
                Samples::new(&track.table, 0).take(KEPT_SAMPLES).collect()
            } else {
                frags[track_index]
                    .first
                    .iter()
                    .map(|f| Sample {
                        offset: f.offset,
                        size: f.size,
                        dts: f.dts,
                        duration: f.duration,
                        cts: f.cts,
                    })
                    .collect()
            };
            let skip = usize::from(fed[i]);
            for sample in samples.iter().skip(skip) {
                let time = packet_time(sample, codec.as_deref());
                let result = timing::push_packet(
                    format,
                    &state.stream,
                    &state.codec,
                    &mut state.timing,
                    time,
                    false,
                );
                if result != WindowState::Open {
                    break;
                }
            }
            let _ = firsts.get(i);
        }
    }

    // The timecode (`mov_read_timecode_track`, `export_orphan_timecode`).
    for (track, text) in &timecodes {
        if let Some(i) = stream_of_track(*track) {
            states[i].stream.tags.set("timecode", text.clone());
        }
    }
    for i in 0..states.len() {
        let Some(track) = track_of_stream[i] else {
            continue;
        };
        let Some(reference) = movie.tracks[track].timecode_track.filter(|&r| r > 0) else {
            continue;
        };
        let target = (0..states.len())
            .find(|&j| track_of_stream[j].is_some_and(|t| movie.tracks[t].id == Some(reference)));
        if let Some(j) = target.filter(|&j| j != i)
            && let Some(text) = states[j].stream.tags.get("timecode").map(str::to_owned)
        {
            states[i].stream.tags.set("timecode", text);
        }
    }
    let mut tags = md.tags.clone();
    for (i, state) in states.iter().enumerate() {
        if state.stream.codec_tag.as_deref() != Some("tmcd") {
            continue;
        }
        let referenced = states.iter().zip(&track_of_stream).any(|(s, t)| {
            s.stream.kind() == StreamKind::Video
                && t.and_then(|t| movie.tracks[t].timecode_track) == Some(i as u32 + 1)
        });
        if !referenced && let Some(text) = state.stream.tags.get("timecode") {
            tags.set("timecode", text.to_owned());
            break;
        }
    }
    let timecode = timecodes
        .iter()
        .filter_map(|(track, text)| stream_of_track(*track).map(|i| (i, text)))
        .min_by_key(|(i, _)| *i)
        .map(|(_, text)| text.clone())
        .or_else(|| {
            states
                .iter()
                .filter(|s| s.stream.kind() == StreamKind::Video)
                .find_map(|s| s.codec.video.timecode.clone())
        });

    // The chapters: Nero `chpl`, then the QuickTime chapter tracks, which
    // replace the chapters with the same ID (`avpriv_new_chapter`).
    let mut chapters: Vec<PendingChapter> = md
        .chpl
        .iter()
        .enumerate()
        .map(|(i, (start, title))| PendingChapter {
            id: i as u64,
            start: *start as f64 / 10_000_000.0,
            end: None,
            title: title.clone(),
        })
        .collect();
    if options.chapters {
        for &id in &movie.chapter_tracks {
            let Some(track_index) = movie.tracks.iter().position(|t| t.id == Some(id)) else {
                continue;
            };
            let track = &movie.tracks[track_index];
            let chapter = true;
            let (kind, _) = streams::kind_and_codec(track, chapter);
            if kind == StreamKind::Video || !streams::has_index(track) {
                continue;
            }
            let timescale = f64::from(track.time_scale(movie.timescale));
            let stream_duration = stream_of_track(track_index)
                .and_then(|i| states[i].stream.duration_ts)
                .unwrap_or(0);
            let samples: Vec<Sample> = Samples::new(&track.table, 0).take(MAX_ENTRIES).collect();
            for (i, sample) in samples.iter().enumerate() {
                let Some((_, _, Some(title))) = chapter_texts
                    .iter()
                    .find(|(t, n, _)| *t == track_index && *n == i)
                else {
                    continue;
                };
                let next = samples.get(i + 1).map_or(stream_duration, |s| s.dts);
                let end = (next >= sample.dts).then(|| next as f64 / timescale);
                let pending = PendingChapter {
                    id: i as u64,
                    start: sample.dts as f64 / timescale,
                    end,
                    title: title.clone(),
                };
                match chapters.iter_mut().find(|c| c.id == pending.id) {
                    Some(existing) => *existing = pending,
                    None => chapters.push(pending),
                }
            }
        }
    }
    if chapters.len() > MAX_ENTRIES {
        return Err(limit(format, "more than 1024 chapters"));
    }
    let file_end = duration.map(|d| d + start_time.unwrap_or(0.0));
    extras::chapter_ends(&mut chapters, file_end);

    // The result.
    let details = Mp4Details {
        major_brand: ftyp.as_ref().map(|f| decode_latin1(&f.major)),
        minor_version: ftyp.as_ref().map(|f| f.minor),
        compatible_brands: ftyp
            .as_ref()
            .map(|f| {
                f.compatible
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| decode_latin1(c))
                    .collect()
            })
            .unwrap_or_default(),
        fast_start: match (moov_offset, first_mdat) {
            (Some(moov), Some(mdat)) => moov < mdat,
            _ => true,
        },
        fragmented,
        all_fragments_read,
        timescale: movie.stored_timescale,
    };
    let mut demuxed = Demuxed::new(format, ContainerDetails::Mp4(details));
    let info = &mut demuxed.info;
    info.size = Some(size);
    info.truncated = truncated;
    info.duration = duration;
    info.duration_exact = duration.is_some() && duration_exact;
    info.start_time = start_time;
    info.creation_time = movie.creation_time.and_then(|t| t.checked_mul(1000));
    info.modification_time = movie.modification_time.and_then(|t| t.checked_mul(1000));
    info.location = tags
        .get("location")
        .or_else(|| tags.get("com.apple.quicktime.location.ISO6709"))
        .and_then(metadata::parse_iso6709);
    info.timecode = timecode;
    info.tags = tags;
    info.chapters = chapters
        .into_iter()
        .map(|c| {
            let mut tags = Tags::default();
            tags.insert("title", c.title.clone());
            Chapter {
                id: c.id,
                start: c.start,
                end: c.end.unwrap_or(c.start),
                title: Some(c.title),
                tags,
            }
        })
        .collect();
    demuxed.streams = states;
    let _ = Rational::new(1, 1);
    Ok(demuxed)
}

/// Decodes a brand as Latin-1, with its padding.
fn decode_latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_format_from_the_brand() {
        let options = ReadVideoInfoOptions::default();
        let mut walk = Walk::new(&options, VideoFormat::Mov);
        assert_eq!(walk.format(), VideoFormat::Mov);
        assert_eq!(
            Walk::new(&options, VideoFormat::Mp4).format(),
            VideoFormat::Mp4
        );
        walk.read_ftyp(b"3gp5\0\0\x02\0isom");
        assert_eq!(walk.format(), VideoFormat::ThreeGp);
        assert_eq!(walk.md.tags.get("compatible_brands"), Some("isom"));
        walk.ftyp = None;
        walk.read_ftyp(b"qt  \0\0\x02\0qt  ");
        assert_eq!(walk.format(), VideoFormat::Mov);
        assert!(!walk.md.isom);
        walk.read_ftyp(b"XAVC\0\0\0\0XAVCmp42");
        assert_eq!(walk.format(), VideoFormat::Mp4);
        assert_eq!(decode_latin1(b"M4A "), "M4A ");
    }

    #[test]
    fn times_packets() {
        let sample = Sample {
            offset: 0,
            size: 10,
            dts: 512,
            duration: 512,
            cts: 1024,
        };
        let time = packet_time(&sample, Some("h264"));
        assert_eq!(
            (time.dts, time.pts, time.duration),
            (Some(512), Some(1536), Some(512))
        );
        assert_eq!(time.repeat_pict, Some(1));
        assert_eq!(repeat_pict(Some("hevc")), None);
        assert_eq!(repeat_pict(Some("vp9")), Some(0));
    }

    /// A box with `kind` and `body`.
    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(body.len() + 8)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// A fragmented MP4 of one video track with a time scale of 1000, and
    /// `segments` segments of one sample of 1 s, each with its own `sidx`.
    fn segmented(segments: u32) -> Vec<u8> {
        let be = |v: u32| v.to_be_bytes();
        let mut mvhd = vec![0; 100];
        mvhd[12..16].copy_from_slice(&be(1000));
        let mut tkhd = vec![0, 0, 0, 1];
        tkhd.extend_from_slice(&[0; 8]);
        tkhd.extend_from_slice(&be(1));
        tkhd.extend_from_slice(&[0; 68]);
        let mut mdhd = vec![0; 24];
        mdhd[12..16].copy_from_slice(&be(1000));
        let mut hdlr = vec![0; 25];
        hdlr[8..12].copy_from_slice(b"vide");
        let stbl = [
            boxed(b"stts", &[0; 8]),
            boxed(b"stsc", &[0; 8]),
            boxed(b"stsz", &[0; 12]),
            boxed(b"stco", &[0; 8]),
        ]
        .concat();
        let minf = boxed(b"minf", &boxed(b"stbl", &stbl));
        let mdia = boxed(
            b"mdia",
            &[boxed(b"mdhd", &mdhd), boxed(b"hdlr", &hdlr), minf].concat(),
        );
        let trak = boxed(b"trak", &[boxed(b"tkhd", &tkhd), mdia].concat());
        let trex = boxed(
            b"trex",
            &[[0; 4], be(1), be(1), be(1000), be(0), be(0)].concat(),
        );
        let moov = boxed(
            b"moov",
            &[boxed(b"mvhd", &mvhd), trak, boxed(b"mvex", &trex)].concat(),
        );
        let mut data = [boxed(b"ftyp", b"isom\0\0\0\0isom"), moov].concat();
        for k in 0..segments {
            let moof = |data_offset: u32| {
                let traf = [
                    boxed(b"tfhd", &[[0, 2, 0, 0], be(1)].concat()),
                    boxed(b"tfdt", &[be(0), be(k * 1000)].concat()),
                    boxed(
                        b"trun",
                        &[[0, 0, 2, 1], be(1), be(data_offset), be(16)].concat(),
                    ),
                ]
                .concat();
                let mfhd = boxed(b"mfhd", &[be(0), be(k + 1)].concat());
                boxed(b"moof", &[mfhd, boxed(b"traf", &traf)].concat())
            };
            let moof_len = u32::try_from(moof(0).len()).unwrap();
            let fragment = [moof(moof_len + 8), boxed(b"mdat", &[0; 16])].concat();
            let reference = u32::try_from(fragment.len()).unwrap();
            let sidx = boxed(
                b"sidx",
                &[
                    be(0),
                    be(1),
                    be(1000),
                    be(k * 1000),
                    be(0),
                    be(1),
                    be(reference),
                    be(1000),
                    be(0x9000_0000),
                ]
                .concat(),
            );
            data.extend_from_slice(&sidx);
            data.extend_from_slice(&fragment);
        }
        data
    }

    /// A remote source in memory.
    struct Remote<'a>(&'a [u8]);

    impl crate::VideoSource for Remote<'_> {
        fn size(&self) -> Option<u64> {
            Some(self.0.len() as u64)
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Remote
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            let rest = self
                .0
                .get(usize::try_from(offset).unwrap_or(usize::MAX)..)
                .unwrap_or_default();
            let n = buf.len().min(rest.len());
            buf.get_mut(..n)
                .unwrap()
                .copy_from_slice(rest.get(..n).unwrap());
            Ok(n)
        }
    }

    #[test]
    fn trusts_only_a_covering_segment_index() {
        // Each segment has a `sidx` for that segment only. A file reads
        // every fragment. A remote source reads the first fragment, whose
        // `sidx` does not cover the file: the duration comes from the last
        // fragment, as ffprobe gives it for an HTTP URL. A forward-only
        // stream gives the `sidx` duration of the first segment, as
        // `cat file | ffprobe -`.
        let data = segmented(3);
        let options = ReadVideoInfoOptions::default();
        let file = crate::read_video_info(&data, &options).unwrap().unwrap();
        assert_eq!((file.duration, file.duration_exact), (Some(3.0), true));
        let remote = crate::read_video_info_source(&mut Remote(&data), &options)
            .unwrap()
            .unwrap();
        assert_eq!((remote.duration, remote.duration_exact), (Some(3.0), false));
        let mut forward = crate::ForwardSource::new(data.as_slice()).with_block_size(4096);
        let forward = crate::read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(forward.duration, Some(1.0));
    }
}
