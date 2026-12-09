//! The Matroska and WebM demuxer. The values follow FFmpeg 7.0.2
//! (`libavformat/matroskadec.c` and `demux.c`), except where §5 of the
//! design says otherwise, and the variable-frame-rate rule follows
//! MediaInfoLib (`File_Mk.cpp`).
//!
//! The steps:
//!
//! 1. The EBML header and the Segment.
//! 2. The level-1 elements before the first Cluster. For a local or remote
//!    input, the SeekHead entries then lead to the other elements (Info,
//!    Tracks, Tags, Chapters, Attachments, and Cues), also at the end of
//!    the file. A forward-only input reads the elements that it meets.
//! 3. The streams of the tracks.
//! 4. One forward walk over the Clusters from the first one: the
//!    first-packet step ([`Probe`]), the MediaInfo walk of up to 129 block
//!    timestamps of each video track, and, with `scan` or for a duration
//!    of a forward-only input, every block to the end.
//! 5. The attachments, the tags, the chapters, the duration, the start
//!    times, and the statistics of each stream.

mod blocks;
mod ebml;
mod header;
mod metadata;
mod riff;
mod streams;
mod walk;

use std::collections::HashMap;
use std::io;

use self::blocks::{decode_frame, lace_sizes, laces, max_lace_header};
use self::ebml::{Header, id, read_header, uint};
use self::header::{
    ChapterAtom, Info, MAX_ITEMS, Seek, Tag, Track, parse_chapters, parse_cues, parse_ebml_header,
    parse_info, parse_seek_head, parse_tags, parse_tracks, valid_seek_id,
};
use self::metadata::{Dict, convert_tags, date_utc_micros, format_timestamp, parse_duration};
use self::streams::{AttachedFile, Context, TrackInfo, attachment_stream, track_stream};
use self::walk::{Block, Item, Walk, find_clusters};
use crate::demux::{Demuxed, Probe, StreamState};
use crate::info::{Chapter, ContainerDetails, MatroskaDetails, Rational, StreamKind};
use crate::input::{self, Input};
use crate::source::SourceKind;
use crate::timing::{
    MATROSKA_VFR_TIMESTAMPS, MatroskaStatistics, PacketTime, ScanPts, matroska_tags_rate,
    matroska_vfr,
};
use crate::{ReadVideoInfoOptions, VideoError, VideoFormat};

/// The step of the backward Cluster search (§5 Duration).
const SEARCH_STEP: u64 = 4 << 20;
/// The farthest that the backward Cluster search reads from the end.
const SEARCH_LIMIT: u64 = 64 << 20;
/// The bytes of an attachment that the demuxer reads for the image size.
const ATTACHMENT_HEAD: u64 = 64 << 10;
/// The most SeekHead elements that the demuxer reads.
const MAX_SEEK_HEADS: usize = 64;
/// The most top-level elements before the Segment.
const MAX_LEADING_ELEMENTS: usize = 64;

/// Reads the info of a Matroska or WebM file.
pub(crate) fn demux(
    input: &mut Input<'_>,
    format: VideoFormat,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let mut reader = Reader {
        format,
        options,
        segment: Segment::default(),
    };
    let ebml = reader.read_ebml_header(input)?;
    reader.read_segment_start(input)?;
    reader.read_header_elements(input)?;
    if input.kind() != SourceKind::Forward {
        reader.execute_seek_heads(input)?;
    }
    let mut session = reader.make_streams()?;
    let mut walked = Walked::default();
    if let Some(first) = reader.segment.first_cluster {
        walked = reader.walk_clusters(input, &mut session, first)?;
    }
    reader.finish(input, ebml, session, walked)
}

/// The values of the EBML header that the result shows.
struct EbmlValues {
    doc_type: String,
    doc_type_version: u64,
}

/// The level-1 elements that the demuxer has read.
#[derive(Default)]
struct Segment {
    /// The offset of the Segment data.
    start: u64,
    /// The end of the Segment data, or `None` for an unknown size.
    end: Option<u64>,
    info: Option<Info>,
    tracks: Option<Vec<Track>>,
    chapters: Option<Vec<ChapterAtom>>,
    attachments: Option<Vec<AttachedFile>>,
    tags: Vec<Tag>,
    tag_offsets: Vec<u64>,
    seek_head_offsets: Vec<u64>,
    seeks: Vec<Seek>,
    /// The offset of the Cues element. It is read only when the duration
    /// needs it.
    cues: Option<u64>,
    first_cluster: Option<u64>,
    /// A level-1 element ends after the end of the input.
    truncated: bool,
}

/// The state of the demuxer.
struct Reader<'a> {
    format: VideoFormat,
    options: &'a ReadVideoInfoOptions,
    segment: Segment,
}

/// The streams and the per-track state of the Cluster walk.
struct Session {
    streams: Vec<StreamState>,
    /// The track state of each stream of a track, by stream index.
    tracks: Vec<TrackState>,
    /// The stream index of each track number.
    numbers: HashMap<u64, usize>,
    timestamp_scale: u64,
    is_webm: bool,
}

/// The state of a track in the Cluster walk.
struct TrackState {
    info: TrackInfo,
    /// The first block PTS that the first-packet step read.
    first_pts: Option<i64>,
    /// The block timestamps of the MediaInfo walk (Cluster `Timestamp` +
    /// the relative timestamp).
    vfr_timestamps: Vec<i64>,
    /// The distinct `BlockDuration` values of the MediaInfo walk (at most
    /// 3 are kept).
    block_durations: Vec<u64>,
    /// The packet count, the frame bytes, the PTS, and the end of the last
    /// packet, with `scan`.
    packets: u64,
    bytes: u64,
    pts: Vec<i64>,
    end: Option<i64>,
}

