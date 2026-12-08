use std::io::{self, Read, Seek, Write};

use crate::zip_writer::ZipWriter;
use crate::{Entry, Error, Format, Kind, Limits, Result, TextEncoding};
use flate2::write::GzEncoder;

/// ZIP comments can be arbitrary bytes or encoded text.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(untagged)]
pub enum Comment {
    /// Encode this text with the selected ZIP encoding.
    Text(String),
    /// Preserve these bytes verbatim.
    Bytes(Vec<u8>),
}
impl Comment {
    pub(crate) fn bytes(&self, enc: TextEncoding) -> Result<Vec<u8>> {
        match self {
            Self::Text(s) => enc.encode(s),
            Self::Bytes(b) => Ok(b.clone()),
        }
    }
}

/// Options for creating an archive.
#[derive(Clone, Debug)]
pub struct CreateOptions {
    /// Output format.
    pub format: Format,
    /// Compression level, 0 to 9.
    pub level: u32,
    /// Entry and output limits.
    pub limits: Limits,
    /// Encoding of legacy header fields.
    pub encoding: TextEncoding,
    /// ZIP archive comment.
    pub comment: Option<Comment>,
    /// Emit ZIP64 headers even for small archives.
    pub force_zip64: bool,
    /// Write final CRC and sizes in ZIP local headers.
    pub no_descriptors: bool,
    /// Normalize timestamps and permissions.
    pub reproducible: bool,
}

impl CreateOptions {
    /// Default options for the given format.
    pub fn new(format: Format) -> Self {
        Self {
            format,
            level: 6,
            limits: Limits::default(),
            encoding: TextEncoding::Utf8,
            comment: None,
            force_zip64: false,
            no_descriptors: false,
            reproducible: false,
        }
    }
}

/// Metadata for an entry to write. The caller supplies its data as a reader.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteEntry {
    /// Name in the output archive.
    pub name: String,
    /// Entry type.
    pub kind: Kind,
    /// Expected length of a regular file, when known.
    #[serde(default, deserialize_with = "optional_size")]
    pub size: Option<u64>,
    /// Unix permissions.
    pub mode: Option<u32>,
    /// Milliseconds since the Unix epoch.
    pub mtime: Option<i64>,
    /// Link target.
    pub target: Option<String>,
    /// Per-entry ZIP comment.
    pub comment: Option<Comment>,
    /// DOS attributes.
    pub dos_attributes: Option<u8>,
    /// ZIP method (0 or 8).
    pub method: Option<u16>,
    /// Per-entry DEFLATE level.
    pub level: Option<u32>,
}
impl WriteEntry {
    /// Create a regular file specification.
    pub fn file(name: String, size: Option<u64>) -> Self {
        Self {
            name,
            kind: Kind::File,
            size,
            mode: None,
            mtime: None,
            target: None,
            comment: None,
            dos_attributes: None,
            method: None,
            level: None,
        }
    }
}

pub(crate) struct Output<W> {
    pub(crate) inner: W,
    pub(crate) count: u64,
    pub(crate) limit: u64,
}
impl<W: Write> Write for Output<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if b.len() as u64 > self.limit - self.count {
            return Err(io::Error::other(Error::limit()));
        }
        let n = self.inner.write(b)?;
        self.count += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
