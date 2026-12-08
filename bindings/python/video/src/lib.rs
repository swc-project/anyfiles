//! Python binding for the video family of `anyfiles`.

mod convert;
mod record;
mod source;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyfiles::video::VideoFormat;
use anyfiles_malloc as _;
use anyfiles_video::{ForwardSource, ReadVideoInfoOptions, VideoSource};
use pyo3::create_exception;
use pyo3::exceptions::{PyBlockingIOError, PyTimeoutError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyFloat, PyInt, PyString, PyTuple};

use record::{DetectedFile, FormatSupport};
use source::{CallableSource, ForwardFile, SeekableSource};

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_video")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp4"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

impl From<VideoFormat> for DetectedFormat {
    fn from(format: VideoFormat) -> Self {
        Self {
            format: format.as_str(),
            mime_type: format.mime_type(),
        }
    }
}

#[pymethods]
impl DetectedFormat {
    fn __repr__(&self) -> String {
        format!(
            "DetectedFormat(format='{}', mime_type='{}')",
            self.format, self.mime_type
        )
    }
}

/// Identifies the video format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::video::detect(data).map(DetectedFormat::from)
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &[u8]) -> usize {
    anyfiles::video::detect_prefix_len(data)
}

/// Identifies the video format of the file at `path`. Reads only the leading
/// bytes that `detect_prefix_len` asks for.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::video::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFormat::from))
}

/// Identifies the video format of the seekable binary file object `f`. Reads
/// the bytes that `detect_prefix_len` asks for from the position of `f`, and
/// then seeks back to that position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let data = read_stream_prefix(
        f,
        anyfiles::video::detect_prefix_len,
        "read a prefix of detect_prefix_len(data) bytes and call detect",
    )?;
    Ok(anyfiles::video::detect(&data).map(DetectedFormat::from))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
}

pyo3::import_exception!(io, UnsupportedOperation);

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does. For example, a missing file gives `FileNotFoundError`, and
/// the `filename` of the exception is `path`.
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = PyErr::from(io::Error::from(error.kind())).get_type(py);
    let message = error.to_string();
    let result = match error.raw_os_error() {
        Some(code) => {
            let suffix = format!(" (os error {code})");
            let strerror = message.strip_suffix(&suffix).unwrap_or(&message);
            if cfg!(windows) {
                // Python finds `errno` from the Windows error code.
                class.call1((py.None(), strerror, path, code))
            } else {
                class.call1((code, strerror, path))
            }
        }
        None => class.call1((message, path)),
    };
    match result {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

/// Reads the leading bytes that `prefix_len` asks for from the binary file
/// object `f`, and seeks back to the position of `f` before the call.
/// `fallback` tells what to do when `f` is not seekable.
fn read_stream_prefix(
    f: &Bound<'_, PyAny>,
    prefix_len: impl Fn(&[u8]) -> usize,
    fallback: &str,
) -> PyResult<Vec<u8>> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(format!(
            "the file object is not seekable; {fallback}"
        )));
    }
    let position = f.call_method0("tell")?;
    let result = read_prefix(f, prefix_len);
    // Seek back also after an error of `read`.
    let seek = f.call_method1("seek", (position,));
    let data = result?;
    seek?;
    Ok(data)
}

fn read_prefix(f: &Bound<'_, PyAny>, prefix_len: impl Fn(&[u8]) -> usize) -> PyResult<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let len = prefix_len(&data);
        if data.len() >= len {
            return Ok(data);
        }
        while data.len() < len {
            let chunk = f.call_method1("read", (len - data.len(),))?;
            if chunk.is_none() {
                return Err(PyBlockingIOError::new_err(
                    "the file object is in non-blocking mode and has no data",
                ));
            }
            let chunk = chunk.cast_into::<PyBytes>()?;
            if chunk.as_bytes().is_empty() {
                return Ok(data);
            }
            data.extend_from_slice(chunk.as_bytes());
        }
    }
}

