//! Node.js binding for the video family of `anyfiles`.

#![deny(clippy::all)]

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use anyfiles::source::errno_name;
use anyfiles::video::VideoFormat;
use anyfiles_malloc as _;
use anyfiles_napi::{PanicSafe, async_task, catch_panic};
use anyfiles_video::{SourceKind, VideoError, VideoSource};
use napi::bindgen_prelude::*;
use napi::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp4"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<VideoFormat> for DetectedFormat {
    fn from(format: VideoFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the video format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::video::detect(data).map(DetectedFormat::from)
}

pub struct DetectTask {
    prefix: Vec<u8>,
}

impl Task for DetectTask {
    type Output = Option<VideoFormat>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::video::detect(&self.prefix))
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFormat::from))
    }
}

/// Identifies the video format of `data` from its leading bytes, on the
/// thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
/// for, so the caller can change `data` after the call.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect(data: &[u8]) -> AsyncTask<PanicSafe> {
    let len = anyfiles::video::detect_prefix_len(data).min(data.len());
    async_task(DetectTask {
        prefix: data[..len].to_vec(),
    })
}

/// Returns the identifiers of every format that `detect` can return.
#[napi(catch_unwind)]
pub fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyfiles::video::detect_prefix_len(data)).unwrap_or(u32::MAX)
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`. The
/// `code` is the Node.js errno name, for example `ENOENT`, or `ERR_IO` when
/// the error has no such name.
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code.unwrap_or("ERR_IO"))?;
        object.set_named_property("path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

/// Identifies the video format of the file at `path`. Reads only the leading
/// bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(env: Env, path: String) -> Result<Option<DetectedFormat>> {
    anyfiles::video::detect_file(&path)
        .map(|format| format.map(DetectedFormat::from))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectFileTask {
    path: String,
}

impl Task for DetectFileTask {
    type Output = io::Result<Option<VideoFormat>>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::video::detect_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|format| format.map(DetectedFormat::from))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Identifies the video format of the file at `path` on the thread pool.
/// Reads only the leading bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect_file(path: String) -> AsyncTask<PanicSafe> {
    async_task(DetectFileTask { path })
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// An error of the binding: an error of the family crate, or a JavaScript
/// argument that has a bad value.
pub enum BindingError {
    Video(VideoError),
    Argument(String),
}

impl From<VideoError> for BindingError {
    fn from(error: VideoError) -> Self {
        Self::Video(error)
    }
}

type BindingResult<T> = std::result::Result<T, BindingError>;

fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument(message.into())
}

/// What `detect` of `anyfiles` found for a file that the read functions
/// cannot read.
#[napi(object, object_from_js = false)]
pub struct DetectedFile {
    /// The format family, for example `"image"`.
    pub family: String,
    /// The format, for example `"png"`.
    pub format: String,
    /// The MIME type of the format.
    pub mime_type: String,
}

impl From<anyfiles::Format> for DetectedFile {
    fn from(format: anyfiles::Format) -> Self {
        Self {
            family: format.family().as_str().to_owned(),
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Makes a JavaScript `Error` with a `code` property, a `format` property
/// when the format is known, and a `detected` property for
/// `ERR_UNSUPPORTED_FORMAT`.
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let build = || -> Result<Error> {
        let (code, message) = match &error {
            BindingError::Video(error) => (error.code(), error.to_string()),
            BindingError::Argument(message) => ("ERR_INVALID_ARG_VALUE", message.clone()),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code)?;
        if let BindingError::Video(error) = &error {
            if let Some(format) = error.format() {
                object.set_named_property("format", format.as_str())?;
            }
            if let VideoError::UnsupportedFormat { detected, .. } = error {
                object.set_named_property("detected", detected.map(DetectedFile::from))?;
            }
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

/// Makes a JavaScript `Error` for an I/O error of a read function. For a
/// file, the message names `path`. The `code` is the Node.js errno name, or
/// `ERR_IO`.
///
/// The JavaScript layer replaces the error of an interrupted read with
/// `signal.reason`, and the error of a JavaScript read with the error that
/// JavaScript threw.
fn read_io_error(env: &Env, error: io::Error, path: Option<&str>) -> Error {
    match path {
        Some(path) => io_error(env, error, path),
        None => {
            let build = || -> Result<Error> {
                let code = errno_name(&error);
                let mut object = env.create_error(Error::from_reason(error.to_string()))?;
                object.set_named_property("code", code.unwrap_or("ERR_IO"))?;
                Ok(Error::from_unknown_without_coercion(object.to_unknown()))
            };
            build().unwrap_or_else(|error| error)
        }
    }
}

/// The result of a read function of the family crate.
type ReadOutcome = io::Result<std::result::Result<anyfiles_video::VideoInfo, VideoError>>;

/// Converts the result of a read function to JavaScript.
fn read_result(env: &Env, outcome: ReadOutcome, path: Option<&str>) -> Result<VideoInfo> {
    match outcome {
        Ok(Ok(info)) => VideoInfo::from_core(env, info),
        Ok(Err(error)) => Err(to_js_error(env, error.into())),
        Err(error) => Err(read_io_error(env, error, path)),
    }
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// The largest integer that a JavaScript number holds exactly.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// The largest `blockSize` of a source: 256 MiB. The read functions keep 16
/// blocks in memory.
const MAX_BLOCK_SIZE: f64 = 268_435_456.0;

/// Checks that `value` is an integer from `min` to `max`.
fn integer(name: &str, value: f64, min: f64, max: f64) -> BindingResult<u64> {
    if value.fract() != 0.0 || !(min..=max).contains(&value) {
        let range = if max == MAX_SAFE_INTEGER {
            format!("an integer >= {min}")
        } else {
            format!("an integer from {min} to {max}")
        };
        return Err(argument(format!("{name} must be {range}, not {value}")));
    }
    Ok(value as u64)
}

/// Options of `readVideoInfo`. The JavaScript layer takes `signal` and
/// passes an `Interrupt`.
#[napi(object, object_to_js = false)]
pub struct ReadVideoInfoOptions {
    /// Accept only these formats.
    pub formats: Option<Vec<String>>,
    /// Read the tags of the container, the streams, and the chapters.
    pub tags: Option<bool>,
    /// Read the chapters.
    pub chapters: Option<bool>,
    /// Read the data of attachments and attached pictures.
    pub attachment_data: Option<bool>,
    /// Read the first packets of each stream.
    pub first_packets: Option<bool>,
    /// The most input bytes that the first-packet step reads.
    pub probe_size: Option<f64>,
    /// Read the packet headers of the whole file.
    pub scan: Option<bool>,
    /// The maximum size of a header that the function reads into memory.
    pub max_header_bytes: Option<f64>,
}

impl ReadVideoInfoOptions {
    fn to_core(
        options: Option<Self>,
        interrupt: Option<&Interrupt>,
    ) -> BindingResult<anyfiles_video::ReadVideoInfoOptions> {
        let mut core = anyfiles_video::ReadVideoInfoOptions {
            interrupt: interrupt.map(Interrupt::to_core),
            ..Default::default()
        };
        let Some(options) = options else {
            return Ok(core);
        };
        if let Some(names) = options.formats {
            core.formats = Some(
                names
                    .iter()
                    .map(|name| {
                        VideoFormat::ALL
                            .iter()
                            .copied()
                            .find(|format| format.as_str() == name)
                            .ok_or_else(|| argument(format!("unknown video format \"{name}\"")))
                    })
                    .collect::<BindingResult<_>>()?,
            );
        }
        if let Some(tags) = options.tags {
            core.tags = tags;
        }
        if let Some(chapters) = options.chapters {
            core.chapters = chapters;
        }
        if let Some(attachment_data) = options.attachment_data {
            core.attachment_data = attachment_data;
        }
        if let Some(first_packets) = options.first_packets {
            core.first_packets = first_packets;
        }
        if let Some(probe_size) = options.probe_size {
            core.probe_size = integer("options.probeSize", probe_size, 0.0, MAX_SAFE_INTEGER)?;
        }
        if let Some(scan) = options.scan {
            core.scan = scan;
        }
        if let Some(max) = options.max_header_bytes {
            core.max_header_bytes = integer("options.maxHeaderBytes", max, 0.0, MAX_SAFE_INTEGER)?;
        }
        Ok(core)
    }
}

/// A flag that stops a read. The JavaScript layer makes one for the
/// `signal` option of an asynchronous function and calls `abort` when the
/// signal aborts.
#[napi]
pub struct Interrupt {
    flag: Arc<AtomicBool>,
}

#[napi]
impl Interrupt {
    /// Makes a flag that is not set.
    #[napi(constructor, catch_unwind)]
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Sets the flag. The read stops before its next read of the input, or
    /// after the next 64 KiB of parsed input.
    #[napi(catch_unwind)]
    pub fn abort(&self) {
        self.flag.store(true, Ordering::Relaxed);
    }

    fn to_core(&self) -> anyfiles_video::Interrupt {
        let flag = Arc::clone(&self.flag);
        Arc::new(move || flag.load(Ordering::Relaxed))
    }
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// A rational number.
#[napi(object, object_from_js = false)]
pub struct Rational {
    pub numerator: f64,
    pub denominator: f64,
}

impl From<anyfiles_video::Rational> for Rational {
    fn from(value: anyfiles_video::Rational) -> Self {
        Self {
            numerator: value.numerator as f64,
            denominator: value.denominator as f64,
        }
    }
}

fn rational(value: Option<anyfiles_video::Rational>) -> Option<Rational> {
    value.map(Rational::from)
}

/// The flags of a stream.
#[napi(object, object_from_js = false)]
#[allow(clippy::struct_excessive_bools)]
pub struct Disposition {
    pub default: bool,
    pub dub: bool,
    pub original: bool,
    pub comment: bool,
    pub lyrics: bool,
    pub karaoke: bool,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub visual_impaired: bool,
    pub clean_effects: bool,
    pub attached_picture: bool,
    pub timed_thumbnails: bool,
    pub captions: bool,
    pub descriptions: bool,
    pub metadata: bool,
    pub dependent: bool,
    pub still_image: bool,
    pub non_diegetic: bool,
    pub multilayer: bool,
}

impl From<anyfiles_video::Disposition> for Disposition {
    fn from(value: anyfiles_video::Disposition) -> Self {
        Self {
            default: value.default,
            dub: value.dub,
            original: value.original,
            comment: value.comment,
            lyrics: value.lyrics,
            karaoke: value.karaoke,
            forced: value.forced,
            hearing_impaired: value.hearing_impaired,
            visual_impaired: value.visual_impaired,
            clean_effects: value.clean_effects,
            attached_picture: value.attached_picture,
            timed_thumbnails: value.timed_thumbnails,
            captions: value.captions,
            descriptions: value.descriptions,
            metadata: value.metadata,
            dependent: value.dependent,
            still_image: value.still_image,
            non_diegetic: value.non_diegetic,
            multilayer: value.multilayer,
        }
    }
}

/// A file attached to the container.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct Attachment {
    pub file_name: Option<String>,
    pub mime_type: String,
    pub description: Option<String>,
    pub size: f64,
    pub data: Option<Buffer>,
}

/// Copies `data` into a buffer that V8 owns, as the image package does: V8
/// counts its memory, and a worker can receive it.
fn js_buffer(env: &Env, data: &[u8]) -> Result<Buffer> {
    BufferSlice::copy_from(env, data)?.into_buffer(env)
}

impl Attachment {
    fn from_core(env: &Env, value: anyfiles_video::Attachment) -> Result<Self> {
        Ok(Self {
            file_name: value.file_name,
            mime_type: value.mime_type,
            description: value.description,
            size: value.size as f64,
            data: value.data.map(|data| js_buffer(env, &data)).transpose()?,
        })
    }
}

/// The mastering display color volume.
#[napi(object, object_from_js = false)]
pub struct MasteringDisplay {
    #[napi(ts_type = "[number, number]")]
    pub red: Vec<f64>,
    #[napi(ts_type = "[number, number]")]
    pub green: Vec<f64>,
    #[napi(ts_type = "[number, number]")]
    pub blue: Vec<f64>,
    #[napi(ts_type = "[number, number]")]
    pub white_point: Vec<f64>,
    pub min_luminance: f64,
    pub max_luminance: f64,
}

impl From<anyfiles_video::MasteringDisplay> for MasteringDisplay {
    fn from(value: anyfiles_video::MasteringDisplay) -> Self {
        let pair = |(x, y): (f64, f64)| vec![x, y];
        Self {
            red: pair(value.red),
            green: pair(value.green),
            blue: pair(value.blue),
            white_point: pair(value.white_point),
            min_luminance: value.min_luminance,
            max_luminance: value.max_luminance,
        }
    }
}

/// The content light level.
#[napi(object, object_from_js = false)]
pub struct ContentLightLevel {
    pub max_cll: u32,
    pub max_fall: u32,
}

/// The Dolby Vision configuration record.
#[napi(object, object_from_js = false)]
pub struct DolbyVisionConfig {
    pub profile: u32,
    pub level: u32,
    pub rpu_present: bool,
    pub el_present: bool,
    pub bl_present: bool,
    pub bl_signal_compatibility_id: u32,
}

/// Stereo 3D.
#[napi(
    object,
    js_name = "Stereo3d",
    object_from_js = false,
    use_nullable = true
)]
pub struct Stereo3d {
    #[napi(js_name = "type")]
    pub kind: String,
    pub inverted: bool,
    pub view: String,
    pub primary_eye: String,
    pub baseline: Option<u32>,
    pub horizontal_disparity_adjustment: Option<Rational>,
    pub horizontal_field_of_view: Option<Rational>,
}

/// Spherical video.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct Spherical {
    pub projection: String,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    #[napi(ts_type = "[number, number, number, number]")]
    pub bounds: Option<Vec<u32>>,
    pub padding: Option<u32>,
}

/// The fields of a video stream. The JavaScript layer copies them into the
/// stream object.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct VideoFields {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub display_width: Option<u32>,
    pub display_height: Option<u32>,
    pub sample_aspect_ratio: Option<Rational>,
    pub display_aspect_ratio: Option<Rational>,
    pub rotation: u32,
    pub mirrored: bool,
    pub frame_rate: Option<f64>,
    pub frame_rate_rational: Option<Rational>,
    pub base_frame_rate: Option<Rational>,
    pub guessed_frame_rate: Option<Rational>,
    pub variable_frame_rate: Option<bool>,
    pub bit_depth: Option<u32>,
    pub chroma_subsampling: Option<String>,
    pub pixel_format: Option<String>,
    pub color_primaries: Option<String>,
    pub color_transfer: Option<String>,
    pub color_space: Option<String>,
    pub color_range: Option<String>,
    pub hdr_formats: Vec<String>,
    pub mastering_display: Option<MasteringDisplay>,
    pub content_light_level: Option<ContentLightLevel>,
    pub dolby_vision: Option<DolbyVisionConfig>,
    pub tier: Option<String>,
    pub has_b_frames: Option<bool>,
    pub interlaced: Option<bool>,
    pub field_order: Option<String>,
    pub has_alpha: Option<bool>,
    pub closed_captions: Option<bool>,
    #[napi(js_name = "stereo3d")]
    pub stereo3d: Option<Stereo3d>,
    pub spherical: Option<Spherical>,
}

fn owned(value: Option<&str>) -> Option<String> {
    value.map(str::to_owned)
}

impl From<anyfiles_video::VideoDetails> for VideoFields {
    fn from(value: anyfiles_video::VideoDetails) -> Self {
        Self {
            width: value.width,
            height: value.height,
            display_width: value.display_width,
            display_height: value.display_height,
            sample_aspect_ratio: rational(value.sample_aspect_ratio),
            display_aspect_ratio: rational(value.display_aspect_ratio),
            rotation: u32::from(value.rotation),
            mirrored: value.mirrored,
            frame_rate: value.frame_rate.map(anyfiles_video::Rational::as_f64),
            frame_rate_rational: rational(value.frame_rate),
            base_frame_rate: rational(value.base_frame_rate),
            guessed_frame_rate: rational(value.guessed_frame_rate),
            variable_frame_rate: value.variable_frame_rate,
            bit_depth: value.bit_depth.map(u32::from),
            chroma_subsampling: owned(value.chroma_subsampling.map(|v| v.as_str())),
            pixel_format: value.pixel_format,
            color_primaries: owned(value.color_primaries),
            color_transfer: owned(value.color_transfer),
            color_space: owned(value.color_space),
            color_range: owned(value.color_range.map(|v| v.as_str())),
            hdr_formats: value
                .hdr_formats
                .iter()
                .map(|format| format.as_str().to_owned())
                .collect(),
            mastering_display: value.mastering_display.map(MasteringDisplay::from),
            content_light_level: value.content_light_level.map(|level| ContentLightLevel {
                max_cll: level.max_cll,
                max_fall: level.max_fall,
            }),
            dolby_vision: value.dolby_vision.map(|config| DolbyVisionConfig {
                profile: u32::from(config.profile),
                level: u32::from(config.level),
                rpu_present: config.rpu_present,
                el_present: config.el_present,
                bl_present: config.bl_present,
                bl_signal_compatibility_id: u32::from(config.bl_signal_compatibility_id),
            }),
            tier: owned(value.tier.map(|v| v.as_str())),
            has_b_frames: value.has_b_frames,
            interlaced: value.interlaced,
            field_order: owned(value.field_order.map(|v| v.as_str())),
            has_alpha: value.has_alpha,
            closed_captions: value.closed_captions,
            stereo3d: value.stereo3d.map(|stereo| Stereo3d {
                kind: stereo.kind.to_owned(),
                inverted: stereo.inverted,
                view: stereo.view.to_owned(),
                primary_eye: stereo.primary_eye.to_owned(),
                baseline: stereo.baseline,
                horizontal_disparity_adjustment: rational(stereo.horizontal_disparity_adjustment),
                horizontal_field_of_view: rational(stereo.horizontal_field_of_view),
            }),
            spherical: value.spherical.map(|spherical| Spherical {
                projection: spherical.projection.to_owned(),
                yaw: spherical.yaw,
                pitch: spherical.pitch,
                roll: spherical.roll,
                bounds: spherical.bounds.map(Vec::from),
                padding: spherical.padding,
            }),
        }
    }
}

/// The fields of an audio stream. The JavaScript layer copies them into the
/// stream object.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct AudioFields {
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub bits_per_sample: Option<u32>,
}

/// The fields of a stream that depend on its kind.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct StreamFields {
    pub video: Option<VideoFields>,
    pub audio: Option<AudioFields>,
}

/// Converts a metadata dictionary to a flat array of keys and values. The
/// JavaScript layer makes a plain object from it, in the order of the
/// entries.
fn tag_list(tags: &anyfiles_video::Tags) -> Vec<String> {
    let mut list = Vec::with_capacity(tags.len() * 2);
    for (key, value) in tags.iter() {
        list.push(key.to_owned());
        list.push(value.to_owned());
    }
    list
}

/// A stream of the container, before the JavaScript layer shapes it.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct NativeStream {
    pub index: u32,
    pub id: Option<f64>,
    pub kind: String,
    pub codec: Option<String>,
    pub codec_long_name: Option<String>,
    pub codec_tag: Option<String>,
    pub codec_string: Option<String>,
    pub profile: Option<String>,
    pub level: Option<String>,
    pub level_idc: Option<i32>,
    pub time_base: Option<Rational>,
    pub start_time: Option<f64>,
    pub start_pts: Option<f64>,
    pub duration: Option<f64>,
    pub duration_ts: Option<f64>,
    pub bitrate: Option<f64>,
    pub frame_count: Option<f64>,
    pub size: Option<f64>,
    pub language: Option<String>,
    pub language_tag: Option<String>,
    pub title: Option<String>,
    pub disposition: Disposition,
    pub encrypted: bool,
    pub attachment: Option<Attachment>,
    /// The tags as a flat array of keys and values.
    pub tags: Vec<String>,
    /// The fields of a video or an audio stream.
    pub fields: StreamFields,
}

fn number(value: Option<u64>) -> Option<f64> {
    value.map(|value| value as f64)
}

impl NativeStream {
    fn from_core(env: &Env, stream: anyfiles_video::Stream) -> Result<Self> {
        let kind = stream.kind().as_str().to_owned();
        let tags = tag_list(&stream.tags);
        let fields = match stream.details {
            anyfiles_video::StreamDetails::Video(video) => StreamFields {
                video: Some(VideoFields::from(*video)),
                audio: None,
            },
            anyfiles_video::StreamDetails::Audio(audio) => StreamFields {
                video: None,
                audio: Some(AudioFields {
                    sample_rate: audio.sample_rate,
                    channels: audio.channels,
                    channel_layout: audio.channel_layout,
                    bits_per_sample: audio.bits_per_sample,
                }),
            },
            _ => StreamFields {
                video: None,
                audio: None,
            },
        };
        Ok(Self {
            index: stream.index,
            id: number(stream.id),
            kind,
            codec: stream.codec,
            codec_long_name: owned(stream.codec_long_name),
            codec_tag: stream.codec_tag,
            codec_string: stream.codec_string,
            profile: stream.profile,
            level: stream.level,
            level_idc: stream.level_idc,
            time_base: rational(stream.time_base),
            start_time: stream.start_time,
            start_pts: stream.start_pts.map(|value| value as f64),
            duration: stream.duration,
            duration_ts: stream.duration_ts.map(|value| value as f64),
            bitrate: number(stream.bitrate),
            frame_count: number(stream.frame_count),
            size: number(stream.size),
            language: stream.language,
            language_tag: stream.language_tag,
            title: stream.title,
            disposition: stream.disposition.into(),
            encrypted: stream.encrypted,
            attachment: stream
                .attachment
                .map(|attachment| Attachment::from_core(env, attachment))
                .transpose()?,
            tags,
            fields,
        })
    }
}

/// A chapter, before the JavaScript layer shapes it.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct NativeChapter {
    pub id: f64,
    pub start: f64,
    pub end: f64,
    pub title: Option<String>,
    /// The tags as a flat array of keys and values.
    pub tags: Vec<String>,
}

/// A geographic location.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f64>,
}

/// The fields of an MP4, M4A, MOV, or 3GP file.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct Mp4Fields {
    pub major_brand: Option<String>,
    pub minor_version: Option<u32>,
    pub compatible_brands: Vec<String>,
    pub fast_start: bool,
    pub fragmented: bool,
    pub all_fragments_read: bool,
    pub timescale: u32,
}

/// The fields of a Matroska or WebM file.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct MatroskaFields {
    pub doc_type: String,
    pub doc_type_version: f64,
    pub muxing_app: Option<String>,
    pub writing_app: Option<String>,
}

/// The info of a video file, before the JavaScript layer shapes it.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct VideoInfo {
    pub format: String,
    pub format_long_name: String,
    pub mime_type: String,
    pub codecs: Option<String>,
    pub size: Option<f64>,
    pub truncated: bool,
    pub duration: Option<f64>,
    pub duration_exact: bool,
    pub start_time: Option<f64>,
    pub bitrate: Option<f64>,
    pub streams: Vec<NativeStream>,
    /// The index in `streams` of the default video stream.
    pub video: Option<u32>,
    /// The index in `streams` of the default audio stream.
    pub audio: Option<u32>,
    /// The tags as a flat array of keys and values.
    pub tags: Vec<String>,
    /// Milliseconds since the Unix epoch.
    pub creation_time: Option<f64>,
    /// Milliseconds since the Unix epoch.
    pub modification_time: Option<f64>,
    pub location: Option<Location>,
    pub timecode: Option<String>,
    pub chapters: Vec<NativeChapter>,
    pub mp4: Option<Mp4Fields>,
    pub matroska: Option<MatroskaFields>,
}

impl VideoInfo {
    fn from_core(env: &Env, info: anyfiles_video::VideoInfo) -> Result<Self> {
        let index = |index: Option<usize>| index.and_then(|index| u32::try_from(index).ok());
        let (mp4, matroska) = match info.details {
            anyfiles_video::ContainerDetails::Mp4(mp4) => (
                Some(Mp4Fields {
                    major_brand: mp4.major_brand,
                    minor_version: mp4.minor_version,
                    compatible_brands: mp4.compatible_brands,
                    fast_start: mp4.fast_start,
                    fragmented: mp4.fragmented,
                    all_fragments_read: mp4.all_fragments_read,
                    timescale: mp4.timescale,
                }),
                None,
            ),
            anyfiles_video::ContainerDetails::Matroska(matroska) => (
                None,
                Some(MatroskaFields {
                    doc_type: matroska.doc_type,
                    doc_type_version: matroska.doc_type_version as f64,
                    muxing_app: matroska.muxing_app,
                    writing_app: matroska.writing_app,
                }),
            ),
            anyfiles_video::ContainerDetails::Other => (None, None),
        };
        Ok(Self {
            format: info.format.as_str().to_owned(),
            format_long_name: info.format_long_name.to_owned(),
            mime_type: info.mime_type.to_owned(),
            codecs: info.codecs,
            size: number(info.size),
            truncated: info.truncated,
            duration: info.duration,
            duration_exact: info.duration_exact,
            start_time: info.start_time,
            bitrate: number(info.bitrate),
            streams: info
                .streams
                .into_iter()
                .map(|stream| NativeStream::from_core(env, stream))
                .collect::<Result<_>>()?,
            video: index(info.video),
            audio: index(info.audio),
            tags: tag_list(&info.tags),
            creation_time: info.creation_time.map(|value| value as f64),
            modification_time: info.modification_time.map(|value| value as f64),
            location: info.location.map(|location| Location {
                latitude: location.latitude,
                longitude: location.longitude,
                altitude: location.altitude,
            }),
            timecode: info.timecode,
            chapters: info
                .chapters
                .into_iter()
                .map(|chapter| NativeChapter {
                    id: chapter.id as f64,
                    start: chapter.start,
                    end: chapter.end,
                    title: chapter.title,
                    tags: tag_list(&chapter.tags),
                })
                .collect(),
            mp4,
            matroska,
        })
    }
}

/// What the read functions can do with a format.
#[napi(object, object_from_js = false)]
pub struct FormatSupport {
    /// The format.
    pub format: String,
    /// The MIME type of the format.
    pub mime_type: String,
    /// The FFmpeg long name of the format.
    pub long_name: String,
    /// `readVideoInfo` can read files of the format.
    pub read_info: bool,
}

/// Returns what the read functions can do with each format. The public API
/// exposes the result as the `formatSupport` constant.
#[napi(catch_unwind)]
pub fn list_format_support() -> Vec<FormatSupport> {
    VideoFormat::ALL
        .iter()
        .map(|&format| {
            let support = anyfiles_video::format_support(format);
            FormatSupport {
                format: format.as_str().to_owned(),
                mime_type: support.mime_type.to_owned(),
                long_name: support.long_name.to_owned(),
                read_info: support.read_info,
            }
        })
        .collect()
}

/// The default value of `maxHeaderBytes`: 268435456 (256 MiB).
#[napi]
pub const DEFAULT_MAX_HEADER_BYTES: u32 = anyfiles_video::DEFAULT_MAX_HEADER_BYTES as u32;

/// The default value of `probeSize`: 5000000, as ffprobe.
#[napi]
pub const DEFAULT_PROBE_SIZE: u32 = anyfiles_video::DEFAULT_PROBE_SIZE as u32;

// ---------------------------------------------------------------------------
// Read info from bytes and files
// ---------------------------------------------------------------------------

/// Reads the container metadata and the stream metadata of the video file
/// in `data`.
#[napi(catch_unwind)]
pub fn read_video_info_sync(
    env: Env,
    data: &[u8],
    options: Option<ReadVideoInfoOptions>,
) -> Result<VideoInfo> {
    let options = sync_result(&env, ReadVideoInfoOptions::to_core(options, None))?;
    let outcome = anyfiles_video::read_video_info(data, &options);
    read_result(&env, outcome, None)
}

pub struct ReadVideoInfoTask {
    data: Vec<u8>,
    options: anyfiles_video::ReadVideoInfoOptions,
}

impl Task for ReadVideoInfoTask {
    type Output = ReadOutcome;
    type JsValue = VideoInfo;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles_video::read_video_info(&self.data, &self.options))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        read_result(&env, output, None)
    }
}

/// Reads the container metadata and the stream metadata of the video file
/// in `data` on the thread pool. Copies `data` before it returns.
#[napi(catch_unwind, ts_return_type = "Promise<VideoInfo>")]
pub fn read_video_info(
    env: Env,
    data: &[u8],
    options: Option<ReadVideoInfoOptions>,
    interrupt: Option<&Interrupt>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadVideoInfoOptions::to_core(options, interrupt))?;
    Ok(async_task(ReadVideoInfoTask {
        data: data.to_vec(),
        options,
    }))
}

/// Reads the container metadata and the stream metadata of the video file
/// at `path`. Reads only the ranges that it needs.
#[napi(catch_unwind)]
pub fn read_video_info_file_sync(
    env: Env,
    path: String,
    options: Option<ReadVideoInfoOptions>,
) -> Result<VideoInfo> {
    let options = sync_result(&env, ReadVideoInfoOptions::to_core(options, None))?;
    let outcome = anyfiles_video::read_video_info_file(&path, &options);
    read_result(&env, outcome, Some(&path))
}

pub struct ReadVideoInfoFileTask {
    path: String,
    options: anyfiles_video::ReadVideoInfoOptions,
}

impl Task for ReadVideoInfoFileTask {
    type Output = ReadOutcome;
    type JsValue = VideoInfo;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles_video::read_video_info_file(
            &self.path,
            &self.options,
        ))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        read_result(&env, output, Some(&self.path))
    }
}

/// Reads the container metadata and the stream metadata of the video file
/// at `path` on the thread pool. Reads only the ranges that it needs.
#[napi(catch_unwind, ts_return_type = "Promise<VideoInfo>")]
pub fn read_video_info_file(
    env: Env,
    path: String,
    options: Option<ReadVideoInfoOptions>,
    interrupt: Option<&Interrupt>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadVideoInfoOptions::to_core(options, interrupt))?;
    Ok(async_task(ReadVideoInfoFileTask { path, options }))
}

// ---------------------------------------------------------------------------
// Read info from JavaScript sources
// ---------------------------------------------------------------------------

/// The reply of JavaScript to one read: the bytes, or `None` when the read
/// failed. JavaScript keeps the error of a failed read.
type ReadReply = Option<Vec<u8>>;

/// One read that the parser thread asks JavaScript for. JavaScript calls
/// `resolve` or `reject` once; later calls do nothing. When JavaScript drops
/// the request without a reply, the read fails.
#[napi]
pub struct ReadRequest {
    reply: Option<mpsc::SyncSender<ReadReply>>,
}

#[napi]
impl ReadRequest {
    /// Gives the bytes of the read to the parser thread.
    #[napi(catch_unwind)]
    pub fn resolve(&mut self, data: &[u8]) {
        if let Some(reply) = self.reply.take() {
            // The parser thread waits for the reply, so the send fails only
            // when the thread has ended.
            let _ = reply.send(Some(data.to_vec()));
        }
    }

    /// Tells the parser thread that the read failed.
    #[napi(catch_unwind)]
    pub fn reject(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(None);
        }
    }
}

/// The JavaScript function that starts a read: `read(request, offset,
/// length)`. It replies through `request`.
type ReadFunction = ThreadsafeFunction<
    FnArgs<(ReadRequest, f64, f64)>,
    Unknown<'static>,
    FnArgs<(ReadRequest, f64, f64)>,
    Status,
    false,
>;

/// A source whose reads are JavaScript calls. The parser runs on its own
/// thread and waits for each reply, while the JavaScript thread runs the
/// read.
struct JsSource {
    read: ReadFunction,
    kind: SourceKind,
    size: Option<u64>,
    block_size: usize,
}

/// The error of a read that JavaScript rejected. The JavaScript layer
/// replaces it with the error that JavaScript threw.
fn rejected_read() -> io::Error {
    io::Error::other("the JavaScript read failed")
}

impl VideoSource for JsSource {
    fn size(&self) -> Option<u64> {
        self.size
    }

    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn block_size(&self) -> usize {
        self.block_size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let (reply, receive) = mpsc::sync_channel(1);
        let request = ReadRequest { reply: Some(reply) };
        let status = self.read.call(
            (request, offset as f64, buf.len() as f64).into(),
            ThreadsafeFunctionCallMode::Blocking,
        );
        if status != Status::Ok {
            return Err(io::Error::other(format!(
                "cannot call the JavaScript read: {status}"
            )));
        }
        // The request drops its sender when JavaScript or the queue drops
        // it, so `recv` does not wait for ever on a lost request.
        match receive.recv() {
            Ok(Some(data)) => {
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                Ok(n)
            }
            Ok(None) => Err(rejected_read()),
            Err(_) => Err(io::Error::other("the JavaScript read gave no reply")),
        }
    }
}

/// Reads the container metadata and the stream metadata of a video file
/// whose bytes come from JavaScript. `kind` is `'local'` (a `Blob`),
/// `'remote'` (a `VideoSource`), or `'forward'` (a stream).
///
/// The parser runs on a new thread, not on the thread pool: a read can need
/// the thread pool, for example a `Blob` read or a read that uses `fs`, and
/// a pool thread that waits for JavaScript could block it.
#[napi(catch_unwind, ts_return_type = "Promise<VideoInfo>")]
#[allow(clippy::too_many_arguments)]
pub fn read_video_info_source<'env>(
    env: &'env Env,
    #[napi(ts_arg_type = "(request: ReadRequest, offset: number, length: number) => void")]
    read: ReadFunction,
    kind: String,
    size: Option<f64>,
    block_size: Option<f64>,
    options: Option<ReadVideoInfoOptions>,
    interrupt: Option<&Interrupt>,
) -> Result<Object<'env>> {
    let kind = match kind.as_str() {
        "local" => SourceKind::Local,
        "remote" => SourceKind::Remote,
        "forward" => SourceKind::Forward,
        _ => {
            return Err(to_js_error(
                env,
                argument(format!("unknown source kind \"{kind}\"")),
            ));
        }
    };
    let size = size
        .map(|size| integer("source.size", size, 0.0, MAX_SAFE_INTEGER))
        .transpose();
    let block_size = block_size
        .map(|block_size| integer("source.blockSize", block_size, 1.0, MAX_BLOCK_SIZE))
        .transpose();
    let options = ReadVideoInfoOptions::to_core(options, interrupt);
    let (size, block_size, options) =
        sync_result(env, size.and_then(|size| Ok((size, block_size?, options?))))?;
    let mut source = JsSource {
        read,
        kind,
        size,
        block_size: block_size.map_or(anyfiles_video::DEFAULT_BLOCK_SIZE, |size| size as usize),
    };
    let (deferred, promise) = env.create_deferred()?;
    let spawned = std::thread::Builder::new()
        .name("anyfiles-video".to_owned())
        .spawn(move || {
            let outcome = catch_panic(|| {
                Ok(anyfiles_video::read_video_info_source(
                    &mut source,
                    &options,
                ))
            });
            // Release the read function before the promise settles, so the
            // event loop does not wait for it.
            drop(source);
            match outcome {
                Ok(outcome) => deferred.resolve(move |env| read_result(&env, outcome, None)),
                Err(error) => deferred.reject(error),
            }
        });
    if let Err(error) = spawned {
        return Err(Error::from_reason(format!(
            "cannot start the parser thread: {error}"
        )));
    }
    Ok(promise)
}