enum Container<W: Write> {
    Zip(ZipWriter<W>),
    Tar(Output<W>),
    Gzip(GzEncoder<Output<W>>),
}
/// A streaming writer. An error while appending prevents finalization.
pub struct ArchiveWriter<W: Write> {
    options: CreateOptions,
    container: Container<W>,
    count: u64,
    total: u64,
    failed: bool,
}
impl<W: Write> ArchiveWriter<W> {
    /// Start writing to a sequential sink.
    pub fn new(sink: W, options: CreateOptions) -> Result<Self> {
        if options.level > 9 {
            return Err(Error::new("ERR_OUT_OF_RANGE", "invalid compression level"));
        }
        let output = Output {
            inner: sink,
            count: 0,
            limit: options.limits.max_input_bytes,
        };
        if options.format != Format::Zip
            && (options.comment.is_some() || options.no_descriptors || options.force_zip64)
        {
            return Err(Error::new(
                "ERR_INVALID_ARG_VALUE",
                "ZIP options require ZIP output",
            ));
        }
        let container = match options.format {
            Format::Zip => Container::Zip(ZipWriter::new(output, &options)?),
            Format::Tar => Container::Tar(output),
            Format::TarGz => Container::Gzip(GzEncoder::new(
                output,
                flate2::Compression::new(options.level),
            )),
        };
        Ok(Self {
            options,
            container,
            count: 0,
            total: 0,
            failed: false,
        })
    }
    /// Append one member. Its reader is consumed before this function returns.
    pub fn append(&mut self, mut entry: WriteEntry, mut data: impl Read) -> Result<Entry> {
        if self.failed {
            return Err(Error::new("CLOSED", "writer failed on a previous member"));
        }
        self.failed = true;
        validate_name(&entry.name)?;
        if self.count >= self.options.limits.max_entries {
            return Err(Error::limit());
        }
        let limit = self
            .options
            .limits
            .max_entry_bytes
            .min(self.options.limits.max_total_bytes - self.total);
        if entry.kind == Kind::Directory && !entry.name.ends_with('/') {
            entry.name.push('/')
        }
        if entry.kind == Kind::Other
            || matches!(entry.kind, Kind::Symlink | Kind::Hardlink) != entry.target.is_some()
        {
            return Err(Error::new(
                "ERR_INVALID_ARG_VALUE",
                "invalid entry type or link target",
            ));
        }
        if entry.kind != Kind::File {
            entry.size = Some(0)
        }
        if entry.size.is_some_and(|n| n > limit) {
            return Err(Error::limit());
        }
        let mode = entry.mode.unwrap_or(if entry.kind == Kind::Directory {
            0o755
        } else {
            0o644
        }) & 0o7777;
        entry.mode = Some(if self.options.reproducible {
            if mode & 0o111 != 0 { 0o755 } else { 0o644 }
        } else {
            mode
        });
        let epoch = if self.options.format == Format::Zip {
            315532800000
        } else {
            0
        };
        entry.mtime = Some(if self.options.reproducible {
            epoch
        } else {
            entry.mtime.unwrap_or(epoch)
        });
        let result = match &mut self.container {
            Container::Zip(zip) => zip.append(&self.options, entry, &mut data, limit)?,
            Container::Tar(out) => tar_member(out, entry, &mut data, limit, self.options.encoding)?,
            Container::Gzip(out) => {
                tar_member(out, entry, &mut data, limit, self.options.encoding)?
            }
        };
        self.count += 1;
        self.total += result.size;
        self.failed = false;
        Ok(result)
    }
    /// Finish the directory or end records and return the sink.
    pub fn finish(self) -> Result<W> {
        if self.failed {
            return Err(Error::new("CLOSED", "cannot finish a failed writer"));
        }
        match self.container {
            Container::Zip(zip) => zip.finish(),
            Container::Tar(mut out) => {
                out.write_all(&[0; 1024])?;
                Ok(out.inner)
            }
            Container::Gzip(mut out) => {
                out.write_all(&[0; 1024])?;
                Ok(out.finish()?.inner)
            }
        }
    }
}

pub(crate) fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('/')
        || name.contains(['\0', '\\', ':'])
        || name.split('/').any(|c| c == "..")
        || name.split('/').all(|p| matches!(p, "" | "."))
    {
        return Err(Error::new("UNSAFE_PATH", "unsafe archive member name"));
    }
    Ok(())
}

pub(crate) fn copy_checked(
    data: &mut impl Read,
    output: &mut impl Write,
    limit: u64,
    size: Option<u64>,
) -> Result<u64> {
    let max = size.unwrap_or(limit).min(limit);
    let copied = io::copy(&mut (&mut *data).take(max), output)?;
    if data.read(&mut [0])? != 0 {
        return Err(if max == limit {
            Error::limit()
        } else {
            Error::invalid("input exceeds declared size")
        });
    }
    if size.is_some_and(|v| v != copied) {
        return Err(Error::invalid("input is shorter than its declared size"));
    }
    Ok(copied)
}

