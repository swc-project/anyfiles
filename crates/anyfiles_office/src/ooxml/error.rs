//! Error types and resource limits for OOXML processing.

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// High-level category of an OOXML error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    /// Malformed, truncated, or structurally invalid container, package, or XML.
    Invalid,
    /// Valid but unsupported format, feature, or edit operation.
    Unsupported,
    /// Input, expanded payload, entry count, or XML depth exceeded limits.
    Limit,
    /// A requested part, relationship, or XML target does not exist.
    Lookup,
    /// Invalid caller-supplied argument, path, or value.
    Value,
    /// Underlying I/O error.
    Io,
}

/// Machine-readable reason identifying common OOXML failure modes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorReason {
    /// The input stream or byte slice is empty.
    EmptyInput,
    /// The input is a legacy binary Office format (such as BIFF `.xls`).
    LegacyXls,
    /// The input does not have a supported ZIP/OOXML signature.
    UnsupportedFormat,
    /// The input starts with a ZIP signature but is corrupt or truncated.
    InvalidZip,
    /// An XML part is not well-formed or violates security rules (such as DTDs).
    InvalidXml,
    /// The package or a ZIP entry is encrypted.
    Encrypted,
    /// The requested edit cannot be safely applied.
    UnsupportedEdit,
    /// Editing or saving would invalidate digital signatures in the package.
    SignedPackage,
    /// A configured resource limit was exceeded.
    LimitExceeded,
    /// An OPC part could not be found in the package.
    MissingPart,
    /// An OPC relationship ID could not be found.
    MissingRelationship,
    /// An OPC part name or relative URI is invalid.
    InvalidPartName,
    /// An XML QName path expression is invalid.
    InvalidPath,
}

impl ErrorReason {
    /// Returns the stable camelCase identifier for this reason.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyInput => "emptyInput",
            Self::LegacyXls => "legacyXls",
            Self::UnsupportedFormat => "unsupportedFormat",
            Self::InvalidZip => "invalidZip",
            Self::InvalidXml => "invalidXml",
            Self::Encrypted => "encrypted",
            Self::UnsupportedEdit => "unsupportedEdit",
            Self::SignedPackage => "signedPackage",
            Self::LimitExceeded => "limitExceeded",
            Self::MissingPart => "missingPart",
            Self::MissingRelationship => "missingRelationship",
            Self::InvalidPartName => "invalidPartName",
            Self::InvalidPath => "invalidPath",
        }
    }
}

/// An error returned by OOXML package, ZIP, or XML operations.
#[derive(Debug)]
pub struct Error {
    /// High-level error category.
    pub kind: ErrorKind,
    /// Optional stable reason code.
    pub reason: Option<ErrorReason>,
    /// OPC part name associated with the error, when known.
    pub part: Option<String>,
    /// Human-readable error message.
    pub message: String,
    /// Original I/O error, when one occurred.
    pub io: Option<io::Error>,
}

impl Error {
    /// Creates an error with the given kind, optional reason, and message.
    pub fn new(kind: ErrorKind, reason: Option<ErrorReason>, message: impl Into<String>) -> Self {
        Self {
            kind,
            reason,
            part: None,
            message: message.into(),
            io: None,
        }
    }

    /// Creates an `Invalid` error with an optional reason.
    pub fn invalid(reason: Option<ErrorReason>, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, reason, message)
    }

    /// Creates an `InvalidXml` error.
    pub fn xml(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, Some(ErrorReason::InvalidXml), message)
    }

    /// Creates an `InvalidZip` error.
    pub fn zip(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, Some(ErrorReason::InvalidZip), message)
    }

    /// Creates an `Unsupported` error.
    pub fn unsupported(reason: Option<ErrorReason>, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, reason, message)
    }

    /// Creates a `Limit` error.
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Limit, Some(ErrorReason::LimitExceeded), message)
    }

    /// Creates a `Lookup` error.
    pub fn lookup(reason: Option<ErrorReason>, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Lookup, reason, message)
    }

    /// Creates a `Value` error.
    pub fn value(reason: Option<ErrorReason>, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Value, reason, message)
    }

    /// Attaches an OPC part name to this error if one is not already set.
    pub fn with_part(mut self, part: impl Into<String>) -> Self {
        if self.part.is_none() {
            self.part = Some(part.into());
        }
        self
    }

    /// Returns a stable error code string for this error category.
    pub const fn code(&self) -> &'static str {
        match self.kind {
            ErrorKind::Invalid => "ERR_OOXML_INVALID",
            ErrorKind::Unsupported => "ERR_OOXML_UNSUPPORTED",
            ErrorKind::Limit => "ERR_OOXML_LIMIT",
            ErrorKind::Lookup => "ERR_OOXML_LOOKUP",
            ErrorKind::Value => "ERR_OOXML_VALUE",
            ErrorKind::Io => "ERR_IO",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(part) = &self.part {
            write!(f, "{part}: {}", self.message)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.io
            .as_ref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if error.get_ref().is_some_and(|cause| cause.is::<Error>()) {
            return *error
                .into_inner()
                .and_then(|e| e.downcast::<Error>().ok())
                .expect("checked ooxml error type");
        }
        Self {
            kind: ErrorKind::Io,
            reason: None,
            part: None,
            message: error.to_string(),
            io: Some(error),
        }
    }
}

/// Convenience result alias for OOXML operations.
pub type Result<T> = std::result::Result<T, Error>;

/// Resource limits enforced when reading or processing an OOXML package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    /// Maximum encoded package size in bytes. Default: 512 MiB.
    pub max_input_bytes: u64,
    /// Maximum aggregate uncompressed payload in bytes. Default: 4 GiB.
    pub max_expanded_bytes: u64,
    /// Maximum number of ZIP entries in a package. Default: 1,000,000.
    pub max_entries: u64,
    /// Maximum XML element nesting depth. Default: 256.
    pub max_xml_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: 512 << 20,
            max_expanded_bytes: 4 << 30,
            max_entries: 1_000_000,
            max_xml_depth: 256,
        }
    }
}

/// Shared accounting counter enforcing `max_expanded_bytes` across part reads.
#[derive(Clone, Debug)]
pub struct Budget {
    used: Arc<AtomicU64>,
    limit: u64,
}

impl Budget {
    /// Creates a new budget with the given byte limit.
    pub fn new(limit: u64) -> Self {
        Self {
            used: Arc::new(AtomicU64::new(0)),
            limit,
        }
    }

    /// Consumes `bytes` from the budget, returning a limit error on overflow.
    pub fn consume(&self, bytes: u64) -> Result<()> {
        let mut current = self.used.load(Ordering::Relaxed);
        loop {
            let next = current
                .checked_add(bytes)
                .filter(|&v| v <= self.limit)
                .ok_or_else(|| {
                    Error::limit(format!(
                        "expanded package payload exceeds limit of {} bytes",
                        self.limit
                    ))
                })?;
            match self.used.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Ok(()),
                Err(actual) => current = actual,
            }
        }
    }

    /// Returns the number of bytes consumed so far.
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// Returns the configured byte limit.
    pub fn limit(&self) -> u64 {
        self.limit
    }
}
