//! Range reads from a [`VideoSource`] with a block cache, and checked
//! readers for bytes and bits.

use std::io;

use crate::info::Interrupt;
use crate::source::{SourceKind, VideoSource};
use crate::{VideoError, VideoFormat};

/// The block size for a local source that is not in memory.
const LOCAL_BLOCK_SIZE: usize = 64 << 10;

/// The number of blocks that the cache keeps.
const CACHED_BLOCKS: usize = 16;

/// The number of parsed bytes between two calls of the interrupt function.
const TICK_BYTES: u64 = 64 << 10;

/// The error of a parser: an I/O error of the source, or an error of the
/// video API.
#[derive(Debug)]
pub(crate) enum Failure {
    Io(io::Error),
    Video(VideoError),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<VideoError> for Failure {
    fn from(error: VideoError) -> Self {
        Self::Video(error)
    }
}

pub(crate) type Result<T> = std::result::Result<T, Failure>;

/// Returns a decode error for `format`.
pub(crate) fn invalid<T>(format: VideoFormat, message: &str) -> Result<T> {
    Err(VideoError::decode(format, message).into())
}

/// The I/O error of an interrupted read.
pub(crate) fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "the read was interrupted")
}

/// The I/O error of a backward read in a forward-only stream.
pub(crate) fn not_available() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the range is no longer available in the forward-only stream",
    )
}

enum Backing<'a> {
    /// The whole input in memory.
    Slice(&'a [u8]),
    /// A source with a block cache.
    Source {
        source: &'a mut dyn VideoSource,
        /// Recently used blocks: the block index and the data. The most
        /// recently used block is last.
        blocks: Vec<(u64, Vec<u8>)>,
        /// For a forward-only source: the offset after the last read.
        position: u64,
    },
}

/// An input of a parser. It reads aligned blocks from the source and keeps
/// the 16 most recently used blocks, so header walks do not become one
/// request each. Bytes in memory are used without copies.
pub(crate) struct Input<'a> {
    backing: Backing<'a>,
    kind: SourceKind,
    size: Option<u64>,
    block_size: usize,
    /// A buffer for a range that spans several blocks.
    scratch: Vec<u8>,
    interrupt: Option<Interrupt>,
    /// Parsed bytes since the last call of the interrupt function.
    ticks: u64,
    /// The number of reads of the source.
    reads: u64,
}

impl<'a> Input<'a> {
    pub(crate) fn new(source: &'a mut dyn VideoSource, interrupt: Option<Interrupt>) -> Self {
        let kind = source.kind();
        let size = source.size();
        let block_size = match kind {
            SourceKind::Local => LOCAL_BLOCK_SIZE,
            SourceKind::Remote | SourceKind::Forward => source.block_size().max(4096),
        };
        let backing = if source.as_slice().is_some() {
            let shared: &'a dyn VideoSource = source;
            Backing::Slice(shared.as_slice().unwrap_or_default())
        } else {
            Backing::Source {
                source,
                blocks: Vec::new(),
                position: 0,
            }
        };
        Self {
            backing,
            kind,
            size,
            block_size,
            scratch: Vec::new(),
            interrupt,
            ticks: 0,
            reads: 0,
        }
    }

    /// How the input can be read.
    pub(crate) fn kind(&self) -> SourceKind {
        self.kind
    }

    /// The size of the input, when it is known. The size of a source
    /// without a size becomes known when a read reaches its end.
    pub(crate) fn size(&self) -> Option<u64> {
        self.size
    }

