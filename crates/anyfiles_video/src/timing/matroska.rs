//! The Matroska rules: the `DefaultDuration` rates of FFmpeg
//! (`matroska_parse_tracks`) and the variable-frame-rate rule of
//! MediaInfoLib (`File_Mk.cpp`, `Streams_Finish`).

use super::ffmpeg::av_reduce;
use super::rational;
use crate::info::Rational;

/// The number of block timestamps of a video track that the MediaInfo
/// walk collects: MediaInfo stops after 129.
pub(crate) const MATROSKA_VFR_TIMESTAMPS: usize = 129;

/// The FFmpeg rates of a track `DefaultDuration` in nanoseconds:
/// `(avg_frame_rate, r_frame_rate)`. The base rate is set only when
/// 5 < fps < 1000. `(None, None)` for a duration of 0.
pub(crate) fn matroska_default_duration_rates(
    default_duration_ns: u64,
) -> (Option<Rational>, Option<Rational>) {
    if default_duration_ns == 0 {
        return (None, None);
    }
    let div = if default_duration_ns <= i64::MAX as u64 {
        1
    } else {
        2
    };
    let (num, den) = av_reduce(
        1_000_000_000 / div,
        i128::from(default_duration_ns / div as u64),
        30000,
    );
    let avg = rational((num, den));
    let base = avg.filter(|_| {
        i128::from(num) < i128::from(den) * 1000 && i128::from(num) > i128::from(den) * 5
    });
    (avg, base)
}

/// The statistics tags of a track, as mkvmerge writes them. Each field is
/// the value of the tag with that name for the track (`TagTrackUID`), or
/// `None` when the tag is missing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MatroskaStatistics<'a> {
    /// `_STATISTICS_TAGS`: the names of the statistics tags, separated by
    /// spaces. Only the listed tags count.
    pub(crate) tags: &'a str,
    /// `_STATISTICS_WRITING_DATE_UTC`, for example `2023-01-01 12:00:00`.
    pub(crate) writing_date_utc: Option<&'a str>,
    /// `DURATION`, for example `00:01:02.062000000`.
    pub(crate) duration: Option<&'a str>,
    /// `NUMBER_OF_FRAMES`.
    pub(crate) number_of_frames: Option<&'a str>,
}

/// The frame rate of the statistics tags (`FrameRate_FromTags` of
/// MediaInfoLib), or `None` when the tags give none.
///
/// The tags count only when they are verified: the writing date is not
/// earlier than the segment `DateUTC` (compared as text). A segment
/// without `DateUTC` counts as verified; a segment with `DateUTC` and tags
/// without a writing date does not. The rate is `NUMBER_OF_FRAMES` /
/// `DURATION`, snapped to N/1.001 or N/1.001001 when it is near one.
///
/// `segment_date_utc` is the first `Info/DateUTC` value (nanoseconds since
/// 2001-01-01). `default_duration_ns` is the track `DefaultDuration`.
pub(crate) fn matroska_tags_rate(
    statistics: &MatroskaStatistics<'_>,
    segment_date_utc: Option<i64>,
    default_duration_ns: Option<u64>,
) -> Option<f64> {
    let segment_date = segment_date_utc.map(format_date).unwrap_or_default();
    let writing_date = statistics.writing_date_utc.unwrap_or("");
    if writing_date < segment_date.as_str() {
        return None;
    }
    let listed = |name: &str| statistics.tags.split([' ', '\0']).any(|tag| tag == name);
    let duration = statistics
        .duration
        .filter(|_| listed("DURATION"))
        .map(parse_duration)
        .unwrap_or(0.0);
    let frames = statistics
        .number_of_frames
        .filter(|_| listed("NUMBER_OF_FRAMES"))
        .map(parse_f64)
        .unwrap_or(0.0);
    if duration == 0.0 || frames == 0.0 {
        return None;
    }
    let mut rate = frames / duration;
    let rounded = round(rate);
    if rounded - rate * 1.001 > -0.0001 && rounded - rate * 1.001 < 0.0001 {
        // A 1.001 rate: the duration often has only a 1 ms precision, so
        // compare the durations of both forms with 3 decimals.
        let duration_1001 = frames / rounded * 1.001000;
        let duration_1000 = frames / rounded * 1.001001;
        let mut can_be_1001 = false;
        let mut can_be_1000 = false;
        if ((duration_1000 - duration_1001) * 10000.0).abs() >= 15.0 {
            let text = format!("{duration:.3}");
            can_be_1001 = text == format!("{duration_1001:.3}");
            can_be_1000 = text == format!("{duration_1000:.3}");
            if can_be_1001 && !can_be_1000 {
                rate = rounded / 1.001;
            }
            if can_be_1000 && !can_be_1001 {
                rate = rounded / 1.001001;
            }
        }
        // The duration is not precise enough: check DefaultDuration.
        if can_be_1000 == can_be_1001
            && let Some(default_duration) = default_duration_ns.filter(|&d| d != 0)
        {
            let default_rate = 1_000_000_000.0 / default_duration as f64;
            let delta = round(default_rate) - default_rate * 1.001000;
            if delta > -0.000002 && delta < 0.000002 {
                rate = round(rate) / 1.001;
            }
            let delta = round(default_rate) - default_rate * 1.001001;
            if delta > -0.000002 && delta < 0.000002 {
                rate = round(rate) / 1.001001;
            }
        }
    }
    Some(rate)
}

