//! The frame rate rules: the average, base, and guessed frame rates of
//! FFmpeg, and the variable-frame-rate rules of MediaInfo.
//!
//! A demuxer fills a [`TimingState`] for each video stream: the rates that
//! the container stores, the packets of the analysis window, and the result
//! of the variable-frame-rate rule of the container. The finish step of
//! [`crate::demux`] then calls [`finish`].
//!
//! The helpers for the demuxers:
//!
//! - The analysis window: [`needs_window`] tells whether a stream needs it,
//!   and [`push_packet`] adds a packet and tells whether the stream has
//!   enough packets ([`WindowState`]).
//! - MP4: [`Mp4Durations`] gives the `stts` rates of FFmpeg and the
//!   variable-frame-rate rule of MediaInfo.
//! - Matroska: [`matroska_default_duration_rates`],
//!   [`matroska_tags_rate`], and [`matroska_vfr`].
//! - FLV: [`flv_frame_rate`] and [`flv_vfr`]. AVI: [`avi_vfr`].
//! - `scan`: [`ScanPts`].

mod avi;
mod ffmpeg;
mod flv;
mod matroska;
mod mp4;
#[cfg(test)]
mod samples;

// The demuxers of the next changes use these helpers.
// TODO: remove the attributes with the last demuxer.
#[allow(unused_imports)]
pub(crate) use avi::avi_vfr;
#[allow(unused_imports)]
pub(crate) use flv::{FLV_VFR_TIMESTAMPS, flv_frame_rate, flv_vfr, flv_vfr_walk_done};
#[allow(unused_imports)]
pub(crate) use matroska::{
    MATROSKA_VFR_TIMESTAMPS, MatroskaStatistics, matroska_default_duration_rates,
    matroska_tags_rate, matroska_vfr,
};
#[allow(unused_imports)]
pub(crate) use mp4::{MAX_PRESENTATION_SAMPLES, Mp4Durations};

use self::ffmpeg::{Analysis, DtsFromPts, Params};
use crate::VideoFormat;
use crate::codec::CodecState;
use crate::codecs;
use crate::info::{Rational, Stream};

/// The timing of one packet of the analysis window, in time-base units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PacketTime {
    /// The decoding timestamp. `None` when the container stores none: the
    /// timing rules then derive it from the PTS as FFmpeg does (Matroska
    /// blocks, which store only a PTS).
    pub(crate) dts: Option<i64>,
    /// The presentation timestamp.
    pub(crate) pts: Option<i64>,
    /// The duration that the container stores. `None` when the container
    /// stores none (MPEG-TS/PS PES packets, Matroska SimpleBlocks without
    /// `DefaultDuration`, FLV tags).
    pub(crate) duration: Option<i64>,
    /// `repeat_pict` of the FFmpeg parser, or `None` when FFmpeg runs no
    /// parser on the stream: FFmpeg has no parser for the codec, or the
    /// demuxer does not set `need_parsing` (for example HEVC in Matroska).
    /// With a parser and no special picture structure, H.264, MPEG-1, and
    /// MPEG-2 frames have `repeat_pict` 1, and HEVC frames 0.
    pub(crate) repeat_pict: Option<i32>,
    /// The size of the packet in bytes.
    pub(crate) size: u32,
}

/// The whole-file PTS statistics of a video stream, which the demuxer
/// collects only with `scan`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScanPts {
    /// The number of distinct PTS values.
    pub(crate) distinct: u64,
    /// The smallest PTS, in time-base units.
    pub(crate) min: i64,
    /// The largest PTS, in time-base units.
    pub(crate) max: i64,
}

impl ScanPts {
    /// Makes the statistics from the PTS of every packet of the stream.
    /// Sorts `pts`. Returns `None` for an empty list.
    pub(crate) fn from_pts(pts: &mut [i64]) -> Option<Self> {
        pts.sort_unstable();
        let (&min, &max) = (pts.first()?, pts.last()?);
        let distinct = 1 + pts.windows(2).filter(|pair| pair[0] != pair[1]).count() as u64;
        Some(Self { distinct, min, max })
    }

