//! Low-level OOXML ZIP container reader and writer built on workspace `rawzip`,
//! `flate2`, `crc32fast`, and `tempfile`.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::Arc;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use rawzip::{
    CompressionMethod, RangeReader, ReaderAt, ZipArchive, ZipArchiveEntryWayfinder, ZipLocator,
};

use crate::ooxml::error::{Budget, Error, ErrorReason, Limits, Result};
use crate::ooxml::part_name::{PartKey, PartName};
use crate::ooxml::spool::{Spool, SpoolConfig, SpoolParts};

const CFB_MAGIC: &[u8; 8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";
const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4B50;
const DATA_DESCRIPTOR_SIG: u32 = 0x0807_4B50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4B50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4B50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4B50;
const EOCD_SIG: u32 = 0x0605_4B50;

/// ZIP64 emission policy for writing OOXML packages.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Zip64Mode {
    /// Emit ZIP64 records automatically when any field overflows 32-bit / 16-bit limits.
    ///
    /// A streamed entry has no known size when it starts. In this mode, a streamed entry that is
    /// larger than [`AUTO_STREAM_PROBE_BYTES`] therefore gets a ZIP64 header.
    #[default]
    Auto,
    /// Always emit ZIP64 records for every entry and the central directory.
    Always,
    /// Never emit ZIP64 records; fail with a limit error on overflow.
    Never,
}

/// Options controlling ZIP container encoding when saving or streaming an OOXML package.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZipWriteOptions {
    /// DEFLATE compression level `0..=9` (`0` stores uncompressed; default `6`).
    pub compression: u32,
    /// ZIP64 emission policy.
    pub zip64: Zip64Mode,
    /// Spooling policy for temporary buffers during streaming publication.
    pub spool: SpoolConfig,
}

impl Default for ZipWriteOptions {
    fn default() -> Self {
        Self {
            compression: 6,
            zip64: Zip64Mode::Auto,
            spool: SpoolConfig::default(),
        }
    }
}

impl ZipWriteOptions {
    /// Validates option values before writing begins.
    pub fn validate(&self) -> Result<()> {
        if self.compression > 9 {
            return Err(Error::value(
                None,
                format!(
                    "ZIP compression level must be 0..=9, got {}",
                    self.compression
                ),
            ));
        }
        Ok(())
    }
}

/// An immutable, thread-safe positional byte source backing an open [`ZipContainer`].
#[derive(Clone)]
pub struct ZipSource {
    reader: Arc<dyn ReaderAt + Send + Sync>,
    len: u64,
}

impl ZipSource {
    /// Creates a `ZipSource` from any `ReaderAt` with known byte length.
    pub fn new(reader: impl ReaderAt + Send + Sync + 'static, len: u64) -> Self {
        Self {
            reader: Arc::new(reader),
            len,
        }
    }

    /// Creates a `ZipSource` backed by owned bytes in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        let len = bytes.len() as u64;
        Self::new(bytes, len)
    }

    /// Creates a `ZipSource` backed by an open `File` without loading the file into memory.
    pub fn from_file(file: File) -> Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self::new(rawzip::FileReader::from(file), len))
    }

    /// Opens a file at `path` as a disk-backed `ZipSource`.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_file(File::open(path)?)
    }

    /// Consumes a sequential `Read` stream into a [`Spool`] and builds a `ZipSource`.
    pub fn from_reader<R: Read>(
        reader: R,
        limits: Limits,
        spool_config: SpoolConfig,
    ) -> Result<Self> {
        let spool = Spool::from_reader(reader, limits.max_input_bytes, spool_config)?;
        match spool.into_parts()? {
            SpoolParts::Memory(bytes) => Ok(Self::from_bytes(bytes)),
            SpoolParts::File { file, len } => Ok(Self::new(rawzip::FileReader::from(file), len)),
        }
    }

    /// Returns the total byte length of the underlying source.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Returns `true` if the source is zero bytes long.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn read_prefix(&self, max_len: usize) -> Result<Vec<u8>> {
        // A length beyond the address space is longer than any `max_len`.
        let n = usize::try_from(self.len).map_or(max_len, |len| len.min(max_len));
        let mut buf = vec![0u8; n];
        if n > 0 {
            self.reader
                .read_exact_at(&mut buf, 0)
                .map_err(|e| Error::zip(format!("failed reading package header: {e}")))?;
        }
        Ok(buf)
    }
}