/// What the Cluster walk found.
#[derive(Default)]
struct Walked {
    /// The largest end (PTS + duration) of the blocks of the walk, in
    /// seconds.
    end: Option<f64>,
    /// The walk reached the end of the Segment.
    reached_end: bool,
    /// The largest Cluster `Timestamp` of the walk.
    largest_cluster: u64,
    truncated: bool,
    /// The first-packet step ran.
    probed: bool,
    /// The number of video tracks whose MediaInfo walk needs more blocks.
    vfr_pending: usize,
}

impl Reader<'_> {
    /// A decode error of the format.
    fn invalid<T>(&self, message: &str) -> input::Result<T> {
        input::invalid(self.format, message)
    }

    /// A limit error of the format.
    fn limit(&self, message: &str) -> input::Failure {
        VideoError::limit(self.format, message).into()
    }

    /// Reads the data of an element into memory, up to `max_header_bytes`.
    fn read_data(&self, input: &mut Input<'_>, body: u64, size: u64) -> input::Result<Vec<u8>> {
        if size > self.options.max_header_bytes {
            return Err(self.limit("an element is larger than maxHeaderBytes"));
        }
        Ok(input.read(body, size)?)
    }

    /// Reads the EBML header at the start of the input.
    fn read_ebml_header(&self, input: &mut Input<'_>) -> input::Result<EbmlValues> {
        let Some(header) = read_header(input, 0)?.filter(|h| h.id == id::EBML) else {
            return self.invalid("EBML header not found");
        };
        let Some(size) = header.size else {
            return self.invalid("EBML header with an unknown size");
        };
        let data = self.read_data(input, u64::from(header.len), size)?;
        let ebml = parse_ebml_header(&data);
        let Some(doc_type) = ebml.doc_type else {
            return self.invalid("EBML header parsing failed");
        };
        if ebml.max_size_length > 8 || ebml.max_id_length > 4 {
            return self.invalid("unsupported EBML header");
        }
        Ok(EbmlValues {
            doc_type,
            doc_type_version: ebml.doc_type_version,
        })
    }

    /// Finds the Segment after the EBML header.
    fn read_segment_start(&mut self, input: &mut Input<'_>) -> input::Result<()> {
        let mut pos = 0u64;
        for _ in 0..MAX_LEADING_ELEMENTS {
            let Some(header) = read_header(input, pos)? else {
                break;
            };
            let body = pos + u64::from(header.len);
            if header.id == id::SEGMENT {
                self.segment.start = body;
                self.segment.end = header.size.map(|size| body.saturating_add(size));
                if let (Some(end), Some(size)) = (self.segment.end, input.size())
                    && end > size
                {
                    self.segment.truncated = true;
                }
                return Ok(());
            }
            let Some(size) = header.size else {
                break;
            };
            pos = body.saturating_add(size);
        }
        self.invalid("Segment not found")
    }

    /// Reads the level-1 elements before the first Cluster.
    fn read_header_elements(&mut self, input: &mut Input<'_>) -> input::Result<()> {
        let mut walk = Walk::new(self.segment.start, self.segment.end);
        loop {
            let pos = walk.position();
            if self.segment.end.is_some_and(|end| pos >= end) {
                break;
            }
            match read_header(input, pos)? {
                Some(header) if header.id == id::CLUSTER => {
                    self.segment.first_cluster = Some(pos);
                    break;
                }
                Some(_) => {}
                None => break,
            }
            match walk.next(input)? {
                Some(Item::Element { offset, header }) => {
                    self.read_element(input, offset, header)?
                }
                Some(Item::Block(_)) | None => break,
            }
        }
        if walk.truncated {
            self.segment.truncated = true;
        }
        Ok(())
    }

    /// Reads a level-1 element that is not a Cluster.
    fn read_element(
        &mut self,
        input: &mut Input<'_>,
        offset: u64,
        header: Header,
    ) -> input::Result<()> {
        let Some(size) = header.size else {
            return Ok(());
        };
        let body = offset + u64::from(header.len);
        if input
            .size()
            .is_some_and(|input_size| body.saturating_add(size) > input_size)
        {
            self.segment.truncated = true;
        }
        let format = self.format;
        let segment = &self.segment;
        match header.id {
            id::INFO if segment.info.is_none() => {
                let data = self.read_data(input, body, size)?;
                self.segment.info = Some(parse_info(&data));
            }
            id::TRACKS if segment.tracks.is_none() => {
                let data = self.read_data(input, body, size)?;
                let tracks = parse_tracks(&data).map_err(|m| VideoError::limit(format, m))?;
                self.segment.tracks = Some(tracks);
            }
            id::CHAPTERS if segment.chapters.is_none() => {
                if self.options.chapters {
                    let data = self.read_data(input, body, size)?;
                    let chapters =
                        parse_chapters(&data).map_err(|m| VideoError::limit(format, m))?;
                    self.segment.chapters = Some(chapters);
                } else {
                    self.segment.chapters = Some(Vec::new());
                }
            }
            id::TAGS
                if !segment.tag_offsets.contains(&offset)
                    && segment.tag_offsets.len() < MAX_ITEMS =>
            {
                self.segment.tag_offsets.push(offset);
                let data = self.read_data(input, body, size)?;
                let tags = parse_tags(&data).map_err(|m| VideoError::limit(format, m))?;
                self.segment.tags.extend(tags);
            }
            id::SEEK_HEAD
                if !segment.seek_head_offsets.contains(&offset)
                    && segment.seek_head_offsets.len() < MAX_SEEK_HEADS =>
            {
                self.segment.seek_head_offsets.push(offset);
                let data = self.read_data(input, body, size)?;
                self.segment.seeks.extend(parse_seek_head(&data));
            }
            id::ATTACHMENTS if segment.attachments.is_none() => {
                let attachments = self.read_attachments(input, body, size)?;
                self.segment.attachments = Some(attachments);
            }
            id::CUES if segment.cues.is_none() => self.segment.cues = Some(offset),
            _ => {}
        }
        Ok(())
    }

    /// Reads the Attachments element through its element headers, so that
    /// the data of each file is read only with `attachment_data`.
    fn read_attachments(
        &self,
        input: &mut Input<'_>,
        body: u64,
        size: u64,
    ) -> input::Result<Vec<AttachedFile>> {
        let end = body.saturating_add(size);
        let mut files = Vec::new();
        let mut pos = body;
        while pos < end {
            let Some(header) = read_header(input, pos)? else {
                break;
            };
            let file_body = pos + u64::from(header.len);
            let Some(file_size) = header.size.filter(|&s| file_body.saturating_add(s) <= end)
            else {
                break;
            };
            pos = file_body + file_size;
            if header.id != id::ATTACHED_FILE {
                continue;
            }
            if files.len() >= MAX_ITEMS {
                return Err(self.limit("more than 1024 attachments"));
            }
            files.push(self.read_attached_file(input, file_body, file_size)?);
            input.tick(file_size)?;
        }
        Ok(files)
    }

    /// Reads an AttachedFile element whose data is `size` bytes at `body`.
    fn read_attached_file(
        &self,
        input: &mut Input<'_>,
        body: u64,
        size: u64,
    ) -> input::Result<AttachedFile> {
        let mut file = AttachedFile {
            uid: 0,
            name: None,
            mime_type: None,
            description: None,
            size: 0,
            head: Vec::new(),
            data: None,
        };
        let end = body.saturating_add(size);
        let mut pos = body;
        while pos < end {
            let Some(header) = read_header(input, pos)? else {
                break;
            };
            let child = pos + u64::from(header.len);
            let Some(child_size) = header.size.filter(|&s| child.saturating_add(s) <= end) else {
                break;
            };
            pos = child + child_size;
            if header.id == id::FILE_DATA {
                file.size = child_size;
                if self.options.attachment_data {
                    let data = self.read_data(input, child, child_size)?;
                    file.head = data
                        .get(..ATTACHMENT_HEAD as usize)
                        .unwrap_or(&data)
                        .to_vec();
                    file.data = Some(data);
                } else {
                    file.head = input.read(child, child_size.min(ATTACHMENT_HEAD))?;
                }
                continue;
            }
            if !matches!(
                header.id,
                id::FILE_UID | id::FILE_NAME | id::FILE_MEDIA_TYPE | id::FILE_DESCRIPTION
            ) {
                continue;
            }
            let value = self.read_data(input, child, child_size)?;
            match header.id {
                id::FILE_UID => file.uid = uint(&value).unwrap_or(0),
                id::FILE_NAME => file.name = Some(ebml::string(&value)),
                id::FILE_MEDIA_TYPE => file.mime_type = Some(ebml::string(&value)),
                _ => file.description = Some(ebml::string(&value)),
            }
        }
        Ok(file)
    }

    /// Reads the elements that the SeekHead entries point to, as FFmpeg
    /// `matroska_execute_seekhead`. Cues are only recorded.
    fn execute_seek_heads(&mut self, input: &mut Input<'_>) -> input::Result<()> {
        let mut index = 0;
        while let Some(&(element, position)) = self.segment.seeks.get(index) {
            index += 1;
            if index > MAX_ITEMS {
                break;
            }
            if !valid_seek_id(element) || element == id::CLUSTER {
                continue;
            }
            let Some(offset) = self.segment.start.checked_add(position) else {
                continue;
            };
            let parsed = match element {
                id::INFO => self.segment.info.is_some(),
                id::TRACKS => self.segment.tracks.is_some(),
                id::CHAPTERS => self.segment.chapters.is_some(),
                id::ATTACHMENTS => self.segment.attachments.is_some(),
                id::CUES => self.segment.cues.is_some(),
                id::TAGS => self.segment.tag_offsets.contains(&offset),
                id::SEEK_HEAD => self.segment.seek_head_offsets.contains(&offset),
                _ => true,
            };
            if parsed || input.size().is_some_and(|size| offset >= size) {
                continue;
            }
            if element == id::CUES {
                self.segment.cues = Some(offset);
                continue;
            }
            let Some(header) = read_header(input, offset)? else {
                continue;
            };
            // FFmpeg parses the element that it finds at the position.
            if header.id != id::CLUSTER && header.id != id::SEGMENT && header.id != id::EBML {
                self.read_element(input, offset, header)?;
            }
        }
        Ok(())
    }

    /// Returns `true` when a SeekHead entry that `execute_seek_heads` parses
    /// points to the level-1 element at `offset`. It only records the
    /// position of a Cues entry.
    fn is_seek_target(&self, offset: u64) -> bool {
        self.segment
            .seeks
            .iter()
            .take(MAX_ITEMS)
            .any(|&(element, position)| {
                valid_seek_id(element)
                    && !matches!(element, id::CLUSTER | id::CUES)
                    && self.segment.start.checked_add(position) == Some(offset)
            })
    }

    /// Makes the streams of the tracks.
    fn make_streams(&mut self) -> input::Result<Session> {
        let info = self.segment.info.clone().unwrap_or_else(|| parse_info(&[]));
        let context = Context {
            timestamp_scale: info.timestamp_scale,
            muxing_app: info.muxing_app.as_deref(),
        };
        let mut session = Session {
            streams: Vec::new(),
            tracks: Vec::new(),
            numbers: HashMap::new(),
            timestamp_scale: info.timestamp_scale,
            is_webm: self.format == VideoFormat::Webm,
        };
        for track in self.segment.tracks.as_deref().unwrap_or_default() {
            let made =
                track_stream(track, &context).map_err(|m| VideoError::decode(self.format, m))?;
            let Some((state, info)) = made else {
                continue;
            };
            session
                .numbers
                .entry(info.number)
                .or_insert(session.streams.len());
            session.streams.push(state);
            session.tracks.push(TrackState {
                info,
                first_pts: None,
                vfr_timestamps: Vec::new(),
                block_durations: Vec::new(),
                packets: 0,
                bytes: 0,
                pts: Vec::new(),
                end: None,
            });
        }
        for state in &mut session.streams {
            crate::codec::apply_config(&mut state.stream, &mut state.codec);
        }
        Ok(session)
    }

    /// Walks the Clusters from `first` for the first-packet step, the
    /// MediaInfo walk, `scan`, and the end of a forward-only input.
    fn walk_clusters(
        &mut self,
        input: &mut Input<'_>,
        session: &mut Session,
        first: u64,
    ) -> input::Result<Walked> {
        let options = self.options;
        let mut probe = Probe::new(self.format, options, &session.streams);
        let mut walked = Walked {
            probed: options.first_packets,
            ..Walked::default()
        };
        let forward = input.kind() == SourceKind::Forward;
        // A forward-only input reads to the end for a duration that the
        // header does not give. The DURATION tags before the Clusters can
        // give it, when `finish` can use one of them.
        let to_end = options.scan
            || (forward
                && self
                    .segment
                    .info
                    .as_ref()
                    .is_none_or(|i| i.duration.is_none())
                && !tag_durations(&self.track_dicts(&session.tracks))
                    .iter()
                    .any(Option::is_some));
        let mut walk = Walk::new(first, self.segment.end);
        if options.first_packets {
            walked.vfr_pending = session
                .streams
                .iter()
                .filter(|s| s.stream.kind() == StreamKind::Video)
                .count();
        }
        loop {
            let probing = !probe.done();
            if !probing && walked.vfr_pending == 0 && !to_end {
                break;
            }
            let Some(item) = walk.next(input)? else {
                walked.reached_end = true;
                break;
            };
            match item {
                Item::Element { offset, header } => {
                    if probing {
                        probe.count(u64::from(header.len) + header.size.unwrap_or(0));
                    }
                    // A seekable input reads only the elements that a
                    // SeekHead lists after the first Cluster
                    // (`execute_seek_heads`); FFmpeg ignores the others.
                    if forward && self.is_seek_target(offset) {
                        self.read_element(input, offset, header)?;
                    }
                }
                Item::Block(block) => {
                    if probing {
                        probe.count(block.total);
                    }
                    let timestamp = block.cluster_timestamp.unwrap_or(0);
                    walked.largest_cluster = walked.largest_cluster.max(timestamp);
                    let Some(&index) = session.numbers.get(&block.header.track) else {
                        continue;
                    };
                    self.handle_block(
                        input,
                        session,
                        &mut probe,
                        &mut walked,
                        index,
                        &block,
                        probing,
                    )?;
                }
            }
        }
        walked.truncated = walk.truncated;
        Ok(walked)
    }

    /// Handles a block of the stream `index` in the Cluster walk.
    #[allow(clippy::too_many_arguments)]
    fn handle_block(
        &self,
        input: &mut Input<'_>,
        session: &mut Session,
        probe: &mut Probe,
        walked: &mut Walked,
        index: usize,
        block: &Block,
        probing: bool,
    ) -> input::Result<()> {
        let options = self.options;
        let timestamp_scale = session.timestamp_scale;
        let is_video = session.streams[index].stream.kind() == StreamKind::Video;
        let Some(track) = session.tracks.get_mut(index) else {
            return Ok(());
        };
        let cluster = block.cluster_timestamp.unwrap_or(0);
        let pts = block_pts(cluster, block.header.relative, &track.info);
        let lacing = block.header.lacing();
        let mut lace_count = 1u64;
        if lacing != 0 {
            let first = match block.payload.as_ref().or(block.lace_head.as_ref()) {
                Some(head) => head.first().copied(),
                None => input.peek(block.data_offset, 1)?.first().copied(),
            };
            lace_count = u64::from(first.unwrap_or(0)) + 1;
        }
        let duration = block_duration(block, &track.info, lace_count, timestamp_scale);
        let time_base = session.streams[index].stream.time_base;
        if let Some(end) = block_end(pts, duration, time_base) {
            walked.end = Some(walked.end.map_or(end, |e: f64| e.max(end)));
        }
        let ticks = i64::try_from(cluster)
            .unwrap_or(i64::MAX)
            .saturating_add(i64::from(block.header.relative));

        if options.first_packets && is_video && track.vfr_timestamps.len() < MATROSKA_VFR_TIMESTAMPS
        {
            track.vfr_timestamps.push(ticks);
            if track.vfr_timestamps.len() == MATROSKA_VFR_TIMESTAMPS {
                walked.vfr_pending = walked.vfr_pending.saturating_sub(1);
            }
            if let Some(duration) = block.duration
                && track.block_durations.len() < 3
                && !track.block_durations.contains(&duration)
            {
                track.block_durations.push(duration);
            }
        }
        // The data that the first-packet step reads. It is read before
        // the lacing header of `scan`, so that a forward-only input reads
        // the data once.
        let payload = match &block.payload {
            _ if !probing || !probe.wants(index) => None,
            Some(payload) => Some(payload.clone()),
            None if block.data_size <= options.max_header_bytes
                && input.can_read(block.data_offset)
                && !(block.behind && input.kind() == SourceKind::Forward) =>
            {
                Some(input.read(block.data_offset, block.data_size)?)
            }
            None => None,
        };
        // FFmpeg makes a packet of each frame, without the lacing header,
        // and drops a block whose lacing is not valid.
        if options.scan
            && let Some((frames, bytes)) = block_frames(input, block, payload.as_deref())?
        {
            track.packets += frames;
            track.bytes += bytes;
            if let Some(pts) = pts {
                if is_video {
                    track.pts.push(pts);
                }
                let end = pts.saturating_add(i64::try_from(duration).unwrap_or(0));
                track.end = Some(track.end.map_or(end, |e| e.max(end)));
                track.first_pts.get_or_insert(pts);
            }
        }
        if !probing {
            return Ok(());
        }
        if track.first_pts.is_none() {
            track.first_pts = pts;
        }
        let Some(payload) = payload else {
            return Ok(());
        };
        let Some(frames) = laces(&payload, lacing) else {
            return Ok(());
        };
        let count = frames.len() as u64;
        let mut lace_pts = pts;
        for (n, (offset, len)) in frames.into_iter().enumerate() {
            let n = n as u64;
            let lace_duration = (duration.saturating_mul(n + 1) / count)
                .saturating_sub(duration.saturating_mul(n) / count);
            let Some(frame) = payload.get(offset..offset + len) else {
                break;
            };
            if let Some(decoded) = decode_frame(&session.tracks[index].info.encoding, frame) {
                let ms_compat = session.tracks[index].info.ms_compat;
                let time = PacketTime {
                    pts: lace_pts.filter(|_| !ms_compat),
                    dts: lace_pts.filter(|_| ms_compat),
                    duration: i64::try_from(lace_duration).ok().filter(|&d| d > 0),
                    ..PacketTime::default()
                };
                probe.feed(&mut session.streams, index, &decoded, time);
            }
            lace_pts = lace_pts
                .filter(|_| lace_duration != 0)
                .map(|p| p.saturating_add(i64::try_from(lace_duration).unwrap_or(0)));
        }
        if is_video {
            let track = &session.tracks[index];
            if block
                .additions
                .iter()
                .any(|(add_id, data)| is_hdr10_plus(*add_id, data, &track.info, session.is_webm))
            {
                session.streams[index].codec.video.hdr10_plus = true;
            }
        }
        Ok(())
    }

    /// The tags of each track: its own values, then the tags that target
    /// it, as `matroska_convert_tags`.
    fn track_dicts(&self, tracks: &[TrackState]) -> Vec<Dict> {
        let mut dicts: Vec<Dict> = tracks.iter().map(|t| t.info.tags.clone()).collect();
        for tag in &self.segment.tags {
            let targets = &tag.targets;
            if targets.attachment_uid != 0 || targets.chapter_uid != 0 || targets.track_uid == 0 {
                continue;
            }
            for (dict, track) in dicts.iter_mut().zip(tracks) {
                if track.info.uid == targets.track_uid {
                    convert_tags(dict, &tag.tags, None);
                }
            }
        }
        dicts
    }

    /// Makes the result.
    fn finish(
        mut self,
        input: &mut Input<'_>,
        ebml: EbmlValues,
        session: Session,
        walked: Walked,
    ) -> input::Result<Demuxed> {
        let Session {
            mut streams,
            tracks,
            timestamp_scale,
            ..
        } = session;
        let info = self.segment.info.clone().unwrap_or_else(|| parse_info(&[]));
        let mut demuxed = Demuxed::new(
            self.format,
            ContainerDetails::Matroska(MatroskaDetails {
                doc_type: ebml.doc_type,
                doc_type_version: ebml.doc_type_version,
                muxing_app: info.muxing_app.clone(),
                writing_app: info.writing_app.clone(),
            }),
        );

        // The attachments come after the tracks.
        let mut dicts = self.track_dicts(&tracks);
        let mut attachment_uids = Vec::new();
        for file in self.segment.attachments.as_deref().unwrap_or_default() {
            if let Some((state, dict)) = attachment_stream(file) {
                attachment_uids.push((streams.len(), file.uid));
                streams.push(state);
                dicts.push(dict);
            }
        }
        if streams.len() > MAX_ITEMS {
            return Err(self.limit("more than 1024 streams"));
        }

        // The chapters, as `matroska_read_header`.
        let mut chapters: Vec<(u64, Chapter, Dict, Option<u64>)> = Vec::new();
        let mut max_start = 0u64;
        for atom in self.segment.chapters.as_deref().unwrap_or_default() {
            let Some(start) = atom.start.filter(|&s| s != u64::MAX) else {
                continue;
            };
            if atom.uid == 0 || (max_start != 0 && start <= max_start) {
                continue;
            }
            max_start = start;
            let mut dict = Dict::default();
            dict.set("title", atom.title.as_deref());
            chapters.push((
                atom.uid,
                Chapter {
                    id: atom.uid,
                    start: start as f64 / 1e9,
                    end: 0.0,
                    title: atom.title.clone(),
                    tags: Default::default(),
                },
                dict,
                atom.end.filter(|&e| e != u64::MAX),
            ));
        }

        // The tags, as `matroska_convert_tags`.
        let mut segment_dict = Dict::default();
        segment_dict.set("title", info.title.as_deref());
        segment_dict.set("encoder", info.muxing_app.as_deref());
        if let Some(date) = info.date_utc {
            let micros = date_utc_micros(date);
            segment_dict.set("creation_time", Some(&format_timestamp(micros)));
            demuxed.info.creation_time = Some(micros.div_euclid(1000));
        }
        for tag in &self.segment.tags {
            let targets = &tag.targets;
            if targets.attachment_uid != 0 {
                for &(index, uid) in &attachment_uids {
                    if uid == targets.attachment_uid {
                        convert_tags(&mut dicts[index], &tag.tags, None);
                    }
                }
            } else if targets.chapter_uid != 0 {
                for chapter in chapters.iter_mut().filter(|c| c.0 == targets.chapter_uid) {
                    convert_tags(&mut chapter.2, &tag.tags, None);
                }
            } else if targets.track_uid != 0 {
                // `track_dicts` has these.
            } else {
                convert_tags(&mut segment_dict, &tag.tags, targets.kind.as_deref());
            }
        }

        // The start times, as `update_stream_timings`.
        let mut start_us: Option<i64> = None;
        let mut start_text_us: Option<i64> = None;
        for (index, track) in tracks.iter().enumerate() {
            let (Some(pts), Some(time_base)) = (track.first_pts, streams[index].stream.time_base)
            else {
                continue;
            };
            let micros = rescale(
                pts,
                time_base,
                Rational {
                    numerator: 1,
                    denominator: 1_000_000,
                },
            );
            let slot = match streams[index].stream.kind() {
                StreamKind::Subtitle | StreamKind::Data => &mut start_text_us,
                _ => &mut start_us,
            };
            *slot = Some(slot.map_or(micros, |s| s.min(micros)));
        }
        let start_us = match (start_us, start_text_us) {
            (None, text) => text,
            (Some(start), Some(text)) if start > text && start - text < 1_000_000 => Some(text),
            (start, _) => start,
        };

        // The duration.
        let mut duration_exact = false;
        let mut duration = None;
        let track_durations = tag_durations(dicts.get(..tracks.len()).unwrap_or_default());
        if self.options.scan {
            let starts = tracks
                .iter()
                .zip(&streams)
                .filter_map(|(t, s)| Some(t.first_pts? as f64 * s.stream.time_base?.as_f64()));
            let ends = tracks
                .iter()
                .zip(&streams)
                .filter_map(|(t, s)| Some(t.end? as f64 * s.stream.time_base?.as_f64()));
            let start = starts.fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.min(v))));
            let end = ends.fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))));
            if let (Some(start), Some(end)) = (start, end) {
                duration = Some(round_micros(end - start));
                duration_exact = true;
            }
        }
        if duration.is_none() {
            if let Some(value) = info.duration {
                let micros = value * timestamp_scale as f64 * 1000.0 / 1_000_000.0;
                duration = Some(micros as i64 as f64 / 1e6);
                duration_exact = true;
            } else if let Some(longest) = track_durations
                .iter()
                .flatten()
                .copied()
                .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))
            {
                duration = Some(longest);
                duration_exact = true;
            } else {
                let end = if walked.reached_end {
                    walked.end
                } else if input.kind() == SourceKind::Forward {
                    // The data has passed.
                    None
                } else {
                    let time_bases: Vec<_> = streams.iter().map(|s| s.stream.time_base).collect();
                    self.last_cluster_end(
                        input,
                        &tracks,
                        &time_bases,
                        walked.largest_cluster,
                        timestamp_scale,
                    )?
                };
                if let Some(end) = end {
                    let start = start_us.map_or(0.0, |s| s as f64 / 1e6);
                    duration = Some(round_micros(end - start).max(0.0));
                }
            }
        }

        // The stream values.
        for (index, state) in streams.iter_mut().enumerate() {
            let stream = &mut state.stream;
            if let Some(track) = tracks.get(index) {
                let dict = &dicts[index];
                let number = |key: &str| {
                    dict.get_any_language(key)
                        .and_then(|v| v.trim().parse::<u64>().ok())
                };
                stream.frame_count = number("NUMBER_OF_FRAMES");
                stream.size = number("NUMBER_OF_BYTES");
                // BPS, else the bit rate of a WAVEFORMATEX header.
                stream.bitrate = number("BPS").or(stream.bitrate);
                stream.duration = track_durations[index];
                if self.options.scan {
                    stream.frame_count = Some(track.packets);
                    stream.size = Some(track.bytes);
                    if let (Some(first), Some(end), Some(time_base)) =
                        (track.first_pts, track.end, stream.time_base)
                    {
                        stream.duration = Some((end - first) as f64 * time_base.as_f64());
                    }
                    if !track.pts.is_empty() {
                        let mut pts = track.pts.clone();
                        state.timing.scan_pts = ScanPts::from_pts(&mut pts);
                    }
                }
                stream.start_pts = track.first_pts;
            }
            // FFmpeg gives a stream without packets the start of the file
            // when it knows the duration of the file
            // (`fill_all_stream_timings`).
            if walked.probed
                && info.duration.is_some()
                && stream.start_pts.is_none()
                && let (Some(start), Some(time_base)) = (start_us, stream.time_base)
            {
                stream.start_pts = Some(rescale(
                    start,
                    Rational {
                        numerator: 1,
                        denominator: 1_000_000,
                    },
                    time_base,
                ));
            }
        }

        // The variable-frame-rate rule of MediaInfo. Without the walk the
        // value is null (§5 First packets), also for an H.264 stream
        // without `fixed_frame_rate_flag`, whose codec fallback the timing
        // rules would use.
        if !walked.probed {
            for state in &mut streams {
                state.codec.fixed_frame_rate = None;
            }
        }
        if walked.probed {
            for (index, track) in tracks.iter().enumerate() {
                let state = &mut streams[index];
                if state.stream.kind() != StreamKind::Video {
                    continue;
                }
                let dict = &dicts[index];
                let statistics = MatroskaStatistics {
                    tags: dict.get_any_language("_STATISTICS_TAGS").unwrap_or(""),
                    writing_date_utc: dict.get_any_language("_STATISTICS_WRITING_DATE_UTC"),
                    duration: dict.get_any_language("DURATION"),
                    number_of_frames: dict.get_any_language("NUMBER_OF_FRAMES"),
                };
                let default_duration = Some(track.info.default_duration).filter(|&d| d != 0);
                let tags_rate = matroska_tags_rate(&statistics, info.date_utc, default_duration);
                let codec_rate = state.codec.frame_rate.map(Rational::as_f64);
                state.timing.container_vfr = Some(matroska_vfr(
                    track.block_durations.len(),
                    &track.vfr_timestamps,
                    default_duration,
                    timestamp_scale,
                    codec_rate,
                    tags_rate,
                ));
            }
        }

        // The timecode: the TIMECODE tag, else the first access unit.
        let timecode = segment_dict.get("TIMECODE").map(str::to_owned).or_else(|| {
            dicts
                .iter()
                .zip(&streams)
                .filter(|(_, s)| s.stream.kind() == StreamKind::Video)
                .find_map(|(d, _)| d.get("TIMECODE").map(str::to_owned))
        });
        demuxed.info.timecode = timecode.or_else(|| {
            streams
                .iter()
                .filter(|s| {
                    s.stream.kind() == StreamKind::Video && !s.stream.disposition.attached_picture
                })
                .find_map(|s| s.codec.video.timecode.clone())
        });

        // The chapter ends, as `compute_chapters_end`.
        let max_time = duration
            .filter(|&d| d > 0.0)
            .map(|d| d + start_us.map_or(0.0, |s| s as f64 / 1e6));
        let mut ordered: Vec<usize> = (0..chapters.len()).collect();
        ordered.sort_by(|&a, &b| chapters[a].1.start.total_cmp(&chapters[b].1.start));
        let starts: Vec<f64> = ordered.iter().map(|&i| chapters[i].1.start).collect();
        for (position, &i) in ordered.iter().enumerate() {
            let chapter = &mut chapters[i];
            chapter.1.end = match chapter.3 {
                Some(end) => end as f64 / 1e9,
                None => {
                    let mut end = max_time.unwrap_or(f64::INFINITY);
                    if let Some(&next) = starts.get(position + 1)
                        && next > chapter.1.start
                        && next < end
                    {
                        end = next;
                    }
                    if end.is_infinite() || end < chapter.1.start {
                        chapter.1.start
                    } else {
                        end
                    }
                }
            };
        }

        for (state, dict) in streams.iter_mut().zip(dicts) {
            state.stream.tags = dict.into_tags();
        }
        demuxed.info.tags = segment_dict.into_tags();
        demuxed.info.chapters = chapters
            .into_iter()
            .map(|(_, mut chapter, dict, _)| {
                chapter.tags = dict.into_tags();
                chapter
            })
            .collect();
        demuxed.info.duration = duration;
        demuxed.info.duration_exact = duration.is_some() && duration_exact;
        demuxed.info.start_time = start_us.map(|s| s as f64 / 1e6);
        demuxed.info.size = input.size();
        demuxed.info.truncated = self.segment.truncated || walked.truncated;
        demuxed.streams = streams;
        Ok(demuxed)
    }

    /// The end of the last Cluster in seconds: from the Cues, else from a
    /// backward search for the Cluster ID (§5 Duration).
    fn last_cluster_end(
        &mut self,
        input: &mut Input<'_>,
        tracks: &[TrackState],
        time_bases: &[Option<Rational>],
        floor: u64,
        timestamp_scale: u64,
    ) -> input::Result<Option<f64>> {
        if let Some(offset) = self.segment.cues
            && let Some(header) = read_header(input, offset)?
            && header.id == id::CUES
            && let Some(size) = header.size
        {
            let data = self.read_data(input, offset + u64::from(header.len), size)?;
            if let Some(position) = parse_cues(&data)
                && let Some(cluster) = self.segment.start.checked_add(position)
                && read_header(input, cluster)?.is_some_and(|h| h.id == id::CLUSTER)
            {
                return Ok(self.end_from(input, cluster, tracks, time_bases, timestamp_scale)?);
            }
        }
        let size = match input.size() {
            Some(size) => size,
            None => input.find_size()?,
        };
        let lowest = size.saturating_sub(SEARCH_LIMIT).max(self.segment.start);
        let mut high = size;
        while high > lowest {
            let low = high.saturating_sub(SEARCH_STEP).max(lowest);
            // The overlap finds a Cluster whose header crosses `high`.
            let data = input.read(low, high - low + 32)?;
            let mut floor = floor;
            let mut last = None;
            for (offset, timestamp) in find_clusters(&data, low) {
                if offset < high && timestamp >= floor {
                    floor = timestamp;
                    last = Some(offset);
                }
            }
            if let Some(offset) = last {
                return Ok(self.end_from(input, offset, tracks, time_bases, timestamp_scale)?);
            }
            high = low;
        }
        Ok(None)
    }

    /// Walks from the Cluster at `offset` to the end and returns the
    /// largest block end in seconds.
    fn end_from(
        &self,
        input: &mut Input<'_>,
        offset: u64,
        tracks: &[TrackState],
        time_bases: &[Option<Rational>],
        timestamp_scale: u64,
    ) -> io::Result<Option<f64>> {
        let numbers: HashMap<u64, usize> = tracks
            .iter()
            .enumerate()
            .rev()
            .map(|(index, track)| (track.info.number, index))
            .collect();
        let mut walk = Walk::new(offset, self.segment.end);
        let mut end = None;
        while let Some(item) = walk.next(input)? {
            let Item::Block(block) = item else {
                continue;
            };
            let Some(&index) = numbers.get(&block.header.track) else {
                continue;
            };
            let Some(track) = tracks.get(index) else {
                continue;
            };
            let Some(cluster) = block.cluster_timestamp else {
                continue;
            };
            let mut lace_count = 1;
            if block.header.lacing() != 0 && block.duration.is_none() {
                let first = match &block.payload {
                    Some(payload) => payload.first().copied(),
                    None => input.peek(block.data_offset, 1)?.first().copied(),
                };
                lace_count = u64::from(first.unwrap_or(0)) + 1;
            }
            let duration = block_duration(&block, &track.info, lace_count, timestamp_scale);
            let pts = block_pts(cluster, block.header.relative, &track.info);
            if let Some(value) = block_end(pts, duration, time_bases.get(index).copied().flatten())
            {
                end = Some(end.map_or(value, |e: f64| e.max(value)));
            }
        }
        Ok(end)
    }
}

