//! The timestamps that FFmpeg gives a parsed frame: `compute_pkt_fields`
//! of libavformat/demux.c (FFmpeg 7.0.2).
//!
//! The parser gives a frame the timestamps of its PES packet, or none when
//! the PES packet has none or another frame took them. For codecs with one
//! output frame for each input frame (MPEG-1/2 and MPEG-4 Part 2), FFmpeg
//! then fills the missing DTS and PTS from the previous frames and the
//! frame durations. ffprobe shows these values, and the frame rate rules
//! use them. For H.264, HEVC, and VVC, FFmpeg fills nothing.

/// `RELATIVE_TS_BASE`: the DTS of a stream before its first timestamp.
pub(super) const RELATIVE_TS_BASE: i64 = i64::MAX - (1 << 48);

/// `is_relative`.
pub(super) fn is_relative(ts: i64) -> bool {
    ts > RELATIVE_TS_BASE - (1 << 48)
}

/// The number of bits of the MPEG timestamps (`pts_wrap_bits`).
const WRAP_BITS: u32 = 33;

/// The state of `compute_pkt_fields` for one stream.
#[derive(Clone, Debug)]
pub(crate) struct Fields {
    /// The codec has one output frame for each input frame.
    onein_oneout: bool,
    cur_dts: i64,
    first_dts: Option<i64>,
    last_ip_pts: Option<i64>,
    last_ip_duration: i64,
    /// `avctx->has_b_frames` is above 0.
    has_b_frames: bool,
    dts_ordered: u32,
    dts_misordered: u32,
    last_dts_for_order_check: Option<i64>,
}

/// What `compute_pkt_fields` needs to know about a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrameInfo {
    /// The parser found a B picture.
    pub(crate) b_picture: bool,
    /// The decoder reports B-frames (`has_b_frames`), from the frames
    /// before this one.
    pub(crate) has_b_frames: bool,
    /// The duration of the frame in time-base units, or 0.
    pub(crate) duration: i64,
}

impl Fields {
    /// The state of a stream whose codec is `codec`.
    pub(crate) fn new(codec: &str) -> Self {
        Self {
            onein_oneout: !matches!(codec, "h264" | "hevc" | "vvc"),
            cur_dts: RELATIVE_TS_BASE,
            first_dts: None,
            last_ip_pts: None,
            last_ip_duration: 0,
            has_b_frames: false,
            dts_ordered: 0,
            dts_misordered: 0,
            last_dts_for_order_check: None,
        }
    }

    /// Returns the PTS and DTS of a video frame after `compute_pkt_fields`.
    pub(crate) fn video(
        &mut self,
        mut pts: Option<i64>,
        mut dts: Option<i64>,
        frame: FrameInfo,
    ) -> (Option<i64>, Option<i64>) {
        if let Some(d) = dts {
            if pts == Some(d)
                && let Some(last) = self.last_dts_for_order_check
            {
                if last <= d {
                    self.dts_ordered += 1;
                } else {
                    self.dts_misordered += 1;
                }
                if self.dts_ordered + self.dts_misordered > 250 {
                    self.dts_ordered >>= 1;
                    self.dts_misordered >>= 1;
                }
            }
            self.last_dts_for_order_check = Some(d);
            if self.dts_ordered < 8 * self.dts_misordered && pts == Some(d) {
                dts = None;
            }
        }
        if frame.has_b_frames || frame.b_picture {
            self.has_b_frames = true;
        }
        let delayed_codec = self.has_b_frames;
        let mut presentation_delayed = delayed_codec && !frame.b_picture;
        if let (Some(p), Some(d)) = (pts, dts) {
            let half = 1i64 << (WRAP_BITS - 1);
            if d.checked_sub(half).is_some_and(|x| x > p) {
                if is_relative(self.cur_dts) || d - half > self.cur_dts {
                    dts = Some(d - (1 << WRAP_BITS));
                } else {
                    pts = Some(p + (1 << WRAP_BITS));
                }
            }
        }
        if delayed_codec && dts.is_some() && dts == pts && presentation_delayed {
            dts = None;
        }
        if let (Some(p), Some(d)) = (pts, dts)
            && p > d
        {
            presentation_delayed = true;
        }
        let duration = frame.duration;
        if self.onein_oneout {
            if presentation_delayed {
                if dts.is_none() {
                    dts = self.last_ip_pts;
                }
                self.update_initial(dts);
                if dts.is_none() {
                    dts = Some(self.cur_dts);
                }
                if self.last_ip_duration == 0 && duration >= 0 && duration <= i64::from(i32::MAX) {
                    self.last_ip_duration = duration;
                }
                if let Some(d) = dts {
                    self.cur_dts = d.saturating_add(self.last_ip_duration);
                }
                if duration >= 0 && duration <= i64::from(i32::MAX) {
                    self.last_ip_duration = duration;
                }
                self.last_ip_pts = pts;
            } else if pts.is_some() || dts.is_some() || duration > 0 {
                if pts.is_none() {
                    pts = dts;
                }
                self.update_initial(pts);
                if pts.is_none() {
                    pts = Some(self.cur_dts);
                }
                dts = pts;
                if let Some(p) = pts
                    && duration >= 0
                {
                    self.cur_dts = p.saturating_add(duration);
                }
            }
        } else {
            self.update_initial(dts);
        }
        if let Some(d) = dts
            && d > self.cur_dts
        {
            self.cur_dts = d;
        }
        // Relative timestamps stay relative: FFmpeg moves them to the
        // first real DTS later, which does not change their intervals.
        (pts, dts)
    }

    /// `update_initial_timestamps`: the first real DTS replaces the
    /// relative DTS.
    fn update_initial(&mut self, dts: Option<i64>) {
        let Some(dts) = dts else {
            return;
        };
        if self.first_dts.is_some() || is_relative(dts) {
            return;
        }
        self.first_dts = Some(dts.saturating_sub(self.cur_dts.saturating_sub(RELATIVE_TS_BASE)));
        self.cur_dts = dts;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_mpeg2_timestamps() {
        // The packets of a soft-telecine MPEG-2 stream in MPEG-PS, from
        // `ffprobe -show_packets`: I P B B, where two frames have no PES
        // timestamps.
        let mut fields = Fields::new("mpeg2video");
        let frame = |b_picture, has_b_frames, duration| FrameInfo {
            b_picture,
            has_b_frames,
            duration,
        };
        let out = [
            fields.video(Some(49505), Some(45000), frame(false, false, 4504)),
            fields.video(Some(54009), Some(49505), frame(false, true, 3003)),
            fields.video(Some(57012), Some(54009), frame(false, true, 4504)),
            fields.video(None, None, frame(false, true, 3003)),
            fields.video(Some(64520), Some(61516), frame(false, true, 4504)),
        ];
        assert_eq!(out[3], (None, Some(57012)));
        assert_eq!(out[4], (Some(64520), Some(61516)));
    }

    #[test]
    fn fills_relative_timestamps() {
        // Without timestamps, the DTS counts the durations from the
        // relative base.
        let mut fields = Fields::new("mpeg2video");
        let info = FrameInfo {
            duration: 3003,
            ..FrameInfo::default()
        };
        let (_, a) = fields.video(None, None, info);
        let (_, b) = fields.video(None, None, info);
        assert_eq!(b.unwrap() - a.unwrap(), 3003);
        // H.264 gets nothing.
        let mut fields = Fields::new("h264");
        assert_eq!(fields.video(None, None, info), (None, None));
        assert_eq!(fields.video(Some(10), Some(5), info), (Some(10), Some(5)));
    }
}
