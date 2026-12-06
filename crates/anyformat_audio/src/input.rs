//! Range reads from a [`ByteSource`], and checked readers for byte slices.

use std::io;

use anyformat::source::ByteSource;

use crate::{AudioError, AudioFormat};

/// The largest size of the read buffer of [`Input`].
const WINDOW: usize = 64 * 1024;

/// The size of the first read of [`Input`]. Most headers and tags of a small
/// file fit in it, so a small read is enough.
const FIRST_WINDOW: usize = 4 * 1024;

/// The error of a parser: an I/O error of the source, or an error of the
/// audio API.
#[derive(Debug)]
pub(crate) enum Failure {
    Io(io::Error),
    Audio(AudioError),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<AudioError> for Failure {
    fn from(error: AudioError) -> Self {
        Self::Audio(error)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Failure>;

/// Returns a decode error for `format`.
pub(crate) fn invalid<T>(format: AudioFormat, message: &str) -> Result<T> {
    Err(AudioError::decode(format, message).into())
}

/// A [`ByteSource`] with a read buffer. Small reads near each other use the
/// buffer, so a parser can read headers one by one. The buffer starts at
/// 4 KiB and doubles at each refill up to 64 KiB, so a parser that reads
/// only a few headers reads little, and a parser that reads on reads in
/// large blocks. A read that skips over data starts again at 4 KiB, so a
/// parser that reads headers far apart, for example the fragments of an
/// MP4 file, does not read the data between them.
pub(crate) struct Input<'a> {
    source: &'a mut dyn ByteSource,
    len: u64,
    window: Vec<u8>,
    window_start: u64,
    next_window: usize,
}

impl<'a> Input<'a> {
    pub(crate) fn new(source: &'a mut dyn ByteSource) -> Self {
        let len = source.len();
        Self {
            source,
            len,
            window: Vec::new(),
            window_start: 0,
            next_window: FIRST_WINDOW,
        }
    }

    /// The length of the input in bytes.
    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// Returns up to `len` bytes at `offset`. The result is shorter at the
    /// end of the input. `len` must not be larger than 64 KiB.
    pub(crate) fn peek(&mut self, offset: u64, len: usize) -> io::Result<&[u8]> {
        debug_assert!(len <= WINDOW);
        let window_end = self.window_start + self.window.len() as u64;
        let end = offset.saturating_add(len as u64).min(self.len);
        if offset < self.window_start || end > window_end {
            if offset < self.window_start || offset > window_end {
                self.next_window = FIRST_WINDOW;
            }
            self.window.resize(len.max(self.next_window), 0);
            self.next_window = (self.next_window * 2).min(WINDOW);
            let n = fill(self.source, offset, &mut self.window)?;
            self.window.truncate(n);
            self.window_start = offset;
        }
        let start = usize::try_from(offset - self.window_start).unwrap_or(usize::MAX);
        let rest = self.window.get(start..).unwrap_or(&[]);
        Ok(&rest[..rest.len().min(len)])
    }

    /// Returns up to `len` bytes at `offset` in a new vector. The result is
    /// shorter at the end of the input.
    pub(crate) fn read(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let len = len.min(self.len.saturating_sub(offset));
        let Ok(len) = usize::try_from(len) else {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "the range is too large",
            ));
        };
        if len <= WINDOW {
            return Ok(self.peek(offset, len)?.to_vec());
        }
        let mut data = vec![0; len];
        let n = fill(self.source, offset, &mut data)?;
        data.truncate(n);
        Ok(data)
    }
}

/// Reads from `source` at `offset` until `buf` is full or the input ends.
/// Returns the number of bytes read.
fn fill(source: &mut dyn ByteSource, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match source.read_at(offset + filled as u64, &mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

/// A checked reader over a byte slice. Each method returns `None` when the
/// slice has not enough bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// The bytes after the position.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or(&[])
    }

    pub(crate) fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.pos..self.pos.checked_add(len)?)?;
        self.pos += len;
        Some(bytes)
    }

    pub(crate) fn skip(&mut self, len: usize) -> Option<()> {
        self.bytes(len).map(|_| ())
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[b]| b)
    }

    pub(crate) fn u16_be(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub(crate) fn u16_le(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub(crate) fn u24_be(&mut self) -> Option<u32> {
        let [a, b, c] = self.array()?;
        Some(u32::from_be_bytes([0, a, b, c]))
    }

    pub(crate) fn u32_be(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    pub(crate) fn u32_le(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub(crate) fn u64_be(&mut self) -> Option<u64> {
        self.array().map(u64::from_be_bytes)
    }

    pub(crate) fn u64_le(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peeks_and_reads() {
        let data: Vec<u8> = (0..=255u8).cycle().take(200_000).collect();
        let mut source = data.as_slice();
        let mut input = Input::new(&mut source);
        assert_eq!(input.len(), 200_000);
        assert_eq!(input.peek(10, 3).unwrap(), &[10, 11, 12]);
        assert_eq!(input.peek(199_998, 10).unwrap(), &[62, 63]);
        assert_eq!(input.peek(300_000, 10).unwrap(), &[] as &[u8]);
        assert_eq!(input.read(5, 100_000).unwrap(), data[5..100_005]);
        assert_eq!(input.read(199_000, 100_000).unwrap(), data[199_000..]);
        assert!(input.read(u64::MAX, 1).unwrap().is_empty());
    }

    #[test]
    fn grows_the_buffer() {
        let data = vec![7u8; 1_000_000];
        let mut source = anyformat::source::CountingSource::new(data.as_slice());
        let mut input = Input::new(&mut source);
        input.peek(0, 4).unwrap();
        input.peek(100, 4).unwrap();
        // A small first read.
        assert_eq!(input.window.len(), FIRST_WINDOW);
        let mut offset = 0;
        for _ in 0..5 {
            offset += input.window.len() as u64;
            input.peek(offset, 4).unwrap();
        }
        assert_eq!(input.window.len(), WINDOW);

        // A read after a gap starts again with a small buffer.
        input.peek(offset + 200_000, 4).unwrap();
        assert_eq!(input.window.len(), FIRST_WINDOW);
    }

    #[test]
    fn reads_checked() {
        let mut reader = Reader::new(&[1, 2, 3, 4, 5]);
        assert_eq!(reader.u16_be(), Some(0x0102));
        assert_eq!(reader.u24_be(), Some(0x030405));
        assert_eq!(reader.u8(), None);
        assert_eq!(reader.rest(), &[] as &[u8]);
    }
}
