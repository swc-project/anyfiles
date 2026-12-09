//! The MP4 sample durations: the `stts` rates of FFmpeg (`mov_read_stts`,
//! `mov_read_trun`, `mov_read_header`) and the variable-frame-rate rule of
//! MediaInfoLib (`File_Mpeg4.cpp`, master 2d8698be).

use super::ffmpeg::{INT_MAX, av_reduce};
use super::rational;
use crate::info::Rational;

/// The most samples whose presentation times the MediaInfo rule sorts.
/// MediaInfo sorts every sample; the limit bounds the memory for a file
/// with huge sample counts. Beyond it, the rule uses the first samples.
pub(crate) const MAX_PRESENTATION_SAMPLES: u64 = 1 << 20;

/// `max_stts_delta` of the FFmpeg MOV demuxer: larger `stts` deltas are
/// negative corrections stored as unsigned values.
const MAX_STTS_DELTA: u32 = u32::MAX - 48000 * 10;

/// The sample durations of an MP4 video track: the `stts` and `ctts` of
/// `moov`, and the `trun` boxes of the fragments that the demuxer reads.
///
/// Call [`Self::set_stts`] and [`Self::set_ctts`] for the `moov` boxes,
/// then [`Self::add_trun`] for each `trun` in file order. Then:
///
/// - [`Self::average_rate`] → `TimingState::demuxer_frame_rate`.
/// - [`Self::base_rate`] → `TimingState::demuxer_base_rate`.
/// - [`Self::variable_frame_rate`] → `TimingState::container_vfr`.
#[derive(Clone, Debug)]
pub(crate) struct Mp4Durations {
    /// The `moov` `stts` entries after the FFmpeg corrections.
    ffmpeg_stts: Vec<(u32, u32)>,
    /// `nb_frames_for_fps`.
    ffmpeg_frames: i64,
    /// `duration_for_fps`.
    ffmpeg_duration: i64,
    /// The decoding durations of every sample as runs of
    /// `(count, duration)`: `stts`, then the fragments.
    runs: Vec<(u32, u32)>,
    /// `stts_Min`.
    min: u32,
    /// `stts_Max`.
    max: u32,
    /// `stts_FrameCount`.
    frames: u64,
    /// The composition offsets as runs of `(count, offset)`.
    ctts: Vec<(u32, i32)>,
    /// `ctts_SampleCount`.
    ctts_samples: u64,
    /// `ctts_HasOffset`.
    ctts_has_offset: bool,
}

impl Default for Mp4Durations {
    fn default() -> Self {
        Self {
            ffmpeg_stts: Vec::new(),
            ffmpeg_frames: 0,
            ffmpeg_duration: 0,
            runs: Vec::new(),
            min: u32::MAX,
            max: 0,
            frames: 0,
            ctts: Vec::new(),
            ctts_samples: 0,
            ctts_has_offset: false,
        }
    }
}

impl Mp4Durations {
    /// Sets the `moov` `stts` entries, as `(sample_count, sample_delta)`.
    pub(crate) fn set_stts(&mut self, entries: &[(u32, u32)]) {
        // FFmpeg mov_read_stts.
        self.ffmpeg_stts.clear();
        let mut duration: i64 = 0;
        let mut total: i64 = 0;
        let mut current: i64 = 0;
        let mut corrected: i64 = 0;
        for &(count, delta) in entries {
            let mut delta_used = delta;
            let count64 = i64::from(count);
            if delta > MAX_STTS_DELTA {
                let magnitude = delta as i32;
                delta_used = 1;
                let step = if magnitude < 0 {
                    i64::from(magnitude)
                } else {
                    1
                };
                corrected = corrected.saturating_add(step.saturating_mul(count64));
            } else {
                corrected = corrected.saturating_add(i64::from(delta).saturating_mul(count64));
            }
            current = current.saturating_add(i64::from(delta_used).saturating_mul(count64));
            if current > corrected {
                let drift = current.saturating_sub(corrected) / count64.max(1);
                let correction = if i64::from(delta_used) > drift {
                    drift as u32
                } else {
                    delta_used.wrapping_sub(1)
                };
                current = current.saturating_sub(i64::from(correction).saturating_mul(count64));
                delta_used = delta_used.wrapping_sub(correction);
            }
            duration = duration.saturating_add(i64::from(delta_used).saturating_mul(count64));
            total = total.saturating_add(count64);
            self.ffmpeg_stts.push((count, delta_used));
        }
        if duration > 0
            && duration <= i64::MAX - self.ffmpeg_duration
            && total <= INT_MAX - self.ffmpeg_frames
        {
            self.ffmpeg_duration += duration;
            self.ffmpeg_frames += total;
        }

        // MediaInfoLib moov_trak_mdia_minf_stbl_stts.
        self.runs.clear();
        self.min = u32::MAX;
        self.max = 0;
        self.frames = 0;
        let entry_count = entries.len();
        for (pos, &(count, delta)) in entries.iter().enumerate() {
            self.add_entry(count, delta, pos, entry_count);
        }
    }

