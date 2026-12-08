use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::ops::Range;
use std::sync::Arc;

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use rawzip::{RangeReader, ReaderAt, ZipArchive, ZipArchiveEntryWayfinder};

use crate::{Entry, Error, Format, Kind, OpenOptions, Result, tar_index, zip_index};

/// An immutable, shareable source of positioned reads.
#[derive(Clone)]
pub struct Source {
    pub(crate) reader: Arc<dyn ReaderAt + Send + Sync>,
    pub(crate) len: u64,
}
impl Source {
    /// Borrow the backing store through a positional reader with a known length.
    pub fn new(reader: impl ReaderAt + Send + Sync + 'static, len: u64) -> Self {
        Self {
            reader: Arc::new(reader),
            len,
        }
    }
    /// Take ownership of archive bytes.
    pub fn bytes(data: Vec<u8>) -> Self {
        let len = data.len() as u64;
        Self::new(data, len)
    }
    /// Keep a descriptor alive without loading the file.
    pub fn file(file: File) -> Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self::new(rawzip::FileReader::from(file), len))
    }
    pub(crate) fn range(&self, r: Range<u64>) -> RangeReader<Arc<dyn ReaderAt + Send + Sync>> {
        RangeReader::new(self.reader.clone(), r)
    }
    pub(crate) fn at(&self, pos: u64, buf: &mut [u8]) -> Result<()> {
        self.reader.read_exact_at(buf, pos).map_err(Error::invalid)
    }
}

// WASI workers have separate descriptor tables. Reopen the private expanded
// tar on the worker that performs each read.
#[cfg(target_os = "wasi")]
struct PrivatePath(tempfile::TempPath);
#[cfg(target_os = "wasi")]
impl ReaderAt for PrivatePath {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        let f = File::open(&self.0)?;
        rawzip::FileReader::from(f).read_at(buf, offset)
    }
}

#[derive(Clone)]
pub(crate) enum Location {
    Zip(ZipArchiveEntryWayfinder),
    Tar(u64),
    Sparse(Vec<(Range<u64>, u64)>),
}

/// An indexed archive. Member streams own their backing store.
pub struct Archive {
    /// Processing format.
    pub format: Format,
    /// Members in on-disk order.
    pub entries: Vec<Entry>,
    /// Original ZIP comment bytes.
    pub raw_comment: Option<Vec<u8>>,
    /// Decoded ZIP comment.
    pub comment: Option<String>,
    pub(crate) source: Source,
    pub(crate) zip: Option<ZipArchive<Arc<dyn ReaderAt + Send + Sync>>>,
    pub(crate) locations: Vec<Location>,
    names: HashMap<String, usize>,
    options: OpenOptions,
    total: u64,
}

impl Archive {
    /// Open a stable source. Only gzip-compressed tar needs expanded temporary storage.
    pub fn open(mut source: Source, options: OpenOptions) -> Result<Self> {
        if source.len > options.limits.max_input_bytes {
            return Err(Error::limit());
        }
        let mut prefix = [0; 4];
        let len = source.len.min(4) as usize;
        source.at(0, &mut prefix[..len])?;
        let format = options
            .format
            .unwrap_or_else(|| Format::from_prefix(&prefix[..len]));
        if format == Format::TarGz {
            let mut decoder = MultiGzDecoder::new(source.range(0..source.len));
            #[cfg(not(target_os = "wasi"))]
            let mut file = crate::temporary_file()?;
            #[cfg(target_os = "wasi")]
            let mut file = tempfile::NamedTempFile::new_in(crate::scratch_directory()?)?;
            let staging_limit = options.limits.expanded_tar_bytes();
            let copied = io::copy(
                &mut (&mut decoder).take(staging_limit.saturating_add(1)),
                &mut file,
            )
            .map_err(Error::invalid)?;
            if copied > staging_limit {
                return Err(Error::limit());
            }
            #[cfg(not(target_os = "wasi"))]
            {
                source = Source::file(file)?;
            }
            #[cfg(target_os = "wasi")]
            {
                source = Source::new(PrivatePath(file.into_temp_path()), copied);
            }
        }
        let mut result = Self::empty(format, source, options);
        if format == Format::Zip {
            zip_index::index(&mut result)?
        } else {
            tar_index::index(&mut result)?
        }
        Ok(result)
    }

