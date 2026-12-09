//! Fragmented MP4: the `moof` boxes (`mov_read_tfhd`, `mov_read_tfdt`,
//! `mov_read_trun`), the segment index (`sidx`), and the movie fragment
//! random access box (`mfra`).

use super::boxes::{Atoms, full};
use crate::input::Reader;
use crate::timing::Mp4Durations;

/// The number of samples of each track that are kept for the first
/// packets and the analysis window.
pub(super) const KEPT_SAMPLES: usize = 512;

/// The most presentation times of a track that `scan` keeps.
pub(super) const MAX_SCAN_PTS: usize = 1 << 22;

/// The most runs of samples of a track whose presence `scan` checks at the
/// end, for an input of unknown size.
const MAX_PENDING: usize = 1 << 20;

/// A `trex` box: the default values of the fragments of a track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Trex {
    pub(super) track_id: u32,
    pub(super) stsd_id: u32,
    pub(super) duration: u32,
    pub(super) size: u32,
    pub(super) flags: u32,
}

/// Reads a `trex` box.
pub(super) fn read_trex(body: &[u8]) -> Option<Trex> {
    let (_, _, rest) = full(body)?;
    let mut r = Reader::new(rest);
    Some(Trex {
        track_id: r.u32_be()?,
        stsd_id: r.u32_be()?,
        duration: r.u32_be()?,
        size: r.u32_be()?,
        flags: r.u32_be()?,
    })
}

/// A sample of a fragment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FragmentSample {
    /// The offset of the sample data.
    pub(super) offset: u64,
    /// The size of the sample.
    pub(super) size: u32,
    /// The decoding time.
    pub(super) dts: i64,
    /// The duration.
    pub(super) duration: u32,
    /// The composition offset.
    pub(super) cts: i32,
}

/// What the fragments that are read give for one track.
#[derive(Clone, Debug, Default)]
pub(super) struct FragmentTrack {
    /// The track ID.
    pub(super) track_id: u32,
    /// The sample durations of `moov` and of the fragments (video
    /// tracks).
    pub(super) durations: Mp4Durations,
    /// The samples of the fragments.
    pub(super) samples: u64,
    /// The bytes of the samples of the fragments.
    pub(super) bytes: u64,
    /// The decoding time after the last sample (`sc->track_end`).
    pub(super) track_end: Option<i64>,
    /// The first samples, up to [`KEPT_SAMPLES`].
    pub(super) first: Vec<FragmentSample>,
    /// With `scan`: the samples and bytes whose data is in the input.
    pub(super) present: (u64, u64),
    /// With `scan` and an input of unknown size: runs of samples of the
    /// same size (offset, size, count) whose presence is checked at the
    /// end.
    pub(super) pending: Vec<(u64, u32, u64)>,
    /// With `scan`: the presentation times of the samples.
    pub(super) pts: Vec<i64>,
    /// The offset after the last byte of sample data.
    pub(super) data_end: u64,
    /// The decoding time of the next `trun` of the current fragment.
    next_dts: Option<i64>,
    /// The `tfdt` of the current track fragment.
    tfdt: Option<i64>,
}

impl FragmentTrack {
    pub(super) fn new(track_id: u32, durations: Mp4Durations, track_end: Option<i64>) -> Self {
        Self {
            track_id,
            durations,
            track_end,
            ..Self::default()
        }
    }
}

/// The defaults of a track fragment (`tfhd` and `trex`).
#[derive(Clone, Copy, Debug)]
struct Defaults {
    base: u64,
    duration: u32,
    size: u32,
}

/// What `scan` collects, and the size of the input when it is known.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scan {
    /// The options ask for `scan`.
    pub(super) enabled: bool,
    /// The size of the input.
    pub(super) size: Option<u64>,
}