// ---------------------------------------------------------------------------
// Read info
// ---------------------------------------------------------------------------

create_exception!(
    anyfiles_video,
    VideoError,
    PyValueError,
    "The base class of the errors of this package."
);
create_exception!(
    anyfiles_video,
    UnsupportedFormatError,
    VideoError,
    "The format is unknown, cannot be read, or is not in `formats`."
);
create_exception!(
    anyfiles_video,
    VideoDecodeError,
    VideoError,
    "A container header is not valid."
);
create_exception!(
    anyfiles_video,
    VideoLimitError,
    VideoError,
    "A header is larger than `max_header_bytes`."
);

/// Makes a `DetectedFile` for a format that `anyfiles::detect` found.
fn detected_file(py: Python<'_>, format: anyfiles::Format) -> PyResult<Bound<'_, PyAny>> {
    let values = record::values::<DetectedFile>(
        py,
        record::items![py;
            "family" => format.family().as_str(),
            "format" => format.as_str(),
            "mime_type" => format.mime_type(),
        ],
    )?;
    Ok(Bound::new(py, DetectedFile::from_values(values)?)?.into_any())
}

/// Converts an error of the family crate to a Python exception.
fn to_py_err(py: Python<'_>, error: anyfiles_video::VideoError) -> PyErr {
    let message = error.to_string();
    let err = match &error {
        anyfiles_video::VideoError::UnsupportedFormat { .. } => {
            UnsupportedFormatError::new_err(message)
        }
        anyfiles_video::VideoError::Decode { .. } => VideoDecodeError::new_err(message),
        anyfiles_video::VideoError::Limit { .. } => VideoLimitError::new_err(message),
        _ => VideoError::new_err(message),
    };
    let value = err.value(py);
    let result = value
        .setattr("format", error.format().map(VideoFormat::as_str))
        .and_then(|()| {
            let detected = match error.detected() {
                Some(format) => detected_file(py, format)?,
                None => py.None().into_bound(py),
            };
            value.setattr("detected", detected)
        });
    match result {
        Ok(()) => err,
        Err(other) => other,
    }
}

/// Returns the bytes of an object that supports the buffer protocol. Copies
/// the data unless it is `bytes`.
fn bytes_of<'py>(data: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyBytes>> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return Ok(bytes.clone());
    }
    if data.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "expected a bytes-like object, not str",
        ));
    }
    let builtins = data.py().import("builtins")?;
    let view = builtins
        .getattr("memoryview")?
        .call1((data,))
        .map_err(|_| {
            PyTypeError::new_err(format!(
                "expected a bytes-like object, not {}",
                data.get_type()
                    .name()
                    .map_or_else(|_| "?".to_owned(), |n| n.to_string())
            ))
        })?;
    Ok(view.call_method0("tobytes")?.cast_into::<PyBytes>()?)
}

/// Returns the value of an optional keyword argument, or None when it is
/// missing or None.
fn given<'a, 'py>(value: Option<&'a Bound<'py, PyAny>>) -> Option<&'a Bound<'py, PyAny>> {
    value.filter(|value| !value.is_none())
}

fn parse_bool(option: &str, value: Option<&Bound<'_, PyAny>>, default: bool) -> PyResult<bool> {
    match given(value) {
        Some(value) => Ok(value
            .cast::<PyBool>()
            .map_err(|_| PyTypeError::new_err(format!("{option} must be a bool")))?
            .is_true()),
        None => Ok(default),
    }
}

/// Extracts a non-negative integer that fits in `u64`.
fn parse_int(option: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<u64>> {
    let Some(value) = given(value) else {
        return Ok(None);
    };
    if !value.is_instance_of::<PyInt>() || value.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!("{option} must be an int")));
    }
    value
        .extract()
        .map(Some)
        .map_err(|_| PyValueError::new_err(format!("{option} must be a non-negative integer")))
}

