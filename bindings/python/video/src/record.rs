//! The frozen result classes and their shared methods: `to_dict()`, `==`,
//! `repr()`, `copy`, and `pickle`.
//!
//! Each class keeps the Python values of its attributes in a tuple, in the
//! order of its `FIELDS`. A subclass keeps only the attributes that it adds;
//! the base class keeps the others. The shared methods work on the list of
//! the attributes of the object (see [`State`]), so they are the same for
//! every class.

use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple, PyType};

/// Removes the `r#` prefix of a raw identifier, for example `r#type`.
const fn unraw(name: &'static str) -> &'static str {
    match name.as_bytes() {
        [b'r', b'#', rest @ ..] => match std::str::from_utf8(rest) {
            Ok(name) => name,
            Err(_) => name,
        },
        _ => name,
    }
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The position of `name` in `names`. Fails the build for an unknown name.
const fn position(names: &[&str], name: &str) -> usize {
    let mut i = 0;
    while i < names.len() {
        if same(names[i], name) {
            return i;
        }
        i += 1;
    }
    panic!("unknown field");
}

/// Returns the attribute at `index` of `values`. A dict is copied, so that
/// each access returns a new dict and the object stays unchanged.
fn field<'py>(values: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyAny>> {
    let value = values.get_item(index)?;
    match value.cast::<PyDict>() {
        Ok(dict) => Ok(dict.copy()?.into_any()),
        Err(_) => Ok(value),
    }
}

/// A result class.
pub(crate) trait Record {
    /// The name of the class.
    const CLASS: &'static str;
    /// The names of the attributes that the class adds, in order.
    const FIELDS: &'static [&'static str];
    /// The values of the attributes that the class adds.
    fn values(&self) -> &Py<PyTuple>;
}

/// Defines a result class. Each field becomes a read-only property. Every
/// class gets the shared methods; on a subclass they override the methods
/// of the base class with the same code.
macro_rules! record {
    (
        $(#[$meta:meta])*
        struct $name:ident [$($args:tt)*] {
            $( $(#[$fmeta:meta])* $field:ident ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[pyclass(frozen, module = "anyfiles_video", $($args)*)]
        pub(crate) struct $name {
            values: Py<PyTuple>,
        }

        impl Record for $name {
            const CLASS: &'static str = stringify!($name);
            const FIELDS: &'static [&'static str] = &[$(unraw(stringify!($field))),*];
            fn values(&self) -> &Py<PyTuple> {
                &self.values
            }
        }

        impl $name {
            /// Makes the class value from the values of its fields.
            #[allow(dead_code)]
            pub(crate) fn from_values(values: Bound<'_, PyTuple>) -> PyResult<Self> {
                check_len(<Self as Record>::CLASS, values.len(), <Self as Record>::FIELDS.len())?;
                Ok(Self { values: values.unbind() })
            }
        }

        #[pymethods]
        impl $name {
            $(
                $(#[$fmeta])*
                #[getter]
                fn $field<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                    const INDEX: usize = position(
                        <$name as Record>::FIELDS,
                        unraw(stringify!($field)),
                    );
                    field(self.values.bind(py), INDEX)
                }
            )*

            /// Returns the attributes as a dict with the shape of the JSON
            /// of the Node.js package, with snake_case keys.
            fn to_dict<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyDict>> {
                to_dict(slf.as_any())
            }

            fn __eq__(slf: &Bound<'_, Self>, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
                equal(slf.as_any(), other)
            }

            fn __repr__(slf: &Bound<'_, Self>) -> PyResult<String> {
                repr(slf.as_any())
            }

            fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
                reduce(slf.as_any())
            }

            fn __copy__<'py>(slf: &Bound<'py, Self>) -> Bound<'py, Self> {
                // The object cannot change, so a copy is the object itself.
                slf.clone()
            }

            fn __deepcopy__<'py>(slf: &Bound<'py, Self>, _memo: &Bound<'py, PyAny>) -> Bound<'py, Self> {
                slf.clone()
            }
        }
    };
}

fn check_len(class: &str, len: usize, expected: usize) -> PyResult<()> {
    if len == expected {
        Ok(())
    } else {
        Err(PyValueError::new_err(format!(
            "{class} has {expected} attributes, not {len}"
        )))
    }
}