    /// Sets the `moov` `ctts` entries, as `(sample_count, sample_offset)`.
    /// MediaInfo reads the offset as signed for both box versions.
    pub(crate) fn set_ctts(&mut self, entries: &[(u32, i32)]) {
        self.ctts.clear();
        self.ctts_samples = 0;
        self.ctts_has_offset = false;
        for &(count, offset) in entries {
            self.add_ctts(count, offset);
        }
    }

    /// Adds a `trun` box. `sample_count` is the sample count of the box.
    /// `default_duration` is the `tfhd` default sample duration, else the
    /// `trex` default, else 0. `durations` and `offsets` are the per-sample
    /// durations and composition offsets when the box has them (one entry
    /// per sample).
    pub(crate) fn add_trun(
        &mut self,
        sample_count: u32,
        default_duration: u32,
        durations: Option<&[u32]>,
        offsets: Option<&[i32]>,
    ) {
        let first_sample = self.frames;
        match durations {
            Some(durations) => {
                for &duration in durations {
                    self.add_entry(1, duration, 0, 0);
                    if self.ffmpeg_duration <= i64::MAX - i64::from(duration)
                        && self.ffmpeg_frames < INT_MAX
                    {
                        self.ffmpeg_duration += i64::from(duration);
                        self.ffmpeg_frames += 1;
                    }
                }
            }
            None => {
                // MediaInfo adds one entry, also for a count of 0.
                self.add_entry(sample_count, default_duration, 0, 0);
                let count = i64::from(sample_count);
                let total = i64::from(default_duration).saturating_mul(count);
                if total <= i64::MAX - self.ffmpeg_duration && count <= INT_MAX - self.ffmpeg_frames
                {
                    self.ffmpeg_duration += total;
                    self.ffmpeg_frames += count;
                }
            }
        }
        // MediaInfo adds the offset of a sample when the offsets of all the
        // previous samples are known; 0 when the box has no offsets.
        let sample_count = durations.map_or(u64::from(sample_count), |d| d.len() as u64);
        let Some(start) = self.ctts_samples.checked_sub(first_sample) else {
            return;
        };
        if start >= sample_count {
            return;
        }
        match offsets {
            Some(offsets) => {
                for &offset in offsets.iter().skip(start as usize) {
                    self.add_ctts(1, offset);
                }
            }
            None => self.add_ctts(u32::try_from(sample_count - start).unwrap_or(u32::MAX), 0),
        }
    }