    pub(crate) fn reset_member(&mut self) {
        self.entries.clear();
        self.names.clear();
        self.locations.clear();
    }
    pub(crate) fn empty(format: Format, source: Source, options: OpenOptions) -> Self {
        Self {
            format,
            source,
            zip: None,
            entries: Vec::new(),
            raw_comment: None,
            comment: None,
            locations: Vec::new(),
            names: HashMap::new(),
            total: 0,
            options,
        }
    }
    pub(crate) fn options(&self) -> &OpenOptions {
        &self.options
    }
    pub(crate) fn push(&mut self, entry: Entry, location: Location) -> Result<()> {
        let limits = self.options.limits;
        self.total = self
            .total
            .checked_add(entry.size)
            .ok_or_else(Error::limit)?;
        if entry.size > limits.max_entry_bytes
            || self.total > limits.max_total_bytes
            || self.entries.len() as u64 >= limits.max_entries
        {
            return Err(Error::limit());
        }
        self.names.insert(entry.name.clone(), self.entries.len());
        self.entries.push(entry);
        self.locations.push(location);
        Ok(())
    }
    /// Select the last member with this exact name.
    pub fn find(&self, name: &str) -> Result<usize> {
        self.names
            .get(name)
            .copied()
            .ok_or_else(|| Error::new("ENTRY_NOT_FOUND", format!("no member named {name:?}")))
    }
    /// Resolve a confined link inside the archive.
    pub fn resolve(&self, mut index: usize, follow: bool) -> Result<usize> {
        for _ in 0..=40 {
            let entry = self
                .entries
                .get(index)
                .ok_or_else(|| Error::new("ENTRY_NOT_FOUND", "invalid member index"))?;
            if entry.kind == Kind::File {
                return Ok(index);
            }
            if !follow || !matches!(entry.kind, Kind::Symlink | Kind::Hardlink) {
                return Err(
                    Error::new("WRONG_ENTRY_KIND", "member is not a regular file").at(index),
                );
            }
            let target = entry
                .link_target
                .as_deref()
                .ok_or_else(|| Error::invalid("missing link target"))?;
            let parent = if entry.kind == Kind::Symlink {
                entry.name.rsplit_once('/').map_or("", |(s, _)| s)
            } else {
                ""
            };
            let name = resolve_target(parent, target)?;
            let matches = |e: &Entry| e.name.trim_start_matches("./") == name;
            index = if entry.kind == Kind::Hardlink {
                self.entries[..index].iter().rposition(matches)
            } else {
                self.entries.iter().rposition(matches)
            }
            .ok_or_else(|| Error::new("ENTRY_NOT_FOUND", "missing archive link target"))?;
        }
        Err(Error::new(
            "UNSAFE_PATH",
            "link cycle or excessive link depth",
        ))
    }
    /// Open a regular member. Byte bounds are half-open, in the uncompressed contents.
    pub fn stream(
        &self,
        index: usize,
        start: u64,
        end: Option<u64>,
        follow: bool,
    ) -> Result<MemberReader> {
        let index = self.resolve(index, follow)?;
        self.payload(index, start, end).map_err(|e| e.at(index))
    }
    pub(crate) fn payload(
        &self,
        index: usize,
        start: u64,
        end: Option<u64>,
    ) -> Result<MemberReader> {
        let entry = &self.entries[index];
        let end = end.unwrap_or(entry.size);
        if start > end || end > entry.size {
            return Err(Error::new(
                "ERR_OUT_OF_RANGE",
                "invalid uncompressed byte range",
            ));
        }
        let full = start == 0 && end == entry.size;
        let reader: Box<dyn Read + Send> = match &self.locations[index] {
            Location::Tar(pos) => Box::new(self.source.range(pos + start..pos + end)),
            Location::Sparse(ranges) => Box::new(SparseReader {
                source: self.source.clone(),
                ranges: ranges.clone(),
                pos: start,
                end,
                extent: ranges.partition_point(|(r, _)| r.end <= start),
            }),
            Location::Zip(key) => {
                let zip = self
                    .zip
                    .as_ref()
                    .ok_or_else(|| Error::invalid("missing ZIP directory"))?;
                let file = zip.get_entry(*key)?;
                let (pos, stop) = file.compressed_data_range();
                let meta = entry
                    .zip
                    .as_ref()
                    .ok_or_else(|| Error::invalid("missing ZIP metadata"))?;
                if stop > zip.directory_offset() || stop < pos {
                    return Err(Error::invalid("member data exceeds the ZIP data area"));
                }
                if meta.encrypted {
                    return Err(Error::new("UNSUPPORTED_FEATURE", "encrypted ZIP member"));
                }
                match meta.method {
                    0 if meta.compressed_size == entry.size => {
                        Box::new(self.source.range(pos + start..pos + end))
                    }
                    0 => return Err(Error::invalid("stored ZIP sizes disagree")),
                    8 => {
                        let mut d = DeflateDecoder::new(self.source.range(pos..stop));
                        if io::copy(&mut (&mut d).take(start), &mut io::sink())
                            .map_err(Error::invalid)?
                            != start
                        {
                            return Err(Error::invalid("truncated DEFLATE stream"));
                        }
                        Box::new(d)
                    }
                    _ => {
                        return Err(Error::new(
                            "UNSUPPORTED_FEATURE",
                            "unsupported ZIP compression method",
                        ));
                    }
                }
            }
        };
        Ok(MemberReader {
            reader,
            remaining: end - start,
            full,
            expected_crc: entry.zip.as_ref().filter(|_| full).map(|v| v.crc32),
            crc: crc32fast::Hasher::new(),
            done: false,
        })
    }
    /// Read a whole regular member and validate its size and checksum.
    pub fn read(&self, index: usize, follow: bool) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.stream(index, 0, None, follow)?
            .read_to_end(&mut bytes)
            .map_err(|e| Error::new("INTEGRITY", e.to_string()).at(index))?;
        Ok(bytes)
    }
    /// Drain all supported payloads and report the first failure.
    pub fn verify(&self) -> Result<()> {
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.kind == Kind::File || entry.zip.is_some() {
                let mut stream = self.payload(index, 0, None).map_err(|e| e.at(index))?;
                io::copy(&mut stream, &mut io::sink())
                    .map_err(|e| Error::new("INTEGRITY", e.to_string()).at(index))?;
            }
        }
        Ok(())
    }
}