/// Metadata for one OPC part entry indexed from the ZIP central directory.
#[derive(Clone, Debug)]
pub struct ZipPartEntry {
    /// Normalized OPC part name (preserving original casing).
    pub part_name: PartName,
    /// ZIP compression method ID (`0` = Stored, `8` = Deflate).
    pub method: u16,
    /// Declared uncompressed byte size.
    pub uncompressed_size: u64,
    /// Declared compressed byte size.
    pub compressed_size: u64,
    /// Expected CRC-32 checksum.
    pub crc32: u32,
    wayfinder: ZipArchiveEntryWayfinder,
}

/// Indexed, random-access ZIP container backing a [`PackageReader`](crate::ooxml::PackageReader).
pub struct ZipContainer {
    zip: ZipArchive<Arc<dyn ReaderAt + Send + Sync>>,
    entries: Vec<ZipPartEntry>,
    index: HashMap<PartKey, usize>,
}

impl ZipContainer {
    /// Opens and indexes a ZIP container from `source`, enforcing `limits` and classifying
    /// non-ZIP inputs (empty input, encrypted CFB, legacy XLS, unsupported format, invalid ZIP).
    pub fn open(source: ZipSource, limits: Limits) -> Result<Self> {
        if source.len == 0 {
            return Err(Error::invalid(
                Some(ErrorReason::EmptyInput),
                "OOXML input is empty",
            ));
        }
        if source.len > limits.max_input_bytes {
            return Err(Error::limit(format!(
                "input size {} exceeds limit of {} bytes",
                source.len, limits.max_input_bytes
            )));
        }

        let header = source.read_prefix(512)?;
        classify_leading_bytes(&source, &header)?;

        let mut buf = vec![0u8; 46 + 3 * usize::from(u16::MAX)];
        let zip = ZipLocator::new()
            .locate_in_reader(source.reader.clone(), &mut buf, source.len)
            .map_err(|(_, e)| Error::zip(format!("invalid ZIP container: {e}")))?;

        let count = zip.entries_hint();
        if count > limits.max_entries {
            return Err(Error::limit(format!(
                "ZIP entry count {count} exceeds limit of {}",
                limits.max_entries
            )));
        }

        let mut entries = Vec::new();
        let mut index = HashMap::new();
        let mut iter = zip.entries(&mut buf);
        let mut seen_count: u64 = 0;

        while let Some(record) = iter
            .next_entry()
            .map_err(|e| Error::zip(format!("corrupt ZIP central directory: {e}")))?
        {
            seen_count += 1;
            if seen_count > limits.max_entries {
                return Err(Error::limit(format!(
                    "ZIP entry count exceeds limit of {}",
                    limits.max_entries
                )));
            }

            let raw_name = std::str::from_utf8(record.file_path().as_bytes())
                .map_err(|_| Error::zip("ZIP entry name is not valid UTF-8"))?;

            // Ignore directory entries (ECMA-376 allows ZIP directory records alongside parts).
            if record.is_dir() || raw_name.ends_with('/') {
                continue;
            }

            if record.flags().is_encrypted() {
                return Err(Error::unsupported(
                    Some(ErrorReason::Encrypted),
                    format!("ZIP entry {raw_name:?} is encrypted"),
                ));
            }

            let uncompressed_size = record.uncompressed_size_hint();
            if uncompressed_size > limits.max_expanded_bytes {
                return Err(Error::limit(format!(
                    "entry {raw_name:?} declares uncompressed size {uncompressed_size}, exceeding limit of {} bytes",
                    limits.max_expanded_bytes
                )));
            }

            let part_name = PartName::from_zip_entry(raw_name)?;
            let key = part_name.key();
            if index.contains_key(&key) {
                return Err(Error::zip(format!(
                    "duplicate OPC part name {part_name} in ZIP container"
                )));
            }

            let method = record.compression_method().as_u16();
            let entry = ZipPartEntry {
                part_name,
                method,
                uncompressed_size,
                compressed_size: record.compressed_size_hint(),
                crc32: record.crc32(),
                wayfinder: record.wayfinder(),
            };
            index.insert(key, entries.len());
            entries.push(entry);
        }

        Ok(Self {
            zip,
            entries,
            index,
        })
    }

    /// Returns all indexed OPC part entries in archive order.
    pub fn entries(&self) -> &[ZipPartEntry] {
        &self.entries
    }

