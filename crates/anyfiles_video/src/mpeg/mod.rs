//! The MPEG-TS (with M2TS) and MPEG-PS demuxers.
//!
//! Both containers carry PES packets without a header that lists the codec
//! parameters, so the values come from the first packets, as with FFmpeg
//! 7.0.2 (`mpegts.c`, `mpeg.c`, and the analysis of
//! `avformat_find_stream_info` in `demux.c`):
//!
//! - [`ts`] and [`ps`] read the container: the TS packets, PSI tables, and
//!   descriptors, or the packs and PES headers of a program stream.
//! - [`pes`] reads PES headers and assembles the PES packets of a PID.
//! - [`parser`] splits the video payloads into frames as the FFmpeg parsers
//!   do, and [`fields`] fills their timestamps as `compute_pkt_fields`.
//! - [`guess`] finds the codec of a stream that the container does not
//!   name, from its payload.
//! - [`duration`] finds the start time and the duration from the PTS at
//!   the start and the end of the file.
//!
//! This module holds the state that both demuxers share: the streams, the
//! first-packet step, and the timestamps of each stream.

mod duration;
mod fields;
mod guess;
mod parser;
mod pes;
mod ps;
mod ts;

pub(crate) use ps::read as read_ps;
pub(crate) use ts::read as read_ts;

use self::duration::{EndPacket, EndPackets, StreamTiming};
use self::fields::{Fields, FrameInfo, RELATIVE_TS_BASE, is_relative};
use self::guess::{Guess, Scope};
use self::parser::{FrameParser, ParserKind};
use crate::codec;
use crate::demux::{Demuxed, Probe, StreamState};
use crate::info::{ContainerDetails, Rational, StreamKind, VideoInfo};
use crate::input;
use crate::timing::{self, PacketTime, ScanPts};
use crate::{ReadVideoInfoOptions, VideoError, VideoFormat};

/// The time base of every stream: 1/90000.
const TIME_BASE: (i64, i64) = (1, 90_000);

/// The most streams of a file (§5 Errors and limits).
const MAX_STREAMS: usize = 1024;

/// The longest frame that the parsers keep.
const MAX_FRAME: usize = 16 << 20;

/// The stream time that FFmpeg analyzes in an MPEG-PS file without a
/// video stream: 5 s in 90 kHz units.
const PS_LIMIT: i64 = 5 * 90_000;

/// The number of bits of the timestamps.
const WRAP_BITS: u32 = 33;

/// The time base as a [`Rational`].
fn time_base() -> Rational {
    Rational {
        numerator: TIME_BASE.0,
        denominator: TIME_BASE.1,
    }
}

/// The payloads of a stream whose codec is not known yet.
#[derive(Clone, Debug, Default)]
struct Pending {
    /// What the guess may find.
    scope: Option<Scope>,
    /// The PES packets so far.
    packets: Vec<(Vec<u8>, Option<i64>, Option<i64>)>,
    /// Their payload bytes.
    bytes: usize,
}

/// The `scan` statistics of a stream.
#[derive(Clone, Debug, Default)]
struct ScanStats {
    /// The number of packets (frames).
    packets: u64,
    /// The sum of their sizes.
    bytes: u64,
    /// Every PTS of a video stream.
    pts: Vec<i64>,
    /// The largest PTS.
    max_pts: Option<i64>,
    /// The bytes of an audio stream that do not make a whole frame yet.
    carry: Vec<u8>,
}

/// The demuxer state of a stream.
#[derive(Clone, Debug, Default)]
pub(super) struct Track {
    /// The video parser.
    parser: Option<FrameParser>,
    /// The `compute_pkt_fields` state of a video stream.
    fields: Option<Fields>,
    /// The payloads of a stream whose codec is not known yet.
    pending: Option<Pending>,
    /// The PTS of the first frame (`st->start_time`).
    start: Option<i64>,
    /// The first DTS.
    first_dts: Option<i64>,
    /// The largest PTS so far.
    last_pts: Option<i64>,
    /// The number of frames given to the first-packet step.
    frames: u64,
    /// The MPEG-1/2 frame rate of the last sequence header.
    mpeg_rate: Option<(i64, i64)>,
    /// The `scan` statistics.
    scan: ScanStats,
}

