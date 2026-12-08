//! The frame rate rules of FFmpeg 7.0.2: the analysis loop of
//! `avformat_find_stream_info`, `compute_frame_duration`, `ff_rfps_add_frame`,
//! `ff_rfps_calculate` (libavformat/demux.c), and `av_guess_frame_rate`
//! (libavformat/avformat.c).
//!
//! Rates are `(numerator, denominator)` pairs as in FFmpeg. A pair with a
//! numerator of 0 is "not set".

use super::PacketTime;

/// `INT_MAX`, the limit of most `av_reduce` calls.
pub(super) const INT_MAX: i64 = i32::MAX as i64;

/// `MAX_STD_TIMEBASES` of libavformat/demux.h.
const MAX_STD_TIMEBASES: usize = 30 * 12 + 30 + 3 + 6;

/// `MAX_REORDER_DELAY` of libavformat/avformat.h.
pub(super) const MAX_REORDER_DELAY: usize = 16;

/// `max_ts_probe`: the packets that FFmpeg reads while it waits for the
/// first timestamp of a stream.
const MAX_TS_PROBE: u64 = 50;

/// `AV_TIME_BASE`.
const AV_TIME_BASE: i128 = 1_000_000;

/// The error sums of `ff_rfps_add_frame`: `[j][0]` sums the errors and
/// `[j][1]` the squared errors, for each standard rate.
type ErrorSums = [[[f64; MAX_STD_TIMEBASES]; 2]; 2];

/// The greatest common divisor, as `av_gcd`.
fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `av_reduce`: the fraction `num / den` reduced, or the nearest fraction
/// whose terms are at most `max` (continued fractions).
pub(super) fn av_reduce(num: i128, den: i128, max: i64) -> (i64, i64) {
    let max = u128::try_from(max).unwrap_or(0);
    let negative = (num < 0) != (den < 0);
    let mut num = num.unsigned_abs();
    let mut den = den.unsigned_abs();
    let gcd = gcd_u128(num, den);
    if let (Some(n), Some(d)) = (num.checked_div(gcd), den.checked_div(gcd)) {
        (num, den) = (n, d);
    }
    let (mut a0n, mut a0d) = (0u128, 1u128);
    let (mut a1n, mut a1d) = (1u128, 0u128);
    if num <= max && den <= max {
        (a1n, a1d) = (num, den);
        den = 0;
    }
    while den != 0 {
        let x = num / den;
        let next_den = num - den * x;
        let a2n = x.saturating_mul(a1n).saturating_add(a0n);
        let a2d = x.saturating_mul(a1d).saturating_add(a0d);
        if a2n > max || a2d > max {
            let mut x = x;
            if let Some(limit) = (max - a0n).checked_div(a1n) {
                x = limit;
            }
            if let Some(limit) = (max - a0d).checked_div(a1d) {
                x = x.min(limit);
            }
            let lhs = den.saturating_mul((2 * x).saturating_mul(a1d).saturating_add(a0d));
            if lhs > num.saturating_mul(a1d) {
                (a1n, a1d) = (x * a1n + a0n, x * a1d + a0d);
            }
            break;
        }
        (a0n, a0d) = (a1n, a1d);
        (a1n, a1d) = (a2n, a2d);
        num = den;
        den = next_den;
    }
    // Both terms are at most `max`, which fits in i64.
    let a1n = i64::try_from(a1n).unwrap_or(i64::MAX);
    let a1d = i64::try_from(a1d).unwrap_or(i64::MAX);
    (if negative { -a1n } else { a1n }, a1d)
}

/// `av_d2q`: the fraction nearest to `d` whose terms are at most `max`.
pub(super) fn av_d2q(d: f64, max: i64) -> (i64, i64) {
    if d.is_nan() {
        return (0, 0);
    }
    if d.abs() > (INT_MAX + 3) as f64 {
        return (if d < 0.0 { -1 } else { 1 }, 0);
    }
    // The exponent of `frexp`: d = m × 2^e with 0.5 ≤ |m| < 1.
    let biased = ((d.to_bits() >> 52) & 0x7ff) as i64;
    let exponent = if d == 0.0 || biased == 0 {
        0
    } else {
        biased - 1022
    };
    let exponent = (exponent - 1).max(0);
    let den = 1i128 << (62 - exponent);
    let num = (d * den as f64 + 0.5).floor() as i128;
    let mut result = av_reduce(num, den, max);
    if (result.0 == 0 || result.1 == 0) && d != 0.0 && max > 0 && max < INT_MAX {
        result = av_reduce(num, den, INT_MAX);
    }
    result
}