    /// Returns `true` if `part` exists in the container (ASCII case-insensitive).
    pub fn contains(&self, part: &PartName) -> bool {
        self.index.contains_key(&part.key())
    }

    /// Looks up the indexed metadata for `part` (ASCII case-insensitive).
    pub fn entry(&self, part: &PartName) -> Option<&ZipPartEntry> {
        let &idx = self.index.get(&part.key())?;
        self.entries.get(idx)
    }

    /// Opens a streaming, CRC-verified, budget-enforced reader for `part`.
    pub fn open_part(&self, part: &PartName, budget: Budget) -> Result<ZipPartReader> {
        let entry = self.entry(part).ok_or_else(|| {
            Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("OPC part {part} not found in package"),
            )
            .with_part(part.as_str())
        })?;

        let local = self.zip.get_entry(entry.wayfinder).map_err(|e| {
            Error::zip(format!("corrupt local header for {part}: {e}")).with_part(part.as_str())
        })?;
        let (start, end) = local.compressed_data_range();
        let raw_reader = RangeReader::new(self.zip.get_ref().clone(), start..end);

        let stream = match entry.method {
            0 => PartStream::Stored(raw_reader),
            8 => PartStream::Deflate(Box::new(DeflateDecoder::new(raw_reader))),
            other => {
                return Err(Error::unsupported(
                    Some(ErrorReason::UnsupportedFormat),
                    format!("unsupported ZIP compression method {other} for {part}"),
                )
                .with_part(part.as_str()));
            }
        };

        Ok(ZipPartReader {
            part_name: entry.part_name.as_str().to_owned(),
            stream,
            hasher: crc32fast::Hasher::new(),
            bytes_read: 0,
            expected_size: entry.uncompressed_size,
            expected_crc: entry.crc32,
            budget,
            eof_verified: false,
        })
    }

    /// Reads an entire OPC part into memory, enforcing `budget`, exact length, and CRC-32.
    pub fn read_part_bytes(&self, part: &PartName, budget: Budget) -> Result<Vec<u8>> {
        let entry = self.entry(part).ok_or_else(|| {
            Error::lookup(
                Some(ErrorReason::MissingPart),
                format!("OPC part {part} not found in package"),
            )
            .with_part(part.as_str())
        })?;
        let mut reader = self.open_part(part, budget)?;
        let capacity = usize::try_from(entry.uncompressed_size)
            .unwrap_or(0)
            .min(16 << 20);
        let mut out = Vec::with_capacity(capacity);
        reader.read_to_end(&mut out)?;
        Ok(out)
    }
}

enum PartStream {
    Stored(RangeReader<Arc<dyn ReaderAt + Send + Sync>>),
    Deflate(Box<DeflateDecoder<RangeReader<Arc<dyn ReaderAt + Send + Sync>>>>),
}

impl Read for PartStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Stored(r) => r.read(buf),
            Self::Deflate(d) => d.read(buf),
        }
    }
}

/// Streaming reader over one OPC part inside a [`ZipContainer`].
///
/// Enforces the shared inflated-byte [`Budget`], validates actual uncompressed length
/// against the central directory, and verifies CRC-32 at EOF.
pub struct ZipPartReader {
    part_name: String,
    stream: PartStream,
    hasher: crc32fast::Hasher,
    bytes_read: u64,
    expected_size: u64,
    expected_crc: u32,
    budget: Budget,
    eof_verified: bool,
}

impl Read for ZipPartReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.stream.read(buf).map_err(|e| {
            io::Error::other(
                Error::zip(format!("decompression error: {e}")).with_part(self.part_name.clone()),
            )
        })?;
        if n == 0 {
            if !self.eof_verified {
                self.eof_verified = true;
                if self.bytes_read != self.expected_size {
                    return Err(io::Error::other(
                        Error::zip(format!(
                            "uncompressed size mismatch: expected {}, got {}",
                            self.expected_size, self.bytes_read
                        ))
                        .with_part(self.part_name.clone()),
                    ));
                }
                let actual_crc = self.hasher.clone().finalize();
                if actual_crc != self.expected_crc {
                    return Err(io::Error::other(
                        Error::zip(format!(
                            "CRC-32 mismatch: expected 0x{:08x}, got 0x{:08x}",
                            self.expected_crc, actual_crc
                        ))
                        .with_part(self.part_name.clone()),
                    ));
                }
            }
            return Ok(0);
        }

        let n_u64 = n as u64;
        self.budget
            .consume(n_u64)
            .map_err(|e| io::Error::other(e.with_part(self.part_name.clone())))?;
        self.bytes_read = self.bytes_read.saturating_add(n_u64);
        if self.bytes_read > self.expected_size {
            return Err(io::Error::other(
                Error::zip(format!(
                    "decompressed payload exceeds declared size {}",
                    self.expected_size
                ))
                .with_part(self.part_name.clone()),
            ));
        }
        self.hasher.update(&buf[..n]);
        Ok(n)
    }
}