/// The wrap correction of the timestamps (`pts_wrap_reference` and
/// `pts_wrap_behavior`).
#[derive(Clone, Copy, Debug)]
struct Wrap {
    reference: i64,
    add: bool,
}

/// The state that the MPEG-TS and MPEG-PS demuxers share.
pub(super) struct Session<'a> {
    format: VideoFormat,
    options: &'a ReadVideoInfoOptions,
    /// The streams, in FFmpeg order.
    streams: Vec<StreamState>,
    tracks: Vec<Track>,
    probe: Probe,
    wrap: Option<Wrap>,
    /// The input bytes of the first-packet step.
    head_bytes: u64,
    /// The file offset and the timestamp of the first and the last PES
    /// packet with a timestamp of the first-packet step, for the bitrate of
    /// the first packets.
    first_ts: Option<(u64, i64)>,
    last_ts: Option<(u64, i64)>,
    /// The PES packets near the end, for an input that is read to its end
    /// in one pass.
    end: EndPackets,
    /// The input ends inside a packet.
    truncated: bool,
}

impl<'a> Session<'a> {
    fn new(format: VideoFormat, options: &'a ReadVideoInfoOptions) -> Self {
        Self {
            format,
            options,
            streams: Vec::new(),
            tracks: Vec::new(),
            probe: Probe::new(format, options, &[]),
            wrap: None,
            head_bytes: 0,
            first_ts: None,
            last_ts: None,
            end: EndPackets::default(),
            truncated: false,
        }
    }

    /// The number of streams.
    fn len(&self) -> usize {
        self.streams.len()
    }

    /// Adds a stream whose container values are set, and returns its
    /// index. `scope` asks for a guess of the codec from the payload.
    fn add_stream(&mut self, mut state: StreamState, scope: Option<Scope>) -> input::Result<usize> {
        if self.streams.len() >= MAX_STREAMS {
            return Err(VideoError::limit(self.format, "too many streams").into());
        }
        state.stream.time_base = Some(time_base());
        codec::apply_config(&mut state.stream, &mut state.codec);
        let index = self.streams.len();
        let track = Track {
            pending: scope.map(|scope| Pending {
                scope: Some(scope),
                ..Pending::default()
            }),
            ..Track::default()
        };
        self.streams.push(state);
        self.tracks.push(track);
        self.reset_codec(index);
        Ok(index)
    }

    /// Sets the parser and the first-packet needs of a stream after its
    /// codec changed.
    fn reset_codec(&mut self, index: usize) {
        let (Some(state), Some(track)) = (self.streams.get_mut(index), self.tracks.get_mut(index))
        else {
            return;
        };
        let name = state.stream.codec.clone().unwrap_or_default();
        state.codec.framing = codec::Framing::AnnexB;
        let video = state.stream.kind() == StreamKind::Video;
        track.parser = ParserKind::of(&name)
            .filter(|_| video)
            .map(|kind| FrameParser::new(kind, MAX_FRAME));
        track.fields = video.then(|| Fields::new(&name));
        self.probe.set_stream(index, self.options, state);
    }

    /// Gives stream `index` the codec of a guess.
    fn set_guess(&mut self, index: usize, guess: Option<Guess>) {
        let Some(state) = self.streams.get_mut(index) else {
            return;
        };
        // Without a guess, FFmpeg keeps the stream as it is.
        if let Some(guess) = guess {
            if state.stream.kind() != guess.kind {
                state.stream.details = crate::info::Stream::new(guess.kind).details;
            }
            state.stream.codec = Some(guess.codec.to_owned());
            state.stream.codec_long_name = None;
            codec::apply_config(&mut state.stream, &mut state.codec);
        }
        self.reset_codec(index);
    }

    /// Counts input bytes of the first-packet step.
    fn count(&mut self, bytes: u64) {
        self.head_bytes = self.head_bytes.saturating_add(bytes);
        self.probe.count(bytes);
    }

