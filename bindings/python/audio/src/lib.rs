//! Python binding for the audio family of `anyfiles`.

use std::io;
use std::path::PathBuf;
use std::sync::OnceLock;

use anyfiles::audio::AudioFormat;
use anyfiles_audio::{AudioError, DurationMode, FormatDetails, PictureMode, TagMap};
use anyfiles_malloc as _;
use pyo3::create_exception;
use pyo3::exceptions::{PyBlockingIOError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyDict, PyInt, PyList, PyString, PyTuple};

create_exception!(
    anyfiles_audio,
    UnsupportedFormatError,
    PyValueError,
    "The format is unknown, has no implementation of the operation, or is not allowed."
);
create_exception!(
    anyfiles_audio,
    AudioDecodeError,
    PyValueError,
    "The data is not a valid file of its format."
);
create_exception!(
    anyfiles_audio,
    AudioLimitError,
    PyValueError,
    "A tag or a picture is larger than `max_tag_bytes` allows."
);

/// Converts an error of the family crate to a Python exception.
fn to_py_err(py: Python<'_>, error: AudioError) -> PyErr {
    let message = error.to_string();
    let err = match &error {
        AudioError::UnsupportedFormat { .. } => UnsupportedFormatError::new_err(message),
        AudioError::Decode { .. } => AudioDecodeError::new_err(message),
        AudioError::Limit { .. } => AudioLimitError::new_err(message),
        _ => PyValueError::new_err(message),
    };
    match err
        .value(py)
        .setattr("format", error.format().map(AudioFormat::as_str))
    {
        Ok(()) => err,
        Err(other) => other,
    }
}

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_audio")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp3"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

impl From<AudioFormat> for DetectedFormat {
    fn from(format: AudioFormat) -> Self {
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

/// Identifies the audio format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let bytes = anyfiles_pyo3::bytes_of(data)?;
    Ok(anyfiles::audio::detect(bytes.as_bytes()).map(DetectedFormat::from))
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &Bound<'_, PyAny>) -> PyResult<usize> {
    let bytes = anyfiles_pyo3::bytes_of(data)?;
    Ok(anyfiles::audio::detect_prefix_len(bytes.as_bytes()))
}

/// Identifies the audio format of the file at `path`. Reads only the leading
/// bytes that `detect_prefix_len` asks for.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::audio::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFormat::from))
}

/// Identifies the audio format of the seekable binary file object `f`. Reads
/// the bytes that `detect_prefix_len` asks for from the position of `f`, and
/// then seeks back to that position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let format = with_restored_position(
        f,
        "read a prefix of detect_prefix_len(data) bytes and call detect",
        |f| {
            let start: u64 = f.call_method0("tell")?.extract()?;
            let data = read_prefix(f, anyfiles::audio::detect_prefix_len)?;
            match anyfiles::audio::id3v2_tag_len(&data) {
                // The prefix ends inside a tag that is larger than the prefix
                // limit. The stream is after the tag.
                Some(tag_len) if data.len() < tag_len => {
                    f.call_method1("seek", (start.saturating_add(tag_len as u64),))?;
                    let rest = read_prefix(f, |_| anyfiles::audio::DETECT_PREFIX_LEN)?;
                    Ok(anyfiles::audio::detect_after_id3v2(&rest))
                }
                _ => Ok(anyfiles::audio::detect(&data)),
            }
        },
    )?;
    Ok(format.map(DetectedFormat::from))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    AudioFormat::ALL
        .iter()
        .copied()
        .map(AudioFormat::as_str)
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

/// Calls `body` with the binary file object `f`, and seeks back to the
/// position of `f` before the call.
fn with_restored_position<T>(
    f: &Bound<'_, PyAny>,
    fallback: &str,
    body: impl FnOnce(&Bound<'_, PyAny>) -> PyResult<T>,
) -> PyResult<T> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(format!(
            "the file object is not seekable; {fallback}"
        )));
    }
    let position = f.call_method0("tell")?;
    let result = body(f);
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

fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// The operations that are available for a format.
#[pyclass(frozen, eq, get_all, module = "anyfiles_audio")]
#[derive(PartialEq, Eq)]
struct FormatSupport {
    /// The format.
    format: &'static str,
    /// The MIME type of the format.
    mime_type: &'static str,
    /// `read_audio_info` can read files of the format.
    read_info: bool,
    /// The tags of files of the format can be written. False for every
    /// format today.
    write_tags: bool,
}

#[pymethods]
impl FormatSupport {
    fn __repr__(&self) -> String {
        format!(
            "FormatSupport(format='{}', read_info={}, write_tags={})",
            self.format,
            py_bool(self.read_info),
            py_bool(self.write_tags)
        )
    }
}

/// The first value of each common tag. A tag that the file does not have is
/// None.
#[pyclass(frozen, get_all, module = "anyfiles_audio")]
struct CommonTags {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    track_number: Option<u32>,
    track_total: Option<u32>,
    disc_number: Option<u32>,
    disc_total: Option<u32>,
    /// The release date, as the file stores it, for example "2024" or
    /// "2024-05-01".
    date: Option<String>,
    /// The first four digits of `date`.
    year: Option<u32>,
    genre: Option<String>,
    composer: Option<String>,
    comment: Option<String>,
    lyrics: Option<String>,
    compilation: Option<bool>,
    bpm: Option<f64>,
    isrc: Option<String>,
    copyright: Option<String>,
    publisher: Option<String>,
    encoder: Option<String>,
}

#[pymethods]
impl CommonTags {
    fn __repr__(&self) -> String {
        let text = |value: &Option<String>| match value {
            Some(value) => format!("{value:?}"),
            None => "None".to_owned(),
        };
        format!(
            "CommonTags(title={}, artist={}, album={})",
            text(&self.title),
            text(&self.artist),
            text(&self.album)
        )
    }
}

impl From<anyfiles_audio::CommonTags> for CommonTags {
    fn from(tags: anyfiles_audio::CommonTags) -> Self {
        Self {
            title: tags.title,
            artist: tags.artist,
            album: tags.album,
            album_artist: tags.album_artist,
            track_number: tags.track_number,
            track_total: tags.track_total,
            disc_number: tags.disc_number,
            disc_total: tags.disc_total,
            date: tags.date,
            year: tags.year,
            genre: tags.genre,
            composer: tags.composer,
            comment: tags.comment,
            lyrics: tags.lyrics,
            compilation: tags.compilation,
            bpm: tags.bpm,
            isrc: tags.isrc,
            copyright: tags.copyright,
            publisher: tags.publisher,
            encoder: tags.encoder,
        }
    }
}

/// A picture in a tag, for example the front cover.
#[pyclass(frozen, get_all, module = "anyfiles_audio")]
struct Picture {
    /// The type of the picture, for example "front-cover".
    picture_type: &'static str,
    /// The MIME type. When the tag does not give it, the detected MIME type
    /// or "".
    mime_type: String,
    /// The description of the picture. Often empty.
    description: String,
    /// The size of the picture data in bytes.
    size: u64,
    /// Data for the selected index or all pictures in data mode without an index.
    data: Option<Py<PyBytes>>,
}

#[pymethods]
impl Picture {
    fn __repr__(&self) -> String {
        format!(
            "Picture(picture_type='{}', mime_type='{}', size={})",
            self.picture_type, self.mime_type, self.size
        )
    }
}

/// A text entry of a tag block, with the key that the format uses, for
/// example "TIT2" or "©nam".
#[pyclass(frozen, get_all, module = "anyfiles_audio")]
struct TagEntry {
    key: String,
    values: Vec<String>,
}

#[pymethods]
impl TagEntry {
    fn __repr__(&self) -> String {
        format!("TagEntry(key={:?}, values={:?})", self.key, self.values)
    }
}