pub(crate) fn resolve_target(parent: &str, target: &str) -> Result<String> {
    let invalid = || Error::new("UNSAFE_PATH", "link target escapes the archive");
    if target.starts_with('/') || target.contains(['\\', '\0', ':']) {
        return Err(invalid());
    }
    let mut parts = Vec::new();
    for p in parent.split('/').chain(target.split('/')) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop().ok_or_else(invalid)?;
            }
            _ => parts.push(p),
        }
    }
    Ok(parts.join("/"))
}

struct SparseReader {
    source: Source,
    ranges: Vec<(Range<u64>, u64)>,
    pos: u64,
    end: u64,
    extent: usize,
}
impl Read for SparseReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = (self.end - self.pos).min(buf.len() as u64);
        if count == 0 {
            return Ok(0);
        }
        let n = match self.ranges.get(self.extent) {
            Some((range, offset)) if range.contains(&self.pos) => {
                let n = count.min(range.end - self.pos) as usize;
                self.source
                    .reader
                    .read_exact_at(&mut buf[..n], offset + (self.pos - range.start))?;
                if self.pos + n as u64 == range.end {
                    self.extent += 1
                }
                n
            }
            next => {
                let n = next.map_or(count, |(r, _)| count.min(r.start - self.pos)) as usize;
                buf[..n].fill(0);
                n
            }
        };
        self.pos += n as u64;
        Ok(n)
    }
}