    /// Returns `true` when the first-packet step has ended. Without
    /// `first_packets`, the step reads until each audio and video stream
    /// has a start time.
    fn head_done(&self) -> bool {
        if self.head_bytes >= self.options.probe_size {
            return true;
        }
        if self.format == VideoFormat::MpegPs {
            return self.ps_done();
        }
        if self.streams.is_empty() {
            return false;
        }
        // A stream whose codec comes from its payload: wait for the guess
        // once its first packets arrived. FFmpeg does not wait for a
        // stream that has no packets yet.
        let guessed = self.tracks.iter().all(|t| {
            t.pending
                .as_ref()
                .is_none_or(|p| p.scope.is_none() || p.packets.is_empty())
        });
        if !self.options.first_packets {
            // The first-packet step stops at the first packets of each
            // stream, so it waits for every guess.
            let guessed = self
                .tracks
                .iter()
                .all(|t| t.pending.as_ref().is_none_or(|p| p.scope.is_none()));
            return guessed
                && self.streams.iter().zip(&self.tracks).all(|(s, t)| {
                    t.start.is_some()
                        || !matches!(s.stream.kind(), StreamKind::Video | StreamKind::Audio)
                });
        }
        self.probe.done() && guessed
    }

    /// The end of the first-packet step of MPEG-PS. FFmpeg reads a format
    /// without a header until the stream-time limit, because a new stream
    /// can start at any packet: the analysis window of a video stream ends
    /// it, else 5 s of audio or video.
    fn ps_done(&self) -> bool {
        let window = self.options.first_packets
            && self.streams.iter().any(|s| {
                s.stream.kind() == StreamKind::Video
                    && !s.stream.disposition.attached_picture
                    && timing::needs_window(&s.timing)
            });
        if window {
            return self.probe.done();
        }
        if self.options.first_packets && !self.probe.done() {
            return false;
        }
        self.streams.iter().zip(&self.tracks).any(|(s, t)| {
            matches!(s.stream.kind(), StreamKind::Video | StreamKind::Audio)
                && matches!((t.start, t.last_pts), (Some(a), Some(b)) if b.saturating_sub(a) >= PS_LIMIT)
        })
    }

    /// The wrap correction of `wrap_timestamp`. The first timestamp sets
    /// the reference for every stream.
    fn wrap(&mut self, pts: Option<i64>, dts: Option<i64>) -> (Option<i64>, Option<i64>) {
        if self.wrap.is_none()
            && let Some(first) = dts.or(pts)
        {
            let full = 1i64 << WRAP_BITS;
            let first = first & (full - 1);
            let minute = 60 * TIME_BASE.1;
            self.wrap = Some(Wrap {
                reference: first - minute,
                add: first < full - (full >> 3) || first < full - minute,
            });
        }
        let apply = |ts: Option<i64>| {
            let (ts, wrap) = (ts?, self.wrap?);
            Some(if wrap.add && ts < wrap.reference {
                ts + (1 << WRAP_BITS)
            } else if !wrap.add && ts >= wrap.reference {
                ts - (1 << WRAP_BITS)
            } else {
                ts
            })
        };
        (apply(pts), apply(dts))
    }

    /// Handles a PES packet of stream `index` that starts at `offset`.
    fn pes(
        &mut self,
        index: usize,
        payload: Vec<u8>,
        pts: Option<i64>,
        dts: Option<i64>,
        offset: u64,
    ) {
        let (pts, dts) = self.wrap(pts, dts);
        if let Some(ts) = dts.or(pts) {
            self.first_ts.get_or_insert((offset, ts));
            self.last_ts = Some((offset, ts));
        }
        // An input that is read to its end in one pass needs the packets of
        // this step for the end passes too.
        self.end.push(EndPacket {
            offset,
            stream: index,
            pts,
            size: payload.len() as u64,
        });
        let Some(track) = self.tracks.get_mut(index) else {
            return;
        };
        if let Some(pending) = track.pending.as_mut()
            && let Some(scope) = pending.scope
        {
            pending.bytes = pending.bytes.saturating_add(payload.len());
            pending.packets.push((payload, pts, dts));
            let data: Vec<u8> = pending
                .packets
                .iter()
                .flat_map(|(p, _, _)| p.iter().copied())
                .take(guess::MAX_PROBE_BYTES)
                .collect();
            let found = guess::guess(&data, scope);
            let give_up = pending.bytes >= guess::MAX_PROBE_BYTES || pending.packets.len() >= 64;
            if found.is_none() && !give_up {
                return;
            }
            self.end_guess(index, found);
            return;
        }
        self.payload(index, payload, pts, dts);
    }

