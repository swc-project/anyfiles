//! The FLV rules: the `onMetaData.framerate` rate of FFmpeg (`flvdec.c`)
//! and the variable-frame-rate rule of MediaInfoLib (`File_Flv.cpp`).

use super::ffmpeg::av_d2q;
use super::rational;
use crate::info::Rational;

/// The number of video tag timestamps that the MediaInfo walk collects:
/// MediaInfo stops after 31 (repeats of the previous timestamp do not
/// count).
pub(crate) const FLV_VFR_TIMESTAMPS: usize = 31;

/// The FFmpeg `avg_frame_rate` of an `onMetaData.framerate` value:
/// `av_d2q(framerate, 1000)`. `None` for 0 and for values that give no
/// rate.
pub(crate) fn flv_frame_rate(framerate: f64) -> Option<Rational> {
    let (num, den) = av_d2q(framerate, 1000);
    if num <= 0 || den <= 0 {
        return None;
    }
    rational((num, den))
}

/// The timestamps that MediaInfo keeps: repeats of the previous timestamp
/// are dropped, and at most [`FLV_VFR_TIMESTAMPS`] are kept.
fn kept(timestamps_ms: &[u32]) -> Vec<u32> {
    let mut kept: Vec<u32> = Vec::with_capacity(FLV_VFR_TIMESTAMPS);
    for &timestamp in timestamps_ms {
        if kept.len() == FLV_VFR_TIMESTAMPS {
            break;
        }
        if kept.last() != Some(&timestamp) {
            kept.push(timestamp);
        }
    }
    kept
}

/// Returns `true` when the MediaInfo walk has collected enough video tag
/// timestamps for [`flv_vfr`].
pub(crate) fn flv_vfr_walk_done(timestamps_ms: &[u32]) -> bool {
    kept(timestamps_ms).len() == FLV_VFR_TIMESTAMPS
}

/// The MediaInfo variable-frame-rate rule of FLV.
///
/// - `metadata_rate`: `onMetaData.framerate`, else
///   `onMetaData.videoframerate`, when present.
/// - `timestamps_ms`: the timestamps of the video tags (every video tag,
///   including the codec configuration tags), in file order. The walk can
///   stop when [`flv_vfr_walk_done`] returns `true`.
///
/// `false` when the metadata has a non-zero rate. Else the sorted
/// intervals between the first 31 timestamps: `false` when they are within
/// ±10% of each other, `true` when not, and `None` with fewer than 2
/// timestamps.
pub(crate) fn flv_vfr(metadata_rate: Option<f64>, timestamps_ms: &[u32]) -> Option<bool> {
    if metadata_rate.is_some_and(|rate| rate != 0.0) {
        return Some(false);
    }
    let kept = kept(timestamps_ms);
    let mut between: Vec<u64> = kept
        .windows(2)
        .map(|pair| u64::from(pair[1]).wrapping_sub(u64::from(pair[0])))
        .collect();
    between.sort_unstable();
    let (&first, &last) = (between.first()?, between.last()?);
    if first as f64 * 0.9 < last as f64 && first as f64 * 1.1 > last as f64 {
        let span = |end: usize| u64::from(kept[end]).wrapping_sub(u64::from(kept[0])) as f32;
        let time = if kept.len() > 30 {
            span(30) / 30.0
        } else {
            span(kept.len() - 1) / (kept.len() - 1) as f32
        };
        (time != 0.0).then_some(false)
    } else {
        Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::samples::FLV_H264_2997;
    use super::*;

    #[test]
    fn converts_metadata_rates() {
        assert_eq!(flv_frame_rate(25.0), Rational::new(25, 1));
        // ffprobe: 989/33 for FLV files with `framerate` 29.97 and 30000/1001.
        assert_eq!(flv_frame_rate(29.97), Rational::new(989, 33));
        assert_eq!(flv_frame_rate(30000.0 / 1001.0), Rational::new(989, 33));
        assert_eq!(flv_frame_rate(0.0), None);
        assert_eq!(flv_frame_rate(-1.0), None);
        assert_eq!(flv_frame_rate(f64::NAN), None);
        assert_eq!(flv_frame_rate(1e300), None);
    }

    #[test]
    fn detects_variable_rates() {
        // MediaInfo: CFR for 30000/1001 H.264 in FLV without metadata. The
        // AVC sequence header tag also has timestamp 0.
        let mut timestamps = vec![0];
        timestamps.extend(FLV_H264_2997.iter().map(|&(_, dts)| dts as u32));
        assert!(flv_vfr_walk_done(&timestamps));
        assert!(!flv_vfr_walk_done(&timestamps[..20]));
        assert_eq!(flv_vfr(None, &timestamps), Some(false));
        // Metadata wins; a zero rate does not count.
        assert_eq!(flv_vfr(Some(29.97), &[0, 10, 100]), Some(false));
        assert_eq!(flv_vfr(Some(0.0), &[0, 10, 100]), Some(true));
        assert_eq!(flv_vfr(None, &[0, 33, 67, 133, 167]), Some(true));
        // Fewer than 2 timestamps.
        assert_eq!(flv_vfr(None, &[0, 0, 0]), None);
        assert_eq!(flv_vfr(None, &[]), None);
        // Backward timestamps give huge unsigned intervals.
        assert_eq!(flv_vfr(None, &[100, 50, 100]), Some(true));
        // Only the first 31 timestamps count.
        let mut late: Vec<u32> = (0..31).map(|i| i * 40).collect();
        late.extend([5000, 9000]);
        assert_eq!(flv_vfr(None, &late), Some(false));
    }
}