/// Extracts `formats`: a sequence of format names, or None.
fn parse_formats(names: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Vec<VideoFormat>>> {
    let Some(names) = given(names) else {
        return Ok(None);
    };
    let message = "formats must be a sequence of format names, for example ['mp4']";
    if names.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!("{message}, not a string")));
    }
    let names: Vec<String> = names.extract().map_err(|_| PyTypeError::new_err(message))?;
    names
        .iter()
        .map(|name| {
            VideoFormat::ALL
                .iter()
                .copied()
                .find(|format| format.as_str() == name)
                .ok_or_else(|| PyValueError::new_err(format!("unknown video format '{name}'")))
        })
        .collect::<PyResult<_>>()
        .map(Some)
}

/// The deadline of the `timeout` keyword argument.
struct Deadline {
    /// The interrupt function stopped the read.
    fired: Arc<AtomicBool>,
    seconds: f64,
}

/// The keyword arguments of the four read functions.
struct Options {
    options: ReadVideoInfoOptions,
    deadline: Option<Deadline>,
}

impl Options {
    #[allow(clippy::too_many_arguments)]
    fn parse(
        formats: Option<&Bound<'_, PyAny>>,
        tags: Option<&Bound<'_, PyAny>>,
        chapters: Option<&Bound<'_, PyAny>>,
        attachment_data: Option<&Bound<'_, PyAny>>,
        first_packets: Option<&Bound<'_, PyAny>>,
        probe_size: Option<&Bound<'_, PyAny>>,
        scan: Option<&Bound<'_, PyAny>>,
        max_header_bytes: Option<&Bound<'_, PyAny>>,
        timeout: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut options = ReadVideoInfoOptions {
            formats: parse_formats(formats)?,
            ..ReadVideoInfoOptions::default()
        };
        options.tags = parse_bool("tags", tags, options.tags)?;
        options.chapters = parse_bool("chapters", chapters, options.chapters)?;
        options.attachment_data =
            parse_bool("attachment_data", attachment_data, options.attachment_data)?;
        options.first_packets = parse_bool("first_packets", first_packets, options.first_packets)?;
        options.scan = parse_bool("scan", scan, options.scan)?;
        if let Some(value) = parse_int("probe_size", probe_size)? {
            options.probe_size = value;
        }
        if let Some(value) = parse_int("max_header_bytes", max_header_bytes)? {
            options.max_header_bytes = value;
        }
        let deadline = match given(timeout) {
            Some(timeout) => {
                if !(timeout.is_instance_of::<PyInt>() || timeout.is_instance_of::<PyFloat>())
                    || timeout.is_instance_of::<PyBool>()
                {
                    return Err(PyTypeError::new_err("timeout must be a number of seconds"));
                }
                let seconds: f64 = timeout.extract()?;
                if seconds.is_nan() || seconds < 0.0 {
                    return Err(PyValueError::new_err(
                        "timeout must be a non-negative number of seconds",
                    ));
                }
                // A timeout that does not fit in an `Instant` never fires.
                let end = Duration::try_from_secs_f64(seconds)
                    .ok()
                    .and_then(|duration| Instant::now().checked_add(duration));
                end.map(|end| {
                    let fired = Arc::new(AtomicBool::new(false));
                    let flag = Arc::clone(&fired);
                    options.interrupt = Some(Arc::new(move || {
                        let stop = Instant::now() >= end;
                        if stop {
                            flag.store(true, Ordering::Relaxed);
                        }
                        stop
                    }));
                    Deadline { fired, seconds }
                })
            }
            None => None,
        };
        Ok(Self { options, deadline })
    }

    /// Returns `TimeoutError` when the deadline stopped the read.
    fn timed_out(&self) -> Option<PyErr> {
        let deadline = self.deadline.as_ref()?;
        deadline.fired.load(Ordering::Relaxed).then(|| {
            PyTimeoutError::new_err(format!(
                "the read did not finish within the timeout of {} seconds",
                deadline.seconds
            ))
        })
    }

