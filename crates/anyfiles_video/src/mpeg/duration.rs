//! The start times and durations of MPEG-TS and MPEG-PS files:
//! `estimate_timings_from_pts`, `update_stream_timings`, and
//! `fill_all_stream_timings` of libavformat/demux.c (FFmpeg 7.0.2), and the
//! fallback of §5 Duration.

use std::collections::VecDeque;

/// `DURATION_MAX_READ_SIZE`: the payload bytes of the first end pass.
pub(crate) const END_READ_SIZE: u64 = 250_000;

/// `DURATION_MAX_RETRY`.
pub(crate) const END_RETRIES: u32 = 6;

/// The file bytes before the end that the last end pass reads.
pub(crate) const END_MAX_BYTES: u64 = END_READ_SIZE << END_RETRIES;

/// `AV_TIME_BASE`.
const TIME_BASE_US: i64 = 1_000_000;

/// A duration above this many microseconds is not trusted (§5 Duration).
const MAX_DURATION_US: i64 = 24 * 3600 * TIME_BASE_US;

/// A PES packet of the end passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EndPacket {
    /// The file offset where the packet starts.
    pub(crate) offset: u64,
    /// The stream index.
    pub(crate) stream: usize,
    /// The PTS after the wrap correction.
    pub(crate) pts: Option<i64>,
    /// The payload size.
    pub(crate) size: u64,
}

/// The PES packets near the end of a file that is read to its end in one
/// pass (a forward-only input, or an input of unknown size). Keeps the
/// packets of the last [`END_MAX_BYTES`] bytes.
#[derive(Clone, Debug, Default)]
pub(crate) struct EndPackets {
    packets: VecDeque<EndPacket>,
}

impl EndPackets {
    /// Adds a packet, and drops the packets that are too far from it.
    pub(crate) fn push(&mut self, packet: EndPacket) {
        let keep_from = packet.offset.saturating_sub(END_MAX_BYTES + (1 << 20));
        while self.packets.front().is_some_and(|p| p.offset < keep_from) {
            self.packets.pop_front();
        }
        self.packets.push_back(packet);
    }

    /// The packets that start at or after `offset`, in file order.
    pub(crate) fn from(&self, offset: u64) -> impl Iterator<Item = &EndPacket> {
        self.packets.iter().filter(move |p| p.offset >= offset)
    }
}

/// The timing of one stream for the duration rules, in time-base units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StreamTiming {
    /// The stream is an audio or video stream.
    pub(crate) media: bool,
    /// The stream is a subtitle or data stream (`is_text`).
    pub(crate) text: bool,
    /// The time base, as (numerator, denominator).
    pub(crate) time_base: (i64, i64),
    /// `st->start_time`.
    pub(crate) start: Option<i64>,
    /// `first_dts`, when the stream has no start time.
    pub(crate) first_dts: Option<i64>,
    /// The duration of one packet at the end, as `compute_frame_duration`
    /// gives it without a parser.
    pub(crate) packet_duration: i64,
    /// `st->duration`.
    pub(crate) duration: Option<i64>,
    /// `info->last_duration`.
    pub(crate) last_duration: i64,
}

impl StreamTiming {
    /// The duration rule of `estimate_timings_from_pts` for one packet.
    /// Returns `true` when the packet counts (`found_duration`).
    pub(crate) fn end_packet(&mut self, pts: Option<i64>) -> bool {
        let Some(pts) = pts else {
            return false;
        };
        let Some(base) = self.start.or(self.first_dts) else {
            return false;
        };
        let duration = pts
            .saturating_add(self.packet_duration)
            .saturating_sub(base);
        if duration > 0 {
            // The largest jump between two end durations: 60 s.
            let max_jump = 60i64.saturating_mul(self.time_base.1) / self.time_base.0.max(1);
            let jump_ok = duration.saturating_sub(self.last_duration).saturating_abs() < max_jump;
            if self.duration.is_none()
                || self.last_duration <= 0
                || (self.duration.is_some_and(|d| d < duration) && jump_ok)
            {
                self.duration = Some(duration);
            }
            self.last_duration = duration;
        }
        true
    }
}