    /// Ends the codec guess of stream `index` with the codec of `guess`
    /// (`None` keeps the codec of the stream), and gives the payloads that
    /// the guess held to the stream.
    fn end_guess(&mut self, index: usize, guess: Option<Guess>) {
        let packets = self
            .tracks
            .get_mut(index)
            .and_then(|track| track.pending.take())
            .map(|pending| pending.packets)
            .unwrap_or_default();
        self.set_guess(index, guess);
        for (payload, pts, dts) in packets {
            self.payload(index, payload, pts, dts);
        }
    }

    /// Gives the payload of a PES packet to the parser of the stream.
    fn payload(&mut self, index: usize, payload: Vec<u8>, pts: Option<i64>, dts: Option<i64>) {
        let Some(track) = self.tracks.get_mut(index) else {
            return;
        };
        let Some(parser) = track.parser.as_mut() else {
            let time = self.prepare(index, &payload, pts, dts);
            self.feed(index, &payload, time);
            return;
        };
        // FFmpeg parses the whole PES packet before the analysis sees its
        // first frame, so the analysis counts the fields of each frame
        // with the `repeat_pict` of the last frame of the PES packet (the
        // state of the parser). The duration of each frame uses its own
        // `repeat_pict` (`compute_pkt_fields` runs during the parse).
        let frames = parser.push(&payload, pts, dts);
        let prepared: Vec<_> = frames
            .into_iter()
            .map(|frame| {
                let time = self.prepare(index, &frame.data, frame.pts, frame.dts);
                (frame.data, time)
            })
            .collect();
        let last = prepared.last().and_then(|(_, time)| time.repeat_pict);
        for (data, mut time) in prepared {
            if time.repeat_pict.is_some() {
                time.repeat_pict = last;
            }
            self.feed(index, &data, time);
        }
    }

    /// The timestamps of a frame (a parser frame, or the payload of a PES
    /// packet for streams without a parser), as `compute_pkt_fields`.
    /// Also records the start time and the `scan` statistics. For MPEG-1/2
    /// video, the result has the `repeat_pict` of the frame and the
    /// duration that it gives.
    fn prepare(
        &mut self,
        index: usize,
        data: &[u8],
        pts: Option<i64>,
        dts: Option<i64>,
    ) -> PacketTime {
        let (Some(state), Some(track)) = (self.streams.get_mut(index), self.tracks.get_mut(index))
        else {
            return PacketTime::default();
        };
        let kind = state.stream.kind();
        let (mut pts, mut dts) = (pts, dts);
        let mut repeat_pict = None;
        let mut duration = None;
        if let Some(fields) = track.fields.as_mut() {
            let mut info = FrameInfo {
                has_b_frames: track.frames > 0
                    && state.stream.video().and_then(|v| v.has_b_frames) == Some(true),
                ..FrameInfo::default()
            };
            if matches!(
                state.stream.codec.as_deref(),
                Some("mpeg1video" | "mpeg2video")
            ) {
                if let Some(rate) = mpeg12_frame_rate(data) {
                    track.mpeg_rate = Some(rate);
                }
                info.b_picture = mpeg12_picture_type(data) == Some(3);
                let parsed = codec::parse_packet(&state.stream, &mut state.codec, data);
                repeat_pict = parsed.map(|p| p.repeat_pict);
                info.duration = mpeg12_duration(track.mpeg_rate, repeat_pict.unwrap_or(0));
                duration = (info.duration > 0).then_some(info.duration);
            } else if state.stream.codec.as_deref() == Some("mpeg4") {
                info.b_picture = mpeg4_vop_type(data) == Some(2);
                info.duration = state
                    .codec
                    .frame_rate
                    .map_or(0, |rate| frame_ticks(rate.denominator, rate.numerator));
            }
            (pts, dts) = fields.video(pts, dts, info);
        }
        if track.start.is_none()
            && let Some(p) = pts.filter(|&p| !is_relative(p))
        {
            track.start = Some(p);
        }
        if track.first_dts.is_none()
            && let Some(d) = dts.filter(|&d| !is_relative(d))
        {
            track.first_dts = Some(d);
        }
        if let Some(p) = pts.filter(|&p| !is_relative(p)) {
            track.last_pts = Some(track.last_pts.map_or(p, |m| m.max(p)));
        }
        if self.options.scan {
            let scan = &mut track.scan;
            scan.bytes = scan.bytes.saturating_add(data.len() as u64);
            scan.packets += audio_frames(state.stream.codec.as_deref(), &mut scan.carry, data);
            if let Some(p) = pts.filter(|&p| !is_relative(p)) {
                scan.max_pts = Some(scan.max_pts.map_or(p, |m| m.max(p)));
                if kind == StreamKind::Video {
                    scan.pts.push(p);
                }
            }
        }
        track.frames += 1;
        // The analysis of FFmpeg moves relative timestamps (a stream that
        // has no timestamp yet) to 0 before it uses them.
        let analysis = |ts: Option<i64>| {
            ts.map(|t| {
                if is_relative(t) {
                    t - RELATIVE_TS_BASE
                } else {
                    t
                }
            })
        };
        PacketTime {
            dts: analysis(dts),
            pts: analysis(pts),
            duration,
            repeat_pict,
            ..PacketTime::default()
        }
    }