/// Classifies non-ZIP files before passing the source to `rawzip`.
fn classify_leading_bytes(source: &ZipSource, header: &[u8]) -> Result<()> {
    if header.len() >= 8 && &header[..8] == CFB_MAGIC {
        return Err(classify_cfb(source, header));
    }
    if header.len() >= 4
        && matches!(
            &header[..4],
            b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x06\x06" | b"PK\x07\x08"
        )
    {
        return Ok(());
    }
    Err(Error::unsupported(
        Some(ErrorReason::UnsupportedFormat),
        "input is not a ZIP/OOXML package",
    ))
}

/// Inspects a Microsoft Compound File Binary (CFB / OLE2) container header and first
/// directory sector to distinguish encrypted OOXML (`EncryptionInfo`/`EncryptedPackage`)
/// from legacy binary `.xls` (`Workbook`/`Book`).
fn classify_cfb(source: &ZipSource, header: &[u8]) -> Error {
    if header.len() >= 512 {
        let sector_shift = u16::from_le_bytes([header[30], header[31]]);
        let first_dir_sector = u32::from_le_bytes([header[48], header[49], header[50], header[51]]);
        if (9..=12).contains(&sector_shift) && first_dir_sector < 0xFFFF_FFFA {
            let sector_size = 1u64 << sector_shift;
            let dir_offset = (u64::from(first_dir_sector) + 1).saturating_mul(sector_size);
            if dir_offset.saturating_add(sector_size) <= source.len {
                let mut dir_buf = vec![0u8; sector_size as usize];
                if source
                    .reader
                    .read_exact_at(&mut dir_buf, dir_offset)
                    .is_ok()
                {
                    let mut saw_xls = false;
                    for chunk in dir_buf.as_chunks::<128>().0 {
                        let name_len = u16::from_le_bytes([chunk[64], chunk[65]]) as usize;
                        if !(2..=64).contains(&name_len) || !name_len.is_multiple_of(2) {
                            continue;
                        }
                        let units: Vec<u16> = chunk[..name_len - 2]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| u16::from_le_bytes(*pair))
                            .collect();
                        let name = String::from_utf16_lossy(&units);
                        if name.eq_ignore_ascii_case("EncryptionInfo")
                            || name.eq_ignore_ascii_case("EncryptedPackage")
                        {
                            return Error::unsupported(
                                Some(ErrorReason::Encrypted),
                                "encrypted Office package is not supported",
                            );
                        }
                        if name.eq_ignore_ascii_case("Workbook")
                            || name.eq_ignore_ascii_case("Book")
                        {
                            saw_xls = true;
                        }
                    }
                    if saw_xls {
                        return Error::unsupported(
                            Some(ErrorReason::LegacyXls),
                            "legacy binary XLS spreadsheet format is not supported",
                        );
                    }
                }
            }
        }
    }
    Error::unsupported(
        Some(ErrorReason::UnsupportedFormat),
        "Compound File Binary document is not an unencrypted OOXML package",
    )
}

/// Counting writer tracking exact byte offset in the ZIP output stream.
struct CountingWriter<W> {
    inner: W,
    written: u64,
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct CentralRecord {
    name: Vec<u8>,
    method: u16,
    flags: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_offset: u64,
    use_zip64: bool,
}

/// Forward-only streaming ZIP writer tailored for OOXML packages.
pub struct ZipPackageWriter<W: Write> {
    out: CountingWriter<W>,
    options: ZipWriteOptions,
    records: Vec<CentralRecord>,
}

impl<W: Write> ZipPackageWriter<W> {
    /// Creates a new `ZipPackageWriter` writing sequentially to `writer`.
    pub fn new(writer: W, options: ZipWriteOptions) -> Result<Self> {
        options.validate()?;
        Ok(Self {
            out: CountingWriter {
                inner: writer,
                written: 0,
            },
            options,
            records: Vec::new(),
        })
    }