    /// Converts the result of a read function. `source_error` is the
    /// exception that a Python call of the source raised, `io_error`
    /// converts another I/O error.
    fn finish<'py>(
        &self,
        py: Python<'py>,
        result: io::Result<Result<anyfiles_video::VideoInfo, anyfiles_video::VideoError>>,
        source_error: Option<PyErr>,
        io_error: impl FnOnce(io::Error) -> PyErr,
    ) -> PyResult<Bound<'py, PyAny>> {
        if let Some(error) = source_error {
            return Err(error);
        }
        match result {
            Ok(Ok(info)) => convert::video_info(py, info),
            Ok(Err(error)) => Err(to_py_err(py, error)),
            Err(error) => Err(match self.timed_out() {
                Some(timeout) if error.kind() == io::ErrorKind::TimedOut => timeout,
                _ => io_error(error),
            }),
        }
    }
}

/// An I/O error of a source that is not a file: an `OSError` subclass.
fn plain_io_error(error: io::Error) -> PyErr {
    PyErr::from(error)
}

/// Reads the container metadata and the stream metadata of the video file
/// in `data`. Does not decode media data.
#[pyfunction]
#[pyo3(
    signature = (data, *, formats = None, tags = None, chapters = None, attachment_data = None, first_packets = None, probe_size = None, scan = None, max_header_bytes = None, timeout = None),
    text_signature = "(data, *, formats=None, tags=True, chapters=True, attachment_data=False, first_packets=True, probe_size=5000000, scan=False, max_header_bytes=268435456, timeout=None)"
)]
#[allow(clippy::too_many_arguments)]
fn read_video_info<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    formats: Option<&Bound<'py, PyAny>>,
    tags: Option<&Bound<'py, PyAny>>,
    chapters: Option<&Bound<'py, PyAny>>,
    attachment_data: Option<&Bound<'py, PyAny>>,
    first_packets: Option<&Bound<'py, PyAny>>,
    probe_size: Option<&Bound<'py, PyAny>>,
    scan: Option<&Bound<'py, PyAny>>,
    max_header_bytes: Option<&Bound<'py, PyAny>>,
    timeout: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let options = Options::parse(
        formats,
        tags,
        chapters,
        attachment_data,
        first_packets,
        probe_size,
        scan,
        max_header_bytes,
        timeout,
    )?;
    let data = bytes_of(data)?;
    let bytes = data.as_bytes();
    let result = py.detach(|| anyfiles_video::read_video_info(bytes, &options.options));
    options.finish(py, result, None, plain_io_error)
}

/// Reads the container metadata and the stream metadata of the video file
/// at `path`. Reads only the ranges that it needs.
#[pyfunction]
#[pyo3(
    signature = (path, *, formats = None, tags = None, chapters = None, attachment_data = None, first_packets = None, probe_size = None, scan = None, max_header_bytes = None, timeout = None),
    text_signature = "(path, *, formats=None, tags=True, chapters=True, attachment_data=False, first_packets=True, probe_size=5000000, scan=False, max_header_bytes=268435456, timeout=None)"
)]
#[allow(clippy::too_many_arguments)]
fn read_video_info_file<'py>(
    py: Python<'py>,
    path: &Bound<'py, PyAny>,
    formats: Option<&Bound<'py, PyAny>>,
    tags: Option<&Bound<'py, PyAny>>,
    chapters: Option<&Bound<'py, PyAny>>,
    attachment_data: Option<&Bound<'py, PyAny>>,
    first_packets: Option<&Bound<'py, PyAny>>,
    probe_size: Option<&Bound<'py, PyAny>>,
    scan: Option<&Bound<'py, PyAny>>,
    max_header_bytes: Option<&Bound<'py, PyAny>>,
    timeout: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let options = Options::parse(
        formats,
        tags,
        chapters,
        attachment_data,
        first_packets,
        probe_size,
        scan,
        max_header_bytes,
        timeout,
    )?;
    // `os.fsdecode` accepts str, bytes, and path-like objects, and raises
    // TypeError for other objects.
    let file: PathBuf = py
        .import("os")?
        .getattr("fsdecode")?
        .call1((path,))?
        .extract()?;
    let result = py.detach(|| anyfiles_video::read_video_info_file(&file, &options.options));
    options.finish(py, result, None, |error| io_error(error, path))
}