/// The PTS of a block in the time base of its track, as
/// `matroska_parse_block`, or `None` when the timestamp is negative before
/// the codec delay.
fn block_pts(cluster: u64, relative: i16, track: &TrackInfo) -> Option<i64> {
    if relative < 0 && cluster < u64::from(relative.unsigned_abs()) {
        return None;
    }
    let cluster = (cluster as f64 / track.timestamp_scale) as u64;
    let pts = i128::from(cluster) + i128::from(relative) - i128::from(track.codec_delay);
    i64::try_from(pts).ok()
}

/// The number of frames of `block` and the sum of their sizes, without the
/// lacing header, or `None` when its lacing is not valid. `payload` is the
/// block data when it has been read.
fn block_frames(
    input: &mut Input<'_>,
    block: &Block,
    payload: Option<&[u8]>,
) -> input::Result<Option<(u64, u64)>> {
    let lacing = block.header.lacing();
    let Ok(len) = usize::try_from(block.data_size) else {
        return Ok(None);
    };
    let head = payload
        .or(block.payload.as_deref())
        .or(block.lace_head.as_deref());
    let sizes = match head {
        Some(head) => lace_sizes(head, len, lacing),
        None if lacing == 0 => lace_sizes(&[], len, lacing),
        None => {
            let head = usize::try_from(max_lace_header(block.data_size)).unwrap_or(len);
            lace_sizes(input.peek(block.data_offset, head)?, len, lacing)
        }
    };
    Ok(sizes.map(|(_, sizes)| (sizes.len() as u64, sizes.iter().map(|&s| s as u64).sum())))
}