    /// MediaInfoLib `moov_trak_mdia_minf_stbl_stts_Common`: one entry of
    /// `stts` (with `pos` of `entry_count`) or of a fragment (`entry_count`
    /// 0). With 2 or 3 `stts` entries, an odd first entry of one sample
    /// and an odd last entry of one sample are left out of min/max.
    fn add_entry(&mut self, count: u32, duration: u32, pos: usize, entry_count: usize) {
        let few_entries = (2..=3).contains(&entry_count);
        if pos == 1 && few_entries && self.frames == 1 && duration != self.max {
            self.min = duration;
            self.max = duration;
        }
        if few_entries
            && pos + 1 == entry_count
            && count == 1
            && self.min == self.max
            && duration != self.max
        {
            // The odd last entry.
        } else {
            self.min = self.min.min(duration);
            self.max = self.max.max(duration);
        }
        self.frames = self.frames.saturating_add(u64::from(count));
        match self.runs.last_mut() {
            Some(last) if last.1 == duration && last.0.checked_add(count).is_some() => {
                last.0 += count
            }
            _ => self.runs.push((count, duration)),
        }
    }

    /// MediaInfoLib `ctts_Add`.
    fn add_ctts(&mut self, count: u32, offset: i32) {
        match self.ctts.last_mut() {
            Some(last) if last.1 == offset && last.0.checked_add(count).is_some() => {
                last.0 += count
            }
            _ => self.ctts.push((count, offset)),
        }
        self.ctts_samples = self.ctts_samples.saturating_add(u64::from(count));
        if offset != 0 {
            self.ctts_has_offset = true;
        }
    }

    /// The FFmpeg `avg_frame_rate`: sample count × `timescale` / the sum
    /// of the sample durations, over `stts` and the fragments.
    pub(crate) fn average_rate(&self, timescale: u32) -> Option<Rational> {
        if self.ffmpeg_frames <= 0 || self.ffmpeg_duration <= 0 {
            return None;
        }
        let num = i128::from(timescale) * i128::from(self.ffmpeg_frames);
        rational(av_reduce(num, self.ffmpeg_duration.into(), INT_MAX))
    }

    /// The FFmpeg `r_frame_rate` of `stts`: `timescale` / the first delta
    /// when `stts` has one entry, or two entries whose second has one
    /// sample.
    pub(crate) fn base_rate(&self, timescale: u32) -> Option<Rational> {
        let uniform = match self.ffmpeg_stts.as_slice() {
            [_] => true,
            [_, (count, _)] => *count == 1,
            _ => false,
        };
        let &(_, delta) = self.ffmpeg_stts.first().filter(|_| uniform)?;
        rational(av_reduce(timescale.into(), delta.into(), INT_MAX))
    }

    /// The MediaInfo variable-frame-rate rule (`FrameRate_Mode`).
    ///
    /// `sample_count` is the number of samples whose sizes are known: the
    /// `stsz` sample count plus the `trun` samples; for a constant `stsz`
    /// sample size, the smaller of the count and the file size / the
    /// sample size.
    ///
    /// The decoding durations give the shortest and longest durations; the
    /// presentation durations replace them when the samples have
    /// composition offsets, the decoding durations are not constant, and no
    /// two samples share a presentation time. A spread of at most 2 ticks
    /// that is at most 10% of the shortest duration is jitter. Then `true`
    /// when timescale/min − timescale/max ≥ 0.001 fps. `None` when the
    /// shortest duration is 0 or the timescale is 0.
    pub(crate) fn variable_frame_rate(&self, timescale: u32, sample_count: u64) -> Option<bool> {
        let constant = |min: u64, max: u64| {
            let spread = max.wrapping_sub(min);
            let jitter = spread <= 2 && spread.saturating_mul(10) <= min;
            let timescale = timescale as f32;
            jitter || f64::from(timescale / min as f32 - timescale / max as f32) < 0.001
        };
        let mut min = u64::from(self.min);
        let mut max = u64::from(self.max);
        if self.ctts_has_offset
            && let Some(presentation) = self.presentation_durations(sample_count)
            && presentation.max > 0
            && presentation.duplicates == 0
            && !(timescale != 0 && min != 0 && max != 0 && constant(min, max))
        {
            min = presentation.min;
            max = presentation.max;
        }
        (timescale != 0 && min != 0 && max != 0).then(|| !constant(min, max))
    }