    /// Writes a complete OPC part whose bytes are already in memory.
    pub fn write_entry(&mut self, part: &PartName, bytes: &[u8]) -> Result<()> {
        write_buffered_entry(
            &mut self.out,
            &mut self.records,
            &self.options,
            part.to_zip_name().as_bytes().to_vec(),
            bytes,
        )
    }

    /// Starts streaming a new OPC part directly to the ZIP output using a data descriptor.
    ///
    /// The entry size is unknown when the local header is written. In [`Zip64Mode::Auto`] the
    /// writer therefore holds back up to [`AUTO_STREAM_PROBE_BYTES`] bytes before it chooses the
    /// header. An entry that ends within the probe is written like a buffered entry. A larger
    /// entry gets a ZIP64 header, so it can grow past the classic 32-bit size limit.
    ///
    /// Call [`ZipEntryWriter::finish`] when all bytes for the part have been written.
    pub fn begin_entry(&mut self, part: &PartName) -> Result<ZipEntryWriter<'_, W>> {
        let method: u16 = if self.options.compression == 0 {
            CompressionMethod::STORE.as_u16()
        } else {
            CompressionMethod::DEFLATE.as_u16()
        };
        let local_offset = self.out.written;
        if self.options.zip64 == Zip64Mode::Never && local_offset >= u64::from(u32::MAX) {
            return Err(Error::limit(
                "ZIP entry offset exceeds 32-bit limits while zip64 is set to 'never'",
            ));
        }
        let use_zip64 =
            self.options.zip64 == Zip64Mode::Always || local_offset >= u64::from(u32::MAX);
        let name = part.to_zip_name().as_bytes().to_vec();
        let flags: u16 = 0x0800 | 0x0008; // UTF-8 + data descriptor.

        let probe = self.options.zip64 == Zip64Mode::Auto && !use_zip64;
        let (state, data_start) = if probe {
            (
                EntryState::Probing {
                    out: &mut self.out,
                    held: Vec::new(),
                },
                0,
            )
        } else {
            write_local_header(&mut self.out, &name, method, flags, 0, 0, 0, use_zip64)?;
            let data_start = self.out.written;
            (
                EntryState::Streaming(open_entry_sink(
                    &mut self.out,
                    method,
                    self.options.compression,
                )),
                data_start,
            )
        };

        Ok(ZipEntryWriter {
            state,
            records: &mut self.records,
            options: &self.options,
            name,
            method,
            flags,
            local_offset,
            data_start,
            use_zip64,
            uncompressed_size: 0,
            hasher: crc32fast::Hasher::new(),
        })
    }

    /// Finalizes the ZIP central directory and EOCD record, returning the inner writer.
    pub fn finish(mut self) -> Result<W> {
        let cd_offset = self.out.written;
        let entry_count = self.records.len() as u64;

        for rec in &self.records {
            write_central_header(&mut self.out, rec, self.options.zip64)?;
        }

        let cd_size = self.out.written - cd_offset;
        let needs_zip64_eocd = entry_count >= u64::from(u16::MAX)
            || cd_size >= u64::from(u32::MAX)
            || cd_offset >= u64::from(u32::MAX);

        if self.options.zip64 == Zip64Mode::Never && needs_zip64_eocd {
            return Err(Error::limit(
                "ZIP central directory exceeds 32-bit limits while zip64 is set to 'never'",
            ));
        }

        let write_zip64 = self.options.zip64 == Zip64Mode::Always || needs_zip64_eocd;
        let mut tail = Vec::with_capacity(98);

        if write_zip64 {
            let zip64_eocd_offset = self.out.written;
            push_u32(&mut tail, ZIP64_EOCD_SIG);
            push_u64(&mut tail, 44); // Remaining size of ZIP64 EOCD record.
            push_u16(&mut tail, 45); // Version made by.
            push_u16(&mut tail, 45); // Version needed.
            push_u32(&mut tail, 0); // Disk number.
            push_u32(&mut tail, 0); // Start disk.
            push_u64(&mut tail, entry_count);
            push_u64(&mut tail, entry_count);
            push_u64(&mut tail, cd_size);
            push_u64(&mut tail, cd_offset);

            push_u32(&mut tail, ZIP64_LOCATOR_SIG);
            push_u32(&mut tail, 0);
            push_u64(&mut tail, zip64_eocd_offset);
            push_u32(&mut tail, 1);
        }

        push_u32(&mut tail, EOCD_SIG);
        push_u16(&mut tail, 0);
        push_u16(&mut tail, 0);
        let count_16 = entry_count.min(u64::from(u16::MAX)) as u16;
        push_u16(&mut tail, count_16);
        push_u16(&mut tail, count_16);
        push_u32(&mut tail, cd_size.min(u64::from(u32::MAX)) as u32);
        push_u32(&mut tail, cd_offset.min(u64::from(u32::MAX)) as u32);
        push_u16(&mut tail, 0); // Comment length.

        self.out.write_all(&tail)?;
        self.out.flush()?;
        Ok(self.out.inner)
    }
}

