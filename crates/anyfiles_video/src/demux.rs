//! The shared part of the demuxers: the state of each stream, and the
//! finish step that fills the fields that every container derives the same
//! way.

use crate::codec::{self, CodecState};
use crate::info::{ContainerDetails, Rational, Stream, StreamKind, VideoInfo};
use crate::timing::{self, PacketTime, TimingState, WindowState};
use crate::{ReadVideoInfoOptions, VideoFormat, codecs, lang};

/// The result of a demuxer for one stream.
#[derive(Clone, Debug)]
pub(crate) struct StreamState {
    /// The fields of the stream that the demuxer sets.
    pub(crate) stream: Stream,
    /// The input of the codec parsers.
    pub(crate) codec: CodecState,
    /// The input of the frame rate rules.
    pub(crate) timing: TimingState,
}

impl StreamState {
    pub(crate) fn new(kind: StreamKind) -> Self {
        Self {
            stream: Stream::new(kind),
            codec: CodecState::default(),
            timing: TimingState::default(),
        }
    }
}

/// The result of a demuxer.
#[derive(Clone, Debug)]
pub(crate) struct Demuxed {
    /// The fields of the file that the demuxer sets. The finish step adds
    /// the streams of `streams`.
    pub(crate) info: VideoInfo,
    /// The streams in FFmpeg stream order.
    pub(crate) streams: Vec<StreamState>,
}

impl Demuxed {
    pub(crate) fn new(format: VideoFormat, details: ContainerDetails) -> Self {
        Self {
            info: VideoInfo::new(format, details),
            streams: Vec::new(),
        }
    }
}

/// The first-packet step of a demuxer (§5 "First packets"): it gives the
/// packets of each stream to the codec parsers until they have what they
/// need, and to the FFmpeg analysis window of each video stream, and tells
/// the demuxer when to stop.
///
/// The demuxer reads packets in file order, calls [`Probe::count`] for the
/// input bytes that it reads, and [`Probe::feed`] for each packet, while
/// [`Probe::done`] is `false`. The MediaInfo timestamp walk of Matroska and
/// FLV is not part of this step: it is not limited by `probe_size`.
#[derive(Clone, Debug)]
pub(crate) struct Probe {
    format: VideoFormat,
    /// The bytes that the step may still read.
    budget: u64,
    /// For each stream: the codec parsers need more packets.
    inspect: Vec<bool>,
    /// For each stream: the state of its analysis window.
    window: Vec<WindowState>,
    /// The step has ended for every stream.
    stopped: bool,
    /// MPEG-PS with a video stream: FFmpeg reads on after every stream is
    /// complete, until the stream-time limit or `probe_size`, because the
    /// format has no header that lists the streams.
    reads_on: bool,
}

impl Probe {
    /// Starts the step for `streams`. With `first_packets` off, the step is
    /// done at once.
    pub(crate) fn new(
        format: VideoFormat,
        options: &ReadVideoInfoOptions,
        streams: &[StreamState],
    ) -> Self {
        let inspect = streams
            .iter()
            .map(|s| matches!(s.stream.kind(), StreamKind::Video | StreamKind::Audio))
            .map(|wanted| wanted && options.first_packets)
            .collect();
        let window: Vec<WindowState> = streams
            .iter()
            .map(|s| {
                if options.first_packets
                    && s.stream.kind() == StreamKind::Video
                    && !s.stream.disposition.attached_picture
                    && timing::needs_window(&s.timing)
                {
                    WindowState::Open
                } else {
                    WindowState::Complete
                }
            })
            .collect();
        let reads_on = format == VideoFormat::MpegPs && window.contains(&WindowState::Open);
        Self {
            format,
            budget: options.probe_size,
            inspect,
            window,
            stopped: !options.first_packets,
            reads_on,
        }
    }

    /// Sets the needs of stream `index` again from `state`, or adds the
    /// stream when `index` is the number of streams. MPEG-TS and MPEG-PS
    /// find streams while they read packets, and learn the codec of some
    /// streams from their first packets.
    pub(crate) fn set_stream(
        &mut self,
        index: usize,
        options: &ReadVideoInfoOptions,
        state: &StreamState,
    ) {
        let kind = state.stream.kind();
        let inspect =
            options.first_packets && matches!(kind, StreamKind::Video | StreamKind::Audio);
        let open = options.first_packets
            && kind == StreamKind::Video
            && !state.stream.disposition.attached_picture
            && timing::needs_window(&state.timing);
        let window = if open {
            WindowState::Open
        } else {
            WindowState::Complete
        };
        if index == self.inspect.len() {
            self.inspect.push(inspect);
            self.window.push(window);
        } else if let (Some(slot), Some(window_slot)) =
            (self.inspect.get_mut(index), self.window.get_mut(index))
        {
            *slot = inspect;
            *window_slot = window;
        }
        if self.format == VideoFormat::MpegPs && open {
            self.reads_on = true;
        }
    }