/// Runs the end passes of `estimate_timings_from_pts` over `read`, which
/// gives the packets from a file offset. `size` is the file size.
pub(crate) fn end_passes(
    streams: &mut [StreamTiming],
    size: u64,
    mut read: impl FnMut(u64, &mut dyn FnMut(&EndPacket) -> bool) -> crate::input::Result<()>,
) -> crate::input::Result<()> {
    let mut found = false;
    let mut retry = 0u32;
    loop {
        let is_end_before = found;
        let offset = size.saturating_sub(END_READ_SIZE << retry);
        let limit = END_READ_SIZE << retry.saturating_sub(1);
        let mut read_size = 0u64;
        read(offset, &mut |packet| {
            if read_size >= limit {
                return false;
            }
            read_size = read_size.saturating_add(packet.size);
            if let Some(stream) = streams.get_mut(packet.stream)
                && stream.end_packet(packet.pts)
            {
                found = true;
            }
            true
        })?;
        let is_end = is_end_before || streams.iter().all(|s| !s.media || s.duration.is_some());
        retry += 1;
        if is_end || offset == 0 || retry > END_RETRIES {
            return Ok(());
        }
    }
}

/// `av_rescale_rnd` with `AV_ROUND_NEAR_INF`.
pub(crate) fn rescale(a: i64, b: i64, c: i64) -> i64 {
    if c <= 0 {
        return 0;
    }
    let product = i128::from(a) * i128::from(b);
    let c = i128::from(c);
    let r = if product < 0 {
        -((-product + c / 2) / c)
    } else {
        (product + c / 2) / c
    };
    i64::try_from(r).unwrap_or(if r < 0 { i64::MIN } else { i64::MAX })
}

/// `av_rescale_q(ts, time_base, AV_TIME_BASE_Q)`.
fn to_us(ts: i64, (num, den): (i64, i64)) -> i64 {
    rescale(ts, num.saturating_mul(TIME_BASE_US), den)
}

/// The result of `update_stream_timings`, in microseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileTiming {
    /// `ic->start_time`.
    pub(crate) start_us: Option<i64>,
    /// `ic->duration`.
    pub(crate) duration_us: Option<i64>,
}

/// `update_stream_timings` without programs (one program gives the same
/// result).
pub(crate) fn file_timing(streams: &[StreamTiming]) -> FileTiming {
    let mut start = i64::MAX;
    let mut start_text = i64::MAX;
    let mut end = i64::MIN;
    let mut end_text = i64::MIN;
    let mut duration = i64::MIN;
    let mut duration_text = i64::MIN;
    for s in streams {
        if s.time_base.1 == 0 {
            continue;
        }
        if let Some(st) = s.start {
            let start1 = to_us(st, s.time_base);
            if s.text {
                start_text = start_text.min(start1);
            } else {
                start = start.min(start1);
            }
            if let Some(d) = s.duration {
                let end1 = to_us(d, s.time_base).saturating_add(start1);
                if s.text {
                    end_text = end_text.max(end1);
                } else {
                    end = end.max(end1);
                }
            }
        }
        if let Some(d) = s.duration {
            let d1 = to_us(d, s.time_base);
            if s.text {
                duration_text = duration_text.max(d1);
            } else {
                duration = duration.max(d1);
            }
        }
    }
    if start == i64::MAX
        || (start > start_text && (start as i128 - start_text as i128) < TIME_BASE_US.into())
    {
        start = start_text;
    }
    if end == i64::MIN || (end < end_text && (end_text as i128 - end as i128) < TIME_BASE_US.into())
    {
        end = end_text;
    }
    if duration == i64::MIN
        || (duration < duration_text
            && (duration_text as i128 - duration as i128) < TIME_BASE_US.into())
    {
        duration = duration_text;
    }
    let mut timing = FileTiming::default();
    if start != i64::MAX {
        timing.start_us = Some(start);
        if end != i64::MIN && end >= start {
            duration = duration.max(end.saturating_sub(start));
        }
    }
    if duration != i64::MIN && duration > 0 {
        timing.duration_us = Some(duration);
    }
    timing
}