/// Makes the values tuple of a class from `(name, value)` pairs. The names
/// must be the `FIELDS` of the class, in order.
pub(crate) fn values<'py, T: Record>(
    py: Python<'py>,
    items: Vec<(&'static str, Bound<'py, PyAny>)>,
) -> PyResult<Bound<'py, PyTuple>> {
    let names = items.iter().map(|(name, _)| *name);
    if !names.eq(T::FIELDS.iter().copied()) {
        return Err(PyRuntimeError::new_err(format!(
            "internal error: the attributes of {} are not in order",
            T::CLASS
        )));
    }
    PyTuple::new(py, items.into_iter().map(|(_, value)| value))
}

/// Makes a list of `(name, value)` pairs, converting each value to Python.
macro_rules! items {
    ($py:expr; $($name:literal => $value:expr),* $(,)?) => {
        vec![$(($name, pyo3::IntoPyObjectExt::into_bound_py_any($value, $py)?)),*]
    };
}
pub(crate) use items;

record! {
    /// What `anyfiles.detect` found for a file that this package cannot
    /// read.
    struct DetectedFile [] {
        /// The family of the format, for example `"image"`.
        family,
        /// The identifier of the format in its family, for example `"png"`.
        format,
        /// The most common MIME type of the format.
        mime_type,
    }
}

record! {
    /// What the read functions can do with a format.
    struct FormatSupport [] {
        /// The format.
        format,
        /// The MIME type of the format.
        mime_type,
        /// The FFmpeg long name, for example "QuickTime / MOV".
        long_name,
        /// `read_video_info` can read files of the format.
        read_info,
    }
}

record! {
    /// The flags of a stream, with the meaning of the FFmpeg disposition
    /// flags.
    struct Disposition [] {
        default, dub, original, comment, lyrics, karaoke, forced,
        hearing_impaired, visual_impaired, clean_effects,
        /// The stream is a cover image: an MP4 `covr` image or a Matroska
        /// image attachment.
        attached_picture,
        timed_thumbnails, captions, descriptions, metadata, dependent,
        still_image, non_diegetic,
        /// The stream has several layers, for example MV-HEVC spatial video.
        multilayer,
    }
}

record! {
    /// A file attached to the container.
    struct Attachment [] {
        file_name, mime_type, description, size,
        /// The data when `attachment_data` is True. Otherwise None.
        data,
    }
}

record! {
    /// The mastering display color volume (SMPTE ST 2086).
    struct MasteringDisplay [] {
        /// CIE 1931 xy chromaticity of the red primary.
        red, green, blue, white_point,
        /// Luminance in cd/m².
        min_luminance, max_luminance,
    }
}

record! {
    /// The content light level (CTA-861.3).
    struct ContentLightLevel [] {
        /// MaxCLL in cd/m².
        max_cll,
        /// MaxFALL in cd/m².
        max_fall,
    }
}

record! {
    /// The Dolby Vision configuration record.
    struct DolbyVisionConfig [] {
        profile, level, rpu_present, el_present, bl_present,
        bl_signal_compatibility_id,
    }
}

record! {
    /// Stereo 3D, with the names that ffprobe prints.
    struct Stereo3d [] {
        r#type,
        /// The right view comes first.
        inverted,
        view, primary_eye,
        /// Apple spatial video (`vexu`): the camera baseline in
        /// micrometers. None when absent.
        baseline,
        horizontal_disparity_adjustment, horizontal_field_of_view,
    }
}

record! {
    /// Spherical (360°) video, with the names that ffprobe prints.
    struct Spherical [] {
        projection,
        /// Degrees.
        yaw, pitch, roll,
        /// Tiled equirectangular bounds (left, top, right, bottom), or None.
        bounds,
        /// Cubemap padding in pixels, or None.
        padding,
    }
}

