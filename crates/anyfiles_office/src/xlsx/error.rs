//! Error types, stable XLSX error codes, and resource limits.

use std::fmt;
use std::io;

use crate::ooxml;

/// Stable XLSX error codes required by the Node.js and Python bindings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XlsxErrorCode {
    /// Malformed, truncated, or structurally invalid XLSX input (`ERR_XLSX_INVALID`).
    Invalid,
    /// Valid but unsupported format, feature, or edit (`ERR_XLSX_UNSUPPORTED`).
    Unsupported,
    /// Configured resource or Excel bound limit exceeded (`ERR_XLSX_LIMIT`).
    Limit,
    /// Requested sheet, tab, object, or defined name not found (`ERR_XLSX_LOOKUP`).
    Lookup,
    /// Invalid argument, coordinate, range, value, or conflict (`ERR_XLSX_VALUE`).
    Value,
    /// Underlying filesystem or stream I/O error (`ERR_IO`).
    Io,
}

impl XlsxErrorCode {
    /// Returns the stable error code identifier string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Invalid => "ERR_XLSX_INVALID",
            Self::Unsupported => "ERR_XLSX_UNSUPPORTED",
            Self::Limit => "ERR_XLSX_LIMIT",
            Self::Lookup => "ERR_XLSX_LOOKUP",
            Self::Value => "ERR_XLSX_VALUE",
            Self::Io => "ERR_IO",
        }
    }
}

/// Stable machine-readable reason strings for common XLSX failure modes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XlsxErrorReason {
    /// Input is zero bytes.
    EmptyInput,
    /// Input is a legacy binary `.xls` file.
    LegacyXls,
    /// Input is not a ZIP/XLSX container.
    UnsupportedFormat,
    /// Input starts with a ZIP signature but is malformed or truncated.
    InvalidZip,
    /// An XML part is malformed or violates security rules (e.g. DTD).
    InvalidXml,
    /// Workbook or package is encrypted.
    Encrypted,
    /// Edit cannot be safely applied (e.g. signed package or unsafe opaque dependency).
    UnsupportedEdit,
    /// Active tab is a chartsheet or non-worksheet tab when a worksheet is required.
    ActiveTabNotWorksheet,
}

impl XlsxErrorReason {
    /// Returns the stable camelCase reason string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyInput => "emptyInput",
            Self::LegacyXls => "legacyXls",
            Self::UnsupportedFormat => "unsupportedFormat",
            Self::InvalidZip => "invalidZip",
            Self::InvalidXml => "invalidXml",
            Self::Encrypted => "encrypted",
            Self::UnsupportedEdit => "unsupportedEdit",
            Self::ActiveTabNotWorksheet => "activeTabNotWorksheet",
        }
    }
}

/// Requested lookup key carried on [`XlsxErrorCode::Lookup`] errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RequestedKey {
    /// String key (sheet name, object name, or defined name).
    Name(String),
    /// Numeric key (sheet index or sheet ID).
    Index(i64),
}

/// Structured error returned by XLSX reading, editing, scanning, and writing operations.
#[derive(Debug)]
pub struct XlsxError(Box<XlsxErrorInner>);

/// Inner payload of [`XlsxError`], boxed so `Result<T, XlsxError>` stays compact.
#[derive(Debug)]
pub struct XlsxErrorInner {
    /// Error category code.
    pub code: XlsxErrorCode,
    /// Optional stable reason identifier.
    pub reason: Option<XlsxErrorReason>,
    /// Optional worksheet or tab name context.
    pub sheet: Option<String>,
    /// Optional A1 cell or range address context.
    pub address: Option<String>,
    /// Optional requested lookup key (for `ERR_XLSX_LOOKUP`).
    pub requested: Option<RequestedKey>,
    /// Optional list of available names (for `ERR_XLSX_LOOKUP`).
    pub available: Option<Vec<String>>,
    /// Human-readable error message.
    pub message: String,
    /// Underlying I/O error, if any.
    pub io: Option<io::Error>,
}