/// `av_q2d`.
pub(super) fn q2d((num, den): (i64, i64)) -> f64 {
    num as f64 / den as f64
}

/// `av_rescale_rnd` with `AV_ROUND_NEAR_INF` and a positive `c`.
fn rescale_near(a: i128, b: i128, c: i128) -> i128 {
    if c <= 0 {
        return 0;
    }
    let product = a.saturating_mul(b);
    if product < 0 {
        -((-product).saturating_add(c / 2) / c)
    } else {
        product.saturating_add(c / 2) / c
    }
}

/// `get_std_framerate`: the standard rate `i` in units of 1/(12 × 1001)
/// frames per second.
fn std_framerate(i: usize) -> i64 {
    let i = i as i64;
    if i < 30 * 12 {
        return (i + 1) * 1001;
    }
    let i = i - 30 * 12;
    if i < 30 {
        return (i + 31) * 1001 * 12;
    }
    let i = i - 30;
    if i < 3 {
        return [80, 120, 240][i as usize] * 1001 * 12;
    }
    let i = i - 3;
    [24, 30, 60, 12, 15, 48][(i as usize).min(5)] * 1000 * 12
}

/// The inputs of the FFmpeg rules for one video stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Params {
    /// The stream time base. Both terms are positive.
    pub(super) time_base: (i64, i64),
    /// The codec frame rate F (`avctx->framerate`), positive.
    pub(super) codec_rate: Option<(i64, i64)>,
    /// The codec has `AV_CODEC_PROP_FIELDS`.
    pub(super) fields: bool,
    /// The demuxer `r_frame_rate`.
    pub(super) demuxer_base: Option<(i64, i64)>,
    /// The demuxer `avg_frame_rate`.
    pub(super) demuxer_avg: Option<(i64, i64)>,
    /// `tb_unreliable`.
    pub(super) unreliable: bool,
    /// `fps_analyze_framecount`.
    pub(super) frame_target: u64,
    /// `max_stream_analyze_duration` in microseconds.
    pub(super) limit_us: i64,
    /// `prefer_codec_framerate` (MPEG-TS).
    pub(super) prefer_codec_rate: bool,
}

impl Params {
    /// `compute_frame_duration` for a video packet, as `(num, den)` seconds.
    fn frame_duration(&self, repeat_pict: Option<i32>) -> Option<(i64, i64)> {
        let has_parser = repeat_pict.is_some();
        if let Some((num, den)) = self.demuxer_base
            && (!has_parser || self.codec_rate.is_none())
        {
            return Some((den, num));
        }
        let (tb_num, tb_den) = self.time_base;
        if i128::from(tb_num) * 1000 > i128::from(tb_den) {
            return Some(self.time_base);
        }
        let (rate_num, rate_den) = self.codec_rate?;
        if i128::from(rate_den) * 1000 <= i128::from(rate_num) {
            return None;
        }
        let ticks = if self.fields { 2 } else { 1 };
        let (mut num, mut den) = av_reduce(rate_den.into(), i128::from(rate_num) * ticks, INT_MAX);
        if let Some(repeat_pict) = repeat_pict
            && repeat_pict != 0
        {
            (num, den) = av_reduce(
                i128::from(num) * (1 + i128::from(repeat_pict)),
                den.into(),
                INT_MAX,
            );
        }
        // A codec with fields needs a parser for the duration.
        if self.fields && !has_parser {
            return None;
        }
        (num > 0 && den > 0).then_some((num, den))
    }

    /// The duration of a packet after `compute_pkt_fields`: the stored
    /// duration, else the frame duration rounded down to whole ticks.
    pub(super) fn packet_duration(&self, packet: &PacketTime) -> i64 {
        let stored = packet.duration.unwrap_or(0);
        if stored > 0 {
            return stored;
        }
        let Some((num, den)) = self.frame_duration(packet.repeat_pict) else {
            return stored;
        };
        let (tb_num, tb_den) = self.time_base;
        let b = i128::from(num) * i128::from(tb_den);
        let c = i128::from(den) * i128::from(tb_num);
        if c <= 0 {
            return stored;
        }
        i64::try_from(b / c).unwrap_or(i64::MAX)
    }