record! {
    /// The base class of the stream classes. Same fields as Node.js
    /// StreamBase.
    struct Stream [subclass] {
        /// The index of the stream. Equal to the FFmpeg stream index.
        index,
        /// The MP4 track ID, the Matroska track number, the MPEG-TS PID, or
        /// the MPEG-PS stream ID.
        id,
        kind,
        /// The FFmpeg codec name, for example "h264", "pcm_s16le", or
        /// "mov_text".
        codec,
        /// The FFmpeg long name of the codec.
        codec_long_name,
        /// The sample-entry type, the FourCC, or the Matroska CodecID.
        codec_tag,
        /// The RFC 6381 codec string in the form of the W3C WebCodecs codec
        /// registry, for example "avc1.64001f".
        codec_string,
        /// The profile with the FFmpeg name, for example "High".
        profile,
        /// The level as text, for example "4.1".
        level,
        /// The level as the integer of ffprobe `level`.
        level_idc,
        /// The time base of the timestamps, for example 1/90000.
        time_base,
        /// The time of the first sample in seconds, after the edit list.
        start_time,
        /// `start_time` in `time_base` units (ffprobe `start_pts`).
        start_pts,
        /// The duration in seconds.
        duration,
        /// `duration` in `time_base` units (ffprobe `duration_ts`).
        duration_ts,
        /// The average bitrate in bits per second.
        bitrate,
        /// The number of frames (video) or packets (other kinds).
        frame_count,
        /// The size of the stream data in bytes.
        size,
        /// The ISO 639-2 language code as FFmpeg reports it, for example
        /// "eng" or "und".
        language,
        /// The language as a normalized BCP 47 tag, for example "en".
        language_tag,
        /// The Matroska track name or the MP4 user-data name.
        title,
        disposition,
        /// The stream is encrypted.
        encrypted,
        /// The attachment data, for an attached picture or an attachment
        /// stream.
        attachment,
        /// A new dict at each access.
        tags,
    }
}

record! {
    /// A video stream.
    struct VideoStream [extends = Stream] {
        /// The coded width after the cropping that the codec signals.
        width, height,
        /// The size that a player shows.
        display_width, display_height,
        sample_aspect_ratio, display_aspect_ratio,
        /// Degrees clockwise to turn the coded picture so that it is
        /// upright.
        rotation,
        /// The display matrix also mirrors the picture horizontally.
        mirrored,
        /// The average frame rate (ffprobe `avg_frame_rate`) as a float.
        frame_rate,
        /// The average frame rate as a Fraction.
        frame_rate_rational,
        /// The base frame rate (ffprobe `r_frame_rate`).
        base_frame_rate,
        /// The frame rate of `av_guess_frame_rate`.
        guessed_frame_rate,
        /// CFR or VFR with the rules of MediaInfo. None when unknown.
        variable_frame_rate,
        bit_depth, chroma_subsampling,
        /// The FFmpeg pixel format, for example "yuv420p".
        pixel_format,
        color_primaries, color_transfer, color_space, color_range,
        /// Every HDR format of the stream. Empty for SDR.
        hdr_formats,
        mastering_display, content_light_level, dolby_vision,
        /// "main" or "high" for HEVC, VVC, and AV1.
        tier,
        has_b_frames, interlaced,
        /// The FFmpeg field order.
        field_order,
        /// The video has an alpha channel.
        has_alpha,
        /// The video carries closed captions (A/53).
        closed_captions,
        stereo3d, spherical,
    }
}

record! {
    /// An audio stream.
    struct AudioStream [extends = Stream] {
        sample_rate, channels,
        /// The FFmpeg channel layout name, for example "stereo".
        channel_layout,
        /// The bits of each stored sample for PCM and lossless codecs.
        bits_per_sample,
    }
}

record! {
    /// A subtitle stream.
    struct SubtitleStream [extends = Stream] {}
}

record! {
    /// A data stream.
    struct DataStream [extends = Stream] {}
}

record! {
    /// An attachment stream.
    struct AttachmentStream [extends = Stream] {}
}

record! {
    /// A chapter.
    struct Chapter [] {
        /// The chapter ID in the container (Matroska ChapterUID, or the
        /// position for MP4).
        id, start, end, title,
        /// A new dict at each access.
        tags,
    }
}

record! {
    /// A geographic location.
    struct Location [] {
        latitude, longitude, altitude,
    }
}

