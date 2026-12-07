//! Python binding for the audio family of `anyfiles`.

use std::io;
use std::path::PathBuf;

use anyfiles::audio::AudioFormat;
use anyfiles_audio::{AudioError, DurationMode, FormatDetails, PictureMode};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyString, PyTuple, PyType};

const OP_DETECT: u32 = 0;
const OP_DETECT_PREFIX_LEN: u32 = 1;
const OP_DETECT_FILE: u32 = 2;
const OP_FORMAT_SUPPORT: u32 = 3;
const OP_READ_AUDIO_INFO: u32 = 4;
const OP_READ_AUDIO_INFO_FILE: u32 = 5;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[cold]
#[inline(never)]
fn value_error(message: &str) -> PyErr {
    PyValueError::new_err(message.to_owned())
}

#[cold]
#[inline(never)]
fn to_py_err(py: Python<'_>, error: AudioError) -> PyErr {
    let message = error.to_string();
    let class_name = match &error {
        AudioError::UnsupportedFormat { .. } => Some("UnsupportedFormatError"),
        AudioError::Decode { .. } => Some("AudioDecodeError"),
        AudioError::Limit { .. } => Some("AudioLimitError"),
        _ => None,
    };
    let class = match class_name {
        Some(name) => match py
            .import("anyfiles_audio")
            .and_then(|module| module.getattr(name))
            .and_then(|obj| obj.cast_into::<PyType>().map_err(PyErr::from))
        {
            Ok(class) => class,
            Err(other) => return other,
        },
        None => py.get_type::<PyValueError>(),
    };
    let err = PyErr::from_type(class, message);
    match err
        .value(py)
        .setattr("format", error.format().map(AudioFormat::as_str))
    {
        Ok(()) => err,
        Err(other) => other,
    }
}

fn os_error_class(py: Python<'_>, kind: io::ErrorKind) -> Bound<'_, PyType> {
    use pyo3::exceptions as e;
    match kind {
        io::ErrorKind::BrokenPipe => py.get_type::<e::PyBrokenPipeError>(),
        io::ErrorKind::ConnectionRefused => py.get_type::<e::PyConnectionRefusedError>(),
        io::ErrorKind::ConnectionAborted => py.get_type::<e::PyConnectionAbortedError>(),
        io::ErrorKind::ConnectionReset => py.get_type::<e::PyConnectionResetError>(),
        io::ErrorKind::Interrupted => py.get_type::<e::PyInterruptedError>(),
        io::ErrorKind::NotFound => py.get_type::<e::PyFileNotFoundError>(),
        io::ErrorKind::PermissionDenied => py.get_type::<e::PyPermissionError>(),
        io::ErrorKind::AlreadyExists => py.get_type::<e::PyFileExistsError>(),
        io::ErrorKind::WouldBlock => py.get_type::<e::PyBlockingIOError>(),
        io::ErrorKind::TimedOut => py.get_type::<e::PyTimeoutError>(),
        io::ErrorKind::OutOfMemory => py.get_type::<e::PyMemoryError>(),
        io::ErrorKind::IsADirectory => py.get_type::<e::PyIsADirectoryError>(),
        io::ErrorKind::NotADirectory => py.get_type::<e::PyNotADirectoryError>(),
        _ => py.get_type::<e::PyOSError>(),
    }
}

#[cold]
#[inline(never)]
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = os_error_class(py, error.kind());
    let message = error.to_string();
    let build = || -> PyResult<Bound<'_, PyAny>> {
        let items: Vec<Py<PyAny>> = match error.raw_os_error() {
            Some(code) => {
                let suffix = format!(" (os error {code})");
                let strerror = message.strip_suffix(&suffix).unwrap_or(&message);
                if cfg!(windows) {
                    vec![
                        py.None(),
                        py_str(py, strerror)?,
                        path.clone().unbind(),
                        py_i32(py, code)?,
                    ]
                } else {
                    vec![
                        py_i32(py, code)?,
                        py_str(py, strerror)?,
                        path.clone().unbind(),
                    ]
                }
            }
            None => vec![py_str(py, &message)?, path.clone().unbind()],
        };
        let args = PyTuple::new(py, items)?;
        class.call1(&args)
    };
    match build() {
        Ok(value) => PyErr::from_value(value),
        Err(other) => other,
    }
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn py_tuple(py: Python<'_>, items: &[Py<PyAny>]) -> PyResult<Py<PyAny>> {
    Ok(PyTuple::new(py, items)?.into_any().unbind())
}

#[inline(never)]
fn py_str(py: Python<'_>, value: &str) -> PyResult<Py<PyAny>> {
    Ok(PyString::new(py, value).into_any().unbind())
}