    /// The fields that a packet adds to `codec_info_duration_fields`.
    fn packet_fields(&self, packet: &PacketTime) -> i64 {
        match packet.repeat_pict {
            Some(repeat_pict) if self.fields => i64::from(repeat_pict) + 1,
            _ => 2,
        }
    }

    /// `r_frame_rate` when nothing else sets it: the codec frame rate × 2
    /// for codecs with fields when the time base is fine enough, else
    /// 1/time base.
    pub(super) fn fallback_base(&self) -> (i64, i64) {
        let (tb_num, tb_den) = self.time_base;
        if let Some((num, den)) = self.codec_rate {
            let mul = if self.fields { 2 } else { 1 };
            let (num, den) = av_reduce(i128::from(num) * mul, den.into(), INT_MAX);
            // time_base <= 1/fr
            if num != 0
                && den != 0
                && i128::from(tb_num) * i128::from(num) <= i128::from(tb_den) * i128::from(den)
            {
                return (num, den);
            }
        }
        (tb_den, tb_num)
    }

    /// `av_guess_frame_rate`.
    pub(super) fn guess(
        &self,
        base: Option<(i64, i64)>,
        avg: Option<(i64, i64)>,
    ) -> Option<(i64, i64)> {
        let mut rate = base;
        if let (Some(avg), Some(base)) = (avg, base)
            && avg.0 > 0
            && base.0 > 0
            && q2d(avg) < 70.0
            && q2d(base) > 210.0
        {
            rate = Some(avg);
        }
        if self.fields
            && let Some(codec) = self.codec_rate
            && codec.0 > 0
        {
            let replace = match rate {
                None => true,
                Some(rate) => {
                    // fabs(1 - avg/fr) > 0.1; an unset average gives NaN.
                    let ratio = avg.map_or(f64::NAN, |avg| q2d(avg) / q2d(rate));
                    q2d(codec) < q2d(rate) * 0.7 && (1.0 - ratio).abs() > 0.1
                }
            };
            if replace {
                rate = Some(codec);
            }
        }
        rate
    }
}

/// The state of the analysis loop of `avformat_find_stream_info` for one
/// video stream (`FFStreamInfo` and `codec_info_nb_frames`).
#[derive(Clone, Debug, Default)]
pub(super) struct Analysis {
    /// `codec_info_nb_frames`.
    nb_frames: u64,
    /// `codec_info_duration`, in time-base units.
    duration: i64,
    /// `codec_info_duration_fields`.
    fields: i64,
    /// `fps_first_dts` and `fps_first_dts_idx`.
    fps_first: Option<(i64, u64)>,
    /// `fps_last_dts` and `fps_last_dts_idx`.
    fps_last: Option<(i64, u64)>,
    /// `last_dts` of `ff_rfps_add_frame`.
    last_dts: Option<i64>,
    /// `duration_count`: the DTS intervals.
    count: u64,
    /// `rfps_duration_sum`.
    sum: i64,
    /// `duration_gcd`.
    gcd: i64,
    /// `duration_error`.
    errors: Option<Box<ErrorSums>>,
    /// A packet had a DTS (`first_dts` is set).
    seen_dts: bool,
    /// The stream-time limit ended the loop.
    pub(super) stopped: bool,
}

impl Analysis {
    /// The analyzed stream time `t` that FFmpeg checks against the limit
    /// when the next packet arrives, in microseconds.
    fn time_us(&self, params: &Params) -> i64 {
        let (tb_num, tb_den) = params.time_base;
        let mut t = rescale_near(
            self.duration.into(),
            i128::from(tb_num) * AV_TIME_BASE,
            tb_den.into(),
        );
        if let Some((num, den)) = params.demuxer_avg
            && num > 0
        {
            let frames = rescale_near(
                self.nb_frames.into(),
                i128::from(den) * AV_TIME_BASE,
                num.into(),
            );
            t = t.max(frames);
        }
        if t == 0
            && self.nb_frames > 30
            && let (Some((first, _)), Some((last, _))) = (self.fps_first, self.fps_last)
        {
            let span = last.saturating_sub(first);
            t = t.max(rescale_near(
                span.into(),
                i128::from(tb_num) * AV_TIME_BASE,
                tb_den.into(),
            ));
        }
        i64::try_from(t).unwrap_or(i64::MAX)
    }