record! {
    /// The info of a video file. The class of AVI, FLV, MPEG-TS, and
    /// MPEG-PS files, and the base class of `Mp4Info` and `MatroskaInfo`.
    struct VideoInfo [subclass] {
        format,
        /// The FFmpeg long name of the format.
        format_long_name,
        /// The MIME type.
        mime_type,
        /// The `codecs` parameter: the `codec_string` of each stream that
        /// has one, joined with ",".
        codecs,
        /// The size of the input in bytes.
        size,
        /// The input ends before the end that the container declares.
        truncated,
        /// The duration in seconds (ffprobe `format.duration`).
        duration,
        /// The container stores the duration, or `scan` measured it.
        duration_exact,
        start_time,
        /// The overall bitrate: size × 8 / duration.
        bitrate,
        /// Every stream, in FFmpeg stream order.
        streams,
        /// The default video stream, or the first video stream that is not
        /// an attached picture.
        video,
        /// The default audio stream, or the first audio stream.
        audio,
        /// A new dict at each access.
        tags,
        /// A timezone-aware datetime in UTC.
        creation_time,
        modification_time,
        location,
        /// The start timecode, "HH:MM:SS:FF" or "HH:MM:SS;FF" for drop
        /// frame.
        timecode,
        chapters,
    }
}

record! {
    /// The info of an MP4, M4A, MOV, or 3GP file.
    struct Mp4Info [extends = VideoInfo] {
        /// The major brand with its padding, for example "qt  ".
        major_brand,
        minor_version, compatible_brands,
        /// The `moov` box comes before the first `mdat` box.
        fast_start,
        /// The `moov` box has an `mvex` box.
        fragmented,
        /// For a fragmented MP4: whether the fragment values cover every
        /// fragment. True for a file that is not fragmented.
        all_fragments_read,
        /// The time scale of the `mvhd` box.
        timescale,
    }
}

record! {
    /// The info of a Matroska or WebM file.
    struct MatroskaInfo [extends = VideoInfo] {
        doc_type, doc_type_version, muxing_app, writing_app,
    }
}

/// The attributes of a result object: one part for a class, two parts for a
/// subclass (the base class first).
pub(crate) struct State<'py> {
    class: &'static str,
    parts: Vec<(&'static [&'static str], Bound<'py, PyTuple>)>,
}

impl<'py> State<'py> {
    fn items(&self) -> impl Iterator<Item = PyResult<(&'static str, Bound<'py, PyAny>)>> + '_ {
        self.parts.iter().flat_map(|(names, values)| {
            names
                .iter()
                .enumerate()
                .map(|(index, name)| Ok((*name, values.get_item(index)?)))
        })
    }
}

fn part<'py, T: Record>(
    py: Python<'py>,
    value: &T,
) -> (&'static [&'static str], Bound<'py, PyTuple>) {
    (T::FIELDS, value.values().bind(py).clone())
}

/// Returns the attributes of `obj` when it is a result object.
fn state<'py>(obj: &Bound<'py, PyAny>) -> Option<State<'py>> {
    let py = obj.py();
    macro_rules! plain {
        ($($class:ty),*) => {
            $(
                if let Ok(value) = obj.cast::<$class>() {
                    return Some(State {
                        class: <$class as Record>::CLASS,
                        parts: vec![part(py, value.get())],
                    });
                }
            )*
        };
    }
    macro_rules! sub {
        ($($class:ty),*) => {
            $(
                if let Ok(value) = obj.cast::<$class>() {
                    return Some(State {
                        class: <$class as Record>::CLASS,
                        parts: vec![
                            part(py, value.as_super().get()),
                            part(py, value.get()),
                        ],
                    });
                }
            )*
        };
    }
    sub!(
        VideoStream,
        AudioStream,
        SubtitleStream,
        DataStream,
        AttachmentStream,
        Mp4Info,
        MatroskaInfo
    );
    plain!(
        VideoInfo,
        Disposition,
        Attachment,
        MasteringDisplay,
        ContentLightLevel,
        DolbyVisionConfig,
        Stereo3d,
        Spherical,
        Chapter,
        Location,
        FormatSupport,
        DetectedFile
    );
    None
}

fn state_of<'py>(obj: &Bound<'py, PyAny>) -> PyResult<State<'py>> {
    state(obj).ok_or_else(|| PyTypeError::new_err("not a result object of anyfiles_video"))
}

static FRACTION: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static DATETIME: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static TIMEDELTA: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static EPOCH: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static RESTORE: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

