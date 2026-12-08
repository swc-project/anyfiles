//! Read ZIP, tar and gzip-compressed tar archives.

#![deny(unsafe_code)]

pub mod adapter;
mod encoding;
mod extract;
mod reader;
pub mod scan;
mod tar_index;
mod writer;
mod zip_index;
mod zip_writer;
pub use writer::{ArchiveWriter, Comment, CreateOptions, WriteEntry};

use std::io;

pub use encoding::TextEncoding;
/// A thread-safe source of positional reads for a binding or file adapter.
pub use rawzip::ReaderAt;
pub use reader::{Archive, MemberReader, Source};

/// A container format the processing functions can open and create.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// A ZIP archive.
    Zip,
    /// A tar archive.
    Tar,
    /// A gzip-compressed tar archive.
    #[serde(rename = "tar.gz")]
    TarGz,
}

impl Format {
    pub(crate) fn from_prefix(prefix: &[u8]) -> Self {
        if prefix.starts_with(&[0x1f, 0x8b]) {
            Self::TarGz
        } else if matches!(
            prefix,
            b"PK\x03\x04" | b"PK\x05\x06" | b"PK\x06\x06" | b"PK\x07\x08"
        ) {
            Self::Zip
        } else {
            Self::Tar
        }
    }

    /// The public identifier used in both bindings.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
        }
    }
}

/// Resource limits for a single operation, in bytes except for the entry count.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Maximum number of members including duplicates and directories.
    pub max_entries: u64,
    /// Maximum encoded archive size.
    #[serde(deserialize_with = "adapter::read_size")]
    pub max_input_bytes: u64,
    /// Maximum uncompressed size of one member.
    #[serde(deserialize_with = "adapter::read_size")]
    pub max_entry_bytes: u64,
    /// Maximum aggregate uncompressed size.
    #[serde(deserialize_with = "adapter::read_size")]
    pub max_total_bytes: u64,
}

impl Limits {
    // Allow space for both member contents and tar framing in a staged gzip
    // stream. The tar index independently enforces the member payload limits.
    pub(crate) fn expanded_tar_bytes(self) -> u64 {
        self.max_total_bytes.saturating_add(self.max_input_bytes)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_entries: 1_000_000,
            max_input_bytes: 8 << 30,
            max_entry_bytes: 8 << 30,
            max_total_bytes: 32 << 30,
        }
    }
}

/// Settings shared by indexed and sequential readers.
#[derive(Clone, Debug)]
pub struct OpenOptions {
    /// Force a particular container type.
    pub format: Option<Format>,
    /// Resource limits.
    pub limits: Limits,
    /// Encoding for legacy tar header fields.
    pub tar_encoding: TextEncoding,
    /// Encoding for ZIP fields without a Unicode flag or extra field.
    pub zip_encoding: TextEncoding,
    /// Override the encoding of the ZIP archive comment.
    pub zip_comment_encoding: Option<TextEncoding>,
    /// Prefer the DOS timestamp even when there is a more precise UTC timestamp.
    pub dos_timestamp: bool,
    /// Interpret DOS timestamps in the local timezone.
    pub local_time: bool,
    /// Treat ZIP backslashes as directory separators.
    pub windows_separators: bool,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            format: None,
            limits: Limits::default(),
            tar_encoding: TextEncoding::Utf8,
            zip_encoding: TextEncoding::Cp437,
            zip_comment_encoding: None,
            dos_timestamp: false,
            local_time: false,
            windows_separators: false,
        }
    }
}

/// Type of an archive member.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Ordinary file.
    File,
    /// Directory.
    Directory,
    /// Symbolic link.
    Symlink,
    /// Hardlink.
    Hardlink,
    /// Other filesystem object.
    Other,
}

impl Kind {
    /// The public name of the entry type.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Directory => "directory",
            Self::Symlink => "symlink",
            Self::Hardlink => "hardlink",
            Self::Other => "other",
        }
    }
}

/// ZIP-specific metadata stored in the central directory.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ZipMetadata {
    /// Compression method number, including unknown methods.
    pub method: u16,
    /// Size of the compressed data.
    #[serde(serialize_with = "adapter::string_size")]
    pub compressed_size: u64,
    /// CRC of the original bytes.
    pub crc32: u32,
    /// Whether the payload needs decryption.
    pub encrypted: bool,
    /// Low byte of the external attributes.
    pub dos_attributes: u8,
    /// Exact comment bytes.
    pub raw_comment: Vec<u8>,
    /// Decoded comment.
    pub comment: String,
}

/// Metadata of a single member in archive order.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Name as stored, after decoding.
    pub name: String,
    /// Member type.
    pub kind: Kind,
    /// Logical size in bytes.
    #[serde(serialize_with = "adapter::string_size")]
    pub size: u64,
    /// Unix permission bits when present.
    pub mode: Option<u32>,
    /// Modification time in milliseconds since the Unix epoch.
    pub mtime: Option<i64>,
    /// Link target, if present.
    pub link_target: Option<String>,
    /// Additional metadata for ZIP members.
    pub zip: Option<ZipMetadata>,
}

/// A processing error with a stable binding error code.
#[derive(Debug)]
pub struct Error {
    /// Stable error code.
    pub code: &'static str,
    /// Human-readable error description.
    pub message: String,
    /// Member index when known.
    pub index: Option<usize>,
    /// Original I/O error, when one occurred.
    pub io: Option<io::Error>,
}

impl Error {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            index: None,
            io: None,
        }
    }
    pub(crate) fn invalid(message: impl ToString) -> Self {
        Self::new("INVALID_ARCHIVE", message.to_string())
    }
    pub(crate) fn limit() -> Self {
        Self::new("LIMIT_EXCEEDED", "archive exceeds the configured limit")
    }
    fn at(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if error.get_ref().is_some_and(|cause| cause.is::<Error>()) {
            return *error
                .into_inner()
                .and_then(|e| e.downcast::<Error>().ok())
                .expect("checked archive error type");
        }
        Self {
            code: "ERR_IO",
            message: error.to_string(),
            index: None,
            io: Some(error),
        }
    }
}
impl From<rawzip::Error> for Error {
    fn from(error: rawzip::Error) -> Self {
        Self::invalid(error)
    }
}

/// Result of an archive operation.
pub type Result<T> = std::result::Result<T, Error>;

/// Configure private temporary storage on hosts where WASI has no default temporary path.
#[cfg(target_os = "wasi")]
pub fn set_scratch_directory(path: &std::path::Path) -> Result<()> {
    if !path.is_absolute() {
        return Err(Error::invalid("scratch directory must be absolute"));
    }
    let _ = SCRATCH_DIRECTORY.set(path.to_owned());
    Ok(())
}

#[cfg(target_os = "wasi")]
static SCRATCH_DIRECTORY: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(target_os = "wasi")]
fn scratch_directory() -> io::Result<&'static std::path::PathBuf> {
    SCRATCH_DIRECTORY.get().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "WASI temporary directory is not configured",
        )
    })
}
pub(crate) fn temporary_file() -> io::Result<std::fs::File> {
    #[cfg(target_os = "wasi")]
    {
        tempfile::tempfile_in(scratch_directory()?)
    }
    #[cfg(not(target_os = "wasi"))]
    {
        tempfile::tempfile()
    }
}