/// A tag block of the file, with its text entries in the order of the file.
#[pyclass(frozen, get_all, module = "anyfiles_audio")]
struct TagBlock {
    /// The kind of the block, for example "id3v2".
    kind: &'static str,
    /// The version of the tag format, for example "2.4" for ID3v2.4.
    version: Option<String>,
    entries: Vec<Py<TagEntry>>,
}

#[pymethods]
impl TagBlock {
    fn __repr__(&self) -> String {
        format!(
            "TagBlock(kind='{}', entries={})",
            self.kind,
            self.entries.len()
        )
    }
}

/// The properties of the audio stream and the tags of an audio file.
///
/// The object keeps the tags, the pictures, and the tag blocks as Rust data,
/// and makes their Python objects at the first access. Most callers read
/// only some of them, and the Python objects take time to make with the GIL.
#[pyclass(frozen, subclass, module = "anyfiles_audio")]
struct AudioInfo {
    /// The format of the file.
    #[pyo3(get)]
    format: &'static str,
    /// The MIME type of the format.
    #[pyo3(get)]
    mime_type: &'static str,
    /// The codec of the audio stream, for example "aac".
    #[pyo3(get)]
    codec: Option<&'static str>,
    /// The duration in seconds.
    #[pyo3(get)]
    duration: Option<f64>,
    /// True when the file stores the duration. False when it is an estimate
    /// from the bitrate.
    #[pyo3(get)]
    duration_exact: bool,
    /// The number of samples in each channel. None when `duration_exact` is
    /// False, and for a chained Ogg file whose streams have different sample
    /// rates.
    #[pyo3(get)]
    sample_frames: Option<u64>,
    /// The sample rate in Hz.
    #[pyo3(get)]
    sample_rate: Option<u32>,
    /// The number of channels.
    #[pyo3(get)]
    channels: Option<u16>,
    /// The number of bits of each sample, for a lossless codec.
    #[pyo3(get)]
    bits_per_sample: Option<u16>,
    /// The average bitrate in bits per second.
    #[pyo3(get)]
    bitrate: Option<u32>,
    tags: TagMap,
    pictures: Vec<anyfiles_audio::Picture>,
    tag_blocks: Vec<anyfiles_audio::TagBlock>,
    common_object: OnceLock<Py<CommonTags>>,
    picture_objects: OnceLock<Vec<Py<Picture>>>,
    tag_block_objects: OnceLock<Vec<Py<TagBlock>>>,
}

/// Returns the value of `cell`, and makes it with `make` at the first call.
fn cached<T>(cell: &OnceLock<T>, make: impl FnOnce() -> PyResult<T>) -> PyResult<&T> {
    if let Some(value) = cell.get() {
        return Ok(value);
    }
    let value = make()?;
    Ok(cell.get_or_init(|| value))
}

#[pymethods]
impl AudioInfo {
    /// The normalized tags of every tag block: each key that the file has,
    /// with all of its values in the order of the file. Each access returns
    /// a new dict.
    #[getter]
    fn tags<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        for (key, values) in &self.tags {
            dict.set_item(key.as_str(), values)?;
        }
        Ok(dict)
    }

    /// The first value of each common tag.
    #[getter]
    fn common(&self, py: Python<'_>) -> PyResult<Py<CommonTags>> {
        let common = cached(&self.common_object, || {
            Py::new(
                py,
                CommonTags::from(anyfiles_audio::CommonTags::from_tags(&self.tags)),
            )
        })?;
        Ok(common.clone_ref(py))
    }

    /// The pictures of every tag block, in the order of the file. Each
    /// access returns a new list of the same objects.
    #[getter]
    fn pictures<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let pictures = cached(&self.picture_objects, || {
            self.pictures
                .iter()
                .map(|picture| {
                    Py::new(
                        py,
                        Picture {
                            picture_type: picture.picture_type.as_str(),
                            mime_type: picture.mime_type.clone(),
                            description: picture.description.clone(),
                            size: picture.size,
                            data: picture
                                .data
                                .as_ref()
                                .map(|data| PyBytes::new(py, data).unbind()),
                        },
                    )
                })
                .collect()
        })?;
        PyList::new(py, pictures)
    }

    /// The tag blocks, in the order of the file. Each access returns a new
    /// list of the same objects.
    #[getter]
    fn tag_blocks<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let blocks = cached(&self.tag_block_objects, || {
            self.tag_blocks
                .iter()
                .map(|block| {
                    let entries = block
                        .entries
                        .iter()
                        .map(|entry| {
                            Py::new(
                                py,
                                TagEntry {
                                    key: entry.key.clone(),
                                    values: entry.values.clone(),
                                },
                            )
                        })
                        .collect::<PyResult<_>>()?;
                    Py::new(
                        py,
                        TagBlock {
                            kind: block.kind.as_str(),
                            version: block.version.clone(),
                            entries,
                        },
                    )
                })
                .collect()
        })?;
        PyList::new(py, blocks)
    }

    fn __repr__(&self) -> String {
        format!(
            "AudioInfo(format='{}', codec={}, duration={})",
            self.format,
            self.codec.map_or("None".to_owned(), |c| format!("'{c}'")),
            self.duration
                .map_or("None".to_owned(), |d| format!("{d:?}"))
        )
    }
}