    /// The average frame rate of @remotion/media-parser `slowFps`:
    /// (distinct − 1) / (max − min), with the time base `time_base`.
    fn rate(&self, time_base: Rational) -> Option<Rational> {
        let span = i128::from(self.max) - i128::from(self.min);
        if self.distinct < 2 || span <= 0 {
            return None;
        }
        let num = i128::from(self.distinct - 1) * i128::from(time_base.denominator);
        let den = span * i128::from(time_base.numerator);
        let (num, den) = ffmpeg::av_reduce(num, den, i64::MAX);
        rational((num, den))
    }
}

/// What a stream needs from the analysis window after a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowState {
    /// The stream needs more packets.
    Open,
    /// The stream has enough packets. It no longer keeps the window open,
    /// but it still takes packets while other streams need them.
    Complete,
    /// The stream-time limit is reached: as in FFmpeg, the window ends for
    /// every stream. The packet that was pushed does not count.
    Stop,
}

/// The incremental state of [`push_packet`].
#[derive(Clone, Debug, Default)]
pub(crate) struct WindowProgress {
    /// The analysis loop so far.
    analysis: Analysis,
    /// The DTS of PTS-only packets.
    dts: DtsFromPts,
}

/// The timing state of a video stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct TimingState {
    /// The average frame rate that the demuxer sets (ffprobe
    /// `avg_frame_rate` from MP4 `stts`, Matroska `DefaultDuration`, FLV
    /// `onMetaData.framerate`, or AVI `strh`).
    pub(crate) demuxer_frame_rate: Option<Rational>,
    /// The base frame rate that the demuxer sets (ffprobe `r_frame_rate`
    /// from a uniform MP4 `stts` or a Matroska `DefaultDuration`).
    pub(crate) demuxer_base_rate: Option<Rational>,
    /// The packets of the analysis window, in decoding order. Add them with
    /// [`push_packet`]. A window with no packets means that the window was
    /// not read (`firstPackets: false`, or no packets of the stream within
    /// `probeSize`): only the demuxer rates are then used.
    pub(crate) window: Vec<PacketTime>,
    /// The result of the variable-frame-rate rule of the container.
    pub(crate) container_vfr: Option<bool>,
    /// The whole-file PTS statistics, only with `scan`. They fill the
    /// average frame rate when no other source gives one.
    pub(crate) scan_pts: Option<ScanPts>,
    /// The state of [`push_packet`].
    pub(crate) progress: WindowProgress,
}

/// Converts a FFmpeg rate pair to a [`Rational`]; `None` for an unset rate
/// (numerator or denominator 0).
fn rational((num, den): (i64, i64)) -> Option<Rational> {
    if num == 0 || den == 0 {
        return None;
    }
    Rational::new(num, den)
}

/// Converts a [`Rational`] to a FFmpeg rate pair; `None` unless positive.
fn pair(rate: Rational) -> Option<(i64, i64)> {
    (rate.numerator > 0 && rate.denominator > 0).then_some((rate.numerator, rate.denominator))
}

/// `max_stream_analyze_duration` of `avformat_find_stream_info` for the
/// format, in microseconds.
fn stream_limit_us(format: VideoFormat) -> i64 {
    match format {
        VideoFormat::Flv => 90_000_000,
        VideoFormat::MpegTs | VideoFormat::MpegPs => 7_000_000,
        _ => 5_000_000,
    }
}

/// `max_analyze_duration`: the limit once every stream is complete
/// (MPEG-PS, which FFmpeg reads without a header, keeps reading until it).
const ALL_STREAMS_LIMIT_US: i64 = 5_000_000;