/// Reads from the current position of `f`. When `f` has `seek` and `tell`
/// and `seekable()` is not false, seeks to the ranges that it needs and
/// seeks back to the start position at the end. Otherwise reads forward. A
/// text file raises TypeError.
#[pyfunction]
#[pyo3(
    signature = (f, *, formats = None, tags = None, chapters = None, attachment_data = None, first_packets = None, probe_size = None, scan = None, max_header_bytes = None, timeout = None),
    text_signature = "(f, *, formats=None, tags=True, chapters=True, attachment_data=False, first_packets=True, probe_size=5000000, scan=False, max_header_bytes=268435456, timeout=None)"
)]
#[allow(clippy::too_many_arguments)]
fn read_video_info_stream<'py>(
    py: Python<'py>,
    f: &Bound<'py, PyAny>,
    formats: Option<&Bound<'py, PyAny>>,
    tags: Option<&Bound<'py, PyAny>>,
    chapters: Option<&Bound<'py, PyAny>>,
    attachment_data: Option<&Bound<'py, PyAny>>,
    first_packets: Option<&Bound<'py, PyAny>>,
    probe_size: Option<&Bound<'py, PyAny>>,
    scan: Option<&Bound<'py, PyAny>>,
    max_header_bytes: Option<&Bound<'py, PyAny>>,
    timeout: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    let options = Options::parse(
        formats,
        tags,
        chapters,
        attachment_data,
        first_packets,
        probe_size,
        scan,
        max_header_bytes,
        timeout,
    )?;
    let text_io = py.import("io")?.getattr("TextIOBase")?;
    if f.is_instance(&text_io)? {
        return Err(PyTypeError::new_err(
            "the file object must be opened in binary mode, not text mode",
        ));
    }
    if !f.hasattr("read")? {
        return Err(PyTypeError::new_err(format!(
            "expected a binary file object with a read method, not {}",
            f.get_type().name()?
        )));
    }
    if is_seekable(f)? {
        let mut source = SeekableSource::new(f)?;
        let result =
            py.detach(|| anyfiles_video::read_video_info_source(&mut source, &options.options));
        // Seek back also after an error.
        let rewind = source.rewind(py);
        let info = options.finish(py, result, source.error.take(), plain_io_error)?;
        rewind?;
        Ok(info)
    } else {
        let mut source = ForwardSource::new(ForwardFile::new(f.clone().unbind()));
        let result =
            py.detach(|| anyfiles_video::read_video_info_source(&mut source, &options.options));
        let error = source.into_inner().error;
        options.finish(py, result, error, plain_io_error)
    }
}

/// Returns `true` when `f` has `seek` and `tell` and `seekable()` is not
/// false.
fn is_seekable(f: &Bound<'_, PyAny>) -> PyResult<bool> {
    if !f.hasattr("seek")? || !f.hasattr("tell")? {
        return Ok(false);
    }
    if !f.hasattr("seekable")? {
        return Ok(true);
    }
    f.call_method0("seekable")?.is_truthy()
}