/// The info of an MP3 file.
#[pyclass(frozen, extends = AudioInfo, get_all, module = "anyfiles_audio")]
struct Mp3Info {
    /// The MPEG version: "1", "2", or "2.5".
    mpeg_version: &'static str,
    /// The layer: 1, 2, or 3.
    layer: u8,
    /// The channel mode: "stereo", "joint-stereo", "dual-channel", or
    /// "mono".
    channel_mode: &'static str,
    /// The header in the first frame that stores the number of frames:
    /// "xing", "info", "vbri", or None.
    vbr_header: Option<&'static str>,
    /// The encoder in the LAME tag, for example "LAME3.100".
    encoder: Option<String>,
}

/// The info of a FLAC file.
#[pyclass(frozen, extends = AudioInfo, get_all, module = "anyfiles_audio")]
struct FlacInfo {
    /// The MD5 hash of the decoded audio in hexadecimal, or None when the
    /// encoder did not compute it.
    md5: Option<String>,
}

fn info_to_py(py: Python<'_>, info: anyfiles_audio::AudioInfo) -> PyResult<Py<PyAny>> {
    let base = AudioInfo {
        format: info.format.as_str(),
        mime_type: info.format.mime_type(),
        codec: info.codec.map(|codec| codec.as_str()),
        duration: info.duration,
        duration_exact: info.duration_exact,
        sample_frames: info.sample_frames,
        sample_rate: info.sample_rate,
        channels: info.channels,
        bits_per_sample: info.bits_per_sample,
        bitrate: info.bitrate,
        tags: info.tags,
        pictures: info.pictures,
        tag_blocks: info.tag_blocks,
        common_object: OnceLock::new(),
        picture_objects: OnceLock::new(),
        tag_block_objects: OnceLock::new(),
    };
    match info.details {
        Some(FormatDetails::Mp3(mp3)) => {
            let initializer = PyClassInitializer::from(base).add_subclass(Mp3Info {
                mpeg_version: mp3.mpeg_version.as_str(),
                layer: mp3.layer,
                channel_mode: mp3.channel_mode.as_str(),
                vbr_header: mp3.vbr_header.map(|header| header.as_str()),
                encoder: mp3.encoder,
            });
            Ok(Py::new(py, initializer)?.into_any())
        }
        Some(FormatDetails::Flac(flac)) => {
            let initializer =
                PyClassInitializer::from(base).add_subclass(FlacInfo { md5: flac.md5 });
            Ok(Py::new(py, initializer)?.into_any())
        }
        _ => Ok(Py::new(py, base)?.into_any()),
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

/// Lists the names of the values for an error message, for example
/// `'none', 'info', or 'data'`.
fn one_of<T: Copy>(all: &[T], as_str: fn(T) -> &'static str) -> String {
    let names: Vec<String> = all
        .iter()
        .map(|value| format!("'{}'", as_str(*value)))
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    }
}

fn parse_name<T: Copy>(
    option: &str,
    value: &str,
    all: &[T],
    as_str: fn(T) -> &'static str,
) -> PyResult<T> {
    all.iter()
        .copied()
        .find(|candidate| as_str(*candidate) == value)
        .ok_or_else(|| {
            PyValueError::new_err(format!(
                "{option} must be {}, not '{value}'",
                one_of(all, as_str)
            ))
        })
}

/// Extracts `formats`: a sequence of format names, or None.
fn parse_formats(names: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Vec<AudioFormat>>> {
    let Some(names) = names.filter(|names| !names.is_none()) else {
        return Ok(None);
    };
    let message = "formats must be a sequence of format names, for example ['mp3']";
    if names.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!("{message}, not a string")));
    }
    let names: Vec<String> = names.extract().map_err(|_| PyTypeError::new_err(message))?;
    names
        .iter()
        .map(|name| {
            AudioFormat::ALL
                .iter()
                .copied()
                .find(|format| format.as_str() == name)
                .ok_or_else(|| PyValueError::new_err(format!("unknown audio format '{name}'")))
        })
        .collect::<PyResult<_>>()
        .map(Some)
}