/// Makes a `fractions.Fraction`.
pub(crate) fn fraction<'py>(
    py: Python<'py>,
    numerator: i64,
    denominator: i64,
) -> PyResult<Bound<'py, PyAny>> {
    FRACTION
        .import(py, "fractions", "Fraction")?
        .call1((numerator, denominator))
}

/// Makes a timezone-aware `datetime` in UTC from milliseconds since the
/// Unix epoch. Returns None when the time is outside the range of
/// `datetime` (years 1 to 9999).
pub(crate) fn datetime(py: Python<'_>, millis: i64) -> PyResult<Bound<'_, PyAny>> {
    let epoch = EPOCH.get_or_try_init(py, || -> PyResult<_> {
        let datetime = py.import("datetime")?;
        let utc = datetime.getattr("timezone")?.getattr("utc")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("tzinfo", utc)?;
        Ok(datetime
            .getattr("datetime")?
            .call((1970, 1, 1), Some(&kwargs))?
            .unbind())
    })?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("milliseconds", millis)?;
    let delta = TIMEDELTA
        .import(py, "datetime", "timedelta")?
        .call((), Some(&kwargs));
    match delta.and_then(|delta| epoch.bind(py).add(delta)) {
        Ok(value) => Ok(value),
        Err(error) if error.is_instance_of::<pyo3::exceptions::PyOverflowError>(py) => {
            Ok(py.None().into_bound(py))
        }
        Err(error) => Err(error),
    }
}

/// Converts an attribute value to the value of `to_dict()`.
fn plain<'py>(value: Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
    let py = value.py();
    if value.is_none()
        || value.is_instance_of::<PyBool>()
        || value.is_instance_of::<PyInt>()
        || value.is_instance_of::<PyFloat>()
        || value.is_instance_of::<PyString>()
        || value.is_instance_of::<PyBytes>()
    {
        return Ok(value);
    }
    if let Ok(tuple) = value.cast::<PyTuple>() {
        let items = tuple.iter().map(plain).collect::<PyResult<Vec<_>>>()?;
        return Ok(PyList::new(py, items)?.into_any());
    }
    if let Ok(dict) = value.cast::<PyDict>() {
        return Ok(dict.copy()?.into_any());
    }
    if value.is_instance(FRACTION.import(py, "fractions", "Fraction")?)? {
        let dict = PyDict::new(py);
        dict.set_item("numerator", value.getattr("numerator")?)?;
        dict.set_item("denominator", value.getattr("denominator")?)?;
        return Ok(dict.into_any());
    }
    if value.is_instance(DATETIME.import(py, "datetime", "datetime")?)? {
        return iso_time(&value).map(Bound::into_any);
    }
    if state(&value).is_some() {
        return to_dict(&value).map(Bound::into_any);
    }
    Ok(value)
}

/// Formats a UTC datetime as Node.js `Date.prototype.toISOString` does, for
/// example "2024-05-01T12:34:56.789Z".
fn iso_time<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyString>> {
    let py = value.py();
    let kwargs = PyDict::new(py);
    kwargs.set_item("timespec", "milliseconds")?;
    let text: String = value
        .call_method("isoformat", (), Some(&kwargs))?
        .extract()?;
    let text = text.strip_suffix("+00:00").unwrap_or(&text);
    Ok(PyString::new(py, &format!("{text}Z")))
}

pub(crate) fn to_dict<'py>(obj: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyDict>> {
    let state = state_of(obj)?;
    let dict = PyDict::new(obj.py());
    for item in state.items() {
        let (name, value) = item?;
        dict.set_item(name, plain(value)?)?;
    }
    Ok(dict)
}

fn equal(obj: &Bound<'_, PyAny>, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    let py = obj.py();
    if !obj.get_type().is(other.get_type()) {
        return Ok(py.NotImplemented());
    }
    let (Some(a), Some(b)) = (state(obj), state(other)) else {
        return Ok(py.NotImplemented());
    };
    for ((_, a), (_, b)) in a.parts.iter().zip(&b.parts) {
        if !a.eq(b)? {
            return Ok(false.into_pyobject(py)?.to_owned().into_any().unbind());
        }
    }
    Ok(true.into_pyobject(py)?.to_owned().into_any().unbind())
}