/// The inputs of the FFmpeg rules, or `None` when the stream is not a
/// video stream or has no valid time base.
fn params(
    format: VideoFormat,
    stream: &Stream,
    codec: &CodecState,
    timing: &TimingState,
) -> Option<Params> {
    stream.video()?;
    let time_base = stream.time_base.and_then(pair)?;
    let name = stream.codec.as_deref().unwrap_or("");
    let fields = codecs::has_fields(name);
    let codec_rate = codec.frame_rate.and_then(pair);
    // tb_unreliable: the time base of the codec rate, else the stream time
    // base (`AVFMTCTX_NOHEADER`, which MPEG-PS keeps, gives 0/1).
    let mul = if fields { 2 } else { 1 };
    let codec_time_base = match codec_rate {
        Some((num, den)) => {
            let (num, den) = ffmpeg::av_reduce(i128::from(num) * mul, den.into(), ffmpeg::INT_MAX);
            (den, num)
        }
        None if format == VideoFormat::MpegPs => (0, 1),
        None => time_base,
    };
    let unreliable = i128::from(codec_time_base.1) >= 101 * i128::from(codec_time_base.0)
        || i128::from(codec_time_base.1) < 5 * i128::from(codec_time_base.0)
        || stream.codec_tag.as_deref() == Some("mp4v")
        || matches!(name, "mpeg2video" | "gif" | "hevc" | "h264");
    let mut frame_target = 20;
    if ffmpeg::q2d(time_base) > 0.0005 {
        frame_target *= 2;
    }
    if !unreliable || stream.disposition.attached_picture {
        frame_target = 0;
    }
    Some(Params {
        time_base,
        codec_rate,
        fields,
        demuxer_base: timing.demuxer_base_rate.and_then(pair),
        demuxer_avg: timing.demuxer_frame_rate.and_then(pair),
        unreliable,
        frame_target,
        limit_us: stream_limit_us(format),
        prefer_codec_rate: format == VideoFormat::MpegTs,
    })
}

/// Returns `true` when a video stream needs the analysis window: the
/// container does not give both the base and the average frame rate. A
/// demuxer can skip the window packets of a stream that does not need it;
/// FFmpeg still reads packets until every stream has its codec parameters.
pub(crate) fn needs_window(timing: &TimingState) -> bool {
    timing.demuxer_base_rate.is_none() || timing.demuxer_frame_rate.is_none()
}

/// Adds a packet to the analysis window of a stream and tells what the
/// stream needs next, as the loop of `avformat_find_stream_info`.
///
/// Call it for each packet of the stream in decoding order, after the
/// demuxer has set the time base, the codec name, the codec frame rate,
/// and the demuxer rates. `all_streams_complete` is `true` when every
/// stream was [`WindowState::Complete`] before this packet: FFmpeg then
/// uses the 5 s limit for every format; it matters only for MPEG-PS, which
/// FFmpeg reads without a header, so it reads on after every stream is
/// complete. The demuxer also stops at `probeSize` input bytes, and when
/// every stream is complete (except MPEG-PS).
///
/// Non-video streams always give [`WindowState::Complete`].
pub(crate) fn push_packet(
    format: VideoFormat,
    stream: &Stream,
    codec: &CodecState,
    timing: &mut TimingState,
    packet: PacketTime,
    all_streams_complete: bool,
) -> WindowState {
    let Some(mut params) = params(format, stream, codec, timing) else {
        return WindowState::Complete;
    };
    if all_streams_complete {
        params.limit_us = ALL_STREAMS_LIMIT_US;
    }
    let progress = &mut timing.progress;
    if progress.analysis.stopped {
        return WindowState::Stop;
    }
    let dts = match (packet.dts, packet.pts) {
        (None, Some(pts)) => progress.dts.next(pts, true),
        (dts, Some(pts)) => {
            progress.dts.next(pts, true);
            dts
        }
        (dts, None) => dts,
    };
    if !progress.analysis.add(&params, &packet, dts) {
        return WindowState::Stop;
    }
    timing.window.push(packet);
    window_state(&params, &timing.progress.analysis)
}

/// The state of a stream after its last packet.
fn window_state(params: &Params, analysis: &Analysis) -> WindowState {
    if analysis.limit_reached(params, params.limit_us) {
        WindowState::Stop
    } else if analysis.needs_more(params) {
        WindowState::Open
    } else {
        WindowState::Complete
    }
}

