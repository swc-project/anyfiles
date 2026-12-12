//! Fragmented MP4 (`mvex`/`moof`/`traf`/`trun`) sample duration and byte accounting.

use crate::info::Context;
use crate::input::{Reader, Result};

use super::{BoxHeader, children, find, read_body};

/// The default duration and size of the samples of a track in the
/// fragments of a fragmented file.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SampleDefaults {
    duration: u32,
    size: u32,
}

/// The totals of the samples of a track in the fragments of a fragmented
/// file.
#[derive(Clone, Copy, Debug)]
pub(super) struct FragmentTotals {
    /// The sum of the sample durations, in the time scale of the media.
    pub(super) units: u64,
    /// The sum of the sample sizes.
    pub(super) bytes: u64,
    /// False when a `trun` box ends before its last sample.
    pub(super) complete: bool,
}

impl Default for FragmentTotals {
    fn default() -> Self {
        Self {
            units: 0,
            bytes: 0,
            complete: true,
        }
    }
}

impl FragmentTotals {
    pub(super) fn add(&mut self, other: FragmentTotals) {
        self.units = self.units.saturating_add(other.units);
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.complete &= other.complete;
    }
}

/// Returns the default sample duration and size of the track `id` in the
/// `trex` boxes of an `mvex` box.
pub(super) fn trex_defaults(
    cx: &mut Context<'_, '_>,
    mvex: &BoxHeader,
    id: u32,
) -> Result<SampleDefaults> {
    for trex in children(cx, mvex.body, mvex.end)? {
        if &trex.kind != b"trex" {
            continue;
        }
        let body = read_body(cx, &trex)?;
        let mut reader = Reader::new(&body);
        if reader.skip(4).and_then(|()| reader.u32_be()) == Some(id) {
            // The sample description index, the duration, and the size.
            reader.skip(4);
            let duration = reader.u32_be().unwrap_or(0);
            let size = reader.u32_be().unwrap_or(0);
            return Ok(SampleDefaults { duration, size });
        }
    }
    Ok(SampleDefaults::default())
}

/// Sums the samples of the track `id` in a `moof` box of a fragmented
/// file.
pub(super) fn fragment_totals(
    cx: &mut Context<'_, '_>,
    moof: &BoxHeader,
    id: u32,
    trex: SampleDefaults,
) -> Result<FragmentTotals> {
    let mut total = FragmentTotals::default();
    for traf in children(cx, moof.body, moof.end)? {
        if &traf.kind != b"traf" {
            continue;
        }
        let boxes = children(cx, traf.body, traf.end)?;
        let Some(tfhd) = find(&boxes, b"tfhd") else {
            continue;
        };
        let tfhd = read_body(cx, &tfhd)?;
        let mut reader = Reader::new(&tfhd);
        let (Some(flags), Some(track)) = (reader.u32_be(), reader.u32_be()) else {
            continue;
        };
        if track != id {
            continue;
        }
        // The optional fields: the base data offset, the sample
        // description index, the default sample duration, and the default
        // sample size.
        let mut defaults = trex;
        let skip = if flags & 0x01 != 0 { 8 } else { 0 } + if flags & 0x02 != 0 { 4 } else { 0 };
        reader.skip(skip);
        if flags & 0x08 != 0
            && let Some(duration) = reader.u32_be()
        {
            defaults.duration = duration;
        }
        if flags & 0x10 != 0
            && let Some(size) = reader.u32_be()
        {
            defaults.size = size;
        }
        for trun in boxes.iter().filter(|b| &b.kind == b"trun") {
            total.add(trun_totals(cx, trun, defaults)?);
        }
    }
    Ok(total)
}

/// Sums the sample durations and sizes of a `trun` box. Reads the table of
/// samples in parts, because a long fragment can have a large table.
fn trun_totals(
    cx: &mut Context<'_, '_>,
    trun: &BoxHeader,
    defaults: SampleDefaults,
) -> Result<FragmentTotals> {
    let mut reader = Reader::new(cx.input.peek(trun.body, 8)?);
    let (Some(flags), Some(count)) = (reader.u32_be(), reader.u32_be()) else {
        return Ok(FragmentTotals {
            complete: false,
            ..FragmentTotals::default()
        });
    };
    let count = u64::from(count);
    // Each sample has a duration, a size, flags, and a composition time
    // offset when the flags say so.
    let has_duration = flags & 0x100 != 0;
    let has_size = flags & 0x200 != 0;
    let sample_len = 4 * u64::from((flags & 0xf00).count_ones());
    if sample_len == 0 {
        return Ok(FragmentTotals {
            units: count * u64::from(defaults.duration),
            bytes: count * u64::from(defaults.size),
            complete: true,
        });
    }
    // The data offset and the flags of the first sample come before the
    // table.
    let skip = if flags & 0x01 != 0 { 4 } else { 0 } + if flags & 0x04 != 0 { 4 } else { 0 };
    let start = trun.body + 8 + skip;
    let end = start
        .saturating_add(count.saturating_mul(sample_len))
        .min(trun.end);
    let part = 64 * 1024 / sample_len * sample_len;
    let mut total = FragmentTotals::default();
    let mut samples = 0u64;
    let mut offset = start;
    while offset < end {
        let len = (end - offset).min(part);
        let data = cx.input.read(offset, len)?;
        for sample in data.chunks_exact(sample_len as usize) {
            let field = |at: usize| {
                u32::from_be_bytes([sample[at], sample[at + 1], sample[at + 2], sample[at + 3]])
            };
            let duration = if has_duration {
                field(0)
            } else {
                defaults.duration
            };
            let size = if has_size {
                field(if has_duration { 4 } else { 0 })
            } else {
                defaults.size
            };
            total.units = total.units.saturating_add(u64::from(duration));
            total.bytes = total.bytes.saturating_add(u64::from(size));
            samples += 1;
        }
        if (data.len() as u64) < len {
            break;
        }
        offset += len;
    }
    total.complete = samples == count;
    Ok(total)
}