fn repr(obj: &Bound<'_, PyAny>) -> PyResult<String> {
    let state = state_of(obj)?;
    let mut text = format!("{}(", state.class);
    for (position, item) in state.items().enumerate() {
        let (name, value) = item?;
        if position > 0 {
            text.push_str(", ");
        }
        text.push_str(name);
        text.push('=');
        match value.cast::<PyBytes>() {
            // Attachment data can be large.
            Ok(bytes) => text.push_str(&format!("<{} bytes>", bytes.as_bytes().len())),
            Err(_) => text.push_str(&value.repr()?.to_cow()?),
        }
    }
    text.push(')');
    Ok(text)
}

/// `__reduce__`: pickles the object as a call of `_native._restore` with the
/// name of the class and the values of its attributes.
fn reduce<'py>(obj: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyTuple>> {
    let py = obj.py();
    let state = state_of(obj)?;
    let restore = RESTORE.get_or_try_init(py, || -> PyResult<_> {
        Ok(py
            .import("anyfiles_video._native")?
            .getattr("_restore")?
            .unbind())
    })?;
    let mut args = vec![PyString::new(py, state.class).into_any()];
    args.extend(state.parts.into_iter().map(|(_, values)| values.into_any()));
    PyTuple::new(
        py,
        [restore.bind(py).clone(), PyTuple::new(py, args)?.into_any()],
    )
}

/// Rebuilds a result object that `pickle` saved. Private: `__reduce__` uses
/// it.
#[pyfunction]
#[pyo3(signature = (class, *parts))]
pub(crate) fn _restore<'py>(
    py: Python<'py>,
    class: &str,
    parts: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyAny>> {
    let part = |index: usize| -> PyResult<Bound<'py, PyTuple>> {
        Ok(parts.get_item(index)?.cast_into::<PyTuple>()?)
    };
    macro_rules! plain {
        ($($class:ident),*) => {
            match class {
                $(stringify!($class) => {
                    check_len(class, parts.len(), 1)?;
                    return Ok(Bound::new(py, $class::from_values(part(0)?)?)?.into_any());
                })*
                _ => {}
            }
        };
    }
    macro_rules! sub {
        ($($class:ident: $base:ident),*) => {
            match class {
                $(stringify!($class) => {
                    check_len(class, parts.len(), 2)?;
                    let init = PyClassInitializer::from($base::from_values(part(0)?)?)
                        .add_subclass($class::from_values(part(1)?)?);
                    return Ok(Bound::new(py, init)?.into_any());
                })*
                _ => {}
            }
        };
    }
    plain!(
        VideoInfo,
        Disposition,
        Attachment,
        MasteringDisplay,
        ContentLightLevel,
        DolbyVisionConfig,
        Stereo3d,
        Spherical,
        Chapter,
        Location,
        FormatSupport,
        DetectedFile
    );
    sub!(
        VideoStream: Stream,
        AudioStream: Stream,
        SubtitleStream: Stream,
        DataStream: Stream,
        AttachmentStream: Stream,
        Mp4Info: VideoInfo,
        MatroskaInfo: VideoInfo
    );
    Err(PyValueError::new_err(format!(
        "unknown anyfiles_video class '{class}'"
    )))
}

/// Registers the result classes in the module.
pub(crate) fn add_classes(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DetectedFile>()?;
    m.add_class::<FormatSupport>()?;
    m.add_class::<Disposition>()?;
    m.add_class::<Attachment>()?;
    m.add_class::<MasteringDisplay>()?;
    m.add_class::<ContentLightLevel>()?;
    m.add_class::<DolbyVisionConfig>()?;
    m.add_class::<Stereo3d>()?;
    m.add_class::<Spherical>()?;
    m.add_class::<Stream>()?;
    m.add_class::<VideoStream>()?;
    m.add_class::<AudioStream>()?;
    m.add_class::<SubtitleStream>()?;
    m.add_class::<DataStream>()?;
    m.add_class::<AttachmentStream>()?;
    m.add_class::<Chapter>()?;
    m.add_class::<Location>()?;
    m.add_class::<VideoInfo>()?;
    m.add_class::<Mp4Info>()?;
    m.add_class::<MatroskaInfo>()?;
    m.add_function(wrap_pyfunction!(_restore, m)?)?;
    Ok(())
}