#[inline(never)]
fn py_opt_str(py: Python<'_>, value: Option<&str>) -> PyResult<Py<PyAny>> {
    match value {
        Some(value) => py_str(py, value),
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn py_bool(py: Python<'_>, value: bool) -> Py<PyAny> {
    PyBool::new(py, value).to_owned().into_any().unbind()
}

#[inline(never)]
fn py_opt_bool(py: Python<'_>, value: Option<bool>) -> Py<PyAny> {
    match value {
        Some(value) => py_bool(py, value),
        None => py.None(),
    }
}

#[inline(never)]
fn py_i32(py: Python<'_>, value: i32) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

#[inline(never)]
fn py_u64(py: Python<'_>, value: u64) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

fn py_u32(py: Python<'_>, value: u32) -> PyResult<Py<PyAny>> {
    py_u64(py, u64::from(value))
}

#[inline(never)]
fn py_opt_u64(py: Python<'_>, value: Option<u64>) -> PyResult<Py<PyAny>> {
    match value {
        Some(value) => py_u64(py, value),
        None => Ok(py.None()),
    }
}

fn py_opt_u32(py: Python<'_>, value: Option<u32>) -> PyResult<Py<PyAny>> {
    py_opt_u64(py, value.map(u64::from))
}

#[inline(never)]
fn py_opt_f64(py: Python<'_>, value: Option<f64>) -> PyResult<Py<PyAny>> {
    match value {
        Some(value) => Ok(value.into_pyobject(py)?.into_any().unbind()),
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn py_bytes(py: Python<'_>, data: &[u8]) -> Py<PyAny> {
    PyBytes::new(py, data).into_any().unbind()
}

#[inline(never)]
fn py_strings(py: Python<'_>, values: &[String]) -> PyResult<Py<PyAny>> {
    let mut items = Vec::with_capacity(values.len());
    for value in values {
        items.push(py_str(py, value)?);
    }
    py_tuple(py, &items)
}

#[inline(never)]
fn arg<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyAny>> {
    args.get_item(index)
}

#[inline(never)]
fn arg_u64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u64> {
    arg(args, index)?.extract()
}

fn arg_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u32> {
    Ok(arg_u64(args, index)? as u32)
}

#[inline(never)]
fn arg_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<bool> {
    arg(args, index)?.extract()
}

#[inline(never)]
fn arg_bytes<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyBytes>> {
    Ok(arg(args, index)?.cast_into::<PyBytes>()?)
}

fn enum_at<T: Copy>(all: &[T], index: u32) -> PyResult<T> {
    all.get(index as usize)
        .copied()
        .ok_or_else(|| value_error("invalid option code"))
}

fn format_index(format: AudioFormat) -> u32 {
    AudioFormat::ALL
        .iter()
        .position(|&candidate| candidate == format)
        .unwrap_or(0) as u32
}

#[inline(never)]
fn detected_to_py(py: Python<'_>, format: Option<AudioFormat>) -> PyResult<Py<PyAny>> {
    match format {
        Some(format) => py_u32(py, format_index(format)),
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn read_info_options_from(val: &Bound<'_, PyAny>) -> PyResult<anyfiles_audio::ReadInfoOptions> {
    let mut options = anyfiles_audio::ReadInfoOptions::default();
    if val.is_none() {
        return Ok(options);
    }
    let tuple = val.cast::<PyTuple>()?;
    let formats_val = arg(tuple, 0)?;
    if !formats_val.is_none() {
        let formats_tuple = formats_val.cast::<PyTuple>()?;
        let mut out = Vec::with_capacity(formats_tuple.len());
        for item in formats_tuple.iter() {
            out.push(enum_at(AudioFormat::ALL, item.extract::<u64>()? as u32)?);
        }
        options.formats = Some(out);
    }
    options.tags = arg_bool(tuple, 1)?;
    options.pictures = enum_at(PictureMode::ALL, arg_u32(tuple, 2)?)?;
    options.duration = enum_at(DurationMode::ALL, arg_u32(tuple, 3)?)?;
    options.max_tag_bytes = arg_u64(tuple, 4)?;
    Ok(options)
}

#[inline(never)]
fn info_to_py(py: Python<'_>, info: anyfiles_audio::AudioInfo) -> PyResult<Py<PyAny>> {
    let common = info.common();
    let common_py = py_tuple(
        py,
        &[
            py_opt_str(py, common.title.as_deref())?,
            py_opt_str(py, common.artist.as_deref())?,
            py_opt_str(py, common.album.as_deref())?,
            py_opt_str(py, common.album_artist.as_deref())?,
            py_opt_u32(py, common.track_number)?,
            py_opt_u32(py, common.track_total)?,
            py_opt_u32(py, common.disc_number)?,
            py_opt_u32(py, common.disc_total)?,
            py_opt_str(py, common.date.as_deref())?,
            py_opt_u32(py, common.year)?,
            py_opt_str(py, common.genre.as_deref())?,
            py_opt_str(py, common.composer.as_deref())?,
            py_opt_str(py, common.comment.as_deref())?,
            py_opt_str(py, common.lyrics.as_deref())?,
            py_opt_bool(py, common.compilation),
            py_opt_f64(py, common.bpm)?,
            py_opt_str(py, common.isrc.as_deref())?,
            py_opt_str(py, common.copyright.as_deref())?,
            py_opt_str(py, common.publisher.as_deref())?,
            py_opt_str(py, common.encoder.as_deref())?,
        ],
    )?;

    let mut tag_pairs = Vec::with_capacity(info.tags.len());
    for (key, values) in &info.tags {
        tag_pairs.push(py_tuple(
            py,
            &[py_str(py, key.as_str())?, py_strings(py, values)?],
        )?);
    }
    let tags_py = py_tuple(py, &tag_pairs)?;

    let mut pictures = Vec::with_capacity(info.pictures.len());
    for picture in &info.pictures {
        let data = match &picture.data {
            Some(data) => py_bytes(py, data),
            None => py.None(),
        };
        pictures.push(py_tuple(
            py,
            &[
                py_str(py, picture.picture_type.as_str())?,
                py_str(py, &picture.mime_type)?,
                py_str(py, &picture.description)?,
                py_u64(py, picture.size)?,
                data,
            ],
        )?);
    }
    let pictures_py = py_tuple(py, &pictures)?;

    let mut blocks = Vec::with_capacity(info.tag_blocks.len());
    for block in &info.tag_blocks {
        let mut entries = Vec::with_capacity(block.entries.len());
        for entry in &block.entries {
            entries.push(py_tuple(
                py,
                &[py_str(py, &entry.key)?, py_strings(py, &entry.values)?],
            )?);
        }
        blocks.push(py_tuple(
            py,
            &[
                py_str(py, block.kind.as_str())?,
                py_opt_str(py, block.version.as_deref())?,
                py_tuple(py, &entries)?,
            ],
        )?);
    }
    let blocks_py = py_tuple(py, &blocks)?;

    let mut items = Vec::with_capacity(18);
    items.push(py_u32(py, format_index(info.format))?);
    items.push(py_opt_str(py, info.codec.map(|c| c.as_str()))?);
    items.push(py_opt_f64(py, info.duration)?);
    items.push(py_bool(py, info.duration_exact));
    items.push(py_opt_u64(py, info.sample_frames)?);
    items.push(py_opt_u32(py, info.sample_rate)?);
    items.push(py_opt_u32(py, info.channels.map(u32::from))?);
    items.push(py_opt_u32(py, info.bits_per_sample.map(u32::from))?);
    items.push(py_opt_u32(py, info.bitrate)?);
    items.push(common_py);
    items.push(tags_py);
    items.push(pictures_py);
    items.push(blocks_py);
    match info.details {
        Some(FormatDetails::Mp3(mp3)) => {
            items.push(py_str(py, mp3.mpeg_version.as_str())?);
            items.push(py_u32(py, u32::from(mp3.layer))?);
            items.push(py_str(py, mp3.channel_mode.as_str())?);
            items.push(py_opt_str(py, mp3.vbr_header.map(|h| h.as_str()))?);
            items.push(py_opt_str(py, mp3.encoder.as_deref())?);
        }
        Some(FormatDetails::Flac(flac)) => {
            items.push(py_opt_str(py, flac.md5.as_deref())?);
        }
        _ => {}
    }
    py_tuple(py, &items)
}

#[pyfunction]
fn invoke(py: Python<'_>, op: u32, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    match op {
        OP_DETECT => {
            let data = arg_bytes(args, 0)?;
            detected_to_py(py, anyfiles::audio::detect(data.as_bytes()))
        }
        OP_DETECT_PREFIX_LEN => {
            let data = arg_bytes(args, 0)?;
            py_u64(
                py,
                anyfiles::audio::detect_prefix_len(data.as_bytes()) as u64,
            )
        }
        OP_DETECT_FILE => {
            let path = arg(args, 0)?;
            let file: PathBuf = path.extract()?;
            let format = py
                .detach(|| anyfiles::audio::detect_file(&file))
                .map_err(|error| io_error(error, &path))?;
            detected_to_py(py, format)
        }
        OP_FORMAT_SUPPORT => {
            let mut out = String::new();
            for (index, &format) in AudioFormat::ALL.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                let item = anyfiles_audio::format_support(format);
                let flags = u8::from(item.read_info) | (u8::from(item.write_tags) << 1);
                out.push_str(format.as_str());
                out.push('\t');
                out.push_str(format.mime_type());
                out.push('\t');
                out.push(char::from(b'0' + flags));
            }
            py_str(py, &out)
        }
        OP_READ_AUDIO_INFO => {
            let data = arg_bytes(args, 0)?;
            let options = read_info_options_from(&arg(args, 1)?)?;
            let bytes = data.as_bytes();
            let info = py
                .detach(|| anyfiles_audio::read_info(bytes, &options))
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        OP_READ_AUDIO_INFO_FILE => {
            let path = arg(args, 0)?;
            let options = read_info_options_from(&arg(args, 1)?)?;
            let file: PathBuf = path.extract()?;
            let info = py
                .detach(|| anyfiles_audio::read_info_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        _ => Err(value_error("unknown operation")),
    }
}

#[pymodule(name = "_native")]
fn anyfiles_audio_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(invoke, m)?)?;
    Ok(())
}