    /// Returns `true` when the step has ended: every stream has what it
    /// needs, the stream-time limit was reached, or `probe_size` bytes were
    /// read.
    pub(crate) fn done(&self) -> bool {
        self.stopped
            || (!self.reads_on
                && self.inspect.iter().all(|&wanted| !wanted)
                && !self.window.contains(&WindowState::Open))
    }

    /// Returns `true` when stream `index` still needs packets.
    pub(crate) fn wants(&self, index: usize) -> bool {
        !self.stopped
            && (self.inspect.get(index).copied().unwrap_or(false)
                || self.window.get(index) == Some(&WindowState::Open))
    }

    /// Returns `true` when the analysis window of stream `index` takes
    /// packets: FFmpeg adds every packet of a video stream while any window
    /// is open.
    pub(crate) fn wants_timing(&self, index: usize) -> bool {
        !self.stopped
            && (self.window.contains(&WindowState::Open) || self.reads_on)
            && self.window.get(index).is_some()
    }

    /// Counts `bytes` of input that the step read. The step ends when the
    /// total reaches `probe_size`.
    pub(crate) fn count(&mut self, bytes: u64) {
        self.budget = self.budget.saturating_sub(bytes);
        if self.budget == 0 {
            self.stopped = true;
        }
    }

    /// Gives a packet of stream `index` to the codec parsers and to the
    /// analysis window. `time` has the timestamps of the packet in the time
    /// base of the stream; `size` is filled here, and `repeat_pict` when it
    /// is `None`.
    pub(crate) fn feed(
        &mut self,
        streams: &mut [StreamState],
        index: usize,
        data: &[u8],
        mut time: PacketTime,
    ) {
        if self.stopped {
            return;
        }
        let all_complete = !self.window.contains(&WindowState::Open);
        let Some(state) = streams.get_mut(index) else {
            return;
        };
        if self.inspect.get(index) == Some(&true)
            && codec::inspect_packet(&mut state.stream, &mut state.codec, data)
        {
            self.inspect[index] = false;
        }
        if state.stream.kind() != StreamKind::Video
            || state.stream.disposition.attached_picture
            || !self.wants_timing(index)
        {
            return;
        }
        // A demuxer can give the `repeat_pict` that the FFmpeg analysis
        // sees (MPEG-TS/PS: the parser state after the whole PES packet).
        let codec = state.stream.codec.as_deref();
        // FFmpeg runs no parser when the demuxer sets no `need_parsing` for
        // the codec: the Matroska demuxer for HEVC, and the MOV and FLV
        // demuxers for MPEG-4 Part 2. (The MOV demuxer parses a video
        // track with an empty `stss` box, which is not modelled.)
        let unparsed = match codec {
            Some("hevc") => matches!(self.format, VideoFormat::Matroska | VideoFormat::Webm),
            Some("mpeg4") => matches!(
                self.format,
                VideoFormat::Mp4 | VideoFormat::Mov | VideoFormat::ThreeGp | VideoFormat::Flv
            ),
            _ => false,
        };
        // Without the parser, FFmpeg sees no VOP types: a B-VOP does not
        // raise `has_b_frames`.
        let parsed = if unparsed && codec == Some("mpeg4") {
            None
        } else {
            codec::parse_packet(&state.stream, &mut state.codec, data).map(|p| p.repeat_pict)
        };
        time.repeat_pict = time.repeat_pict.or(parsed).filter(|_| !unparsed);
        time.size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        match timing::push_packet(
            self.format,
            &state.stream,
            &state.codec,
            &mut state.timing,
            time,
            all_complete,
        ) {
            WindowState::Stop => self.stopped = true,
            new_state => {
                if let Some(slot) = self.window.get_mut(index)
                    && *slot == WindowState::Open
                {
                    *slot = new_state;
                }
            }
        }
    }
}