/// The MediaInfo variable-frame-rate rule of a Matroska video track
/// (`File_Mk.cpp` 1200–1295). It always gives a value.
///
/// - `distinct_block_durations`: the number of distinct `BlockDuration`
///   values of the track in the blocks that the walk reads.
/// - `timestamps`: the timestamps of the first blocks of the track
///   (Cluster `Timestamp` + the block relative timestamp, in
///   `TimestampScale` units), in file order. MediaInfo uses at most
///   [`MATROSKA_VFR_TIMESTAMPS`]; more are ignored.
/// - `default_duration_ns`: the track `DefaultDuration`.
/// - `timestamp_scale`: the segment `TimestampScale`.
/// - `codec_frame_rate`: the frame rate that the codec signals (H.264 or
///   HEVC VUI timing, MPEG-2 sequence header), as MediaInfo shows it.
/// - `tags_rate`: [`matroska_tags_rate`].
///
/// The steps: true for more than 2 distinct block durations; else sort
/// the timestamps, take the non-zero intervals, trim them, and give true
/// when they are not within ±10% of each other; else compare the mean
/// interval (snapped to `DefaultDuration`, halved for one field per block)
/// with the statistics rate.
pub(crate) fn matroska_vfr(
    distinct_block_durations: usize,
    timestamps: &[i64],
    default_duration_ns: Option<u64>,
    timestamp_scale: u64,
    codec_frame_rate: Option<f64>,
    tags_rate: Option<f64>,
) -> bool {
    if distinct_block_durations > 2 {
        return true;
    }
    let timestamps = timestamps
        .get(..MATROSKA_VFR_TIMESTAMPS)
        .unwrap_or(timestamps);
    if timestamps.len() <= 1 {
        return false;
    }
    // MediaInfo keeps the timestamps as unsigned values.
    let mut sorted: Vec<u64> = timestamps.iter().map(|&t| t as u64).collect();
    sorted.sort_unstable();
    let mut between: Vec<i64> = sorted
        .windows(2)
        .map(|pair| pair[1].wrapping_sub(pair[0]) as i64)
        .filter(|&interval| interval != 0)
        .collect();
    // The last ones are PTS out of order.
    if between.len() >= 60 + 32 {
        between.truncate(between.len() - 16);
    }
    between.sort_unstable();
    if between.len() > 2 {
        // Look for 3 equal consecutive values from the largest, to remove
        // missing frames from the statistics.
        let mut i = between.len() - 1;
        let mut previous = between[i];
        loop {
            i -= 1;
            if between[i] == previous && between[i - 1] == previous {
                break;
            }
            previous = between[i];
            if i <= 2 {
                break;
            }
        }
        if i > between.len() / 2 {
            between.truncate(i + 2);
        }
    }
    // Ignore skipped frames.
    if between.len() >= 40 {
        between.truncate(between.len() - between.len() / 10);
    } else if between.len() >= 7 {
        between.truncate(between.len() - 4);
    }
    let (Some(&first), Some(&last)) = (between.first(), between.last()) else {
        return false;
    };
    if between.len() <= 2 {
        return false;
    }
    if !(first as f64 * 0.9 < last as f64
        && first as f64 * 1.1 > last as f64
        && timestamp_scale != 0)
    {
        return true;
    }
    let mut time: f32 = 0.0;
    for &interval in &between {
        time += interval as f32;
    }
    time /= between.len() as f32;
    if let Some(default_duration) = default_duration_ns.filter(|&d| d != 0) {
        let scaled = (default_duration / timestamp_scale) as f64;
        if f64::from(time) >= scaled * 0.95 && f64::from(time) <= scaled * 1.05 {
            time = default_duration as f32 / timestamp_scale as f32;
        }
    }
    if time == 0.0 {
        return false;
    }
    let mut cluster_rate: f32 = 1_000_000_000.0 / time / timestamp_scale as f32;
    if let Some(codec_rate) = codec_frame_rate {
        // MediaInfo reads the rate of the codec parser from its text with
        // 3 decimals.
        let codec_rate = format!("{codec_rate:.3}").parse::<f32>().unwrap_or(0.0);
        let double = f64::from(codec_rate * 2.0);
        if codec_rate != 0.0
            && double > f64::from(cluster_rate) * 0.9
            && double < f64::from(cluster_rate) * 1.1
        {
            // One field per block.
            cluster_rate /= 2.0;
        }
    }
    if let Some(tags_rate) = tags_rate.filter(|&rate| rate != 0.0) {
        let tolerance = tags_rate * (timestamp_scale as f64 * 0.0000000010021);
        let cluster_rate = f64::from(cluster_rate);
        return cluster_rate < tags_rate - tolerance || cluster_rate > tags_rate + tolerance;
    }
    false
}

