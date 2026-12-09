//! ISO BMFF boxes: the iteration over the child boxes of a box in memory,
//! the box headers of the top level, and small helpers.

use std::io;

use crate::input::{Input, Reader};

/// A four-character code.
pub(super) type FourCc = [u8; 4];

/// A box in memory.
#[derive(Clone, Copy, Debug)]
pub(super) struct Atom<'a> {
    /// The box type.
    pub(super) kind: FourCc,
    /// The body after the header.
    pub(super) body: &'a [u8],
}

/// The child boxes of a box, as `mov_read_default` of FFmpeg walks them: a
/// size of 0 extends to the end of the parent, a size of 1 is a 64-bit
/// size, and a box that is larger than the rest of the parent is cut at
/// its end. The walk stops at a header that is not valid.
#[derive(Clone, Debug)]
pub(super) struct Atoms<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Atoms<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
}

impl<'a> Iterator for Atoms<'a> {
    type Item = Atom<'a>;

    fn next(&mut self) -> Option<Atom<'a>> {
        let rest = self.data.get(self.pos..)?;
        let mut r = Reader::new(rest);
        let size = r.u32_be()?;
        let kind = r.array::<4>()?;
        let (size, header) = match size {
            0 => (rest.len() as u64, 8),
            1 => (r.u64_be()?, 16),
            size => (u64::from(size), 8),
        };
        if size < header as u64 {
            self.pos = self.data.len();
            return None;
        }
        let end = usize::try_from(size).unwrap_or(usize::MAX).min(rest.len());
        let body = rest.get(header..end).unwrap_or(&[]);
        self.pos = self.pos.saturating_add(end.max(header));
        Some(Atom { kind, body })
    }
}

/// Splits the version and the flags of a full box from its body.
pub(super) fn full(body: &[u8]) -> Option<(u8, u32, &[u8])> {
    let mut r = Reader::new(body);
    let version = r.u8()?;
    let flags = r.u24_be()?;
    Some((version, flags, r.rest()))
}

/// The header of a box of the top level of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    /// The box type.
    pub(super) kind: FourCc,
    /// The offset of the box.
    pub(super) offset: u64,
    /// The size of the header: 8 or 16 bytes.
    pub(super) header: u64,
    /// The size of the box, or `None` for a box that extends to the end of
    /// the file (size 0).
    pub(super) size: Option<u64>,
}

impl Header {
    /// The offset of the body.
    pub(super) fn body_offset(&self) -> u64 {
        self.offset.saturating_add(self.header)
    }

    /// The offset after the box, or `None` for a box that extends to the
    /// end of the file.
    pub(super) fn end(&self) -> Option<u64> {
        self.size.map(|size| self.offset.saturating_add(size))
    }
}

/// Reads the box header at `offset`. Returns `None` at the end of the
/// input or for a header that is not valid.
pub(super) fn read_header(input: &mut Input<'_>, offset: u64) -> io::Result<Option<Header>> {
    let bytes = input.peek(offset, 16)?;
    let mut r = Reader::new(bytes);
    let (Some(size), Some(kind)) = (r.u32_be(), r.array::<4>()) else {
        return Ok(None);
    };
    let (size, header) = match size {
        0 => (None, 8),
        1 => match r.u64_be() {
            Some(size) => (Some(size), 16),
            None => return Ok(None),
        },
        size => (Some(u64::from(size)), 8),
    };
    if size.is_some_and(|size| size < header) {
        return Ok(None);
    }
    Ok(Some(Header {
        kind,
        offset,
        header,
        size,
    }))
}

/// Formats a four-character code as `av_fourcc_make_string`: letters,
/// digits, and `. -_` as they are, other bytes as `[n]`.
pub(super) fn fourcc_string(code: FourCc) -> String {
    let mut out = String::new();
    for c in code {
        if c.is_ascii_alphanumeric() || (c != 0 && b". -_".contains(&c)) {
            out.push(char::from(c));
        } else {
            out.push_str(&format!("[{c}]"));
        }
    }
    out
}

/// Reads a NUL-terminated string (the bytes before the first NUL).
pub(super) fn c_string(data: &[u8]) -> &[u8] {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    &data[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walks_child_boxes() {
        let mut data = Vec::new();
        data.extend_from_slice(b"\0\0\0\x0cfree\x01\x02\x03\x04");
        data.extend_from_slice(b"\0\0\0\x01mdat\0\0\0\0\0\0\0\x12ab");
        data.extend_from_slice(b"\0\0\0\0skipxyz");
        let atoms: Vec<_> = Atoms::new(&data).collect();
        assert_eq!(atoms.len(), 3);
        assert_eq!(&atoms[0].kind, b"free");
        assert_eq!(atoms[0].body, &[1, 2, 3, 4]);
        assert_eq!(atoms[1].body, b"ab");
        assert_eq!(atoms[2].body, b"xyz");
        // A size below the header stops the walk.
        assert_eq!(Atoms::new(b"\0\0\0\x04free").count(), 0);
        // A box larger than its parent is cut.
        let cut: Vec<_> = Atoms::new(b"\0\0\0\xffabcdxy").collect();
        assert_eq!(cut[0].body, b"xy");
    }

    #[test]
    fn formats_fourccs() {
        assert_eq!(fourcc_string(*b"avc1"), "avc1");
        assert_eq!(fourcc_string([0; 4]), "[0][0][0][0]");
        assert_eq!(fourcc_string(*b"ap4h"), "ap4h");
        assert_eq!(fourcc_string(*b"FF\xa9P"), "FF[169]P");
        assert_eq!(full(&[1, 0, 0, 2, 9]), Some((1, 2, &[9][..])));
        assert_eq!(c_string(b"ab\0cd"), b"ab");
    }
}