    /// Adds one packet of the stream. `dts` is the DTS after
    /// `compute_pkt_fields`. Returns `false` when the stream-time limit ends
    /// the loop before this packet counts.
    pub(super) fn add(&mut self, params: &Params, packet: &PacketTime, dts: Option<i64>) -> bool {
        if self.stopped {
            return false;
        }
        let duration = params.packet_duration(packet);
        let index = self.nb_frames;
        if let Some(dts) = dts {
            self.seen_dts = true;
            if index > 1 {
                self.track_dts(dts, index);
            }
        }
        if index > 1 {
            if self.time_us(params) >= params.limit_us {
                self.stopped = true;
                return false;
            }
            if duration > 0 {
                self.duration = self.duration.saturating_add(duration);
                self.fields = self.fields.saturating_add(params.packet_fields(packet));
            }
        }
        self.rfps_add_frame(params, dts);
        self.nb_frames += 1;
        true
    }

    /// The DTS bookkeeping of the analysis loop: resets on a non-increasing
    /// DTS and on a discontinuity.
    fn track_dts(&mut self, dts: i64, index: u64) {
        if let Some((last, _)) = self.fps_last
            && last >= dts
        {
            self.fps_first = None;
            self.fps_last = None;
        }
        if let (Some((first, first_index)), Some((last, last_index))) =
            (self.fps_first, self.fps_last)
            && last_index > first_index
        {
            let jump = (dts as u64).wrapping_sub(last as u64) / 1000;
            let mean = (last as u64).wrapping_sub(first as u64) / (last_index - first_index);
            if jump > mean {
                self.fps_first = None;
                self.fps_last = None;
            }
        }
        if self.fps_first.is_none() {
            self.fps_first = Some((dts, index));
        }
        self.fps_last = Some((dts, index));
    }

    /// `ff_rfps_add_frame`.
    fn rfps_add_frame(&mut self, params: &Params, ts: Option<i64>) {
        if let (Some(ts), Some(last)) = (ts, self.last_dts)
            && ts > last
            && (ts as i128 - last as i128) < i128::from(i64::MAX)
        {
            let seconds = ts as f64 * q2d(params.time_base);
            let duration = ts - last;
            let errors = self
                .errors
                .get_or_insert_with(|| Box::new([[[0.0; MAX_STD_TIMEBASES]; 2]; 2]));
            for i in 0..MAX_STD_TIMEBASES {
                if errors[0][1][i] < 1e10 {
                    let framerate = std_framerate(i) as f64;
                    let sdts = seconds * framerate / (1001.0 * 12.0);
                    for (j, sums) in errors.iter_mut().enumerate() {
                        let half = j as f64 * 0.5;
                        let ticks = (sdts + half).round_ties_even();
                        let error = sdts - ticks + half;
                        sums[0][i] += error;
                        sums[1][i] += error * error;
                    }
                }
            }
            if self.sum <= i64::MAX - duration {
                self.count += 1;
                self.sum += duration;
            }
            if self.count.is_multiple_of(10) {
                let n = self.count as f64;
                for i in 0..MAX_STD_TIMEBASES {
                    if errors[0][1][i] < 1e10 {
                        let a0 = errors[0][0][i] / n;
                        let error0 = errors[0][1][i] / n - a0 * a0;
                        let a1 = errors[1][0][i] / n;
                        let error1 = errors[1][1][i] / n - a1 * a1;
                        if error0 > 0.04 && error1 > 0.04 {
                            errors[0][1][i] = 2e10;
                            errors[1][1][i] = 2e10;
                        }
                    }
                }
            }
            if self.count > 3 {
                self.gcd = gcd_u128(self.gcd as u128, duration as u128) as i64;
            }
        }
        if ts.is_some() {
            self.last_dts = ts;
        }
    }

    /// The per-stream check at the top of the analysis loop: `true` when
    /// the stream still keeps the loop open.
    pub(super) fn needs_more(&self, params: &Params) -> bool {
        let rates_known = params.demuxer_base.is_some() && params.demuxer_avg.is_some();
        if !rates_known && self.count < params.frame_target {
            return true;
        }
        !self.seen_dts && self.nb_frames < MAX_TS_PROBE
    }

    /// `true` when the next packet of the stream would reach the
    /// stream-time limit `limit_us`.
    pub(super) fn limit_reached(&self, params: &Params, limit_us: i64) -> bool {
        self.stopped || (self.nb_frames > 1 && self.time_us(params) >= limit_us)
    }

