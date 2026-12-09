//! Random-access inputs: the bytes of a file in memory or a file on disk.
//!
//! The file variants of the detection and probe functions read only the byte
//! ranges that they need through [`ByteSource`].

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// The largest prefix that a `detect_prefix_len` function of a family module
/// returns: 16 MiB.
pub const MAX_PREFIX_LEN: usize = 16 << 20;

/// An input that can be read at any offset.
pub trait ByteSource {
    /// The length of the input in bytes.
    fn len(&self) -> u64;

    /// Returns `true` when the input has no bytes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads up to `buf.len()` bytes at `offset`. Returns the number of bytes
    /// read. A return value of 0 for a non-empty `buf` means that `offset` is
    /// at or after the end of the input.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;
}

impl ByteSource for &[u8] {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let Some(rest) = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.get(offset..))
        else {
            return Ok(0);
        };
        let n = rest.len().min(buf.len());
        let (Some(dst), Some(src)) = (buf.get_mut(..n), rest.get(..n)) else {
            return Ok(0);
        };
        dst.copy_from_slice(src);
        Ok(n)
    }
}

/// A file on disk. The length is read once, when the source is made.
#[derive(Debug)]
pub struct FileSource {
    file: File,
    len: u64,
}

impl FileSource {
    /// Opens the file at `path` for reading.
    ///
    /// Returns an error of the kind [`io::ErrorKind::IsADirectory`] when
    /// `path` is a directory.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::new(File::open(path)?)
    }

    /// Makes a source from an open file.
    ///
    /// Returns an error of the kind [`io::ErrorKind::IsADirectory`] when
    /// `file` is a directory.
    pub fn new(file: File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        if metadata.is_dir() {
            return Err(is_a_directory());
        }
        Ok(Self {
            file,
            len: metadata.len(),
        })
    }
}

/// The error of a read from a directory. Linux and macOS let `File::open`
/// open a directory, and the first read fails with `EISDIR`. Give that error
/// before the read, because the length of a directory is not 0.
fn is_a_directory() -> io::Error {
    // EISDIR is 21 on Linux, macOS, and the BSDs.
    if cfg!(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )) {
        io::Error::from_raw_os_error(21)
    } else {
        io::Error::new(io::ErrorKind::IsADirectory, "is a directory")
    }
}

impl ByteSource for FileSource {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read(buf)
    }
}

/// A source that counts the bytes that it reads from another source.
///
/// Tests use it to check that a function reads only the ranges that it needs.
#[derive(Debug)]
pub struct CountingSource<S> {
    inner: S,
    bytes_read: u64,
    end: u64,
}

impl<S: ByteSource> CountingSource<S> {
    /// Wraps `inner`.
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            bytes_read: 0,
            end: 0,
        }
    }

    /// The total number of bytes that the reads returned.
    pub fn bytes_read(&self) -> u64 {
        self.bytes_read
    }

    /// The end offset of the last byte that a read returned. A function that
    /// reads only a prefix of the input reads no byte at or after this offset.
    pub fn end(&self) -> u64 {
        self.end
    }
}

impl<S: ByteSource> ByteSource for CountingSource<S> {
    fn len(&self) -> u64 {
        self.inner.len()
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read_at(offset, buf)?;
        self.bytes_read += n as u64;
        if n > 0 {
            self.end = self.end.max(offset + n as u64);
        }
        Ok(n)
    }
}

/// Extends `data` with the next bytes of `source` until `data` has `len`
/// bytes or the input ends. `data` holds the bytes of `source` from offset 0.
///
/// Returns `true` when `data` has at least `len` bytes.
pub fn read_to<S: ByteSource + ?Sized>(
    source: &mut S,
    data: &mut Vec<u8>,
    len: usize,
) -> io::Result<bool> {
    if data.len() >= len {
        return Ok(true);
    }
    let available = usize::try_from(source.len()).unwrap_or(usize::MAX);
    let target = len.min(available);
    let mut filled = data.len();
    data.resize(target.max(filled), 0);
    while filled < target {
        // `data` has at least `target` bytes, so the range is always valid.
        let Some(buf) = data.get_mut(filled..target) else {
            break;
        };
        match source.read_at(filled as u64, buf) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                data.truncate(filled);
                return Err(error);
            }
        }
    }
    data.truncate(filled);
    Ok(filled >= len)
}