impl std::ops::Deref for XlsxError {
    type Target = XlsxErrorInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for XlsxError {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl XlsxError {
    /// Creates an error with the given code, optional reason, and message.
    pub fn new(
        code: XlsxErrorCode,
        reason: Option<XlsxErrorReason>,
        message: impl Into<String>,
    ) -> Self {
        Self(Box::new(XlsxErrorInner {
            code,
            reason,
            sheet: None,
            address: None,
            requested: None,
            available: None,
            message: message.into(),
            io: None,
        }))
    }

    /// Creates an `ERR_XLSX_INVALID` error.
    pub fn invalid(reason: Option<XlsxErrorReason>, message: impl Into<String>) -> Self {
        Self::new(XlsxErrorCode::Invalid, reason, message)
    }

    /// Creates an `ERR_XLSX_UNSUPPORTED` error.
    pub fn unsupported(reason: Option<XlsxErrorReason>, message: impl Into<String>) -> Self {
        Self::new(XlsxErrorCode::Unsupported, reason, message)
    }

    /// Creates an `ERR_XLSX_LIMIT` error.
    pub fn limit(message: impl Into<String>) -> Self {
        Self::new(XlsxErrorCode::Limit, None, message)
    }

    /// Creates an `ERR_XLSX_LOOKUP` error with requested key and available names.
    pub fn lookup(
        requested: RequestedKey,
        available: Vec<String>,
        message: impl Into<String>,
    ) -> Self {
        Self(Box::new(XlsxErrorInner {
            code: XlsxErrorCode::Lookup,
            reason: None,
            sheet: None,
            address: None,
            requested: Some(requested),
            available: Some(available),
            message: message.into(),
            io: None,
        }))
    }

    /// Creates an `ERR_XLSX_LOOKUP` error with a reason.
    pub fn lookup_with_reason(
        reason: XlsxErrorReason,
        requested: Option<RequestedKey>,
        available: Option<Vec<String>>,
        message: impl Into<String>,
    ) -> Self {
        Self(Box::new(XlsxErrorInner {
            code: XlsxErrorCode::Lookup,
            reason: Some(reason),
            sheet: None,
            address: None,
            requested,
            available,
            message: message.into(),
            io: None,
        }))
    }

    /// Creates an `ERR_XLSX_VALUE` error.
    pub fn value(message: impl Into<String>) -> Self {
        Self::new(XlsxErrorCode::Value, None, message)
    }

    /// Attaches worksheet name context if not already set.
    pub fn with_sheet(mut self, sheet: impl Into<String>) -> Self {
        if self.sheet.is_none() {
            self.sheet = Some(sheet.into());
        }
        self
    }

    /// Attaches cell/range address context if not already set.
    pub fn with_address(mut self, address: impl Into<String>) -> Self {
        if self.address.is_none() {
            self.address = Some(address.into());
        }
        self
    }

    /// Attaches both worksheet and address context.
    pub fn with_cell(self, sheet: impl Into<String>, address: impl Into<String>) -> Self {
        self.with_sheet(sheet).with_address(address)
    }
}

impl fmt::Display for XlsxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.sheet, &self.address) {
            (Some(s), Some(a)) => write!(f, "{s}!{a}: {}", self.message),
            (Some(s), None) => write!(f, "{s}: {}", self.message),
            (None, Some(a)) => write!(f, "{a}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for XlsxError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.io
            .as_ref()
            .map(|e| e as &(dyn std::error::Error + 'static))
    }
}

impl From<io::Error> for XlsxError {
    fn from(error: io::Error) -> Self {
        if error.get_ref().is_some_and(|c| c.is::<XlsxError>()) {
            return *error
                .into_inner()
                .and_then(|e| e.downcast::<XlsxError>().ok())
                .expect("checked XlsxError");
        }
        Self(Box::new(XlsxErrorInner {
            code: XlsxErrorCode::Io,
            reason: None,
            sheet: None,
            address: None,
            requested: None,
            available: None,
            message: error.to_string(),
            io: Some(error),
        }))
    }
}

impl From<ooxml::Error> for XlsxError {
    fn from(err: ooxml::Error) -> Self {
        let code = match err.kind {
            ooxml::ErrorKind::Invalid => XlsxErrorCode::Invalid,
            ooxml::ErrorKind::Unsupported => XlsxErrorCode::Unsupported,
            ooxml::ErrorKind::Limit => XlsxErrorCode::Limit,
            ooxml::ErrorKind::Lookup => XlsxErrorCode::Lookup,
            ooxml::ErrorKind::Value => XlsxErrorCode::Value,
            ooxml::ErrorKind::Io => XlsxErrorCode::Io,
        };
        let reason = err.reason.and_then(|r| match r {
            ooxml::ErrorReason::EmptyInput => Some(XlsxErrorReason::EmptyInput),
            ooxml::ErrorReason::LegacyXls => Some(XlsxErrorReason::LegacyXls),
            ooxml::ErrorReason::UnsupportedFormat => Some(XlsxErrorReason::UnsupportedFormat),
            ooxml::ErrorReason::InvalidZip => Some(XlsxErrorReason::InvalidZip),
            ooxml::ErrorReason::InvalidXml => Some(XlsxErrorReason::InvalidXml),
            ooxml::ErrorReason::Encrypted => Some(XlsxErrorReason::Encrypted),
            ooxml::ErrorReason::UnsupportedEdit | ooxml::ErrorReason::SignedPackage => {
                Some(XlsxErrorReason::UnsupportedEdit)
            }
            ooxml::ErrorReason::LimitExceeded
            | ooxml::ErrorReason::MissingPart
            | ooxml::ErrorReason::MissingRelationship
            | ooxml::ErrorReason::InvalidPartName
            | ooxml::ErrorReason::InvalidPath => None,
        });
        Self(Box::new(XlsxErrorInner {
            code,
            reason,
            sheet: None,
            address: None,
            requested: None,
            available: None,
            message: err.to_string(),
            io: err.io,
        }))
    }
}

/// Convenience result alias for XLSX operations.
pub type XlsxResult<T> = std::result::Result<T, XlsxError>;

/// Resource limits for reading and scanning XLSX workbooks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XlsxLimits {
    /// Maximum encoded input size in bytes. Default: 512 MiB.
    pub max_input_bytes: u64,
    /// Maximum aggregate decompressed payload in bytes. Default: 4 GiB.
    pub max_expanded_bytes: u64,
    /// Maximum number of populated cells visited. Default: 10,000,000.
    pub max_cells: u64,
}

impl Default for XlsxLimits {
    fn default() -> Self {
        Self {
            max_input_bytes: 512 << 20,
            max_expanded_bytes: 4 << 30,
            max_cells: 10_000_000,
        }
    }
}

impl XlsxLimits {
    /// Validates that every configured limit is strictly positive.
    pub fn validate(&self) -> XlsxResult<()> {
        if self.max_input_bytes == 0 {
            return Err(XlsxError::value("maxInputBytes must be a positive integer"));
        }
        if self.max_expanded_bytes == 0 {
            return Err(XlsxError::value(
                "maxExpandedBytes must be a positive integer",
            ));
        }
        if self.max_cells == 0 {
            return Err(XlsxError::value("maxCells must be a positive integer"));
        }
        Ok(())
    }

    /// Converts these XLSX limits into [`ooxml::Limits`].
    pub fn to_ooxml_limits(self) -> ooxml::Limits {
        ooxml::Limits {
            max_input_bytes: self.max_input_bytes,
            max_expanded_bytes: self.max_expanded_bytes,
            ..ooxml::Limits::default()
        }
    }
}