    /// `ff_rfps_calculate`: may set `base` (`r_frame_rate`) and `avg`.
    pub(super) fn rfps_calculate(
        &self,
        params: &Params,
        base: &mut Option<(i64, i64)>,
        avg: &mut Option<(i64, i64)>,
    ) {
        let (tb_num, tb_den) = params.time_base;
        let tb = q2d(params.time_base);
        if base.is_none()
            && params.unreliable
            && self.count > 15
            && i128::from(self.gcd) > (i128::from(tb_den) / (500 * i128::from(tb_num))).max(1)
            && self.gcd < i64::MAX / tb_num
        {
            *base = Some(av_reduce(
                tb_den.into(),
                i128::from(tb_num) * i128::from(self.gcd),
                INT_MAX,
            ))
            .filter(|rate| rate.0 != 0);
        }
        if self.count > 1
            && base.is_none()
            && params.unreliable
            && let Some(errors) = &self.errors
        {
            let mut num = 0;
            let mut best_error = 0.01;
            let reference = (tb_den, tb_num);
            let n = self.count as f64;
            for j in 0..MAX_STD_TIMEBASES {
                let rate = std_framerate(j);
                if self.duration != 0 && (self.duration as f64) * tb < (1001.0 * 11.5) / rate as f64
                {
                    continue;
                }
                if self.duration == 0 && rate < 1001 * 12 {
                    continue;
                }
                if tb * self.sum as f64 / n < (1001.0 * 12.0 * 0.8) / rate as f64 {
                    continue;
                }
                for sums in errors.iter() {
                    let a = sums[0][j] / n;
                    let error = sums[1][j] / n - a * a;
                    if error < best_error && best_error > 0.000000001 {
                        best_error = error;
                        num = rate;
                    }
                }
            }
            // Do not increase the rate by more than 1% to match a standard
            // rate.
            if num != 0 && (num as f64) / (12.0 * 1001.0) < 1.01 * q2d(reference) {
                *base = Some(av_reduce(num.into(), 12 * 1001, INT_MAX));
            }
        }
        if avg.is_none()
            && let Some(rate) = *base
            && rate.0 != 0
            && self.sum != 0
            && self.duration <= 0
            && self.count > 2
            && (1.0 / (q2d(rate) * tb) - self.sum as f64 / self.count as f64).abs() <= 1.0
        {
            *avg = Some(rate);
        }
    }

    /// The average frame rate of `avformat_find_stream_info` from the
    /// packet durations, rounded to a standard rate within 1%.
    pub(super) fn estimate_average(&self, params: &Params) -> Option<(i64, i64)> {
        let (tb_num, tb_den) = params.time_base;
        if self.fields == 0 || self.duration == 0 {
            return None;
        }
        if self.duration >= i64::MAX / tb_num / 2
            || self.fields >= i64::MAX / tb_den
            || self.duration < 0
        {
            return None;
        }
        let measured = av_reduce(
            i128::from(self.fields) * i128::from(tb_den),
            i128::from(self.duration) * 2 * i128::from(tb_num),
            60000,
        );
        let mut best_fps = 0;
        let mut best_error = 0.01;
        for j in 0..MAX_STD_TIMEBASES {
            let standard = (std_framerate(j), 12 * 1001);
            let error = (q2d(measured) / q2d(standard) - 1.0).abs();
            if error < best_error {
                best_error = error;
                best_fps = standard.0;
            }
            if params.prefer_codec_rate
                && let Some(codec) = params.codec_rate
            {
                let error = (q2d(codec) / q2d(standard) - 1.0).abs();
                if error < best_error {
                    best_error = error;
                    best_fps = standard.0;
                }
            }
        }
        let rate = if best_fps != 0 {
            av_reduce(best_fps.into(), 12 * 1001, INT_MAX)
        } else {
            measured
        };
        (rate.0 != 0).then_some(rate)
    }
}

/// Derives the DTS of packets that have only a PTS (Matroska), as
/// `compute_pkt_fields` does with its PTS reorder buffer
/// (`select_from_pts_buffer`).
#[derive(Clone, Debug)]
pub(super) struct DtsFromPts {
    /// `pts_buffer`, with `i64::MIN` for `AV_NOPTS_VALUE`.
    buffer: [i64; MAX_REORDER_DELAY + 1],
    /// The PTS of the most recent packets, for the reorder delay.
    recent: Vec<i64>,
    /// The reorder delay (`has_b_frames`).
    pub(super) delay: usize,
}

impl Default for DtsFromPts {
    fn default() -> Self {
        Self {
            buffer: [i64::MIN; MAX_REORDER_DELAY + 1],
            recent: Vec::with_capacity(MAX_REORDER_DELAY),
            delay: 0,
        }
    }
}