    /// The number of reads of the source. Bytes in memory have no reads.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn reads(&self) -> u64 {
        self.reads
    }

    /// Returns `true` when a read at `offset` is possible. Only a
    /// forward-only source can return `false`: for an offset before the
    /// blocks that it keeps.
    pub(crate) fn can_read(&self, offset: u64) -> bool {
        match &self.backing {
            Backing::Source {
                blocks, position, ..
            } if self.kind == SourceKind::Forward => {
                let index = offset / self.block_size as u64;
                offset >= *position
                    || blocks.iter().any(|(i, _)| *i == index)
                    || index * (self.block_size as u64) >= *position
            }
            _ => true,
        }
    }

    /// Calls the interrupt function after each 64 KiB of parsed input.
    /// Parsers call this for the bytes that they parse.
    pub(crate) fn tick(&mut self, bytes: u64) -> io::Result<()> {
        self.ticks += bytes;
        if self.ticks >= TICK_BYTES {
            self.ticks = 0;
            self.check()?;
        }
        Ok(())
    }

    /// Fails with a [`io::ErrorKind::TimedOut`] error when the interrupt
    /// function returns `true`.
    pub(crate) fn check(&self) -> io::Result<()> {
        match &self.interrupt {
            Some(interrupt) if interrupt() => Err(interrupted()),
            _ => Ok(()),
        }
    }

    /// Returns up to `len` bytes at `offset`. The result is shorter at the
    /// end of the input.
    pub(crate) fn peek(&mut self, offset: u64, len: usize) -> io::Result<&[u8]> {
        if let Backing::Slice(data) = self.backing {
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(data.len());
            let end = start.saturating_add(len).min(data.len());
            return Ok(&data[start..end]);
        }
        let block_size = self.block_size as u64;
        let first = offset / block_size;
        let last = offset.saturating_add(len.max(1) as u64 - 1) / block_size;
        if first == last {
            let start = (offset - first * block_size) as usize;
            let block = self.block(first)?;
            let end = start.saturating_add(len).min(block.len());
            return Ok(block.get(start..end).unwrap_or(&[]));
        }
        let data = self.read(offset, len as u64)?;
        self.scratch = data;
        Ok(&self.scratch)
    }

    /// Returns up to `len` bytes at `offset` in a new vector. The result is
    /// shorter at the end of the input.
    pub(crate) fn read(&mut self, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let len = match self.size {
            Some(size) => len.min(size.saturating_sub(offset)),
            None => len,
        };
        let Ok(len) = usize::try_from(len) else {
            return Err(io::Error::new(
                io::ErrorKind::OutOfMemory,
                "the range is too large",
            ));
        };
        if let Backing::Slice(data) = self.backing {
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(data.len());
            let end = start.saturating_add(len).min(data.len());
            return Ok(data[start..end].to_vec());
        }
        let block_size = self.block_size as u64;
        let mut out = Vec::with_capacity(len.min(64 << 20));
        let mut pos = offset;
        let end = offset.saturating_add(len as u64);
        while pos < end {
            let index = pos / block_size;
            let cached = matches!(&self.backing, Backing::Source { blocks, .. }
                if blocks.iter().any(|(i, _)| *i == index));
            let block_start = index * block_size;
            // A long range that is not cached: one read for all of its
            // whole blocks, without the cache.
            if !cached && pos == block_start && end - pos > block_size * 2 {
                let direct = ((end - pos) / block_size) * block_size;
                let start = out.len();
                out.resize(start + direct as usize, 0);
                let n = self.fill(pos, &mut out[start..])?;
                out.truncate(start + n);
                if (n as u64) < direct {
                    break;
                }
                pos += direct;
                continue;
            }
            let block = self.block(index)?;
            let start = (pos - block_start) as usize;
            let Some(rest) = block.get(start..) else {
                break;
            };
            if rest.is_empty() {
                break;
            }
            let take = rest.len().min((end - pos) as usize);
            out.extend_from_slice(&rest[..take]);
            pos += take as u64;
        }
        Ok(out)
    }

    /// Reads forward to the end of an input without a size, and returns the
    /// size. Memory stays bounded: only the last blocks are kept.
    pub(crate) fn find_size(&mut self) -> io::Result<u64> {
        if let Some(size) = self.size {
            return Ok(size);
        }
        let mut index = match &self.backing {
            Backing::Source {
                blocks, position, ..
            } => blocks
                .iter()
                .map(|(i, _)| *i)
                .max()
                .unwrap_or(0)
                .max(position / self.block_size as u64),
            Backing::Slice(data) => return Ok(data.len() as u64),
        };
        loop {
            self.block(index)?;
            if let Some(size) = self.size {
                return Ok(size);
            }
            index += 1;
        }
    }

    /// Returns the block `index` from the cache or from the source.
    fn block(&mut self, index: u64) -> io::Result<&[u8]> {
        let block_size = self.block_size;
        let Backing::Source { blocks, .. } = &mut self.backing else {
            unreachable!("a slice input has no blocks");
        };
        if let Some(pos) = blocks.iter().position(|(i, _)| *i == index) {
            let entry = blocks.remove(pos);
            blocks.push(entry);
        } else {
            let offset = index * block_size as u64;
            let mut data = vec![0; block_size];
            let n = self.fill(offset, &mut data)?;
            data.truncate(n);
            let Backing::Source { blocks, .. } = &mut self.backing else {
                unreachable!("a slice input has no blocks");
            };
            if blocks.len() >= CACHED_BLOCKS {
                blocks.remove(0);
            }
            blocks.push((index, data));
        }
        let Backing::Source { blocks, .. } = &self.backing else {
            unreachable!("a slice input has no blocks");
        };
        Ok(blocks.last().map_or(&[][..], |(_, data)| data.as_slice()))
    }

    /// Reads from the source at `offset` until `buf` is full or the input
    /// ends. Returns the number of bytes read, and records the size of the
    /// input when the read reaches its end.
    fn fill(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(size) = self.size
            && offset >= size
        {
            return Ok(0);
        }
        let kind = self.kind;
        let Backing::Source {
            source, position, ..
        } = &mut self.backing
        else {
            unreachable!("a slice input reads no source");
        };
        if kind == SourceKind::Forward && offset < *position {
            return Err(not_available());
        }
        let mut filled = 0;
        while filled < buf.len() {
            if let Some(interrupt) = &self.interrupt
                && interrupt()
            {
                return Err(interrupted());
            }
            self.reads += 1;
            match source.read_at(offset + filled as u64, &mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => {
                    filled += n.min(buf.len() - filled);
                    // Make no request after a known end of the input. A
                    // remote source returns fewer bytes only at its end
                    // (`VideoSource::read_at`), so without a size another
                    // request would only confirm the end. With a size, a
                    // short read before the end breaks that contract: read
                    // the rest at the next offset.
                    let at_end = match self.size {
                        Some(size) => offset + filled as u64 >= size,
                        None => kind == SourceKind::Remote,
                    };
                    if at_end {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        if kind == SourceKind::Forward {
            *position = offset + filled as u64;
        }
        if filled < buf.len() && self.size.is_none() {
            self.size = Some(offset + filled as u64);
        }
        Ok(filled)
    }
}

/// A checked reader over a byte slice. Each method returns `None` when the
/// slice has not enough bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

#[allow(dead_code)]
impl<'a> Reader<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// The position in the slice.
    pub(crate) fn position(&self) -> usize {
        self.pos
    }

    /// The bytes after the position.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or(&[])
    }

    /// The number of bytes after the position.
    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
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

    pub(crate) fn i16_be(&mut self) -> Option<i16> {
        self.array().map(i16::from_be_bytes)
    }

    pub(crate) fn i32_be(&mut self) -> Option<i32> {
        self.array().map(i32::from_be_bytes)
    }

    pub(crate) fn i64_be(&mut self) -> Option<i64> {
        self.array().map(i64::from_be_bytes)
    }
}

/// A checked reader of bits, most significant bit first. Each method
/// returns `None` when the data has not enough bits.
#[derive(Clone, Debug)]
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    /// The position in bits.
    pos: usize,
}