/// Reads a `moof` box at `moof_offset` and adds its samples to `tracks`.
pub(super) fn read_moof(
    body: &[u8],
    moof_offset: u64,
    trex: &[Trex],
    tracks: &mut [FragmentTrack],
    scan: Scan,
) {
    let mut implicit = moof_offset;
    for track in tracks.iter_mut() {
        track.next_dts = None;
    }
    for traf in Atoms::new(body).filter(|a| &a.kind == b"traf") {
        let mut current: Option<(usize, Defaults)> = None;
        for atom in Atoms::new(traf.body) {
            match &atom.kind {
                b"tfhd" => {
                    current = read_tfhd(atom.body, moof_offset, implicit, trex, tracks);
                    if let Some((index, _)) = current
                        && let Some(track) = tracks.get_mut(index)
                    {
                        track.next_dts = None;
                        track.tfdt = None;
                    }
                }
                b"tfdt" => {
                    if let Some((index, _)) = current
                        && let Some((version, _, rest)) = full(atom.body)
                        && let Some(track) = tracks.get_mut(index)
                    {
                        let mut r = Reader::new(rest);
                        let time = if version != 0 {
                            r.u64_be().map(|t| t as i64)
                        } else {
                            r.u32_be().map(i64::from)
                        };
                        if let Some(time) = time {
                            track.tfdt = Some(time);
                            track.track_end = Some(time);
                        }
                    }
                }
                b"trun" => {
                    if let Some((index, defaults)) = current
                        && let Some(track) = tracks.get_mut(index)
                        && let Some(end) = read_trun(atom.body, defaults, track, scan)
                    {
                        implicit = end;
                    }
                }
                _ => {}
            }
        }
    }
}

/// Reads a `tfhd` box. Returns the index of the track and the defaults.
fn read_tfhd(
    body: &[u8],
    moof_offset: u64,
    implicit: u64,
    trex: &[Trex],
    tracks: &[FragmentTrack],
) -> Option<(usize, Defaults)> {
    let (_, flags, rest) = full(body)?;
    let mut r = Reader::new(rest);
    let track_id = r.u32_be()?;
    if track_id == 0 {
        return None;
    }
    let trex = trex.iter().find(|t| t.track_id == track_id)?;
    let index = tracks.iter().position(|t| t.track_id == track_id)?;
    let base = if flags & 0x01 != 0 {
        r.u64_be()?
    } else if flags & 0x02_0000 != 0 {
        moof_offset
    } else {
        implicit
    };
    if flags & 0x02 != 0 {
        r.u32_be()?;
    }
    let duration = if flags & 0x08 != 0 {
        r.u32_be()?
    } else {
        trex.duration
    };
    let size = if flags & 0x10 != 0 {
        r.u32_be()?
    } else {
        trex.size
    };
    Some((
        index,
        Defaults {
            base,
            duration,
            size,
        },
    ))
}

/// Adds a run of `count` samples of `size` bytes at `offset` to the
/// `scan` values of a track.
fn scan_run(track: &mut FragmentTrack, scan: Scan, offset: u64, size: u32, count: u64) {
    if !scan.enabled || count == 0 {
        return;
    }
    let total = u64::from(size).saturating_mul(count);
    match scan.size {
        Some(input) if offset >= input => {}
        Some(input) => {
            let end = offset.saturating_add(total);
            let samples = if end <= input || size == 0 {
                count
            } else {
                (input - offset).div_ceil(u64::from(size)).min(count)
            };
            track.present.0 += samples;
            track.present.1 += end.min(input) - offset;
        }
        None if track.pending.len() < MAX_PENDING => track.pending.push((offset, size, count)),
        None => {
            track.present.0 += count;
            track.present.1 = track.present.1.saturating_add(total);
        }
    }
}