/// Makes the options of `read_info` from the keyword arguments.
fn read_info_options<'py>(
    formats: Option<&Bound<'py, PyAny>>,
    tags: Option<&Bound<'py, PyAny>>,
    picture_index: Option<&Bound<'py, PyAny>>,
    pictures: Option<&Bound<'py, PyAny>>,
    duration: Option<&Bound<'py, PyAny>>,
    max_tag_bytes: Option<&Bound<'py, PyAny>>,
) -> PyResult<anyfiles_audio::ReadInfoOptions> {
    let mut options = anyfiles_audio::ReadInfoOptions::default();
    options.formats = parse_formats(formats)?;
    let given = |value: Option<&Bound<'py, PyAny>>| value.filter(|v| !v.is_none()).cloned();
    if let Some(tags) = given(tags) {
        options.tags = tags
            .cast::<PyBool>()
            .map_err(|_| PyTypeError::new_err("tags must be a bool"))?
            .is_true();
    }
    let name = |option: &str, value: &Bound<'_, PyAny>| -> PyResult<String> {
        value
            .extract()
            .map_err(|_| PyTypeError::new_err(format!("{option} must be a string")))
    };
    if let Some(pictures) = given(pictures) {
        options.pictures = parse_name(
            "pictures",
            &name("pictures", &pictures)?,
            PictureMode::ALL,
            PictureMode::as_str,
        )?;
    }
    if let Some(index) = given(picture_index) {
        if !index.is_instance_of::<PyInt>() || index.is_instance_of::<PyBool>() {
            return Err(PyTypeError::new_err("picture_index must be an int"));
        }
        options.picture_index = Some(index.extract().map_err(|_| {
            PyValueError::new_err("picture_index must be a non-negative 32-bit integer")
        })?);
    }
    if let Some(duration) = given(duration) {
        options.duration = parse_name(
            "duration",
            &name("duration", &duration)?,
            DurationMode::ALL,
            DurationMode::as_str,
        )?;
    }
    if let Some(max) = given(max_tag_bytes) {
        if !max.is_instance_of::<PyInt>() || max.is_instance_of::<PyBool>() {
            return Err(PyTypeError::new_err("max_tag_bytes must be an int"));
        }
        options.max_tag_bytes = max
            .extract()
            .map_err(|_| PyValueError::new_err("max_tag_bytes must be a non-negative integer"))?;
    }
    Ok(options)
}