    /// MediaInfoLib `PresentationTimes`: the shortest and longest
    /// durations between consecutive presentation times, and the number of
    /// samples that share a presentation time with the previous one.
    fn presentation_durations(&self, sample_count: u64) -> Option<Presentation> {
        if self.runs.is_empty() || self.ctts.is_empty() {
            return None;
        }
        let limit = sample_count
            .min(self.frames)
            .min(self.ctts_samples)
            .min(MAX_PRESENTATION_SAMPLES);
        let mut times = Vec::with_capacity(limit as usize);
        let mut decoding: i64 = 0;
        let mut ctts = self
            .ctts
            .iter()
            .flat_map(|&(count, offset)| std::iter::repeat_n(offset, count as usize));
        'runs: for &(count, duration) in &self.runs {
            for _ in 0..count {
                if times.len() as u64 >= limit {
                    break 'runs;
                }
                let Some(offset) = ctts.next() else {
                    break 'runs;
                };
                times.push(decoding.wrapping_add(i64::from(offset)));
                // A delta of 0x80000000 or more is negative.
                decoding = decoding.wrapping_add(i64::from(duration as i32));
            }
        }
        if times.is_empty() {
            return None;
        }
        times.sort_unstable();
        let mut result = Presentation {
            min: u64::MAX,
            max: 0,
            duplicates: 0,
        };
        for pair in times.windows(2) {
            let duration = pair[1].wrapping_sub(pair[0]) as u64;
            if duration == 0 {
                result.duplicates += 1;
                continue;
            }
            result.min = result.min.min(duration);
            result.max = result.max.max(duration);
        }
        Some(result)
    }
}

/// The result of [`Mp4Durations::presentation_durations`].
struct Presentation {
    /// The shortest duration.
    min: u64,
    /// The longest duration.
    max: u64,
    /// The samples with the presentation time of the previous sample.
    duplicates: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(num: i64, den: i64) -> Option<Rational> {
        Rational::new(num, den)
    }

    /// `ctts` of the MP4 with dropped frames (`select`, `-fps_mode vfr`).
    #[rustfmt::skip]
    const VFR_CTTS: &[(u32, i32)] = &[
        (1, 1024), (1, 2048), (2, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2048), (2, 512),
        (1, 1536), (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 5120), (1, 1024), (1, 0),
        (1, 512), (1, 5120), (1, 1024), (1, 0), (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512),
        (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 1536), (1, 512), (1, 2560), (1, 1024), (1, 0),
        (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512),
        (5, 1024), (1, 3584), (1, 1024), (1, 0), (1, 512), (1, 3584), (1, 1024), (1, 0), (1, 512),
        (1, 1536), (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2560), (1, 1024), (1, 0),
        (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2048), (2, 512), (1, 2560), (1, 1024),
        (1, 0), (1, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2560), (1, 1024), (1, 0),
        (1, 512), (1, 2048), (2, 512), (1, 2560), (1, 1024), (1, 0), (1, 512), (1, 2560), (1, 1024),
        (1, 0), (1, 512), (1, 1536), (1, 512), (1, 1024), (1, 1536), (1, 512), (1, 2560), (1, 1024),
        (1, 0), (1, 512), (1, 1536), (1, 512), (1, 1536), (1, 512),
    ];