/// The `DURATION` tag of each track dict in seconds, when it is valid.
fn tag_durations(dicts: &[Dict]) -> Vec<Option<f64>> {
    dicts
        .iter()
        .map(|d| d.get_any_language("DURATION").and_then(parse_duration))
        .collect()
}

/// The duration of a block in `TimestampScale` units: `BlockDuration`,
/// else `DefaultDuration` × the lace count, as `matroska_parse_block`.
fn block_duration(block: &Block, track: &TrackInfo, laces: u64, timestamp_scale: u64) -> u64 {
    match block.duration {
        Some(duration) if duration > 0 => duration.min(i64::MAX as u64),
        _ if track.default_duration != 0 => (u128::from(track.default_duration) * u128::from(laces)
            / u128::from(timestamp_scale.max(1)))
        .min(i64::MAX as u128) as u64,
        _ => 0,
    }
}

/// The end of a block in seconds: its PTS plus its duration.
fn block_end(pts: Option<i64>, duration: u64, time_base: Option<Rational>) -> Option<f64> {
    let end = pts?.saturating_add(i64::try_from(duration).unwrap_or(i64::MAX));
    Some(end as f64 * time_base?.as_f64())
}

/// Returns `true` for a BlockAddition with HDR10+ metadata: ITU-T T.35 with
/// the US country code, the SMPTE provider code, provider-oriented code 1,
/// and application identifier 4, as `matroska_parse_block_additional`.
fn is_hdr10_plus(add_id: u64, data: &[u8], track: &TrackInfo, is_webm: bool) -> bool {
    let mapping = track.mappings.iter().find(|(value, _)| *value == add_id);
    if add_id != 1 && !is_webm && mapping.is_none() {
        return false;
    }
    let kind = match mapping {
        Some(&(_, kind)) if kind != 0 => kind,
        _ => add_id,
    };
    kind == 4 && data.len() >= 6 && data[..6] == [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04]
}