/// Reads a `trun` box. Returns the offset after its data.
fn read_trun(
    body: &[u8],
    defaults: Defaults,
    track: &mut FragmentTrack,
    scan: Scan,
) -> Option<u64> {
    let (_, flags, rest) = full(body)?;
    let mut r = Reader::new(rest);
    let entries = r.u32_be()?;
    let data_offset = if flags & 0x01 != 0 { r.i32_be()? } else { 0 };
    if flags & 0x04 != 0 {
        r.u32_be()?;
    }
    let per_sample = [0x100, 0x200, 0x400, 0x800]
        .iter()
        .filter(|&&f| flags & f != 0)
        .count()
        * 4;
    let entries = match r.remaining().checked_div(per_sample) {
        Some(fit) => (entries as usize).min(fit),
        None => entries as usize,
    };
    let mut dts = track
        .next_dts
        .or(track.tfdt)
        .or(track.track_end)
        .unwrap_or(0);
    let mut offset = defaults.base.checked_add_signed(i64::from(data_offset))?;
    let mut durations = (flags & 0x100 != 0).then(|| Vec::with_capacity(entries.min(1 << 16)));
    let mut offsets = (flags & 0x800 != 0).then(|| Vec::with_capacity(entries.min(1 << 16)));
    let mut count = 0u64;
    let mut i = 0usize;
    while i < entries {
        if per_sample == 0 && i >= KEPT_SAMPLES {
            // The samples of a run without per-sample fields are all the
            // same: add the rest at once.
            let rest = (entries - i) as u64;
            let size = defaults.size;
            if size == 0 {
                break;
            }
            scan_run(track, scan, offset, size, rest);
            if scan.enabled {
                for k in 0..rest.min(MAX_SCAN_PTS.saturating_sub(track.pts.len()) as u64) {
                    let k = i64::try_from(k).unwrap_or(i64::MAX);
                    track
                        .pts
                        .push(dts.saturating_add(k.saturating_mul(i64::from(defaults.duration))));
                }
            }
            dts = dts.saturating_add(
                i64::try_from(rest)
                    .unwrap_or(i64::MAX)
                    .saturating_mul(i64::from(defaults.duration)),
            );
            offset = offset.saturating_add(u64::from(size).saturating_mul(rest));
            track.samples += rest;
            track.bytes = track
                .bytes
                .saturating_add(u64::from(size).saturating_mul(rest));
            count += rest;
            break;
        }
        i += 1;
        let duration = if flags & 0x100 != 0 {
            r.u32_be()?
        } else {
            defaults.duration
        };
        let size = if flags & 0x200 != 0 {
            r.u32_be()?
        } else {
            defaults.size
        };
        if flags & 0x400 != 0 {
            r.u32_be()?;
        }
        let cts = if flags & 0x800 != 0 { r.i32_be()? } else { 0 };
        if size == 0 {
            break;
        }
        let sample = FragmentSample {
            offset,
            size,
            dts,
            duration,
            cts,
        };
        if track.first.len() < KEPT_SAMPLES {
            track.first.push(sample);
        }
        scan_run(track, scan, offset, size, 1);
        if scan.enabled && track.pts.len() < MAX_SCAN_PTS {
            track.pts.push(dts.saturating_add(i64::from(cts)));
        }
        if let Some(d) = durations.as_mut() {
            d.push(duration);
        }
        if let Some(o) = offsets.as_mut() {
            o.push(cts);
        }
        dts = dts.saturating_add(i64::from(duration));
        offset = offset.saturating_add(u64::from(size));
        track.samples += 1;
        track.bytes = track.bytes.saturating_add(u64::from(size));
        count += 1;
    }
    track.data_end = track.data_end.max(offset);
    track.durations.add_trun(
        u32::try_from(count).unwrap_or(u32::MAX),
        defaults.duration,
        durations.as_deref(),
        offsets.as_deref(),
    );
    track.next_dts = Some(dts);
    track.track_end = Some(dts);
    Some(offset)
}