/// Replays the analysis loop over the window, with the reorder delay of
/// the whole window for PTS-only packets.
fn replay(params: &Params, window: &[PacketTime]) -> Analysis {
    let mut analysis = Analysis::default();
    let mut derive = DtsFromPts::default();
    if window.iter().any(|p| p.dts.is_none() && p.pts.is_some()) {
        derive.delay = DtsFromPts::delay_of(window.iter().filter_map(|p| p.pts));
    }
    for packet in window {
        let derived = packet.pts.and_then(|pts| derive.next(pts, false));
        let dts = packet.dts.or(derived);
        if !analysis.add(params, packet, dts) {
            break;
        }
    }
    analysis
}

/// Fills the frame rates and `variable_frame_rate` of a video stream.
///
/// - `frame_rate` (`avg_frame_rate`): the demuxer rate; else the rule of
///   `avformat_find_stream_info` over the window; else the scan average
///   ([`ScanPts`]).
/// - `base_frame_rate` (`r_frame_rate`): the demuxer rate; else
///   `ff_rfps_calculate` over the window; else the codec rate (× 2 for
///   codecs with fields) or 1/time base. Without window packets, only the
///   demuxer rate.
/// - `guessed_frame_rate`: `av_guess_frame_rate`.
/// - `variable_frame_rate`: the container rule; else `true` for H.264 with
///   `fixed_frame_rate_flag` 0.
///
/// A field that is already set keeps its value.
pub(crate) fn finish(
    format: VideoFormat,
    stream: &mut Stream,
    codec: &CodecState,
    timing: &TimingState,
) {
    let params = params(format, stream, codec, timing);
    let time_base = stream.time_base;
    let is_h264 = stream.codec.as_deref() == Some("h264");
    let Some(video) = stream.video_mut() else {
        return;
    };
    let mut avg = timing.demuxer_frame_rate.and_then(pair);
    let mut base = timing.demuxer_base_rate.and_then(pair);
    let mut guessed = None;
    if let Some(params) = params {
        if !timing.window.is_empty() {
            let analysis = replay(&params, &timing.window);
            analysis.rfps_calculate(&params, &mut base, &mut avg);
            if avg.is_none() {
                avg = analysis.estimate_average(&params);
            }
            if base.is_none() {
                base = Some(params.fallback_base());
            }
        }
        guessed = params.guess(base, avg);
    }
    if video.frame_rate.is_none() {
        video.frame_rate = avg.and_then(rational);
    }
    if video.frame_rate.is_none()
        && let (Some(scan), Some(time_base)) = (timing.scan_pts, time_base)
    {
        video.frame_rate = scan.rate(time_base);
    }
    if video.base_frame_rate.is_none() {
        video.base_frame_rate = base.and_then(rational);
    }
    if video.guessed_frame_rate.is_none() {
        video.guessed_frame_rate = guessed.and_then(rational);
    }
    if video.variable_frame_rate.is_none() {
        video.variable_frame_rate = timing
            .container_vfr
            .or_else(|| (is_h264 && codec.fixed_frame_rate == Some(false)).then_some(true));
    }
}