/// The §5 fallback: a duration that is unknown, or longer than 24 hours,
/// becomes size × 8 / bitrate when the bitrate of the first packets is
/// known, else unknown.
pub(crate) fn checked_duration(
    duration_us: Option<i64>,
    size: Option<u64>,
    bitrate: Option<u64>,
) -> Option<i64> {
    match duration_us {
        Some(d) if d <= MAX_DURATION_US => Some(d),
        _ => {
            let (size, bitrate) = (size?, bitrate?);
            if bitrate == 0 {
                return None;
            }
            let us = i128::from(size) * 8 * i128::from(TIME_BASE_US) / i128::from(bitrate);
            i64::try_from(us).ok().filter(|&us| us > 0)
        }
    }
}

/// `av_rescale_q(us, AV_TIME_BASE_Q, time_base)`.
pub(crate) fn from_us(us: i64, (num, den): (i64, i64)) -> i64 {
    rescale(us, den, num.saturating_mul(TIME_BASE_US))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(start: i64, packet_duration: i64) -> StreamTiming {
        StreamTiming {
            media: true,
            time_base: (1, 90000),
            start: Some(start),
            packet_duration,
            ..StreamTiming::default()
        }
    }

    #[test]
    fn measures_end_durations() {
        // The H.264 + AAC MPEG-TS fixture: ffprobe gives the video 90000
        // and the audio 65280 ticks, and the file 1.021333 s from 1.458667.
        let mut streams = [stream(133_200, 3600), stream(131_280, 1920)];
        let packets = [
            EndPacket {
                offset: 0,
                stream: 0,
                pts: Some(219_600),
                size: 10,
            },
            EndPacket {
                offset: 10,
                stream: 1,
                pts: Some(194_640),
                size: 10,
            },
        ];
        end_passes(&mut streams, 24_000, |offset, f| {
            for p in packets.iter().filter(|p| p.offset >= offset) {
                if !f(p) {
                    break;
                }
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(streams[0].duration, Some(90_000));
        assert_eq!(streams[1].duration, Some(65_280));
        let timing = file_timing(&streams);
        assert_eq!(timing.start_us, Some(1_458_667));
        assert_eq!(timing.duration_us, Some(1_021_333));
    }

    #[test]
    fn ignores_jumps_back() {
        let mut s = stream(0, 0);
        assert!(s.end_packet(Some(900_000)));
        // A jump of more than 60 s is not taken, but it becomes the last
        // duration.
        s.end_packet(Some(90_000_000));
        assert_eq!(s.duration, Some(900_000));
        s.end_packet(Some(90_000_100));
        assert_eq!(s.duration, Some(90_000_100));
        assert!(!s.end_packet(None));
    }

    #[test]
    fn falls_back_to_the_bitrate() {
        assert_eq!(checked_duration(Some(5), None, None), Some(5));
        let day = MAX_DURATION_US + 1;
        assert_eq!(
            checked_duration(Some(day), Some(1000), Some(8000)),
            Some(1_000_000)
        );
        assert_eq!(checked_duration(None, Some(1000), None), None);
        assert_eq!(checked_duration(None, Some(1000), Some(0)), None);
        assert_eq!(from_us(1_000_000, (1, 90000)), 90000);
        assert_eq!(rescale(-3, 1, 2), -2);
    }

    #[test]
    fn keeps_recent_end_packets() {
        let mut packets = EndPackets::default();
        for i in 0..100u64 {
            packets.push(EndPacket {
                offset: i << 20,
                stream: 0,
                pts: None,
                size: 1,
            });
        }
        assert!(packets.packets.len() < 30);
        assert_eq!(packets.from(99 << 20).count(), 1);
    }
}
