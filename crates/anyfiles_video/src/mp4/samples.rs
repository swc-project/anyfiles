//! The samples of the sample tables of a track, in file order, as
//! `mov_build_index` of FFmpeg builds its index.

use super::track::SampleTable;

/// A sample (or, for uncompressed audio, a group of PCM frames).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sample {
    /// The offset of the data.
    pub(super) offset: u64,
    /// The size of the data.
    pub(super) size: u32,
    /// The decoding time, before the edit list.
    pub(super) dts: i64,
    /// The duration.
    pub(super) duration: u32,
    /// The composition offset.
    pub(super) cts: i32,
}

/// The samples of a track.
#[derive(Clone, Debug)]
pub(super) struct Samples<'a> {
    table: &'a SampleTable,
    /// The PCM frame size for the chunk mode of uncompressed audio, or 0.
    chunk_frame_size: u32,
    chunk: usize,
    stsc_index: usize,
    in_chunk: u32,
    chunk_samples: u32,
    offset: u64,
    sample: u32,
    stts_index: usize,
    stts_used: u32,
    ctts_index: usize,
    ctts_used: u32,
    dts: i64,
}

impl<'a> Samples<'a> {
    /// Iterates the samples of `table`. `chunk_frame_size` is the size of
    /// one PCM frame of all channels for the chunk mode of FFmpeg
    /// (uncompressed audio whose `stts` has one entry of duration 1), else
    /// 0.
    pub(super) fn new(table: &'a SampleTable, chunk_frame_size: u32) -> Self {
        let mut samples = Self {
            table,
            chunk_frame_size,
            chunk: 0,
            stsc_index: 0,
            in_chunk: 0,
            chunk_samples: 0,
            offset: 0,
            sample: 0,
            stts_index: 0,
            stts_used: 0,
            ctts_index: 0,
            ctts_used: 0,
            dts: -table.dts_shift,
        };
        samples.enter_chunk();
        samples
    }

    /// Moves to the chunk `self.chunk`.
    fn enter_chunk(&mut self) {
        let table = self.table;
        let Some(&offset) = table.chunks.get(self.chunk) else {
            return;
        };
        while self.stsc_index + 1 < table.stsc.len()
            && self.chunk as u64 + 1 == u64::from(table.stsc[self.stsc_index + 1].first)
        {
            self.stsc_index += 1;
        }
        self.offset = offset;
        self.in_chunk = 0;
        self.chunk_samples = table.stsc.get(self.stsc_index).map_or(0, |e| e.count);
    }

    /// The next PCM group of the chunk mode.
    fn next_group(&mut self) -> Option<Sample> {
        loop {
            self.table.chunks.get(self.chunk)?;
            let left = self.chunk_samples.saturating_sub(self.in_chunk);
            if left == 0 {
                self.chunk += 1;
                self.enter_chunk();
                continue;
            }
            let frames = left.min(1024);
            let size = frames.saturating_mul(self.chunk_frame_size);
            let sample = Sample {
                offset: self.offset,
                size,
                dts: self.dts,
                duration: frames,
                cts: 0,
            };
            self.in_chunk += frames;
            self.offset = self.offset.saturating_add(u64::from(size));
            self.dts = self.dts.saturating_add(i64::from(frames));
            return Some(sample);
        }
    }
}

impl Iterator for Samples<'_> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if self.chunk_frame_size > 0 {
            return self.next_group();
        }
        let table = self.table;
        loop {
            table.chunks.get(self.chunk)?;
            if self.in_chunk >= self.chunk_samples {
                self.chunk += 1;
                self.enter_chunk();
                continue;
            }
            if self.sample >= table.sample_count {
                return None;
            }
            let size = if table.sample_size > 0 {
                table.sample_size
            } else {
                table.sizes.get(self.sample as usize).copied().unwrap_or(0)
            };
            let duration = table.stts.get(self.stts_index).map_or(0, |e| e.1);
            let cts = table.ctts.get(self.ctts_index).map_or(0, |e| e.1);
            let sample = Sample {
                offset: self.offset,
                size,
                dts: self.dts,
                duration,
                cts,
            };
            self.offset = self.offset.saturating_add(u64::from(size));
            self.dts = self.dts.saturating_add(i64::from(duration));
            self.in_chunk += 1;
            self.sample += 1;
            self.stts_used += 1;
            if self.stts_index + 1 < table.stts.len()
                && table
                    .stts
                    .get(self.stts_index)
                    .is_some_and(|e| self.stts_used >= e.0)
            {
                self.stts_index += 1;
                self.stts_used = 0;
            }
            self.ctts_used += 1;
            if table
                .ctts
                .get(self.ctts_index)
                .is_some_and(|e| self.ctts_used >= e.0)
            {
                self.ctts_index += 1;
                self.ctts_used = 0;
            }
            return Some(sample);
        }
    }
}

/// The chunks of a track with the number of samples of each, as FFmpeg
/// places them (`mov_build_index`): (offset, samples). In the chunk mode
/// of uncompressed audio, the samples are PCM frames and are not limited
/// by the `stsz` sample count.
pub(super) fn chunk_runs(
    table: &SampleTable,
    chunk_mode: bool,
) -> impl Iterator<Item = (u64, u64)> + '_ {
    let mut stsc_index = 0usize;
    let mut remaining = u64::from(table.sample_count);
    table
        .chunks
        .iter()
        .enumerate()
        .map_while(move |(i, &offset)| {
            while stsc_index + 1 < table.stsc.len()
                && i as u64 + 1 == u64::from(table.stsc[stsc_index + 1].first)
            {
                stsc_index += 1;
            }
            let count = u64::from(table.stsc.get(stsc_index).map_or(0, |e| e.count));
            if chunk_mode {
                return Some((offset, count));
            }
            if remaining == 0 {
                return None;
            }
            let count = count.min(remaining);
            remaining -= count;
            Some((offset, count))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::track::Stsc;

    #[test]
    fn walks_chunks() {
        let table = SampleTable {
            stts: vec![(3, 512)],
            ctts: vec![(1, 1024), (2, 0)],
            stsc: vec![
                Stsc {
                    first: 1,
                    count: 2,
                    id: 1,
                },
                Stsc {
                    first: 2,
                    count: 1,
                    id: 1,
                },
            ],
            sample_size: 0,
            sample_count: 3,
            sizes: vec![10, 20, 30],
            data_size: 60,
            chunks: vec![100, 500],
            dts_shift: 0,
        };
        let samples: Vec<_> = Samples::new(&table, 0).collect();
        assert_eq!(samples.len(), 3);
        assert_eq!(
            chunk_runs(&table, false).collect::<Vec<_>>(),
            [(100, 2), (500, 1)]
        );
        assert_eq!(
            (samples[0].offset, samples[0].size, samples[0].cts),
            (100, 10, 1024)
        );
        assert_eq!((samples[1].offset, samples[1].dts), (110, 512));
        assert_eq!(
            (samples[2].offset, samples[2].dts, samples[2].cts),
            (500, 1024, 0)
        );

        // The chunk mode of PCM audio: 1500 frames of 4 bytes in one chunk.
        let pcm = SampleTable {
            stts: vec![(1500, 1)],
            stsc: vec![Stsc {
                first: 1,
                count: 1500,
                id: 1,
            }],
            sample_size: 1,
            sample_count: 1500,
            chunks: vec![8],
            ..SampleTable::default()
        };
        let groups: Vec<_> = Samples::new(&pcm, 4).collect();
        assert_eq!(groups.len(), 2);
        assert_eq!(
            (groups[0].size, groups[1].offset, groups[1].dts),
            (4096, 4104, 1024)
        );
    }
}
