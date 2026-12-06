//! The error type of the page functions.

use std::fmt;

/// The kind of an [`Error`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The data is not a PDF file that the parser can read.
    Parse,
    /// The file is encrypted, and the password does not open it.
    Password,
    /// The file uses a feature that the functions do not support, for
    /// example an unknown security handler.
    Unsupported,
    /// A page index is not in the document.
    PageIndex {
        /// The page index as the caller gave it, not normalized. From
        /// [`parse_page_ranges`](crate::parse_page_ranges), the index that
        /// the text gives (`"r20"` gives -20).
        page: i64,
        /// The number of pages of the document.
        page_count: usize,
    },
    /// An argument has a value that is not valid.
    InvalidArgument,
}

/// An error of the page functions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    message: String,
    input: Option<usize>,
}

impl Error {
    /// Makes an error of the kind [`ErrorKind::Parse`].
    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Parse, message)
    }

    /// Makes an error of the kind [`ErrorKind::Password`].
    pub fn password() -> Self {
        Self::new(
            ErrorKind::Password,
            "the password does not open the encrypted PDF file",
        )
    }

    /// Makes an error of the kind [`ErrorKind::Unsupported`].
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unsupported, message)
    }

    /// Makes an error of the kind [`ErrorKind::PageIndex`].
    pub fn page_index(page: i64, page_count: usize) -> Self {
        let message = format!(
            "the page index {page} is not in a document with {page_count} {}",
            if page_count == 1 { "page" } else { "pages" }
        );
        Self::new(ErrorKind::PageIndex { page, page_count }, message)
    }

    /// Makes an error of the kind [`ErrorKind::InvalidArgument`].
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidArgument, message)
    }

    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            input: None,
        }
    }

    /// Sets the index of the input of `merge_pdfs` that caused the error.
    /// Keeps an index that is already set.
    #[must_use]
    pub fn with_input(mut self, input: usize) -> Self {
        self.input.get_or_insert(input);
        self
    }

    /// Returns the kind of the error.
    pub fn kind(&self) -> &ErrorKind {
        &self.kind
    }

    /// Returns the message of the error, without the code.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the index of the input of `merge_pdfs` that caused the error.
    pub fn input(&self) -> Option<usize> {
        self.input
    }

    /// Returns the stable error code that the Node.js binding uses, for
    /// example `"ERR_PDF_PARSE"`.
    pub fn code(&self) -> &'static str {
        match self.kind {
            ErrorKind::Parse => "ERR_PDF_PARSE",
            ErrorKind::Password => "ERR_PDF_PASSWORD",
            ErrorKind::Unsupported => "ERR_PDF_UNSUPPORTED",
            ErrorKind::PageIndex { .. } => "ERR_PDF_PAGE_INDEX",
            ErrorKind::InvalidArgument => "ERR_INVALID_ARG_VALUE",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// The result type of the page functions.
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_first_input() {
        let error = Error::password().with_input(2).with_input(5);
        assert_eq!(error.input(), Some(2));
        assert_eq!(error.code(), "ERR_PDF_PASSWORD");
    }

    #[test]
    fn describes_page_index_errors() {
        let error = Error::page_index(-20, 15);
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: -20,
                page_count: 15
            }
        );
        assert_eq!(
            error.to_string(),
            "the page index -20 is not in a document with 15 pages"
        );
    }
}