    #[test]
    fn reads_vfr_mp4() {
        // ffmpeg -f lavfi -i testsrc2=rate=30 -t 4 -vf "select=..." -fps_mode
        // vfr -c:v libx264 vfr.mp4. ffprobe: avg_frame_rate 3390/119; no
        // r_frame_rate from stts. MediaInfo: VFR (the last stts delta is 0,
        // so the presentation durations decide).
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[
            (21, 512),
            (1, 3072),
            (34, 512),
            (1, 1536),
            (55, 512),
            (1, 0),
        ]);
        durations.set_ctts(VFR_CTTS);
        assert_eq!(durations.average_rate(15360), q(3390, 119));
        assert_eq!(durations.base_rate(15360), None);
        assert_eq!(durations.variable_frame_rate(15360, 113), Some(true));
    }

    #[test]
    fn reads_cfr_mp4() {
        // A constant 30000/1001 track with a short last sample: FFmpeg
        // r_frame_rate from the first entry; MediaInfo leaves the odd last
        // entry out.
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[(299, 1001), (1, 500)]);
        assert_eq!(durations.base_rate(30000), q(30000, 1001));
        assert_eq!(
            durations.average_rate(30000),
            q(300 * 30000, 299 * 1001 + 500)
        );
        assert_eq!(durations.variable_frame_rate(30000, 300), Some(false));

        // An odd first entry is left out too.
        durations.set_stts(&[(1, 2002), (299, 1001)]);
        assert_eq!(durations.variable_frame_rate(30000, 300), Some(false));
        assert_eq!(durations.base_rate(30000), None);

        // With 4 entries, every entry counts.
        durations.set_stts(&[(1, 2002), (100, 1001), (100, 1001), (1, 500)]);
        assert_eq!(durations.variable_frame_rate(30000, 202), Some(true));
    }

    #[test]
    fn treats_tick_jitter_as_constant() {
        // 1/1000 timestamps of 30 fps: 33 and 34 ms alternate. The spread
        // of 1 tick is at most 10% of 33.
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[(1, 33), (2, 34), (1, 33), (1, 34), (1, 33), (2, 34)]);
        assert_eq!(durations.variable_frame_rate(1000, 9), Some(false));
        // A spread of 3 ticks is not jitter.
        durations.set_stts(&[(10, 33), (1, 36), (10, 33), (1, 36)]);
        assert_eq!(durations.variable_frame_rate(1000, 22), Some(true));
        // 90 kHz: 3003 and 3004 differ by less than 0.001 fps.
        durations.set_stts(&[(10, 3003), (1, 3004), (10, 3003), (1, 3004)]);
        assert_eq!(durations.variable_frame_rate(90000, 22), Some(false));
    }

    #[test]
    fn gives_no_value_for_zero_durations() {
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[(10, 0)]);
        assert_eq!(durations.variable_frame_rate(1000, 10), None);
        assert_eq!(durations.average_rate(1000), None);
        assert_eq!(durations.base_rate(1000), None);
        let empty = Mp4Durations::default();
        assert_eq!(empty.variable_frame_rate(1000, 0), None);
        assert_eq!(empty.average_rate(1000), None);
    }

    /// The composition offsets of the 23 samples of the fragmented test
    /// files (three fragments of 8, 8, and 7 samples).
    const FRAGMENT_OFFSETS: [&[i32]; 3] = [
        &[2002, 5005, 2002, 0, 1001, 5005, 2002, 0],
        &[1001, 4004, 2002, 0, 4004, 2002, 0, 5005],
        &[2002, 0, 1001, 5005, 2002, 0, 1001],
    ];

    fn fragmented(fragment_durations: [&[u32]; 3]) -> Mp4Durations {
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[]);
        for (samples, offsets) in fragment_durations.iter().zip(FRAGMENT_OFFSETS) {
            durations.add_trun(samples.len() as u32, 0, Some(samples), Some(offsets));
        }
        durations
    }

    #[test]
    fn reads_fragments() {
        // frag-cfr.mp4: ffprobe 24000/1001 and 24000/1001; MediaInfo CFR.
        let cfr = fragmented([&[1001; 8], &[1001; 8], &[1001; 7]]);
        assert_eq!(cfr.average_rate(24000), q(24000, 1001));
        assert_eq!(cfr.base_rate(24000), None);
        assert_eq!(cfr.variable_frame_rate(24000, 23), Some(false));

        // frag-vfr-first.mp4 and frag-vfr-last.mp4: ffprobe avg_frame_rate
        // 4600/221; MediaInfo VFR. Fragments have no first/last rule.
        let odd: &[u32] = &[1001, 1001, 2000, 3000, 1500, 1001, 1001, 1001];
        let first = fragmented([odd, &[1001; 8], &[1001; 7]]);
        assert_eq!(first.average_rate(24000), q(4600, 221));
        assert_eq!(first.variable_frame_rate(24000, 23), Some(true));
        let last = fragmented([
            &[1001; 8],
            &[1001; 8],
            &[1001, 1001, 2000, 3000, 1500, 1001, 1001],
        ]);
        assert_eq!(last.average_rate(24000), q(4600, 221));
        assert_eq!(last.variable_frame_rate(24000, 23), Some(true));

        // frag-lastzero.mp4: ffprobe avg_frame_rate 276000/11011. The
        // shortest decoding duration is 0, so the presentation durations
        // decide (MediaInfo master).
        let zero = fragmented([
            &[1001; 8],
            &[1001; 8],
            &[1001, 1001, 1001, 1001, 1001, 1001, 0],
        ]);
        assert_eq!(zero.average_rate(24000), q(276000, 11011));
        assert_eq!(zero.variable_frame_rate(24000, 23), Some(false));

        // frag-zero.mp4: every duration is 0; the presentation times repeat,
        // so the rule gives no value.
        let zeros = fragmented([&[0; 8], &[0; 8], &[0; 7]]);
        assert_eq!(zeros.average_rate(24000), None);
        assert_eq!(zeros.variable_frame_rate(24000, 23), None);
    }

    #[test]
    fn reads_default_durations() {
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[]);
        durations.add_trun(48, 512, None, None);
        durations.add_trun(48, 512, None, None);
        assert_eq!(durations.average_rate(15360), q(30, 1));
        assert_eq!(durations.variable_frame_rate(15360, 96), Some(false));
        // A trun of 0 samples still adds its default duration to min/max.
        durations.add_trun(0, 0, None, None);
        assert_eq!(durations.variable_frame_rate(15360, 96), None);
        // Huge counts without per-sample fields cost no time or memory.
        durations.add_trun(u32::MAX, 512, None, None);
    }

    #[test]
    fn adds_fragment_offsets_after_known_offsets() {
        let mut durations = Mp4Durations::default();
        // moov has 2 samples and offsets for 3.
        durations.set_stts(&[(2, 100)]);
        durations.set_ctts(&[(3, 200)]);
        durations.add_trun(2, 100, None, Some(&[7, 8]));
        // Sample 2 has the moov offset; sample 3 gets 8.
        assert_eq!(durations.ctts, [(3, 200), (1, 8)]);
        assert_eq!(durations.ctts_samples, 4);
        // A gap: offsets of later fragments are not added.
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[(2, 100)]);
        durations.set_ctts(&[(1, 200)]);
        durations.add_trun(2, 100, None, Some(&[7, 8]));
        assert_eq!(durations.ctts_samples, 1);
    }

    #[test]
    fn corrects_negative_stts_deltas() {
        // A delta of -1000 stored as unsigned: FFmpeg clips it to 1 and
        // takes the drift from the next entry.
        let mut durations = Mp4Durations::default();
        durations.set_stts(&[(10, 3000), (1, (-1000i32) as u32), (10, 3000)]);
        assert_eq!(durations.ffmpeg_stts[1], (1, 1));
        assert_eq!(durations.ffmpeg_stts[2], (10, 2900));
    }

    #[test]
    fn survives_extreme_values() {
        let mut durations = Mp4Durations::default();
        let big = [
            (u32::MAX, u32::MAX),
            (u32::MAX, 0),
            (1, MAX_STTS_DELTA + 1),
            (u32::MAX, 1),
        ];
        durations.set_stts(&big);
        durations.set_ctts(&[(u32::MAX, i32::MIN), (u32::MAX, i32::MAX), (0, 1)]);
        durations.add_trun(
            u32::MAX,
            u32::MAX,
            Some(&[u32::MAX, 0, 1]),
            Some(&[i32::MIN]),
        );
        durations.add_trun(u32::MAX, u32::MAX, None, None);
        for timescale in [0, 1, u32::MAX] {
            let _ = durations.average_rate(timescale);
            let _ = durations.base_rate(timescale);
            let _ = durations.variable_frame_rate(timescale, u64::MAX);
        }
    }
}