/// Fills the derived fields and returns the result.
pub(crate) fn finish(demuxed: Demuxed, options: &ReadVideoInfoOptions) -> VideoInfo {
    let Demuxed { mut info, streams } = demuxed;
    info.streams = Vec::with_capacity(streams.len());
    for (index, state) in streams.into_iter().enumerate() {
        let StreamState {
            mut stream,
            codec,
            timing,
        } = state;
        stream.index = u32::try_from(index).unwrap_or(u32::MAX);
        codec::finish(&mut stream, &codec);
        timing::finish(info.format, &mut stream, &codec, &timing);
        finish_stream(&mut stream);
        info.streams.push(stream);
    }
    finish_info(&mut info);
    if !options.tags {
        info.tags.clear();
        for stream in &mut info.streams {
            stream.tags.clear();
        }
        for chapter in &mut info.chapters {
            chapter.tags.clear();
        }
    }
    if !options.chapters {
        info.chapters.clear();
    }
    info
}

/// Fills the fields of a stream that come from its other fields.
fn finish_stream(stream: &mut Stream) {
    if stream.codec_long_name.is_none() {
        stream.codec_long_name = stream.codec.as_deref().and_then(codecs::long_name);
    }
    if stream.language_tag.is_none() {
        stream.language_tag = stream.language.as_deref().and_then(lang::bcp47);
    }
    if let (Some(time_base), Some(start_pts), None) =
        (stream.time_base, stream.start_pts, stream.start_time)
    {
        stream.start_time = Some(start_pts as f64 * time_base.as_f64());
    }
    if let (Some(time_base), Some(duration_ts), None) =
        (stream.time_base, stream.duration_ts, stream.duration)
    {
        stream.duration = Some(duration_ts as f64 * time_base.as_f64());
    }
    if let (None, Some(size), Some(duration)) = (stream.bitrate, stream.size, stream.duration)
        && duration > 0.0
    {
        stream.bitrate = Some((size as f64 * 8.0 / duration).round() as u64);
    }
    if let Some(video) = stream.video_mut() {
        let sar = video
            .sample_aspect_ratio
            .filter(|sar| sar.numerator > 0 && sar.denominator > 0);
        if let (Some(width), Some(height)) = (video.width, video.height)
            && width > 0
            && height > 0
        {
            if video.display_aspect_ratio.is_none() {
                let sar = sar.unwrap_or(Rational {
                    numerator: 1,
                    denominator: 1,
                });
                video.display_aspect_ratio = Rational::new(
                    i64::from(width) * sar.numerator,
                    i64::from(height) * sar.denominator,
                );
            }
            let display_width = match sar {
                Some(sar) => (f64::from(width) * sar.numerator as f64 / sar.denominator as f64)
                    .round() as u32,
                None => width,
            };
            let (display_width, display_height) = if video.rotation % 180 == 90 {
                (height, display_width)
            } else {
                (display_width, height)
            };
            video.display_width.get_or_insert(display_width);
            video.display_height.get_or_insert(display_height);
        }
    }
}

