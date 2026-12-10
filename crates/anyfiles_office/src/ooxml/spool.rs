//! Memory-or-disk spooling for streaming OOXML reads and writes.

use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::ooxml::error::{Error, Result};

/// Default threshold (4 MiB) before `SpoolMode::Auto` spills from memory to a temporary file.
pub const DEFAULT_SPILL_THRESHOLD: usize = 4 << 20;

/// Storage policy for spooled input streams and streaming output buffers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpoolMode {
    /// Keep small payloads in memory and spill to a private temporary file once large.
    #[default]
    Auto,
    /// Always keep spooled data in memory (never creates temporary files).
    Memory,
    /// Always store spooled data in a private temporary file on disk.
    Disk,
}

/// Configuration for creating a [`Spool`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SpoolConfig {
    /// Storage policy (`Auto`, `Memory`, or `Disk`).
    pub mode: SpoolMode,
    /// Optional parent directory for owned temporary files.
    ///
    /// When `None`, uses the platform default temporary directory.
    /// Unused in [`SpoolMode::Memory`].
    pub directory: Option<PathBuf>,
    /// Optional in-memory byte threshold for [`SpoolMode::Auto`].
    pub spill_threshold: Option<usize>,
}

impl SpoolConfig {
    /// Returns the effective spill threshold in bytes.
    pub fn effective_threshold(&self) -> usize {
        self.spill_threshold.unwrap_or(DEFAULT_SPILL_THRESHOLD)
    }
}

/// A private temporary buffer backed by either memory or an unlinked temporary file.
///
/// Any temporary file created by a `Spool` is automatically removed when dropped.
pub struct Spool {
    inner: SpoolInner,
    config: SpoolConfig,
    len: u64,
}

enum SpoolInner {
    Memory(Vec<u8>),
    File(File),
}

impl Spool {
    /// Creates an empty spool following `config`.
    pub fn new(config: SpoolConfig) -> Result<Self> {
        let inner = match config.mode {
            SpoolMode::Disk => SpoolInner::File(create_temp_file(config.directory.as_deref())?),
            SpoolMode::Memory | SpoolMode::Auto => SpoolInner::Memory(Vec::new()),
        };
        Ok(Self {
            inner,
            config,
            len: 0,
        })
    }

    /// Reads all bytes from `reader` into a spool, enforcing `max_bytes`.
    pub fn from_reader<R: Read>(
        mut reader: R,
        max_bytes: u64,
        config: SpoolConfig,
    ) -> Result<Self> {
        let mut spool = Self::new(config)?;
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let next_len = spool
                .len
                .checked_add(n as u64)
                .filter(|&v| v <= max_bytes)
                .ok_or_else(|| {
                    Error::limit(format!(
                        "input exceeds configured limit of {max_bytes} bytes"
                    ))
                })?;
            spool.write_all(&buf[..n])?;
            debug_assert_eq!(spool.len, next_len);
        }
        Ok(spool)
    }

    /// Returns the total number of bytes written to the spool.
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Returns `true` if no bytes have been written.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns `true` if the spool is currently backed by a file on disk.
    pub fn is_disk_backed(&self) -> bool {
        matches!(self.inner, SpoolInner::File(_))
    }

    /// Consumes the spool and returns a sequential reader positioned at offset 0.
    pub fn into_reader(self) -> Result<SpoolReader> {
        match self.inner {
            SpoolInner::Memory(bytes) => Ok(SpoolReader::Memory(Cursor::new(bytes))),
            SpoolInner::File(mut file) => {
                file.seek(SeekFrom::Start(0))?;
                Ok(SpoolReader::File(file))
            }
        }
    }

    /// Consumes the spool into either owned bytes or an open `File` positioned at 0.
    pub fn into_parts(self) -> Result<SpoolParts> {
        match self.inner {
            SpoolInner::Memory(bytes) => Ok(SpoolParts::Memory(bytes)),
            SpoolInner::File(mut file) => {
                file.seek(SeekFrom::Start(0))?;
                Ok(SpoolParts::File {
                    file,
                    len: self.len,
                })
            }
        }
    }

    fn spill_to_disk(&mut self) -> io::Result<()> {
        if let SpoolInner::Memory(bytes) = &mut self.inner {
            let mut file = create_temp_file(self.config.directory.as_deref())?;
            file.write_all(bytes)?;
            *bytes = Vec::new();
            self.inner = SpoolInner::File(file);
        }
        Ok(())
    }
}

impl Write for Spool {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.config.mode == SpoolMode::Auto
            && let SpoolInner::Memory(mem) = &self.inner
            && mem.len().saturating_add(buf.len()) > self.config.effective_threshold()
        {
            self.spill_to_disk()?;
        }
        let n = match &mut self.inner {
            SpoolInner::Memory(mem) => {
                mem.extend_from_slice(buf);
                buf.len()
            }
            SpoolInner::File(file) => file.write(buf)?,
        };
        self.len = self.len.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.inner {
            SpoolInner::Memory(_) => Ok(()),
            SpoolInner::File(file) => file.flush(),
        }
    }
}

/// Owned backing storage extracted from a [`Spool`].
pub enum SpoolParts {
    /// Data held in memory.
    Memory(Vec<u8>),
    /// Data held in a private temporary file positioned at offset 0.
    File {
        /// Open file handle.
        file: File,
        /// Exact byte length of the spooled payload.
        len: u64,
    },
}

/// Sequential reader over a finished [`Spool`].
pub enum SpoolReader {
    /// Reader over an in-memory buffer.
    Memory(Cursor<Vec<u8>>),
    /// Reader over a private temporary file.
    File(File),
}

impl Read for SpoolReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Memory(c) => c.read(buf),
            Self::File(f) => f.read(buf),
        }
    }
}

/// Creates a private temporary file in `dir`, or in the platform default temporary directory.
pub(crate) fn create_temp_file(dir: Option<&Path>) -> io::Result<File> {
    if let Some(dir) = dir {
        return tempfile::tempfile_in(dir);
    }
    #[cfg(target_os = "wasi")]
    {
        tempfile::tempfile_in(scratch_directory()?)
    }
    #[cfg(not(target_os = "wasi"))]
    {
        tempfile::tempfile()
    }
}

/// Configure private temporary storage on hosts where WASI has no default temporary path.
#[cfg(target_os = "wasi")]
pub fn set_scratch_directory(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::value(None, "scratch directory must be absolute"));
    }
    let _ = SCRATCH_DIRECTORY.set(path.to_owned());
    Ok(())
}

#[cfg(target_os = "wasi")]
static SCRATCH_DIRECTORY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

#[cfg(target_os = "wasi")]
fn scratch_directory() -> io::Result<&'static PathBuf> {
    SCRATCH_DIRECTORY.get().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "WASI temporary directory is not configured",
        )
    })
}
