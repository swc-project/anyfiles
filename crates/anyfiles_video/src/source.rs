//! The inputs of the read functions.

use std::io::{self, Read};

use anyfiles::source::ByteSource;

/// The default size of a block that the read functions ask a remote or
/// forward-only source for: 256 KiB.
pub const DEFAULT_BLOCK_SIZE: usize = 256 << 10;

/// How an input can be read. The kind decides which fragments of a
/// fragmented MP4 file the read functions read (see the `Fragments`
/// paragraph of the documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// Bytes in memory, a file, a `Blob`, or a seekable file object. Reads
    /// are cheap at any offset.
    Local,
    /// A random-access source where each read can be a network request, for
    /// example an object in S3 read with HTTP range requests.
    Remote,
    /// A forward-only stream. The offset of each read is at or after the
    /// end of the previous read.
    Forward,
}

/// An input of the read functions.
pub trait VideoSource {
    /// The size of the input in bytes, when it is known.
    fn size(&self) -> Option<u64>;

    /// How the input can be read.
    fn kind(&self) -> SourceKind;

    /// The smallest read in bytes for a remote or forward-only source.
    /// The read functions ask for aligned blocks of this size.
    fn block_size(&self) -> usize {
        DEFAULT_BLOCK_SIZE
    }

    /// Reads up to `buf.len()` bytes at `offset`. Returns the number of
    /// bytes read. A return value of 0 for a non-empty `buf` means that
    /// `offset` is at or after the end of the input.
    ///
    /// A [`SourceKind::Remote`] source returns fewer than `buf.len()` bytes
    /// only at the end of the input, so that each request is an aligned
    /// block. When the source has no [`size`](Self::size), a shorter result
    /// is the end of the input. When it has a size, the read functions ask
    /// for the rest of a shorter result before the end at the next offset.
    /// Other sources can return fewer bytes at any offset.
    ///
    /// For a [`SourceKind::Forward`] source, `offset` is at or after the end
    /// of the previous read. The source skips the bytes before `offset`.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;

    /// Returns the bytes of the whole input when they are in memory. The
    /// read functions then use them without copies.
    fn as_slice(&self) -> Option<&[u8]> {
        None
    }
}

impl VideoSource for &[u8] {
    fn size(&self) -> Option<u64> {
        Some(<[u8]>::len(self) as u64)
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        ByteSource::read_at(self, offset, buf)
    }

    fn as_slice(&self) -> Option<&[u8]> {
        Some(self)
    }
}

/// A local [`ByteSource`], for example an [`anyfiles::source::FileSource`].
#[derive(Debug)]
pub struct LocalSource<S>(pub S);

impl<S: ByteSource> VideoSource for LocalSource<S> {
    fn size(&self) -> Option<u64> {
        Some(self.0.len())
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_at(offset, buf)
    }
}

/// A forward-only source over a [`Read`], for example a pipe.
#[derive(Debug)]
pub struct ForwardSource<R> {
    reader: R,
    position: u64,
    block_size: usize,
}

impl<R: Read> ForwardSource<R> {
    /// Wraps `reader`. The first byte of `reader` is offset 0.
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            position: 0,
            block_size: DEFAULT_BLOCK_SIZE,
        }
    }

    /// Sets the size of the blocks that the read functions ask for.
    pub fn with_block_size(mut self, block_size: usize) -> Self {
        self.block_size = block_size.max(1);
        self
    }

    /// Returns the reader.
    pub fn into_inner(self) -> R {
        self.reader
    }
}

impl<R: Read> VideoSource for ForwardSource<R> {
    fn size(&self) -> Option<u64> {
        None
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Forward
    }

    fn block_size(&self) -> usize {
        self.block_size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if offset < self.position {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "cannot read backward in a forward-only stream",
            ));
        }
        let mut skip = offset - self.position;
        let mut scratch = [0u8; 8192];
        while skip > 0 {
            let len = usize::try_from(skip)
                .unwrap_or(usize::MAX)
                .min(scratch.len());
            match self.reader.read(&mut scratch[..len]) {
                Ok(0) => return Ok(0),
                Ok(n) => {
                    self.position += n as u64;
                    skip -= n as u64;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        loop {
            match self.reader.read(buf) {
                Ok(n) => {
                    self.position += n as u64;
                    return Ok(n);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_forward() {
        let data: Vec<u8> = (0..100).collect();
        let mut source = ForwardSource::new(data.as_slice());
        let mut buf = [0u8; 4];
        assert_eq!(source.read_at(10, &mut buf).unwrap(), 4);
        assert_eq!(buf, [10, 11, 12, 13]);
        assert_eq!(source.read_at(50, &mut buf).unwrap(), 4);
        assert_eq!(buf, [50, 51, 52, 53]);
        assert!(source.read_at(0, &mut buf).is_err());
        assert_eq!(source.read_at(200, &mut buf).unwrap(), 0);
    }
}