/// Number of bytes that an `Auto` streamed entry holds back before it chooses its header.
pub const AUTO_STREAM_PROBE_BYTES: usize = 1 << 20;

enum EntrySink<'a, W: Write> {
    Stored(&'a mut CountingWriter<W>),
    Deflate(DeflateEncoder<&'a mut CountingWriter<W>>),
}

fn open_entry_sink<W: Write>(
    out: &mut CountingWriter<W>,
    method: u16,
    compression: u32,
) -> EntrySink<'_, W> {
    if method == 8 {
        EntrySink::Deflate(DeflateEncoder::new(out, Compression::new(compression)))
    } else {
        EntrySink::Stored(out)
    }
}

enum EntryState<'a, W: Write> {
    /// Nothing has reached the output yet; the entry bytes are held back in `held`.
    Probing {
        out: &'a mut CountingWriter<W>,
        held: Vec<u8>,
    },
    /// The local header is written and the entry bytes go to the output.
    Streaming(EntrySink<'a, W>),
    Finished,
}

/// Streaming writer for a single OPC part inside a [`ZipPackageWriter`].
pub struct ZipEntryWriter<'a, W: Write> {
    state: EntryState<'a, W>,
    records: &'a mut Vec<CentralRecord>,
    options: &'a ZipWriteOptions,
    name: Vec<u8>,
    method: u16,
    flags: u16,
    local_offset: u64,
    data_start: u64,
    use_zip64: bool,
    uncompressed_size: u64,
    hasher: crc32fast::Hasher,
}

impl<W: Write> ZipEntryWriter<'_, W> {
    /// Leaves the probing state: writes a ZIP64 local header and replays the held bytes.
    fn start_zip64_streaming(&mut self) -> io::Result<()> {
        let EntryState::Probing { out, held } =
            std::mem::replace(&mut self.state, EntryState::Finished)
        else {
            return Ok(());
        };
        self.use_zip64 = true;
        write_local_header(
            out,
            &self.name,
            self.method,
            self.flags,
            0,
            0,
            0,
            self.use_zip64,
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
        self.data_start = out.written;
        let mut sink = open_entry_sink(out, self.method, self.options.compression);
        match &mut sink {
            EntrySink::Deflate(enc) => enc.write_all(&held)?,
            EntrySink::Stored(w) => w.write_all(&held)?,
        }
        self.hasher.update(&held);
        self.uncompressed_size = held.len() as u64;
        self.state = EntryState::Streaming(sink);
        Ok(())
    }
}

impl<W: Write> Write for ZipEntryWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let EntryState::Probing { held, .. } = &mut self.state {
            if held.len() + buf.len() <= AUTO_STREAM_PROBE_BYTES {
                held.extend_from_slice(buf);
                return Ok(buf.len());
            }
            self.start_zip64_streaming()?;
        }
        let n = match &mut self.state {
            EntryState::Streaming(EntrySink::Deflate(enc)) => enc.write(buf)?,
            EntryState::Streaming(EntrySink::Stored(w)) => w.write(buf)?,
            EntryState::Probing { .. } | EntryState::Finished => return Ok(0),
        };
        self.hasher.update(&buf[..n]);
        self.uncompressed_size = self.uncompressed_size.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.state {
            EntryState::Streaming(EntrySink::Deflate(enc)) => enc.flush(),
            EntryState::Streaming(EntrySink::Stored(w)) => w.flush(),
            EntryState::Probing { .. } | EntryState::Finished => Ok(()),
        }
    }
}