#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;
    use crate::info::StreamKind;

    fn q(num: i64, den: i64) -> Rational {
        Rational::new(num, den).unwrap()
    }

    /// A video stream with a codec, a time base, and a codec frame rate.
    fn video(codec: &str, time_base: Rational, rate: Option<Rational>) -> (Stream, CodecState) {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some(codec.into());
        stream.time_base = Some(time_base);
        let state = CodecState {
            frame_rate: rate,
            ..CodecState::default()
        };
        (stream, state)
    }

    /// Pushes packets until the window is complete, as a demuxer of one
    /// stream does, and returns the number of packets pushed.
    fn fill(
        format: VideoFormat,
        stream: &Stream,
        codec: &CodecState,
        timing: &mut TimingState,
        packets: impl IntoIterator<Item = PacketTime>,
    ) -> usize {
        let mut pushed = 0;
        for packet in packets {
            pushed += 1;
            match push_packet(format, stream, codec, timing, packet, false) {
                WindowState::Open => {}
                WindowState::Complete | WindowState::Stop => break,
            }
        }
        pushed
    }

    fn rates(
        format: VideoFormat,
        mut stream: Stream,
        codec: &CodecState,
        timing: &TimingState,
    ) -> (Option<Rational>, Option<Rational>, Option<Rational>) {
        finish(format, &mut stream, codec, timing);
        let video = stream.video().unwrap();
        (
            video.frame_rate,
            video.base_frame_rate,
            video.guessed_frame_rate,
        )
    }

    fn with_parser(pts: i64, dts: i64, repeat_pict: i32) -> PacketTime {
        PacketTime {
            dts: Some(dts),
            pts: Some(pts),
            repeat_pict: Some(repeat_pict),
            ..PacketTime::default()
        }
    }

    #[test]
    fn measures_h264_in_mpeg_ts() {
        // ffprobe: avg_frame_rate 25/1, r_frame_rate 25/1.
        let (stream, codec) = video("h264", q(1, 90000), Some(q(25, 1)));
        let mut timing = TimingState::default();
        let packets = TS_H264_25
            .iter()
            .map(|&(pts, dts)| with_parser(pts, dts, 1));
        let pushed = fill(VideoFormat::MpegTs, &stream, &codec, &mut timing, packets);
        // 20 DTS intervals.
        assert_eq!(pushed, 21);
        let (avg, base, guessed) = rates(VideoFormat::MpegTs, stream, &codec, &timing);
        assert_eq!(avg, Some(q(25, 1)));
        assert_eq!(base, Some(q(25, 1)));
        assert_eq!(guessed, Some(q(25, 1)));
    }

    #[test]
    fn measures_hevc_in_mpeg_ts() {
        // ffprobe: 25/1 and 25/1. HEVC has no fields: a packet counts 2.
        let (stream, codec) = video("hevc", q(1, 90000), Some(q(25, 1)));
        let mut timing = TimingState::default();
        let packets = TS_HEVC_25
            .iter()
            .map(|&(pts, dts)| with_parser(pts, dts, 0));
        fill(VideoFormat::MpegTs, &stream, &codec, &mut timing, packets);
        let (avg, base, _) = rates(VideoFormat::MpegTs, stream, &codec, &timing);
        assert_eq!(avg, Some(q(25, 1)));
        assert_eq!(base, Some(q(25, 1)));
    }

    #[test]
    fn measures_mpeg1_vcd() {
        // ffprobe: avg_frame_rate 25/1, r_frame_rate 50/1. MPEG-1 has a
        // reliable time base: no window frames are needed, and the base
        // rate is the codec rate × 2.
        let (stream, codec) = video("mpeg1video", q(1, 90000), Some(q(25, 1)));
        let mut timing = TimingState::default();
        let packets = PS_VCD.iter().map(|&(pts, dts)| with_parser(pts, dts, 1));
        // The window is complete once a DTS is seen; MPEG-PS reads on to
        // the 5 s limit, so push every packet.
        for packet in packets {
            push_packet(
                VideoFormat::MpegPs,
                &stream,
                &codec,
                &mut timing,
                packet,
                true,
            );
        }
        let (avg, base, guessed) = rates(VideoFormat::MpegPs, stream, &codec, &timing);
        assert_eq!(avg, Some(q(25, 1)));
        assert_eq!(base, Some(q(50, 1)));
        // av_guess_frame_rate: the codec rate, as 25 < 50 × 0.7 and the
        // average differs from the base by more than 10%.
        assert_eq!(guessed, Some(q(25, 1)));
    }

    #[test]
    fn measures_h264_in_flv() {
        // ffprobe: avg_frame_rate 1000/33, r_frame_rate 30000/1001.
        let (stream, codec) = video("h264", q(1, 1000), Some(q(30000, 1001)));
        let mut timing = TimingState::default();
        let packets = FLV_H264_2997
            .iter()
            .map(|&(pts, dts)| with_parser(pts, dts, 1));
        let pushed = fill(VideoFormat::Flv, &stream, &codec, &mut timing, packets);
        // 40 DTS intervals for a time base coarser than 0.5 ms.
        assert_eq!(pushed, 41);
        let (avg, base, _) = rates(VideoFormat::Flv, stream, &codec, &timing);
        assert_eq!(avg, Some(q(1000, 33)));
        assert_eq!(base, Some(q(30000, 1001)));

        // ffprobe: avg_frame_rate 293/12, r_frame_rate 24000/1001.
        let (stream, codec) = video("h264", q(1, 1000), Some(q(24000, 1001)));
        let mut timing = TimingState::default();
        let packets = FLV_H264_23976
            .iter()
            .map(|&(pts, dts)| with_parser(pts, dts, 1));
        fill(VideoFormat::Flv, &stream, &codec, &mut timing, packets);
        let (avg, base, _) = rates(VideoFormat::Flv, stream, &codec, &timing);
        assert_eq!(avg, Some(q(293, 12)));
        assert_eq!(base, Some(q(24000, 1001)));
    }

    #[test]
    fn measures_matroska_without_default_duration() {
        // ffprobe: avg_frame_rate 1000/33, r_frame_rate 30000/1001 for both.
        // H.264 has a parser in Matroska; HEVC has none, and its blocks get
        // 1/F from the decoder frame rate.
        for (codec, samples, repeat_pict) in [
            ("h264", MKV_H264_2997, Some(1)),
            ("hevc", MKV_HEVC_2997, None),
        ] {
            let (stream, state) = video(codec, q(1, 1000), Some(q(30000, 1001)));
            let mut timing = TimingState::default();
            let packets = samples.iter().map(|&pts| PacketTime {
                pts: Some(pts),
                repeat_pict,
                ..PacketTime::default()
            });
            fill(VideoFormat::Matroska, &stream, &state, &mut timing, packets);
            let (avg, base, _) = rates(VideoFormat::Matroska, stream, &state, &timing);
            assert_eq!(avg, Some(q(1000, 33)), "{codec}");
            assert_eq!(base, Some(q(30000, 1001)), "{codec}");
        }
    }

    #[test]
    fn measures_media_recorder_webm() {
        // ffprobe: 30/1 and 30/1 for regular timestamps; avg_frame_rate 0/0
        // and r_frame_rate 30/1 for timestamps with jitter.
        let (stream, codec) = video("vp8", q(1, 1000), None);
        let mut timing = TimingState::default();
        let packets = WEBM_VP8_30.iter().map(|&pts| PacketTime {
            pts: Some(pts),
            ..PacketTime::default()
        });
        fill(VideoFormat::Webm, &stream, &codec, &mut timing, packets);
        let (avg, base, guessed) = rates(VideoFormat::Webm, stream.clone(), &codec, &timing);
        assert_eq!(avg, Some(q(30, 1)));
        assert_eq!(base, Some(q(30, 1)));
        assert_eq!(guessed, Some(q(30, 1)));

        let mut timing = TimingState::default();
        let packets = WEBM_VP8_JITTER.iter().map(|&pts| PacketTime {
            pts: Some(pts),
            ..PacketTime::default()
        });
        fill(VideoFormat::Webm, &stream, &codec, &mut timing, packets);
        let (avg, base, _) = rates(VideoFormat::Webm, stream, &codec, &timing);
        assert_eq!(avg, None);
        assert_eq!(base, Some(q(30, 1)));
    }

    #[test]
    fn measures_soft_telecine_mpeg2() {
        // Soft telecine: 23.976 film coded as 30000/1001 with
        // repeat_first_field on every other frame (repeat_pict 2 and 1).
        // FFmpeg gives avg_frame_rate 30000/1001: a frame with repeat_pict 2
        // counts 3 fields and lasts 3/(2F), rounded down to 4504 ticks.
        // MPEG-TS also prefers the codec rate; MPEG-PS measures it.
        for format in [VideoFormat::MpegTs, VideoFormat::MpegPs] {
            let (stream, codec) = video("mpeg2video", q(1, 90000), Some(q(30000, 1001)));
            let mut timing = TimingState::default();
            let mut dts = 0;
            for i in 0..60 {
                let repeat_pict = if i % 2 == 0 { 2 } else { 1 };
                let packet = with_parser(dts, dts, repeat_pict);
                dts += if repeat_pict == 2 {
                    4504 + i % 4 / 2
                } else {
                    3003
                };
                push_packet(format, &stream, &codec, &mut timing, packet, false);
            }
            let (avg, _, _) = rates(format, stream, &codec, &timing);
            assert_eq!(avg, Some(q(30000, 1001)), "{format:?}");
        }
    }

    #[test]
    fn measures_mp4_window_for_base_rate() {
        // An MP4 with dropped frames: `stts` is not uniform, so FFmpeg
        // measures r_frame_rate over the window. ffprobe: 30/1, and the
        // average 3390/119 from `stts`.
        let (stream, codec) = video("h264", q(1, 15360), Some(q(30, 1)));
        let mut timing = TimingState {
            demuxer_frame_rate: Some(q(3390, 119)),
            ..TimingState::default()
        };
        assert!(needs_window(&timing));
        let packets = MP4_VFR.iter().map(|&(pts, dts)| PacketTime {
            dts: Some(dts),
            pts: Some(pts),
            duration: Some(512),
            repeat_pict: Some(1),
            ..PacketTime::default()
        });
        fill(VideoFormat::Mp4, &stream, &codec, &mut timing, packets);
        let (avg, base, _) = rates(VideoFormat::Mp4, stream, &codec, &timing);
        assert_eq!(avg, Some(q(3390, 119)));
        assert_eq!(base, Some(q(30, 1)));
    }

    #[test]
    fn stops_at_the_stream_time_limit() {
        // A 1 fps H.264 stream in MPEG-TS reaches 7 s before 20 intervals.
        let (stream, codec) = video("h264", q(1, 90000), Some(q(1, 1)));
        let mut timing = TimingState::default();
        let mut states = Vec::new();
        for i in 0..30 {
            let packet = with_parser(i * 90000, i * 90000, 1);
            let state = push_packet(
                VideoFormat::MpegTs,
                &stream,
                &codec,
                &mut timing,
                packet,
                false,
            );
            states.push(state);
            if state == WindowState::Stop {
                break;
            }
        }
        // Packets 2 to 8 add 7 s; the 9th packet would see t = 7 s.
        assert_eq!(states.len(), 9);
        assert_eq!(timing.window.len(), 9);
        assert_eq!(states.last(), Some(&WindowState::Stop));
        assert_eq!(
            push_packet(
                VideoFormat::MpegTs,
                &stream,
                &codec,
                &mut timing,
                with_parser(0, 0, 1),
                false
            ),
            WindowState::Stop
        );
    }

    #[test]
    fn keeps_container_rates() {
        // Matroska DefaultDuration: both rates come from the container and
        // no window is needed.
        let (stream, codec) = video("h264", q(1, 1000), Some(q(30000, 1001)));
        let (avg, base) = matroska_default_duration_rates(33_366_667);
        let timing = TimingState {
            demuxer_frame_rate: avg,
            demuxer_base_rate: base,
            ..TimingState::default()
        };
        assert!(!needs_window(&timing));
        let (avg, base, guessed) = rates(VideoFormat::Matroska, stream, &codec, &timing);
        assert_eq!(avg, Some(q(30000, 1001)));
        assert_eq!(base, Some(q(30000, 1001)));
        assert_eq!(guessed, Some(q(30000, 1001)));
    }

    #[test]
    fn leaves_rates_unset_without_window() {
        // firstPackets: false for MPEG-TS: no measured rates.
        let (stream, codec) = video("h264", q(1, 90000), None);
        let timing = TimingState::default();
        let (avg, base, guessed) = rates(VideoFormat::MpegTs, stream, &codec, &timing);
        assert_eq!((avg, base, guessed), (None, None, None));
    }

    #[test]
    fn falls_back_to_the_time_base() {
        // VP9 with one DTS interval in MPEG-TS: no standard rate (it needs 2
        // intervals), no codec rate.
        let (stream, codec) = video("vp9", q(1, 90000), None);
        let mut timing = TimingState::default();
        for i in 0..2 {
            let packet = PacketTime {
                dts: Some(i * 3000),
                pts: Some(i * 3000),
                ..PacketTime::default()
            };
            push_packet(
                VideoFormat::MpegTs,
                &stream,
                &codec,
                &mut timing,
                packet,
                false,
            );
        }
        let (avg, base, _) = rates(VideoFormat::MpegTs, stream, &codec, &timing);
        assert_eq!(avg, None);
        assert_eq!(base, Some(q(90000, 1)));
    }

    #[test]
    fn fills_the_scan_average() {
        let (stream, codec) = video("vp8", q(1, 1000), None);
        let mut pts = vec![0, 33, 67, 67, 100, 133];
        let timing = TimingState {
            scan_pts: ScanPts::from_pts(&mut pts),
            ..TimingState::default()
        };
        assert_eq!(
            timing.scan_pts,
            Some(ScanPts {
                distinct: 5,
                min: 0,
                max: 133
            })
        );
        let (avg, base, _) = rates(VideoFormat::Webm, stream, &codec, &timing);
        assert_eq!(avg, Some(q(4000, 133)));
        assert_eq!(base, None);
        assert_eq!(ScanPts::from_pts(&mut []), None);
    }

    #[test]
    fn chooses_variable_frame_rate() {
        let (mut stream, mut codec) = video("h264", q(1, 90000), None);
        codec.fixed_frame_rate = Some(false);
        let mut timing = TimingState::default();
        finish(VideoFormat::MpegTs, &mut stream, &codec, &timing);
        assert_eq!(stream.video().unwrap().variable_frame_rate, Some(true));

        // The container rule wins.
        let (mut stream, _) = video("h264", q(1, 90000), None);
        timing.container_vfr = Some(false);
        finish(VideoFormat::Mp4, &mut stream, &codec, &timing);
        assert_eq!(stream.video().unwrap().variable_frame_rate, Some(false));

        // No value for MPEG-1 in MPEG-PS, and for H.264 with a fixed rate.
        let (mut stream, _) = video("mpeg1video", q(1, 90000), None);
        timing.container_vfr = None;
        finish(VideoFormat::MpegPs, &mut stream, &codec, &timing);
        assert_eq!(stream.video().unwrap().variable_frame_rate, None);
        let (mut stream, _) = video("h264", q(1, 90000), None);
        codec.fixed_frame_rate = Some(true);
        finish(VideoFormat::MpegTs, &mut stream, &codec, &timing);
        assert_eq!(stream.video().unwrap().variable_frame_rate, None);
    }

    #[test]
    fn survives_extreme_values() {
        let values = [i64::MIN, -1, 0, 1, i64::MAX];
        for time_base in [q(1, 90000), q(i64::MAX, 1), q(1, i64::MAX), q(1001, 30000)] {
            for rate in [
                None,
                Some(q(i64::MAX, 1)),
                Some(q(1, i64::MAX)),
                Some(q(25, 1)),
            ] {
                for codec in ["h264", "vp9", "mpeg2video"] {
                    let (stream, mut state) = video(codec, time_base, rate);
                    state.fixed_frame_rate = Some(false);
                    let mut timing = TimingState {
                        demuxer_base_rate: rate,
                        scan_pts: Some(ScanPts {
                            distinct: u64::MAX,
                            min: i64::MIN,
                            max: i64::MAX,
                        }),
                        ..TimingState::default()
                    };
                    for (i, &dts) in values.iter().cycle().take(60).enumerate() {
                        let packet = PacketTime {
                            dts: (i % 3 != 0).then_some(dts),
                            pts: Some(values[i % 4]),
                            duration: Some(values[i % 5]),
                            repeat_pict: [None, Some(i32::MIN), Some(i32::MAX), Some(1)][i % 4],
                            size: 0,
                        };
                        push_packet(
                            VideoFormat::MpegTs,
                            &stream,
                            &state,
                            &mut timing,
                            packet,
                            false,
                        );
                    }
                    let mut stream = stream;
                    finish(VideoFormat::MpegTs, &mut stream, &state, &timing);
                }
            }
        }
    }

    #[test]
    fn ignores_other_streams() {
        let mut stream = Stream::new(StreamKind::Audio);
        stream.time_base = Some(q(1, 48000));
        let codec = CodecState::default();
        let mut timing = TimingState::default();
        let state = push_packet(
            VideoFormat::Mp4,
            &stream,
            &codec,
            &mut timing,
            PacketTime::default(),
            false,
        );
        assert_eq!(state, WindowState::Complete);
        finish(VideoFormat::Mp4, &mut stream, &codec, &timing);
    }
}