/// Fills the fields of the file that come from the streams.
fn finish_info(info: &mut VideoInfo) {
    info.video = info
        .streams
        .iter()
        .position(|s| {
            s.kind() == StreamKind::Video
                && s.disposition.default
                && !s.disposition.attached_picture
        })
        .or_else(|| {
            info.streams
                .iter()
                .position(|s| s.kind() == StreamKind::Video && !s.disposition.attached_picture)
        });
    info.audio = info
        .streams
        .iter()
        .position(|s| s.kind() == StreamKind::Audio && s.disposition.default)
        .or_else(|| {
            info.streams
                .iter()
                .position(|s| s.kind() == StreamKind::Audio)
        });
    let codecs: Vec<&str> = info
        .streams
        .iter()
        .filter_map(|s| s.codec_string.as_deref())
        .collect();
    if !codecs.is_empty() {
        info.codecs = Some(codecs.join(","));
    }
    if matches!(info.details, ContainerDetails::Mp4(_)) && info.video.is_none() {
        info.mime_type = "audio/mp4";
    }
    if let (None, Some(size), Some(duration)) = (info.bitrate, info.size, info.duration)
        && duration > 0.0
    {
        info.bitrate = Some((size as f64 * 8.0 / duration) as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::Mp4Details;

    #[test]
    fn fills_derived_fields() {
        let mut demuxed = Demuxed::new(
            VideoFormat::Mp4,
            ContainerDetails::Mp4(Mp4Details::default()),
        );
        let mut audio = StreamState::new(StreamKind::Audio);
        audio.stream.codec = Some("aac".into());
        audio.stream.language = Some("ger".into());
        audio.stream.codec_string = Some("mp4a.40.2".into());
        demuxed.streams.push(audio);
        let mut video = StreamState::new(StreamKind::Video);
        video.stream.codec = Some("h264".into());
        video.stream.codec_string = Some("avc1.64001f".into());
        let details = video.stream.video_mut().unwrap();
        details.width = Some(1920);
        details.height = Some(1080);
        details.rotation = 90;
        details.sample_aspect_ratio = Rational::new(4, 3);
        demuxed.streams.push(video);
        demuxed.info.size = Some(1_000_000);
        demuxed.info.duration = Some(8.0);

        let info = finish(demuxed, &ReadVideoInfoOptions::default());
        assert_eq!(info.video, Some(1));
        assert_eq!(info.audio, Some(0));
        assert_eq!(info.codecs.as_deref(), Some("mp4a.40.2,avc1.64001f"));
        assert_eq!(info.mime_type, "video/mp4");
        assert_eq!(info.bitrate, Some(1_000_000));
        let audio = &info.streams[0];
        assert_eq!(audio.codec_long_name, Some("AAC (Advanced Audio Coding)"));
        assert_eq!(audio.language_tag.as_deref(), Some("de"));
        let video = info.streams[1].video().unwrap();
        assert_eq!(info.streams[1].index, 1);
        assert_eq!(video.display_width, Some(1080));
        assert_eq!(video.display_height, Some(2560));
        assert_eq!(video.display_aspect_ratio, Rational::new(64, 27));
    }

    #[test]
    fn names_audio_only_mp4() {
        let mut demuxed = Demuxed::new(
            VideoFormat::Mp4,
            ContainerDetails::Mp4(Mp4Details::default()),
        );
        demuxed.streams.push(StreamState::new(StreamKind::Audio));
        let mut cover = StreamState::new(StreamKind::Video);
        cover.stream.disposition.attached_picture = true;
        demuxed.streams.push(cover);
        demuxed.info.tags.insert("title", "x");
        let options = ReadVideoInfoOptions {
            tags: false,
            ..ReadVideoInfoOptions::default()
        };
        let info = finish(demuxed, &options);
        assert_eq!(info.mime_type, "audio/mp4");
        assert_eq!(info.video, None);
        assert!(info.tags.is_empty());
    }

    #[test]
    fn parses_b_vops_where_ffmpeg_has_a_parser() {
        let b_vop: &[u8] = &[0x00, 0x00, 0x01, 0xb6, 0x90, 0xe0];
        for (format, parsed) in [
            (VideoFormat::Avi, true),
            (VideoFormat::Matroska, true),
            (VideoFormat::MpegPs, true),
            (VideoFormat::Mp4, false),
            (VideoFormat::Mov, false),
            (VideoFormat::Flv, false),
        ] {
            let mut video = StreamState::new(StreamKind::Video);
            video.stream.codec = Some("mpeg4".into());
            let mut streams = vec![video];
            let mut probe = Probe::new(format, &ReadVideoInfoOptions::default(), &streams);
            probe.feed(&mut streams, 0, b_vop, PacketTime::default());
            assert_eq!(streams[0].codec.video.b_pictures, parsed, "{format:?}");
        }
    }

    #[test]
    fn ends_the_first_packet_step() {
        let mut streams = vec![
            StreamState::new(StreamKind::Audio),
            StreamState::new(StreamKind::Subtitle),
        ];
        let off = ReadVideoInfoOptions {
            first_packets: false,
            ..ReadVideoInfoOptions::default()
        };
        assert!(Probe::new(VideoFormat::Mp4, &off, &streams).done());

        let options = ReadVideoInfoOptions {
            probe_size: 100,
            ..ReadVideoInfoOptions::default()
        };
        let mut probe = Probe::new(VideoFormat::Mp4, &options, &streams);
        assert!(!probe.done());
        assert!(probe.wants(0));
        assert!(!probe.wants(1));
        // An audio stream without a codec name needs one packet.
        probe.feed(&mut streams, 0, b"data", PacketTime::default());
        assert!(probe.done());

        let mut probe = Probe::new(VideoFormat::Mp4, &options, &streams);
        probe.count(60);
        assert!(!probe.done());
        probe.count(60);
        assert!(probe.done());
    }
}
