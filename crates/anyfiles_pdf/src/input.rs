//! Reading a PDF file from a path with a size budget.
//!
//! The bindings read the file of a path into memory before they parse it.
//! The budget keeps a source that has no end, for example `/dev/zero`, or a
//! file that grows while it is read, from filling the memory of the process:
//! the read stops with an ordinary I/O error.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// The largest size of a PDF file that is read from a path: 1 GiB. A
/// longer file fails with [`io::ErrorKind::FileTooLarge`] (`EFBIG`). A
/// source in memory has no such limit.
pub const MAX_FILE_SIZE: u64 = 1 << 30;

/// Reads the file at `path` completely, and closes it, as [`std::fs::read`]
/// does, but fails with [`io::ErrorKind::FileTooLarge`] when the file has
/// more than [`MAX_FILE_SIZE`] bytes.
///
/// # Errors
/// Returns the I/O error of the file system, or the error for a file over
/// the limit.
pub fn read_file(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    read_source(file, length)
}

/// Reads `source` to its end, and fails with [`io::ErrorKind::FileTooLarge`]
/// when it gives more than [`MAX_FILE_SIZE`] bytes. `length` is the length
/// that the file system reports. It is a hint for the allocation, and a
/// length over the limit fails before anything is read. A pipe has no
/// length, and a file can grow, so the read stops at the limit as well.
///
/// # Errors
/// Returns the I/O error of the source, or the error for a source over the
/// limit.
pub fn read_source(source: impl Read, length: u64) -> io::Result<Vec<u8>> {
    read_limited(source, length, MAX_FILE_SIZE)
}

fn read_limited(source: impl Read, length: u64, limit: u64) -> io::Result<Vec<u8>> {
    if length > limit {
        return Err(too_large());
    }
    let mut data = Vec::new();
    // The length is a hint: the allocation can fail, and the read goes on.
    let _ = data.try_reserve_exact(usize::try_from(length).unwrap_or(0));
    // One byte more than the limit shows that the source is over the limit.
    source
        .take(limit.saturating_add(1))
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(too_large());
    }
    Ok(data)
}

fn too_large() -> io::Error {
    // EFBIG is 27 on every Unix system. With the error code, Python gives
    // the error its `errno`, and Node.js its `code`.
    #[cfg(unix)]
    return io::Error::from_raw_os_error(27);
    #[cfg(not(unix))]
    io::Error::new(io::ErrorKind::FileTooLarge, "File too large")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_source_within_the_limit() {
        let data = read_limited(&b"%PDF-1.7"[..], 8, 8).unwrap();
        assert_eq!(data, b"%PDF-1.7");
        // The length is only a hint.
        assert_eq!(read_limited(&b"%PDF"[..], 0, 8).unwrap(), b"%PDF");
        assert_eq!(
            read_limited(&b"%PDF"[..], 1 << 40, u64::MAX).unwrap(),
            b"%PDF"
        );
        assert!(read_source(&b""[..], 0).unwrap().is_empty());
    }

    #[test]
    fn stops_a_source_over_the_limit() {
        // A source that has no end stops at the limit, with an ordinary
        // error, after it has read only one byte more than the limit.
        let error = read_limited(io::repeat(0), 0, 4096).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        let error = read_limited(&[0u8; 9][..], 0, 8).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        // A length over the limit fails before any read.
        struct Never;
        impl Read for Never {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("the source must not be read");
            }
        }
        let error = read_limited(Never, 9, 8).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn reads_a_file_and_reports_a_missing_one() {
        let path = std::env::temp_dir().join(format!("anyfiles-pdf-input-{}", std::process::id()));
        std::fs::write(&path, b"%PDF-1.7").unwrap();
        assert_eq!(read_file(&path).unwrap(), b"%PDF-1.7");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            read_file(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