/// Reads the properties of the audio stream and the tags of an audio file.
/// Detects the format with `detect`. Does not decode the audio. When `detect`
/// finds no format, also reads an MP3 file with other data between the ID3v2
/// tag and the first frame, and an MPEG-4 file with another brand, for
/// example `isom`, that has a sound track and no video track.
///
/// A tag that is not valid does not make the function fail: the result keeps
/// the entries before the problem. A stream header that is not valid raises
/// `AudioDecodeError`.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(
    signature = (data, *, formats = None, tags = None, picture_index = None, pictures = None, duration = None, max_tag_bytes = None),
    text_signature = "(data, *, formats=None, tags=True, picture_index=None, pictures='info', duration='fast', max_tag_bytes=67108864)"
)]
fn read_audio_info(
    py: Python<'_>,
    data: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
    tags: Option<&Bound<'_, PyAny>>,
    picture_index: Option<&Bound<'_, PyAny>>,
    pictures: Option<&Bound<'_, PyAny>>,
    duration: Option<&Bound<'_, PyAny>>,
    max_tag_bytes: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let options = read_info_options(
        formats,
        tags,
        picture_index,
        pictures,
        duration,
        max_tag_bytes,
    )?;
    let data = bytes_of(data)?;
    let bytes = data.as_bytes();
    let info = py
        .detach(|| anyfiles_audio::read_info(bytes, &options))
        .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

/// Reads the properties of the audio stream and the tags of the audio file
/// at `path`. Reads only the byte ranges that it needs: the headers, the
/// tags, and for Ogg files the last page.
#[pyfunction]
#[allow(clippy::too_many_arguments)]
#[pyo3(
    signature = (path, *, formats = None, tags = None, picture_index = None, pictures = None, duration = None, max_tag_bytes = None),
    text_signature = "(path, *, formats=None, tags=True, picture_index=None, pictures='info', duration='fast', max_tag_bytes=67108864)"
)]
fn read_audio_info_file(
    py: Python<'_>,
    path: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
    tags: Option<&Bound<'_, PyAny>>,
    picture_index: Option<&Bound<'_, PyAny>>,
    pictures: Option<&Bound<'_, PyAny>>,
    duration: Option<&Bound<'_, PyAny>>,
    max_tag_bytes: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let options = read_info_options(
        formats,
        tags,
        picture_index,
        pictures,
        duration,
        max_tag_bytes,
    )?;
    let file: PathBuf = path.extract()?;
    let info = py
        .detach(|| anyfiles_audio::read_info_file(&file, &options))
        .map_err(|error| io_error(error, path))?
        .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

#[pymodule(name = "_native")]
fn anyfiles_audio_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<DetectedFormat>()?;
    m.add_class::<FormatSupport>()?;
    m.add_class::<CommonTags>()?;
    m.add_class::<Picture>()?;
    m.add_class::<TagEntry>()?;
    m.add_class::<TagBlock>()?;
    m.add_class::<AudioInfo>()?;
    m.add_class::<Mp3Info>()?;
    m.add_class::<FlacInfo>()?;
    m.add(
        "UnsupportedFormatError",
        py.get_type::<UnsupportedFormatError>(),
    )?;
    m.add("AudioDecodeError", py.get_type::<AudioDecodeError>())?;
    m.add("AudioLimitError", py.get_type::<AudioLimitError>())?;
    // Class defaults, so that the attribute exists on an exception that code
    // creates itself, for example in a test.
    for error_type in [
        py.get_type::<UnsupportedFormatError>(),
        py.get_type::<AudioDecodeError>(),
        py.get_type::<AudioLimitError>(),
    ] {
        error_type.setattr("format", py.None())?;
    }
    let support = AudioFormat::ALL
        .iter()
        .map(|&format| {
            let support = anyfiles_audio::format_support(format);
            Py::new(
                py,
                FormatSupport {
                    format: format.as_str(),
                    mime_type: format.mime_type(),
                    read_info: support.read_info,
                    write_tags: support.write_tags,
                },
            )
        })
        .collect::<PyResult<Vec<_>>>()?;
    m.add("FORMAT_SUPPORT", PyTuple::new(py, support)?)?;
    m.add(
        "DEFAULT_MAX_TAG_BYTES",
        anyfiles_audio::DEFAULT_MAX_TAG_BYTES,
    )?;
    m.add_function(wrap_pyfunction!(read_audio_info, m)?)?;
    m.add_function(wrap_pyfunction!(read_audio_info_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}
