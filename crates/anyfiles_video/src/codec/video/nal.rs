//! NAL units of H.264, HEVC, and VVC: the iteration over the units of a
//! packet, and the removal of the emulation prevention bytes.

use crate::codec::Framing;

/// Iterates over the NAL units of `data`, with the framing of the stream.
/// Each item is a whole NAL unit with its header and the emulation
/// prevention bytes. `Framing::Raw` is read as Annex B.
pub(crate) fn units(data: &[u8], framing: Framing) -> Units<'_> {
    Units {
        data,
        pos: 0,
        framing,
    }
}

/// The iterator of [`units`].
#[derive(Clone, Debug)]
pub(crate) struct Units<'a> {
    data: &'a [u8],
    pos: usize,
    framing: Framing,
}

impl<'a> Iterator for Units<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        match self.framing {
            Framing::LengthPrefixed(size) => self.next_length_prefixed(size),
            Framing::AnnexB | Framing::Raw => self.next_annex_b(),
        }
    }
}

impl<'a> Units<'a> {
    fn next_length_prefixed(&mut self, size: u8) -> Option<&'a [u8]> {
        let size = usize::from(size);
        if !(1..=4).contains(&size) {
            return None;
        }
        loop {
            let header = self.data.get(self.pos..self.pos.checked_add(size)?)?;
            let len = header
                .iter()
                .fold(0usize, |acc, &b| (acc << 8) | usize::from(b));
            let start = self.pos + size;
            let end = start.checked_add(len)?;
            // A length past the end is an error: stop, as FFmpeg does.
            let unit = self.data.get(start..end)?;
            self.pos = end;
            if !unit.is_empty() {
                return Some(unit);
            }
        }
    }

    fn next_annex_b(&mut self) -> Option<&'a [u8]> {
        loop {
            let start = find_start_code(self.data, self.pos)? + 3;
            let end = find_start_code(self.data, start).unwrap_or(self.data.len());
            self.pos = end;
            let unit = self.data.get(start..end)?;
            // Remove the trailing zero bytes: the first byte of a 4-byte
            // start code, or `trailing_zero_8bits`.
            let len = unit.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
            let unit = &unit[..len];
            if !unit.is_empty() {
                return Some(unit);
            }
        }
    }
}

/// Returns the position of the next `00 00 01` at or after `from`.
fn find_start_code(data: &[u8], from: usize) -> Option<usize> {
    let rest = data.get(from..)?;
    rest.windows(3)
        .position(|w| w == [0, 0, 1])
        .map(|i| from + i)
}

/// Returns `true` when `data` starts with an Annex B start code.
pub(crate) fn starts_with_start_code(data: &[u8]) -> bool {
    data.starts_with(&[0, 0, 1]) || data.starts_with(&[0, 0, 0, 1])
}

/// Removes the emulation prevention bytes (`00 00 03` → `00 00`) of at most
/// the first `limit` bytes of a NAL unit.
pub(crate) fn unescape(data: &[u8], limit: usize) -> Vec<u8> {
    let data = data.get(..limit).unwrap_or(data);
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &byte in data {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// The most bytes of a parameter set or an SEI NAL unit that the parsers
/// read. Larger units are cut.
pub(crate) const MAX_UNIT: usize = 1 << 16;

/// The most bytes of a slice NAL unit that the parsers read: enough for
/// the fields of the slice header that they need.
pub(crate) const MAX_SLICE_HEADER: usize = 256;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_annex_b() {
        let data = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 0, 1, 0x65, 4,
        ];
        let units: Vec<_> = units(&data, Framing::AnnexB).collect();
        assert_eq!(units, [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 4]]);
        assert_eq!(units_count(&[0, 0, 1], Framing::AnnexB), 0);
        assert_eq!(units_count(&[1, 2, 3], Framing::Raw), 0);
    }

    fn units_count(data: &[u8], framing: Framing) -> usize {
        units(data, framing).count()
    }

    #[test]
    fn splits_length_prefixed() {
        let data = [0, 0, 0, 2, 0x67, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0x68];
        let units: Vec<_> = units(&data, Framing::LengthPrefixed(4)).collect();
        assert_eq!(units, [&[0x67, 1][..], &[0x68]]);
        // A length past the end stops the iteration.
        let data = [0, 2, 0x67, 1, 0, 9, 1];
        assert_eq!(units_count(&data, Framing::LengthPrefixed(2)), 1);
        assert_eq!(units_count(&data, Framing::LengthPrefixed(0)), 0);
        assert_eq!(units_count(&data, Framing::LengthPrefixed(5)), 0);
    }

    #[test]
    fn removes_emulation_prevention() {
        assert_eq!(unescape(&[0, 0, 3, 1, 0, 0, 3], 100), [0, 0, 1, 0, 0]);
        assert_eq!(unescape(&[0, 0, 3, 0, 0, 3, 0], 100), [0, 0, 0, 0, 0]);
        assert_eq!(unescape(&[5, 0, 0, 3, 1], 3), [5, 0, 0]);
        assert!(starts_with_start_code(&[0, 0, 0, 1, 9]));
        assert!(!starts_with_start_code(&[0, 1]));
    }
}