/// The end of each track fragment of a `moof` box: the track ID and the
/// decoding time after its last sample, from `tfdt` (or `start` when the
/// box has none) and the sample durations.
pub(super) fn moof_ends(body: &[u8], trex: &[Trex], start: Option<(u32, i64)>) -> Vec<(u32, i64)> {
    let mut ends: Vec<(u32, i64)> = Vec::new();
    for traf in Atoms::new(body).filter(|a| &a.kind == b"traf") {
        let mut track_id = None;
        let mut duration = 0;
        let mut dts = None;
        let mut total: i64 = 0;
        for atom in Atoms::new(traf.body) {
            match &atom.kind {
                b"tfhd" => {
                    let Some((_, flags, rest)) = full(atom.body) else {
                        continue;
                    };
                    let mut r = Reader::new(rest);
                    let Some(id) = r.u32_be() else { continue };
                    track_id = Some(id);
                    if flags & 0x01 != 0 {
                        r.skip(8);
                    }
                    if flags & 0x02 != 0 {
                        r.skip(4);
                    }
                    duration = if flags & 0x08 != 0 {
                        r.u32_be().unwrap_or(0)
                    } else {
                        trex.iter()
                            .find(|t| t.track_id == id)
                            .map_or(0, |t| t.duration)
                    };
                }
                b"tfdt" => {
                    if let Some((version, _, rest)) = full(atom.body) {
                        let mut r = Reader::new(rest);
                        dts = if version != 0 {
                            r.u64_be().map(|t| t as i64)
                        } else {
                            r.u32_be().map(i64::from)
                        };
                    }
                }
                b"trun" => {
                    let Some((_, flags, rest)) = full(atom.body) else {
                        continue;
                    };
                    let mut r = Reader::new(rest);
                    let Some(entries) = r.u32_be() else { continue };
                    if flags & 0x01 != 0 {
                        r.skip(4);
                    }
                    if flags & 0x04 != 0 {
                        r.skip(4);
                    }
                    if flags & 0x100 == 0 {
                        total = total.saturating_add(i64::from(duration) * i64::from(entries));
                        continue;
                    }
                    let stride = [0x100, 0x200, 0x400, 0x800]
                        .iter()
                        .filter(|&&f| flags & f != 0)
                        .count()
                        * 4;
                    for _ in 0..(entries as usize).min(r.remaining() / stride) {
                        let d = r.u32_be().unwrap_or(0);
                        r.skip(stride - 4);
                        total = total.saturating_add(i64::from(d));
                    }
                }
                _ => {}
            }
        }
        let Some(id) = track_id else { continue };
        let base = dts.or_else(|| start.filter(|(t, _)| *t == id).map(|(_, time)| time));
        if let Some(base) = base {
            ends.push((id, base.saturating_add(total)));
        }
    }
    ends
}

/// A segment index (`sidx`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sidx {
    /// The reference ID.
    pub(super) track_id: u32,
    /// The time scale.
    pub(super) timescale: u32,
    /// The presentation time after the last subsegment.
    pub(super) end_time: i64,
    /// The offset after the last referenced byte.
    pub(super) end_offset: u64,
    /// A reference has `reference_type` 1 (an index of indexes).
    pub(super) hierarchical: bool,
}

/// Reads a `sidx` box whose box ends at `box_end` (`mov_read_sidx`).
pub(super) fn read_sidx(body: &[u8], box_end: u64) -> Option<Sidx> {
    let (version, _, rest) = full(body)?;
    if version > 1 {
        return None;
    }
    let mut r = Reader::new(rest);
    let track_id = r.u32_be()?;
    let timescale = r.u32_be()?;
    if timescale == 0 || timescale > i32::MAX as u32 {
        return None;
    }
    let (mut time, first_offset) = if version == 0 {
        (i64::from(r.u32_be()?), u64::from(r.u32_be()?))
    } else {
        (r.u64_be()? as i64, r.u64_be()?)
    };
    let mut offset = box_end.checked_add(first_offset)?;
    r.skip(2)?;
    let count = r.u16_be()?;
    if count == 0 {
        return None;
    }
    let mut hierarchical = false;
    for _ in 0..count {
        let size = r.u32_be()?;
        let duration = r.u32_be()?;
        r.u32_be()?;
        if size & 0x8000_0000 != 0 {
            hierarchical = true;
        }
        offset = offset.checked_add(u64::from(size & 0x7FFF_FFFF))?;
        time = time.checked_add(i64::from(duration))?;
    }
    Some(Sidx {
        track_id,
        timescale,
        end_time: time,
        end_offset: offset,
        hierarchical,
    })
}