impl DtsFromPts {
    /// The number of earlier packets among the last 16 whose PTS is greater
    /// than `pts`: the reorder delay that this packet needs.
    fn displacement(recent: &[i64], pts: i64) -> usize {
        recent.iter().filter(|&&earlier| earlier > pts).count()
    }

    /// The reorder delay of a list of PTS: the largest displacement,
    /// capped at `MAX_REORDER_DELAY`.
    pub(super) fn delay_of(pts: impl Iterator<Item = i64>) -> usize {
        let mut recent: Vec<i64> = Vec::with_capacity(MAX_REORDER_DELAY);
        let mut delay = 0;
        for pts in pts {
            delay = delay.max(Self::displacement(&recent, pts));
            if recent.len() == MAX_REORDER_DELAY {
                recent.remove(0);
            }
            recent.push(pts);
        }
        delay.min(MAX_REORDER_DELAY)
    }

    /// Feeds the PTS of a packet. With `grow`, the delay grows with the
    /// displacement seen so far. Returns the derived DTS.
    pub(super) fn next(&mut self, pts: i64, grow: bool) -> Option<i64> {
        if grow {
            self.delay = self
                .delay
                .max(Self::displacement(&self.recent, pts))
                .min(MAX_REORDER_DELAY);
            if self.recent.len() == MAX_REORDER_DELAY {
                self.recent.remove(0);
            }
            self.recent.push(pts);
        }
        self.buffer[0] = pts;
        for i in 0..self.delay {
            if self.buffer[i] > self.buffer[i + 1] {
                self.buffer.swap(i, i + 1);
            } else {
                break;
            }
        }
        (self.buffer[0] != i64::MIN).then_some(self.buffer[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduces_as_ffmpeg() {
        assert_eq!(av_reduce(30000, 1001, INT_MAX), (30000, 1001));
        assert_eq!(av_reduce(60000, 2002, INT_MAX), (30000, 1001));
        assert_eq!(av_reduce(-6, 4, INT_MAX), (-3, 2));
        assert_eq!(av_reduce(0, 0, INT_MAX), (0, 0));
        assert_eq!(av_reduce(1, 0, INT_MAX), (1, 0));
        // Approximation: pi with terms of at most 1000.
        assert_eq!(av_reduce(314_159_265, 100_000_000, 1000), (355, 113));
        // 2 × 1000 × 44 frames over 2 × 33 × 44 ms, as the FLV case.
        assert_eq!(av_reduce(88 * 1000, 33 * 44 * 2, 60000), (1000, 33));
    }

    #[test]
    fn converts_doubles_as_ffmpeg() {
        // ffprobe shows 989/33 for an FLV with `framerate` 29.97.
        assert_eq!(av_d2q(29.97, 1000), (989, 33));
        assert_eq!(av_d2q(29.97, 10000), (2997, 100));
        assert_eq!(av_d2q(25.0, 1000), (25, 1));
        assert_eq!(av_d2q(0.0, 1000), (0, 1));
        assert_eq!(av_d2q(f64::NAN, 1000), (0, 0));
    }

    #[test]
    fn lists_standard_rates() {
        assert_eq!(std_framerate(0), 1001);
        assert_eq!(std_framerate(359), 360 * 1001);
        assert_eq!(std_framerate(360), 31 * 1001 * 12);
        assert_eq!(std_framerate(390), 80 * 1001 * 12);
        assert_eq!(std_framerate(393), 24 * 1000 * 12);
        assert_eq!(std_framerate(MAX_STD_TIMEBASES - 1), 48 * 1000 * 12);
    }

    #[test]
    fn derives_dts_from_pts() {
        // The block timestamps of x264 with B-pyramid in Matroska; ffprobe
        // shows the DTS N/A, N/A, 0, 33, 67, 100, 133, 167.
        let pts = [0, 100, 33, 67, 234, 167, 133, 200];
        let delay = DtsFromPts::delay_of(pts.iter().copied());
        assert_eq!(delay, 2);
        let mut derive = DtsFromPts {
            delay,
            ..DtsFromPts::default()
        };
        let dts: Vec<_> = pts.iter().map(|&pts| derive.next(pts, false)).collect();
        assert_eq!(
            dts,
            [
                None,
                None,
                Some(0),
                Some(33),
                Some(67),
                Some(100),
                Some(133),
                Some(167)
            ]
        );
    }
}