/// `float64_int64s` of ZenLib: rounds half up.
fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The numeric prefix of `text` as a number, or 0 (as `Ztring::To_float64`).
fn parse_f64(text: &str) -> f64 {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let digits_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    if bytes.get(end) == Some(&b'.') {
        end += 1;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
    }
    if end == digits_start {
        return 0.0;
    }
    text.get(..end).and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

/// The `DURATION` tag in seconds: `hours:minutes:seconds`.
fn parse_duration(text: &str) -> f64 {
    let mut parts = text.split(':');
    let mut seconds = 0.0;
    if let Some(hours) = parts.next() {
        seconds += parse_f64(hours) * 60.0 * 60.0;
    }
    if let Some(minutes) = parts.next() {
        seconds += parse_f64(minutes) * 60.0;
    }
    if let Some(rest) = parts.next() {
        seconds += parse_f64(rest);
    }
    seconds
}

/// The segment date as MediaInfo compares it: `YYYY-MM-DD HH:MM:SS` of the
/// whole seconds since 1970, as a 32-bit unsigned number.
fn format_date(date_utc: i64) -> String {
    let seconds = (date_utc / 1_000_000_000).wrapping_add(978_307_200) as u32;
    let days = i64::from(seconds / 86400);
    let rest = seconds % 86400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::super::samples::{MKV_H264_2997, WEBM_VP8_30, WEBM_VP8_JITTER};
    use super::*;

    #[test]
    fn converts_default_durations() {
        let q = |n, d| Rational::new(n, d);
        assert_eq!(
            matroska_default_duration_rates(33_366_667),
            (q(30000, 1001), q(30000, 1001))
        );
        assert_eq!(
            matroska_default_duration_rates(40_000_000),
            (q(25, 1), q(25, 1))
        );
        // ffprobe shows 19001/317 for a 60000/1001 track written by FFmpeg
        // (terms of at most 30000).
        assert_eq!(
            matroska_default_duration_rates(16_683_333),
            (q(19001, 317), q(19001, 317))
        );
        // 1 fps: no base rate.
        assert_eq!(
            matroska_default_duration_rates(1_000_000_000),
            (q(1, 1), None)
        );
        assert_eq!(matroska_default_duration_rates(0), (None, None));
        assert_eq!(matroska_default_duration_rates(u64::MAX).1, None);
    }

    #[test]
    fn detects_constant_rates() {
        // MediaInfo: CFR for 30000/1001 H.264 and 30 fps VP8 without
        // DefaultDuration, VFR for VP8 with ±6 ms jitter.
        assert!(!matroska_vfr(
            0,
            MKV_H264_2997,
            None,
            1_000_000,
            Some(29.97),
            None
        ));
        assert!(!matroska_vfr(0, WEBM_VP8_30, None, 1_000_000, None, None));
        assert!(matroska_vfr(
            0,
            WEBM_VP8_JITTER,
            None,
            1_000_000,
            None,
            None
        ));
        // Block durations.
        assert!(matroska_vfr(3, MKV_H264_2997, None, 1_000_000, None, None));
        assert!(!matroska_vfr(2, MKV_H264_2997, None, 1_000_000, None, None));
        // Too few timestamps.
        assert!(!matroska_vfr(0, &[0], None, 1_000_000, None, None));
        assert!(!matroska_vfr(0, &[0, 40, 120], None, 1_000_000, None, None));
        assert!(!matroska_vfr(0, &[], None, 1_000_000, None, None));
    }

    #[test]
    fn compares_with_statistics() {
        // 25 fps blocks: the statistics say 25 → CFR, 30 → VFR.
        let timestamps: Vec<i64> = (0..129).map(|i| i * 40).collect();
        assert!(!matroska_vfr(
            0,
            &timestamps,
            None,
            1_000_000,
            None,
            Some(25.0)
        ));
        assert!(matroska_vfr(
            0,
            &timestamps,
            None,
            1_000_000,
            None,
            Some(30.0)
        ));
        // 50 blocks per second with a codec rate of 25: one field per block.
        let fields: Vec<i64> = (0..129).map(|i| i * 20).collect();
        assert!(!matroska_vfr(
            0,
            &fields,
            None,
            1_000_000,
            Some(25.0),
            Some(25.0)
        ));
        assert!(matroska_vfr(0, &fields, None, 1_000_000, None, Some(25.0)));
        // 29.97 with 1 ms timestamps: the mean interval snaps to
        // DefaultDuration, so the 30000/1001 statistics rate matches.
        let ntsc: Vec<i64> = (0..129).map(|i| i * 1001 / 30).collect();
        let tags = Some(30000.0 / 1001.0);
        assert!(!matroska_vfr(
            0,
            &ntsc,
            Some(33_366_667),
            1_000_000,
            None,
            tags
        ));
    }

    #[test]
    fn trims_missing_frames() {
        // A few dropped frames (double intervals) are trimmed away.
        let mut timestamps: Vec<i64> = (0..129).map(|i| i * 40).collect();
        timestamps.retain(|&t| t != 400 && t != 2000);
        assert!(!matroska_vfr(0, &timestamps, None, 1_000_000, None, None));
        // Half of the intervals doubled: VFR.
        let timestamps: Vec<i64> = (0..129).map(|i| i * 40 + (i / 2) * 40).collect();
        assert!(matroska_vfr(0, &timestamps, None, 1_000_000, None, None));
    }

    #[test]
    fn reads_statistics_tags() {
        let statistics = MatroskaStatistics {
            tags: "BPS DURATION NUMBER_OF_FRAMES NUMBER_OF_BYTES",
            writing_date_utc: Some("2023-05-01 10:00:00"),
            duration: Some("00:00:10.010000000"),
            number_of_frames: Some("240"),
        };
        // 2023-05-01 09:00:00 UTC.
        let date = (1_682_931_600 - 978_307_200) * 1_000_000_000;
        assert_eq!(format_date(date), "2023-05-01 09:00:00");
        let rate = matroska_tags_rate(&statistics, Some(date), None).unwrap();
        assert!((rate - 24000.0 / 1001.0).abs() < 1e-9, "{rate}");
        // No DateUTC: verified.
        assert!(matroska_tags_rate(&statistics, None, None).is_some());
        // Written before the segment date: not verified.
        let later = date + 7200 * 1_000_000_000;
        assert_eq!(matroska_tags_rate(&statistics, Some(later), None), None);
        // DateUTC without a writing date: not verified.
        let undated = MatroskaStatistics {
            writing_date_utc: None,
            ..statistics
        };
        assert_eq!(matroska_tags_rate(&undated, Some(date), None), None);
        assert!(matroska_tags_rate(&undated, None, None).is_some());
        // Unlisted tags do not count.
        let unlisted = MatroskaStatistics {
            tags: "BPS NUMBER_OF_FRAMES",
            ..statistics
        };
        assert_eq!(matroska_tags_rate(&unlisted, None, None), None);
        // A whole rate stays.
        let whole = MatroskaStatistics {
            duration: Some("00:00:10.000000000"),
            number_of_frames: Some("250"),
            ..statistics
        };
        assert_eq!(matroska_tags_rate(&whole, None, None), Some(25.0));
    }

    #[test]
    fn parses_numbers_as_mediainfo() {
        assert_eq!(parse_f64("12.5abc"), 12.5);
        assert_eq!(parse_f64(" 7"), 7.0);
        assert_eq!(parse_f64("x"), 0.0);
        assert_eq!(parse_f64("-"), 0.0);
        assert_eq!(parse_duration("01:02:03.5"), 3723.5);
        assert_eq!(parse_duration("5"), 18000.0);
        assert_eq!(format_date(0), "2001-01-01 00:00:00");
    }

    #[test]
    fn survives_odd_timestamps() {
        assert!(matroska_vfr(
            0,
            &[i64::MIN, 0, i64::MAX, -1],
            None,
            1_000_000,
            None,
            None
        ));
        assert!(!matroska_vfr(0, &[5, 5, 5, 5], None, 1_000_000, None, None));
        assert!(matroska_vfr(0, &[0, 40, 80, 120], None, 0, None, None));
        let _ = matroska_vfr(
            0,
            &[0, 1, 2, 3, 4],
            Some(u64::MAX),
            1,
            Some(f64::NAN),
            Some(f64::NAN),
        );
    }
}