fn tar_member(
    out: &mut impl Write,
    entry: WriteEntry,
    data: &mut impl Read,
    limit: u64,
    encoding: TextEncoding,
) -> Result<Entry> {
    if entry.comment.is_some()
        || entry.method.is_some()
        || entry.level.is_some()
        || entry.dos_attributes.is_some()
    {
        return Err(Error::new(
            "ERR_INVALID_ARG_VALUE",
            "ZIP member options require ZIP output",
        ));
    }
    let mut staged;
    let (size, mut input): (u64, Box<dyn Read + '_>) = match entry.size {
        None => {
            staged = crate::temporary_file()?;
            let n = copy_checked(data, &mut staged, limit, None)?;
            staged.rewind()?;
            (n, Box::new(staged))
        }
        Some(n) => (n, Box::new(data)),
    };
    let mut h = tar::Header::new_ustar();
    let mut pax = Vec::new();
    for (key, value, range) in [
        ("path", Some(&entry.name), 0..100),
        ("linkpath", entry.target.as_ref(), 157..257),
    ] {
        if let Some(value) = value {
            match encoding.encode(value) {
                Ok(bytes) if bytes.len() <= range.len() => {
                    h.as_mut_bytes()[range.start..range.start + bytes.len()].copy_from_slice(&bytes)
                }
                _ => {
                    pax.push((key, value.as_bytes().to_vec()));
                    h.as_mut_bytes()[range.start..range.start + 3].copy_from_slice(b"Pax")
                }
            }
        }
    }
    let mtime = entry.mtime.unwrap_or(0);
    if mtime < 0 || mtime % 1000 != 0 || mtime / 1000 > 0o77777777777 {
        pax.push(("mtime", format!("{:.3}", mtime as f64 / 1000.).into_bytes()))
    }
    if size > 0o77777777777 {
        pax.push(("size", size.to_string().into_bytes()))
    }
    h.set_size(size.min(0o77777777777));
    h.set_mtime((mtime / 1000).clamp(0, 0o77777777777) as u64);
    h.set_mode(entry.mode.unwrap_or(0o644));
    h.set_entry_type(match entry.kind {
        Kind::File => tar::EntryType::Regular,
        Kind::Directory => tar::EntryType::Directory,
        Kind::Hardlink => tar::EntryType::Link,
        Kind::Symlink => tar::EntryType::Symlink,
        Kind::Other => return Err(Error::invalid("unsupported member type")),
    });
    h.set_cksum();
    if !pax.is_empty() {
        let mut builder = tar::Builder::new(Vec::new());
        builder.append_pax_extensions(pax.iter().map(|(k, v)| (*k, v.as_slice())))?;
        // The builder would append end records on finish. Only the PAX header belongs here.
        out.write_all(builder.get_ref())?;
    }
    out.write_all(h.as_bytes())?;
    copy_checked(&mut input, out, limit, Some(size))?;
    let padding = (512 - size % 512) % 512;
    out.write_all(&[0; 512][..padding as usize])?;
    Ok(Entry {
        name: entry.name,
        kind: entry.kind,
        size,
        mode: entry.mode,
        mtime: entry.mtime,
        link_target: entry.target,
        zip: None,
    })
}

fn optional_size<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<u64>, D::Error> {
    use serde::Deserialize;
    Option::<String>::deserialize(d)?
        .map(|s| s.parse().map_err(serde::de::Error::custom))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Archive, OpenOptions, Source};
    #[test]
    fn deflated_directory_has_its_final_local_size() {
        for no_descriptors in [false, true] {
            let mut options = CreateOptions::new(Format::Zip);
            options.no_descriptors = no_descriptors;
            let mut writer = ArchiveWriter::new(Vec::new(), options).unwrap();
            let mut dir = WriteEntry::file("dir/".into(), Some(0));
            dir.kind = Kind::Directory;
            dir.method = Some(8);
            let entry = writer.append(dir, &[][..]).unwrap();
            let compressed = entry.zip.unwrap().compressed_size;
            let bytes = writer.finish().unwrap();
            assert!(compressed > 0);
            assert_eq!(
                u32::from_le_bytes(bytes[18..22].try_into().unwrap()) as u64,
                compressed
            );
        }
    }

    #[test]
    fn round_trip_archives_without_a_seekable_sink() {
        for format in [Format::Zip, Format::Tar, Format::TarGz] {
            let mut options = CreateOptions::new(format);
            options.force_zip64 = format == Format::Zip;
            let mut writer = ArchiveWriter::new(Vec::new(), options).unwrap();
            for bytes in [b"first".as_slice(), b"last"] {
                writer
                    .append(WriteEntry::file("dir/doc".into(), None), bytes)
                    .unwrap();
            }
            let archive = Archive::open(
                Source::bytes(writer.finish().unwrap()),
                OpenOptions::default(),
            )
            .unwrap();
            assert_eq!(archive.read(0, false).unwrap(), b"first");
            assert_eq!(
                archive
                    .read(archive.find("dir/doc").unwrap(), false)
                    .unwrap(),
                b"last"
            );
        }
    }
    #[test]
    fn writes_local_sizes_and_crc_for_stored_streams() {
        let mut options = CreateOptions::new(Format::Zip);
        options.level = 0;
        options.no_descriptors = true;
        let mut w = ArchiveWriter::new(Vec::new(), options).unwrap();
        w.append(WriteEntry::file("log".into(), Some(3)), b"abc".as_slice())
            .unwrap();
        let data = w.finish().unwrap();
        assert_eq!(data[6] & 8, 0);
        assert_eq!(&data[14..18], &crc32fast::hash(b"abc").to_le_bytes());
        assert_eq!(&data[18..22], &3u32.to_le_bytes());
    }
}