impl<W: Write> ZipEntryWriter<'_, W> {
    /// Finishes compressing this entry, writes its data descriptor, and records it in the
    /// central directory.
    pub fn finish(mut self) -> Result<()> {
        let out: &mut CountingWriter<W> =
            match std::mem::replace(&mut self.state, EntryState::Finished) {
                EntryState::Probing { out, held } => {
                    // The whole entry fits in the probe, so write it as a buffered entry.
                    return write_buffered_entry(out, self.records, self.options, self.name, &held);
                }
                EntryState::Streaming(EntrySink::Deflate(enc)) => enc.finish()?,
                EntryState::Streaming(EntrySink::Stored(w)) => w,
                EntryState::Finished => unreachable!("an active entry has a state"),
            };

        let compressed_size = out.written - self.data_start;
        let crc32 = self.hasher.finalize();

        let overflow_32 =
            self.uncompressed_size >= u64::from(u32::MAX) || compressed_size >= u64::from(u32::MAX);
        if overflow_32 && !self.use_zip64 {
            return Err(Error::limit(
                "streamed ZIP entry exceeds 32-bit size limit while zip64 is 'never'",
            ));
        }

        let mut desc = Vec::with_capacity(24);
        push_u32(&mut desc, DATA_DESCRIPTOR_SIG);
        push_u32(&mut desc, crc32);
        if self.use_zip64 {
            push_u64(&mut desc, compressed_size);
            push_u64(&mut desc, self.uncompressed_size);
        } else {
            push_u32(&mut desc, compressed_size as u32);
            push_u32(&mut desc, self.uncompressed_size as u32);
        }
        out.write_all(&desc)?;

        self.records.push(CentralRecord {
            name: self.name,
            method: self.method,
            flags: self.flags,
            crc32,
            compressed_size,
            uncompressed_size: self.uncompressed_size,
            local_offset: self.local_offset,
            use_zip64: self.use_zip64 || self.local_offset >= u64::from(u32::MAX),
        });
        Ok(())
    }
}

/// Atomically writes an OOXML file by staging to a sibling temporary file in the destination's
/// parent directory and persisting it only after `write_fn` succeeds.
pub fn write_atomic_file(
    path: impl AsRef<Path>,
    write_fn: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    let dest = path.as_ref();
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    write_fn(temp.as_file_mut())?;
    temp.as_file_mut().flush()?;
    temp.persist(dest).map_err(|e| Error::from(e.error))?;
    Ok(())
}