/// Reads the leading bytes of `source` that `prefix_len` asks for.
///
/// `prefix_len` gets the bytes read so far and returns the number of leading
/// bytes that are needed. The function reads more bytes and calls
/// `prefix_len` again until the bytes are enough, the input ends, or the
/// prefix has [`MAX_PREFIX_LEN`] bytes.
pub fn read_prefix<S: ByteSource + ?Sized>(
    source: &mut S,
    prefix_len: impl Fn(&[u8]) -> usize,
) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let len = prefix_len(&data).min(MAX_PREFIX_LEN);
        if data.len() >= len || !read_to(source, &mut data, len)? {
            return Ok(data);
        }
    }
}

/// Returns the POSIX name of the error code of `error`, for example `ENOENT`,
/// or `None` when the kind of the error has no such name.
///
/// The Node.js bindings use this name as the `code` of an I/O error, as the
/// Node.js `fs` module does.
pub fn errno_name(error: &io::Error) -> Option<&'static str> {
    use io::ErrorKind::*;

    Some(match error.kind() {
        NotFound => "ENOENT",
        // EPERM is 1 on every Unix system.
        PermissionDenied if cfg!(unix) && error.raw_os_error() == Some(1) => "EPERM",
        PermissionDenied => "EACCES",
        IsADirectory => "EISDIR",
        NotADirectory => "ENOTDIR",
        AlreadyExists => "EEXIST",
        InvalidFilename => "ENAMETOOLONG",
        ResourceBusy => "EBUSY",
        StorageFull => "ENOSPC",
        ReadOnlyFilesystem => "EROFS",
        StaleNetworkFileHandle => "ESTALE",
        FileTooLarge => "EFBIG",
        NotSeekable => "ESPIPE",
        Interrupted => "EINTR",
        WouldBlock => "EAGAIN",
        TimedOut => "ETIMEDOUT",
        OutOfMemory => "ENOMEM",
        // A loop of symbolic links. `ErrorKind::FilesystemLoop` is not
        // stable, so compare the error code.
        #[cfg(any(unix, target_os = "wasi"))]
        _ if error.raw_os_error() == Some(libc::ELOOP) => "ELOOP",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_slices() {
        let mut source: &[u8] = b"abcdef";
        let mut buf = [0u8; 4];
        assert_eq!(source.len(), 6);
        assert_eq!(source.read_at(4, &mut buf).unwrap(), 2);
        assert_eq!(&buf[..2], b"ef");
        assert_eq!(source.read_at(6, &mut buf).unwrap(), 0);
        assert_eq!(source.read_at(u64::MAX, &mut buf).unwrap(), 0);
    }

    #[test]
    fn reads_prefix_that_grows() {
        let input: &[u8] = &[3, 1, 2, 3, 4, 5, 6, 7];
        let mut source = CountingSource::new(input);
        // The first byte tells the number of bytes after it.
        let data = read_prefix(&mut source, |data| {
            data.first().map_or(1, |&n| 1 + usize::from(n))
        })
        .unwrap();
        assert_eq!(data, [3, 1, 2, 3]);
        assert_eq!(source.bytes_read(), 4);
        assert_eq!(source.end(), 4);
    }

    #[test]
    fn stops_at_end_of_input() {
        let input: &[u8] = &[200, 1, 2];
        let mut source = CountingSource::new(input);
        let data = read_prefix(&mut source, |data| {
            data.first().map_or(1, |&n| 1 + usize::from(n))
        })
        .unwrap();
        assert_eq!(data, [200, 1, 2]);
        assert_eq!(source.bytes_read(), 3);
    }

    #[test]
    fn caps_prefix() {
        let input = vec![0u8; MAX_PREFIX_LEN + 10];
        let mut source = input.as_slice();
        let data = read_prefix(&mut source, |_| usize::MAX).unwrap();
        assert_eq!(data.len(), MAX_PREFIX_LEN);
    }

    #[test]
    fn reports_directories() {
        let error = FileSource::open(std::env::temp_dir()).unwrap_err();
        // Windows cannot open a directory as a file.
        if cfg!(unix) {
            assert_eq!(error.kind(), io::ErrorKind::IsADirectory);
            assert_eq!(errno_name(&error), Some("EISDIR"));
        }
    }

    #[test]
    fn names_missing_files() {
        let error = FileSource::open("/this/path/does/not/exist").unwrap_err();
        assert_eq!(errno_name(&error), Some("ENOENT"));
    }

    #[cfg(unix)]
    #[test]
    fn names_symbolic_link_loops() {
        let dir = std::env::temp_dir().join(format!("anyfiles-eloop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("loop");
        let _ = std::fs::remove_file(&path);
        std::os::unix::fs::symlink(&path, &path).unwrap();
        let error = FileSource::open(&path).unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(errno_name(&error), Some("ELOOP"));
    }
}