    /// Gives a frame to the first-packet step.
    fn feed(&mut self, index: usize, data: &[u8], time: PacketTime) {
        if self.probe.wants(index) || self.probe.wants_timing(index) {
            self.probe.feed(&mut self.streams, index, data, time);
        }
    }

    /// Records a PES packet of a read to the end of the file.
    fn end_packet(
        &mut self,
        index: usize,
        pts: Option<i64>,
        dts: Option<i64>,
        offset: u64,
        size: u64,
    ) {
        let (pts, _) = self.wrap(pts, dts);
        self.end.push(EndPacket {
            offset,
            stream: index,
            pts,
            size,
        });
    }

    /// Ends the read at the end of the input: the parsers give their last
    /// frames (only with `scan`, which reads every packet).
    fn flush(&mut self) {
        for index in 0..self.tracks.len() {
            let frame = self
                .tracks
                .get_mut(index)
                .and_then(|t| t.parser.as_mut())
                .and_then(FrameParser::flush);
            if let Some(frame) = frame {
                let time = self.prepare(index, &frame.data, frame.pts, frame.dts);
                self.feed(index, &frame.data, time);
            }
        }
    }

    /// The duration of one packet at the end of each stream, and the other
    /// inputs of the duration rules.
    fn timings(&self) -> Vec<StreamTiming> {
        self.streams
            .iter()
            .zip(&self.tracks)
            .map(|(state, track)| {
                let kind = state.stream.kind();
                StreamTiming {
                    media: matches!(kind, StreamKind::Video | StreamKind::Audio),
                    text: matches!(kind, StreamKind::Subtitle | StreamKind::Data),
                    time_base: TIME_BASE,
                    start: track.start,
                    first_dts: track.first_dts,
                    packet_duration: packet_duration(self.format, state),
                    duration: None,
                    last_duration: 0,
                }
            })
            .collect()
    }

    /// The bitrate of the first packets: the bytes between the first and
    /// the last PES packet with a timestamp of the first-packet step, over
    /// their time.
    fn head_bitrate(&self) -> Option<u64> {
        let ((first_offset, first_ts), (last_offset, last_ts)) = (self.first_ts?, self.last_ts?);
        let bytes = last_offset.checked_sub(first_offset)?;
        let ticks = last_ts.checked_sub(first_ts).filter(|&t| t > 0)?;
        let rate = i128::from(bytes) * 8 * i128::from(TIME_BASE.1) / i128::from(ticks);
        u64::try_from(rate).ok().filter(|&r| r > 0)
    }