/// The last entry of each track of the `tfra` boxes of an `mfra` box: the
/// track ID, the time, and the offset of the `moof` box.
pub(super) fn read_mfra(body: &[u8]) -> Vec<(u32, i64, u64)> {
    let mut last = Vec::new();
    for atom in Atoms::new(body).filter(|a| &a.kind == b"tfra") {
        let Some((version, _, rest)) = full(atom.body) else {
            continue;
        };
        let mut r = Reader::new(rest);
        let (Some(track_id), Some(lengths), Some(count)) = (r.u32_be(), r.u32_be(), r.u32_be())
        else {
            continue;
        };
        let extra = ((lengths >> 4) & 3) + ((lengths >> 2) & 3) + (lengths & 3) + 3;
        let mut entry = None;
        for _ in 0..count {
            let (time, offset) = if version == 1 {
                let (Some(t), Some(o)) = (r.u64_be(), r.u64_be()) else {
                    break;
                };
                (t as i64, o)
            } else {
                let (Some(t), Some(o)) = (r.u32_be(), r.u32_be()) else {
                    break;
                };
                (i64::from(t), u64::from(o))
            };
            if r.skip(extra as usize).is_none() {
                break;
            }
            if entry.is_none_or(|(_, o)| offset >= o) {
                entry = Some((time, offset));
            }
        }
        if let Some((time, offset)) = entry {
            last.push((track_id, time, offset));
        }
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fragments() {
        // tfhd: track 1, default-base-is-moof, default duration 512, default
        // size 100; trun: 3 samples with data offset 8 and sizes.
        let mut traf = Vec::new();
        traf.extend_from_slice(b"\0\0\0\x18tfhd\0\x02\0\x18\0\0\0\x01\0\0\x02\0\0\0\0\x64");
        traf.extend_from_slice(b"\0\0\0\x14tfdt\x01\0\0\0\0\0\0\0\0\0\x04\0");
        traf.extend_from_slice(b"\0\0\0\x20trun\0\0\x02\x01\0\0\0\x03\0\0\0\x08");
        traf.extend_from_slice(&[0, 0, 0, 10, 0, 0, 0, 20, 0, 0, 0, 30]);
        let mut moof = Vec::new();
        moof.extend_from_slice(&(8 + traf.len() as u32).to_be_bytes());
        moof.extend_from_slice(b"traf");
        moof.extend_from_slice(&traf);
        let trex = [Trex {
            track_id: 1,
            ..Trex::default()
        }];
        let mut tracks = vec![FragmentTrack::new(1, Mp4Durations::default(), None)];
        let scan = Scan {
            enabled: true,
            size: Some(1050),
        };
        read_moof(&moof, 1000, &trex, &mut tracks, scan);
        let track = &tracks[0];
        assert_eq!(track.samples, 3);
        assert_eq!(track.bytes, 60);
        assert_eq!(track.track_end, Some(1024 + 3 * 512));
        assert_eq!(track.first[0].offset, 1008);
        assert_eq!(track.first[2].offset, 1038);
        assert_eq!(track.data_end, 1068);
        // The third sample is cut: FFmpeg returns its first 12 bytes.
        assert_eq!(track.present, (3, 42));
        assert_eq!(track.pts, [1024, 1536, 2048]);
        assert_eq!(moof_ends(&moof, &trex, None), [(1, 1024 + 3 * 512)]);
    }

    #[test]
    fn reads_segment_indexes() {
        let mut body = vec![1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0x32, 0];
        body.extend_from_slice(&[0; 8]);
        body.extend_from_slice(&76u64.to_be_bytes());
        body.extend_from_slice(&[0, 0, 0, 2]);
        for (size, duration) in [(100u32, 512u32), (200, 512)] {
            body.extend_from_slice(&size.to_be_bytes());
            body.extend_from_slice(&duration.to_be_bytes());
            body.extend_from_slice(&[0x90, 0, 0, 0]);
        }
        let sidx = read_sidx(&body, 1000).unwrap();
        assert_eq!(sidx.end_offset, 1376);
        assert_eq!(sidx.end_time, 1024);
        assert!(!sidx.hierarchical);
    }
}