/// `av_rescale_q` with rounding to the nearest, half away from zero.
fn rescale(value: i64, from: Rational, to: Rational) -> i64 {
    let num = i128::from(value) * i128::from(from.numerator) * i128::from(to.denominator);
    let den = i128::from(from.denominator) * i128::from(to.numerator);
    if den <= 0 {
        return 0;
    }
    let half = den / 2;
    let result = if num >= 0 {
        (num + half) / den
    } else {
        -((-num + half) / den)
    };
    i64::try_from(result).unwrap_or(if result < 0 { i64::MIN } else { i64::MAX })
}

/// Rounds seconds to microseconds, as FFmpeg keeps the file duration.
fn round_micros(seconds: f64) -> f64 {
    (seconds * 1e6).round() / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescales() {
        let ms = Rational {
            numerator: 1,
            denominator: 1000,
        };
        let us = Rational {
            numerator: 1,
            denominator: 1_000_000,
        };
        assert_eq!(rescale(-7, ms, us), -7000);
        assert_eq!(rescale(-7500, us, ms), -8);
        assert_eq!(rescale(1500, us, ms), 2);
    }

    #[test]
    fn detects_hdr10_plus() {
        let info = TrackInfo {
            number: 1,
            uid: 1,
            timestamp_scale: 1.0,
            codec_delay: 0,
            default_duration: 0,
            encoding: Default::default(),
            mappings: vec![(4, 4)],
            ms_compat: false,
            tags: Dict::default(),
        };
        let payload = [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04, 0x01];
        assert!(is_hdr10_plus(4, &payload, &info, false));
        assert!(!is_hdr10_plus(5, &payload, &info, false));
        assert!(is_hdr10_plus(
            4,
            &payload,
            &TrackInfo {
                mappings: Vec::new(),
                ..info.clone()
            },
            true
        ));
        assert!(!is_hdr10_plus(4, &payload[..5], &info, false));
    }

    #[test]
    fn computes_block_times() {
        let info = TrackInfo {
            number: 1,
            uid: 1,
            timestamp_scale: 1.0,
            codec_delay: 7,
            default_duration: 20_000_000,
            encoding: Default::default(),
            mappings: Vec::new(),
            ms_compat: false,
            tags: Dict::default(),
        };
        assert_eq!(block_pts(0, 0, &info), Some(-7));
        assert_eq!(block_pts(0, -1, &info), None);
        assert_eq!(block_pts(100, -1, &info), Some(92));
    }
}