    /// Makes the result. `timings` has the durations of the end passes;
    /// `size` is the input size.
    fn finish(mut self, mut timings: Vec<StreamTiming>, size: Option<u64>) -> Demuxed {
        if self.options.scan {
            for (timing, track) in timings.iter_mut().zip(&self.tracks) {
                if let (Some(start), Some(max)) = (timing.start, track.scan.max_pts) {
                    let duration = max.saturating_add(timing.packet_duration) - start;
                    timing.duration = (duration > 0).then_some(duration);
                }
            }
        }
        let file = duration::file_timing(&timings);
        let mut info = VideoInfo::new(self.format, ContainerDetails::Other);
        info.size = size;
        info.truncated = self.truncated;
        info.duration_exact = self.options.scan;
        let duration_us = duration::checked_duration(file.duration_us, size, self.head_bitrate());
        info.start_time = file.start_us.map(|us| us as f64 / 1e6);
        info.duration = duration_us.map(|us| us as f64 / 1e6);
        if let (Some(size), Some(us)) = (size, duration_us)
            && us > 0
        {
            let bitrate = size as f64 * 8.0 * 1e6 / us as f64;
            if bitrate.is_finite() && bitrate >= 0.0 {
                info.bitrate = Some(bitrate as u64);
            }
        }
        for ((state, track), timing) in self.streams.iter_mut().zip(&self.tracks).zip(&timings) {
            let stream = &mut state.stream;
            let (start, duration) = match timing.start {
                Some(start) => (Some(start), timing.duration),
                None => (
                    file.start_us.map(|us| duration::from_us(us, TIME_BASE)),
                    file.duration_us.map(|us| duration::from_us(us, TIME_BASE)),
                ),
            };
            stream.start_pts = start;
            stream.duration_ts = duration;
            if self.options.scan {
                stream.frame_count = Some(track.scan.packets);
                stream.size = Some(track.scan.bytes);
                if stream.kind() == StreamKind::Video {
                    let mut pts = track.scan.pts.clone();
                    state.timing.scan_pts = ScanPts::from_pts(&mut pts);
                }
            }
            if info.timecode.is_none() && stream.kind() == StreamKind::Video {
                info.timecode = state
                    .codec
                    .video
                    .mpeg12
                    .timecode
                    .clone()
                    .or_else(|| state.codec.video.timecode.clone());
            }
        }
        Demuxed {
            info,
            streams: std::mem::take(&mut self.streams),
        }
    }
}

/// The duration in time-base units of `num / den` seconds, rounded down.
fn frame_ticks(num: i64, den: i64) -> i64 {
    if num <= 0 || den <= 0 {
        return 0;
    }
    let ticks =
        i128::from(num) * i128::from(TIME_BASE.1) / (i128::from(den) * i128::from(TIME_BASE.0));
    i64::try_from(ticks).unwrap_or(0)
}

/// The duration of an MPEG-1/2 frame for `compute_pkt_fields`:
/// (1 + `repeat_pict`) / (2 × the frame rate).
fn mpeg12_duration(rate: Option<(i64, i64)>, repeat_pict: i32) -> i64 {
    let Some((num, den)) = rate else {
        return 0;
    };
    let fields = 1 + i64::from(repeat_pict.max(0));
    frame_ticks(den.saturating_mul(fields), num.saturating_mul(2))
}

/// The frame rate of the MPEG-1/2 sequence header and sequence extension
/// in `data`, or `None` when `data` has no sequence header.
fn mpeg12_frame_rate(data: &[u8]) -> Option<(i64, i64)> {
    const RATES: [(i64, i64); 16] = [
        (0, 0),
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (15, 1),
        (5, 1),
        (10, 1),
        (12, 1),
        (15, 1),
        (0, 0),
        (0, 0),
    ];
    let mut rate = None;
    let mut base = (0, 0);
    for i in 0..data.len().saturating_sub(4) {
        if data.get(i..i + 3) != Some(&[0, 0, 1]) {
            continue;
        }
        match data.get(i + 3) {
            Some(0xb3) => {
                let code = data.get(i + 7).map_or(0, |b| usize::from(b & 0x0f));
                base = RATES.get(code).copied().unwrap_or((0, 0));
                if base.0 == 0 {
                    base = RATES[1];
                }
                rate = Some(base);
            }
            Some(0xb5) if rate.is_some() && data.get(i + 4).is_some_and(|b| b >> 4 == 1) => {
                let b5 = data.get(i + 9).copied().unwrap_or(0);
                let n = i64::from((b5 >> 5) & 3) + 1;
                let d = i64::from(b5 & 0x1f) + 1;
                rate = Some((base.0 * n, base.1 * d));
            }
            Some(0x00) => break,
            _ => {}
        }
    }
    rate
}

/// The `picture_coding_type` of the first picture header in `data`: 1 I,
/// 2 P, 3 B.
fn mpeg12_picture_type(data: &[u8]) -> Option<u8> {
    let i = data.windows(4).position(|w| w == [0, 0, 1, 0])?;
    let b = data.get(i + 5)?;
    Some((b >> 3) & 7)
}