/// A bounded member reader. Read to EOF to validate a complete member.
pub struct MemberReader {
    reader: Box<dyn Read + Send>,
    remaining: u64,
    full: bool,
    expected_crc: Option<u32>,
    crc: crc32fast::Hasher,
    done: bool,
}
impl Read for MemberReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.done || buf.is_empty() {
            return Ok(0);
        }
        let len = self.remaining.min(buf.len() as u64) as usize;
        if len > 0 {
            let n = self.reader.read(&mut buf[..len])?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated member",
                ));
            }
            self.remaining -= n as u64;
            if self.expected_crc.is_some() {
                self.crc.update(&buf[..n])
            }
            return Ok(n);
        }
        if self.full
            && (self.reader.read(&mut [0])? != 0
                || self
                    .expected_crc
                    .is_some_and(|crc| crc != self.crc.clone().finalize()))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "member size or CRC mismatch",
            ));
        }
        self.done = true;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tar_bytes() -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for data in [b"first".as_slice(), b"last"] {
            let mut h = tar::Header::new_ustar();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            tar.append_data(&mut h, "dup", data).unwrap();
        }
        tar.into_inner().unwrap()
    }

    #[test]
    fn global_pax_only_inherits_archive_wide_fields() {
        for (record, valid) in [("12 mtime=42\n", true), ("12 path=doc\n", false)] {
            let mut builder = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_ustar();
            header.set_entry_type(tar::EntryType::XGlobalHeader);
            header.set_mode(0o644);
            header.set_size(record.len() as u64);
            builder
                .append_data(&mut header, "global", record.as_bytes())
                .unwrap();
            let mut bytes = builder.into_inner().unwrap();
            bytes.truncate(1024);
            bytes.extend(tar_bytes());
            let opened = Archive::open(Source::bytes(bytes), OpenOptions::default());
            if valid {
                assert!(
                    opened
                        .unwrap()
                        .entries
                        .iter()
                        .all(|e| e.mtime == Some(42000))
                );
            } else {
                assert_eq!(opened.err().unwrap().code, "INVALID_ARCHIVE");
            }
        }
    }

    #[test]
    fn opens_a_tar_starting_with_pkg_info() {
        let mut tar = tar::Builder::new(Vec::new());
        let mut h = tar::Header::new_ustar();
        h.set_size(0);
        h.set_mode(0o644);
        tar.append_data(&mut h, "PKG-INFO", &[][..]).unwrap();
        let archive = Archive::open(
            Source::bytes(tar.into_inner().unwrap()),
            OpenOptions::default(),
        )
        .unwrap();
        assert_eq!(archive.format, Format::Tar);
    }

    #[test]
    fn indexes_tar_and_gzip_members_in_order() {
        let bytes = tar_bytes();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&bytes).unwrap();
        for (format, bytes) in [(Format::Tar, bytes), (Format::TarGz, gz.finish().unwrap())] {
            let mut options = OpenOptions::default();
            options.limits.max_total_bytes = 9; // The two payloads contain five and four bytes.
            let archive = Archive::open(Source::bytes(bytes), options).unwrap();
            assert_eq!(archive.format, format);
            assert_eq!(archive.find("dup").unwrap(), 1);
            assert_eq!(archive.read(0, false).unwrap(), b"first");
            let mut range = archive.stream(1, 1, Some(3), false).unwrap();
            drop(archive);
            let mut data = Vec::new();
            range.read_to_end(&mut data).unwrap();
            assert_eq!(data, b"as");
        }
    }

    #[test]
    fn verifies_zip_data_and_rejects_a_bad_crc() {
        let mut zip = rawzip::ZipArchiveWriter::new(Vec::new());
        let (mut entry, config) = zip.new_file("doc").start().unwrap();
        let mut w = config.wrap(&mut entry);
        w.write_all(b"content").unwrap();
        let (_, descriptor) = w.finish().unwrap();
        entry.finish(descriptor).unwrap();
        let mut data = zip.finish().unwrap();
        let archive = Archive::open(Source::bytes(data.clone()), OpenOptions::default()).unwrap();
        assert_eq!(archive.read(0, false).unwrap(), b"content");
        archive.verify().unwrap();
        let pos = data.windows(7).position(|w| w == b"content").unwrap();
        data[pos] ^= 1;
        let archive = Archive::open(Source::bytes(data), OpenOptions::default()).unwrap();
        let err = archive.verify().unwrap_err();
        assert_eq!(err.code, "INTEGRITY");
        assert_eq!(err.index, Some(0));
    }

    #[test]
    fn entry_limits_apply_before_returning_a_reader() {
        let mut opts = OpenOptions::default();
        opts.limits.max_entries = 1;
        assert_eq!(
            Archive::open(Source::bytes(tar_bytes()), opts)
                .err()
                .unwrap()
                .code,
            "LIMIT_EXCEEDED"
        );
    }
}