/// Writes a complete ZIP entry whose uncompressed bytes are already in memory.
fn write_buffered_entry<W: Write>(
    out: &mut CountingWriter<W>,
    records: &mut Vec<CentralRecord>,
    options: &ZipWriteOptions,
    name: Vec<u8>,
    bytes: &[u8],
) -> Result<()> {
    let method: u16 = if options.compression == 0 {
        CompressionMethod::STORE.as_u16()
    } else {
        CompressionMethod::DEFLATE.as_u16()
    };
    let uncompressed_size = bytes.len() as u64;
    let crc32 = crc32fast::hash(bytes);

    let compressed_buf;
    let payload: &[u8] = if method == 8 {
        let mut enc = DeflateEncoder::new(
            Vec::with_capacity(bytes.len().min(64 * 1024)),
            Compression::new(options.compression),
        );
        enc.write_all(bytes)?;
        compressed_buf = enc.finish()?;
        &compressed_buf
    } else {
        bytes
    };
    let compressed_size = payload.len() as u64;

    let local_offset = out.written;
    let needs_zip64_sizes =
        uncompressed_size >= u64::from(u32::MAX) || compressed_size >= u64::from(u32::MAX);
    let needs_zip64_offset = local_offset >= u64::from(u32::MAX);
    if options.zip64 == Zip64Mode::Never && (needs_zip64_sizes || needs_zip64_offset) {
        return Err(Error::limit(
            "ZIP entry exceeds 32-bit limits while zip64 is set to 'never'",
        ));
    }
    let use_zip64 = options.zip64 == Zip64Mode::Always || needs_zip64_sizes;
    let flags: u16 = 0x0800; // UTF-8 filename flag.

    write_local_header(
        out,
        &name,
        method,
        flags,
        crc32,
        compressed_size,
        uncompressed_size,
        use_zip64,
    )?;
    out.write_all(payload)?;

    records.push(CentralRecord {
        name,
        method,
        flags,
        crc32,
        compressed_size,
        uncompressed_size,
        local_offset,
        use_zip64: use_zip64 || needs_zip64_offset,
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_local_header<W: Write>(
    out: &mut CountingWriter<W>,
    name: &[u8],
    method: u16,
    flags: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    use_zip64: bool,
) -> Result<()> {
    let name_len = u16::try_from(name.len())
        .map_err(|_| Error::value(None, "ZIP entry name exceeds 65535 bytes"))?;
    let extra_len: u16 = if use_zip64 { 20 } else { 0 };
    let mut buf = Vec::with_capacity(30 + name.len() + usize::from(extra_len));

    push_u32(&mut buf, LOCAL_FILE_HEADER_SIG);
    push_u16(&mut buf, if use_zip64 { 45 } else { 20 });
    push_u16(&mut buf, flags);
    push_u16(&mut buf, method);
    // Fixed deterministic DOS timestamp: 1980-01-01 00:00:00.
    push_u16(&mut buf, 0);
    push_u16(&mut buf, 0x0021);
    push_u32(&mut buf, crc32);
    if use_zip64 {
        push_u32(&mut buf, u32::MAX);
        push_u32(&mut buf, u32::MAX);
    } else {
        push_u32(&mut buf, compressed_size as u32);
        push_u32(&mut buf, uncompressed_size as u32);
    }
    push_u16(&mut buf, name_len);
    push_u16(&mut buf, extra_len);
    buf.extend_from_slice(name);
    if use_zip64 {
        push_u16(&mut buf, 0x0001); // ZIP64 extra field tag.
        push_u16(&mut buf, 16);
        push_u64(&mut buf, uncompressed_size);
        push_u64(&mut buf, compressed_size);
    }
    out.write_all(&buf)?;
    Ok(())
}

fn write_central_header<W: Write>(
    out: &mut CountingWriter<W>,
    rec: &CentralRecord,
    mode: Zip64Mode,
) -> Result<()> {
    let name_len = u16::try_from(rec.name.len())
        .map_err(|_| Error::value(None, "ZIP entry name exceeds 65535 bytes"))?;
    let need_sizes = mode == Zip64Mode::Always
        || rec.uncompressed_size >= u64::from(u32::MAX)
        || rec.compressed_size >= u64::from(u32::MAX);
    let need_offset = mode == Zip64Mode::Always || rec.local_offset >= u64::from(u32::MAX);
    let zip64_data_len: u16 = 16 * u16::from(need_sizes) + 8 * u16::from(need_offset);
    let extra_len: u16 = if zip64_data_len > 0 {
        zip64_data_len + 4
    } else {
        0
    };

    let mut buf = Vec::with_capacity(46 + rec.name.len() + usize::from(extra_len));
    push_u32(&mut buf, CENTRAL_DIR_HEADER_SIG);
    push_u16(&mut buf, 0x032D); // Unix + version 4.5.
    push_u16(
        &mut buf,
        if rec.use_zip64 || extra_len > 0 {
            45
        } else {
            20
        },
    );
    push_u16(&mut buf, rec.flags);
    push_u16(&mut buf, rec.method);
    push_u16(&mut buf, 0);
    push_u16(&mut buf, 0x0021);
    push_u32(&mut buf, rec.crc32);
    push_u32(
        &mut buf,
        if need_sizes {
            u32::MAX
        } else {
            rec.compressed_size as u32
        },
    );
    push_u32(
        &mut buf,
        if need_sizes {
            u32::MAX
        } else {
            rec.uncompressed_size as u32
        },
    );
    push_u16(&mut buf, name_len);
    push_u16(&mut buf, extra_len);
    push_u16(&mut buf, 0); // Comment length.
    push_u16(&mut buf, 0); // Disk number start.
    push_u16(&mut buf, 0); // Internal attributes.
    push_u32(&mut buf, 0o100644 << 16); // External attributes.
    push_u32(
        &mut buf,
        if need_offset {
            u32::MAX
        } else {
            rec.local_offset as u32
        },
    );
    buf.extend_from_slice(&rec.name);
    if zip64_data_len > 0 {
        push_u16(&mut buf, 0x0001);
        push_u16(&mut buf, zip64_data_len);
        if need_sizes {
            push_u64(&mut buf, rec.uncompressed_size);
            push_u64(&mut buf, rec.compressed_size);
        }
        if need_offset {
            push_u64(&mut buf, rec.local_offset);
        }
    }
    out.write_all(&buf)?;
    Ok(())
}

#[inline]
fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_le_bytes());
}