/// The `vop_coding_type` of the first VOP in `data`: 0 I, 1 P, 2 B, 3 S.
fn mpeg4_vop_type(data: &[u8]) -> Option<u8> {
    let i = data.windows(4).position(|w| w == [0, 0, 1, 0xb6])?;
    Some(data.get(i + 4)? >> 6)
}

/// Counts the audio frames that `data` completes, as the FFmpeg parser
/// splits them (`scan`). Codecs without a frame splitter count each PES
/// packet as one packet.
fn audio_frames(codec: Option<&str>, carry: &mut Vec<u8>, data: &[u8]) -> u64 {
    let size: fn(&[u8]) -> Option<usize> = match codec {
        Some("aac") => guess::adts_frame,
        Some("ac3" | "eac3") => guess::ac3_frame,
        Some("mp1" | "mp2" | "mp3") => guess::mpa_frame,
        _ => return 1,
    };
    carry.extend_from_slice(data);
    let mut pos = 0;
    let mut count = 0;
    while pos < carry.len() {
        match carry.get(pos..).and_then(size) {
            Some(len) if pos + len <= carry.len() => {
                count += 1;
                pos += len;
            }
            Some(_) => break,
            None => pos += 1,
        }
    }
    carry.drain(..pos);
    count
}

/// The duration of one packet at the end of the file, as
/// `compute_frame_duration` gives it without a parser: 1 / `r_frame_rate`
/// for video, the samples of one frame for audio.
fn packet_duration(format: VideoFormat, state: &StreamState) -> i64 {
    let stream = &state.stream;
    match stream.kind() {
        StreamKind::Video => {
            let mut copy = stream.clone();
            timing::finish(format, &mut copy, &state.codec, &state.timing);
            copy.video()
                .and_then(|v| v.base_frame_rate)
                .map_or(0, |rate| frame_ticks(rate.denominator, rate.numerator))
        }
        StreamKind::Audio => {
            let Some(rate) = stream.audio().and_then(|a| a.sample_rate) else {
                return 0;
            };
            let samples = match stream.codec.as_deref() {
                Some("mp1") => 384,
                Some("mp2") => 1152,
                Some("mp3") => {
                    if rate <= 24000 {
                        576
                    } else {
                        1152
                    }
                }
                Some("ac3" | "eac3") => 1536,
                Some("aac") => {
                    if matches!(stream.profile.as_deref(), Some("HE-AAC" | "HE-AACv2")) {
                        2048
                    } else {
                        1024
                    }
                }
                Some("dts") => 512,
                // Opus has no fixed frame duration, and its decoder sets
                // no `frame_size`: FFmpeg adds nothing.
                _ => 0,
            };
            frame_ticks(samples, i64::from(rate))
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mpeg12_headers() {
        // A sequence header with frame_rate_code 4, and a sequence
        // extension with frame_rate_extension 0.
        let seq = [
            0, 0, 1, 0xb3, 0x16, 0x00, 0xf0, 0x34, 0xff, 0xff, 0xe0, 0x18, 0, 0, 1, 0xb5, 0x14,
            0x8a, 0x00, 0x01, 0x00, 0x00, 0, 0, 1, 0, 0x00, 0x10, 0xff,
        ];
        assert_eq!(mpeg12_frame_rate(&seq), Some((30000, 1001)));
        assert_eq!(mpeg12_frame_rate(&[0, 0, 1, 0]), None);
        assert_eq!(mpeg12_picture_type(&seq), Some(2));
        assert_eq!(mpeg12_duration(Some((30000, 1001)), 2), 4504);
        assert_eq!(mpeg12_duration(Some((30000, 1001)), 1), 3003);
        assert_eq!(mpeg12_duration(None, 1), 0);
        assert_eq!(mpeg4_vop_type(&[0, 0, 1, 0xb6, 0x80]), Some(2));
    }

    #[test]
    fn counts_audio_frames() {
        let mut carry = Vec::new();
        let mut frame = vec![0xff, 0xf1, 0x4c, 0x80, 0x04, 0x1f, 0xfc];
        frame.resize(32, 0);
        let mut data = frame.repeat(3);
        data.truncate(80);
        assert_eq!(audio_frames(Some("aac"), &mut carry, &data), 2);
        assert_eq!(audio_frames(Some("aac"), &mut carry, &frame[16..]), 1);
        assert_eq!(audio_frames(Some("pcm_dvd"), &mut carry, &[1]), 1);
    }
}
