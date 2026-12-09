//! The frame rate rules: the average, base, and guessed frame rates of
//! FFmpeg, and the variable-frame-rate rules of MediaInfo.
//!
//! A demuxer fills a [`TimingState`] for each video stream: the rates that
//! the container stores, the packets of the analysis window, and the result
//! of the variable-frame-rate rule of the container. The finish step of
//! [`crate::demux`] then calls [`finish`].

use crate::VideoFormat;
use crate::codec::CodecState;
use crate::info::{Rational, Stream};

/// The timing of one packet of the analysis window, in time-base units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct PacketTime {
    /// The decoding timestamp.
    pub(crate) dts: Option<i64>,
    /// The presentation timestamp.
    pub(crate) pts: Option<i64>,
    /// The duration that the container stores. `None` when the container
    /// stores none (MPEG-TS/PS PES packets, Matroska SimpleBlocks without
    /// `DefaultDuration`, FLV tags).
    pub(crate) duration: Option<i64>,
    /// `repeat_pict` of the FFmpeg parser, or `None` when FFmpeg has no
    /// parser for the codec.
    pub(crate) repeat_pict: Option<i32>,
    /// The size of the packet in bytes.
    pub(crate) size: u32,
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
    /// The packets of the analysis window, in decoding order.
    pub(crate) window: Vec<PacketTime>,
    /// The result of the variable-frame-rate rule of the container.
    pub(crate) container_vfr: Option<bool>,
}

/// Fills the frame rates and `variable_frame_rate` of a video stream.
pub(crate) fn finish(
    _format: VideoFormat,
    stream: &mut Stream,
    _codec: &CodecState,
    timing: &TimingState,
) {
    let Some(video) = stream.video_mut() else {
        return;
    };
    if video.frame_rate.is_none() {
        video.frame_rate = timing.demuxer_frame_rate;
    }
    if video.base_frame_rate.is_none() {
        video.base_frame_rate = timing.demuxer_base_rate;
    }
    if video.variable_frame_rate.is_none() {
        video.variable_frame_rate = timing.container_vfr;
    }
}