#[allow(dead_code)]
impl<'a> BitReader<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// The position in bits.
    pub(crate) fn position(&self) -> usize {
        self.pos
    }

    /// The number of bits after the position.
    pub(crate) fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    /// Reads one bit.
    pub(crate) fn bit(&mut self) -> Option<bool> {
        let byte = *self.data.get(self.pos / 8)?;
        let bit = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(bit == 1)
    }

    /// Reads `n` bits as an unsigned number. `n` is at most 64.
    pub(crate) fn bits(&mut self, n: u32) -> Option<u64> {
        if n > 64 || self.bits_left() < n as usize {
            return None;
        }
        let mut value = 0u64;
        for _ in 0..n {
            value = (value << 1) | u64::from(self.bit()?);
        }
        Some(value)
    }

    /// Reads `n` bits (at most 32) as a `u32`.
    pub(crate) fn u32(&mut self, n: u32) -> Option<u32> {
        if n > 32 {
            return None;
        }
        self.bits(n).map(|v| v as u32)
    }

    /// Reads a flag bit.
    pub(crate) fn flag(&mut self) -> Option<bool> {
        self.bit()
    }

    /// Skips `n` bits.
    pub(crate) fn skip(&mut self, n: usize) -> Option<()> {
        if self.bits_left() < n {
            return None;
        }
        self.pos += n;
        Some(())
    }

    /// Reads an unsigned Exp-Golomb code (`ue(v)`), up to 32 leading zeros.
    pub(crate) fn ue(&mut self) -> Option<u64> {
        let mut zeros = 0;
        while !self.bit()? {
            zeros += 1;
            if zeros > 32 {
                return None;
            }
        }
        Some((1u64 << zeros) - 1 + self.bits(zeros)?)
    }

    /// Reads a signed Exp-Golomb code (`se(v)`).
    pub(crate) fn se(&mut self) -> Option<i64> {
        let value = self.ue()?;
        let magnitude = value.div_ceil(2) as i64;
        Some(if value % 2 == 1 {
            magnitude
        } else {
            -magnitude
        })
    }

    /// Moves to the next byte boundary.
    pub(crate) fn byte_align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }

    /// Returns `true` when the position is at a byte boundary.
    pub(crate) fn is_byte_aligned(&self) -> bool {
        self.pos.is_multiple_of(8)
    }

    /// The bytes after the position, from the byte that holds it.
    pub(crate) fn rest_bytes(&self) -> &'a [u8] {
        self.data.get(self.pos / 8..).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::ForwardSource;

    /// A remote source in memory that counts its reads.
    struct Remote<'a> {
        data: &'a [u8],
        size: Option<u64>,
        reads: Vec<(u64, usize)>,
    }

    impl VideoSource for Remote<'_> {
        fn size(&self) -> Option<u64> {
            self.size
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Remote
        }

        fn block_size(&self) -> usize {
            4096
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.push((offset, buf.len()));
            let mut slice = self.data;
            anyfiles::source::ByteSource::read_at(&mut slice, offset, buf)
        }
    }

    #[test]
    fn reads_slices_without_copies() {
        let data: Vec<u8> = (0..=255u8).cycle().take(10_000).collect();
        let mut slice = data.as_slice();
        let mut input = Input::new(&mut slice, None);
        assert_eq!(input.peek(10, 3).unwrap(), &[10, 11, 12]);
        assert_eq!(input.peek(9_998, 10).unwrap(), &[14, 15]);
        assert_eq!(input.read(20_000, 4).unwrap(), Vec::<u8>::new());
        assert_eq!(input.reads(), 0);
        assert_eq!(input.size(), Some(10_000));
    }

    #[test]
    fn reads_aligned_blocks() {
        let data: Vec<u8> = (0..=255u8).cycle().take(100_000).collect();
        let mut remote = Remote {
            data: &data,
            size: Some(100_000),
            reads: Vec::new(),
        };
        let mut input = Input::new(&mut remote, None);
        assert_eq!(input.peek(10, 4).unwrap(), &data[10..14]);
        assert_eq!(input.peek(100, 4).unwrap(), &data[100..104]);
        // A range across two blocks.
        assert_eq!(input.peek(4094, 4).unwrap(), &data[4094..4098]);
        assert_eq!(input.read(0, 50_000).unwrap(), data[..50_000]);
        assert_eq!(input.read(99_990, 100).unwrap(), data[99_990..]);
        drop(input);
        assert_eq!(remote.reads[0], (0, 4096));
        assert_eq!(remote.reads[1], (4096, 4096));
        assert!(remote.reads.iter().all(|(offset, _)| offset % 4096 == 0));
    }

    #[test]
    fn finds_the_size() {
        let data = vec![1u8; 10_000];
        let mut remote = Remote {
            data: &data,
            size: None,
            reads: Vec::new(),
        };
        let mut input = Input::new(&mut remote, None);
        assert_eq!(input.size(), None);
        assert_eq!(input.find_size().unwrap(), 10_000);
        assert_eq!(input.read(9_000, 5_000).unwrap().len(), 1_000);
    }

    /// A remote source in memory that returns at most 4 bytes for each read.
    struct ShortReads<'a> {
        data: &'a [u8],
        size: Option<u64>,
        /// The offset and the length of each result.
        reads: Vec<(u64, usize)>,
    }

    impl VideoSource for ShortReads<'_> {
        fn size(&self) -> Option<u64> {
            self.size
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Remote
        }

        fn block_size(&self) -> usize {
            4096
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(4);
            let mut slice = self.data;
            let n = anyfiles::source::ByteSource::read_at(&mut slice, offset, &mut buf[..len])?;
            self.reads.push((offset, n));
            Ok(n)
        }
    }

    #[test]
    fn continues_short_remote_reads() {
        let data: Vec<u8> = (0..=255u8).cycle().take(100_000).collect();
        let mut remote = ShortReads {
            data: &data,
            size: Some(100_000),
            reads: Vec::new(),
        };
        let mut input = Input::new(&mut remote, None);
        assert_eq!(input.peek(10, 4).unwrap(), &data[10..14]);
        assert_eq!(input.peek(4094, 4).unwrap(), &data[4094..4098]);
        assert_eq!(input.read(0, 50_000).unwrap(), data[..50_000]);
        assert_eq!(input.read(99_990, 100).unwrap(), data[99_990..]);
        drop(input);
        // Each byte is read once, and no read is made at the end of the
        // input.
        let mut reads = remote.reads.clone();
        reads.sort_unstable();
        for pair in reads.windows(2) {
            let [(offset, len), (next, _)] = pair else {
                unreachable!()
            };
            assert!(offset + *len as u64 <= *next, "{pair:?}");
        }
        assert!(remote.reads.iter().all(|(_, n)| *n > 0));

        // Without a size, a short read is the end of the input.
        let mut remote = ShortReads {
            data: &data,
            size: None,
            reads: Vec::new(),
        };
        let mut input = Input::new(&mut remote, None);
        assert_eq!(input.peek(0, 8).unwrap(), &data[..4]);
        assert_eq!(input.size(), Some(4));
        drop(input);
        assert_eq!(remote.reads, [(0, 4)]);
    }

    #[test]
    fn reads_forward() {
        let data: Vec<u8> = (0..=255u8).cycle().take(200_000).collect();
        let mut source = ForwardSource::new(data.as_slice()).with_block_size(4096);
        let mut input = Input::new(&mut source, None);
        assert_eq!(input.peek(0, 4).unwrap(), &data[..4]);
        assert_eq!(input.peek(150_000, 4).unwrap(), &data[150_000..150_004]);
        assert!(input.can_read(150_000));
        // The first block is cached, and the third block was skipped.
        assert!(input.can_read(0));
        assert!(!input.can_read(8192));
        assert!(input.peek(8192, 4).is_err());
        assert_eq!(input.find_size().unwrap(), 200_000);
    }

    #[test]
    fn stops_when_interrupted() {
        let data = vec![0u8; 100_000];
        let mut remote = Remote {
            data: &data,
            size: Some(100_000),
            reads: Vec::new(),
        };
        let interrupt: Interrupt = std::sync::Arc::new(|| true);
        let mut input = Input::new(&mut remote, Some(interrupt));
        let error = input.peek(0, 4).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(
            input.tick(1 << 20).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn reads_bits() {
        let mut bits = BitReader::new(&[0b1010_0110, 0b0100_0000]);
        assert_eq!(bits.bits(3), Some(0b101));
        // 00110 0100: ue = 0b00110 -> zeros 2, then "10" -> 3 + 2 = 5.
        assert_eq!(bits.ue(), Some(5));
        assert_eq!(bits.position(), 8);
        // 010 -> ue 1 -> se +1.
        assert_eq!(bits.se(), Some(1));
        bits.byte_align();
        assert_eq!(bits.bits_left(), 0);
        assert_eq!(bits.bit(), None);
    }

    #[test]
    fn reads_bytes_checked() {
        let mut reader = Reader::new(&[1, 2, 3, 4, 5]);
        assert_eq!(reader.u16_be(), Some(0x0102));
        assert_eq!(reader.u24_be(), Some(0x030405));
        assert_eq!(reader.u8(), None);
        assert_eq!(reader.rest(), &[] as &[u8]);
    }
}