/// `read(offset, length)` returns the bytes at `offset` as any buffer
/// (bytes, bytearray, memoryview); more than `length` is allowed, fewer only
/// at the end. Called with the GIL held, from the calling thread, for aligned
/// blocks of at least `block_size` bytes.
///
/// See "Timeout" in Behavior for the `timeout` keyword of all four
/// functions.
#[pyfunction]
#[pyo3(
    signature = (read, *, size = None, block_size = None, formats = None, tags = None, chapters = None, attachment_data = None, first_packets = None, probe_size = None, scan = None, max_header_bytes = None, timeout = None),
    text_signature = "(read, *, size=None, block_size=262144, formats=None, tags=True, chapters=True, attachment_data=False, first_packets=True, probe_size=5000000, scan=False, max_header_bytes=268435456, timeout=None)"
)]
#[allow(clippy::too_many_arguments)]
fn read_video_info_source<'py>(
    py: Python<'py>,
    read: &Bound<'py, PyAny>,
    size: Option<&Bound<'py, PyAny>>,
    block_size: Option<&Bound<'py, PyAny>>,
    formats: Option<&Bound<'py, PyAny>>,
    tags: Option<&Bound<'py, PyAny>>,
    chapters: Option<&Bound<'py, PyAny>>,
    attachment_data: Option<&Bound<'py, PyAny>>,
    first_packets: Option<&Bound<'py, PyAny>>,
    probe_size: Option<&Bound<'py, PyAny>>,
    scan: Option<&Bound<'py, PyAny>>,
    max_header_bytes: Option<&Bound<'py, PyAny>>,
    timeout: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    if !read.is_callable() {
        return Err(PyTypeError::new_err(format!(
            "read must be a callable read(offset, length), not {}",
            read.get_type().name()?
        )));
    }
    let size = parse_int("size", size)?;
    let block_size = match parse_int("block_size", block_size)? {
        Some(0) => {
            return Err(PyValueError::new_err(
                "block_size must be a positive integer",
            ));
        }
        Some(value) => {
            usize::try_from(value).map_err(|_| PyValueError::new_err("block_size is too large"))?
        }
        None => anyfiles_video::DEFAULT_BLOCK_SIZE,
    };
    let options = Options::parse(
        formats,
        tags,
        chapters,
        attachment_data,
        first_packets,
        probe_size,
        scan,
        max_header_bytes,
        timeout,
    )?;
    let mut source = CallableSource::new(read.clone().unbind(), size, block_size);
    let result = py.detach(|| {
        anyfiles_video::read_video_info_source(
            &mut source as &mut dyn VideoSource,
            &options.options,
        )
    });
    options.finish(py, result, source.error.take(), plain_io_error)
}

#[pymodule(name = "_native")]
fn anyfiles_video_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<DetectedFormat>()?;
    record::add_classes(m)?;
    m.add("VideoError", py.get_type::<VideoError>())?;
    m.add(
        "UnsupportedFormatError",
        py.get_type::<UnsupportedFormatError>(),
    )?;
    m.add("VideoDecodeError", py.get_type::<VideoDecodeError>())?;
    m.add("VideoLimitError", py.get_type::<VideoLimitError>())?;
    // Class defaults, so that the attributes exist on an exception that code
    // creates itself, for example in a test.
    py.get_type::<VideoError>().setattr("format", py.None())?;
    py.get_type::<UnsupportedFormatError>()
        .setattr("detected", py.None())?;
    let support = VideoFormat::ALL
        .iter()
        .map(|&format| {
            let support = anyfiles_video::format_support(format);
            let values = record::values::<FormatSupport>(
                py,
                record::items![py;
                    "format" => format.as_str(),
                    "mime_type" => support.mime_type,
                    "long_name" => support.long_name,
                    "read_info" => support.read_info,
                ],
            )?;
            Bound::new(py, FormatSupport::from_values(values)?)
        })
        .collect::<PyResult<Vec<_>>>()?;
    m.add("FORMAT_SUPPORT", PyTuple::new(py, support)?)?;
    m.add(
        "DEFAULT_MAX_HEADER_BYTES",
        anyfiles_video::DEFAULT_MAX_HEADER_BYTES,
    )?;
    m.add("DEFAULT_PROBE_SIZE", anyfiles_video::DEFAULT_PROBE_SIZE)?;
    m.add_function(wrap_pyfunction!(read_video_info, m)?)?;
    m.add_function(wrap_pyfunction!(read_video_info_file, m)?)?;
    m.add_function(wrap_pyfunction!(read_video_info_stream, m)?)?;
    m.add_function(wrap_pyfunction!(read_video_info_source, m)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}
