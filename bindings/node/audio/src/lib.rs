//! Node.js binding for the audio family of `anyfiles`.

#![deny(clippy::all)]

use std::collections::BTreeMap;
use std::io;

use anyfiles::audio::AudioFormat;
use anyfiles::source::errno_name;
use anyfiles_audio::{AudioError, DurationMode, FormatDetails, PictureMode, TagKey};
use anyfiles_malloc as _;
use anyfiles_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp3"`.
    pub format: String,
    /// The most common MIME type of the format.
    pub mime_type: String,
}

impl From<AudioFormat> for DetectedFormat {
    fn from(format: AudioFormat) -> Self {
        Self {
            format: format.as_str().to_owned(),
            mime_type: format.mime_type().to_owned(),
        }
    }
}

/// Identifies the audio format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::audio::detect(data).map(DetectedFormat::from)
}

pub struct DetectTask {
    prefix: Vec<u8>,
    /// Whether `prefix` is the part of the input after an ID3v2 tag.
    after_id3v2: bool,
}

impl Task for DetectTask {
    type Output = Option<AudioFormat>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(if self.after_id3v2 {
            anyfiles::audio::detect_after_id3v2(&self.prefix)
        } else {
            anyfiles::audio::detect(&self.prefix)
        })
    }

    fn resolve(&mut self, _env: Env, output: Self::Output) -> Result<Self::JsValue> {
        Ok(output.map(DetectedFormat::from))
    }
}

/// Identifies the audio format of `data` from its leading bytes, on the
/// thread pool. Copies only the bytes that it needs, so the caller can change
/// `data` after the call.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect(data: &[u8]) -> AsyncTask<PanicSafe> {
    // The stream can be after a tag that is larger than the prefix limit. Copy
    // only the bytes after the tag then.
    if let Some(tag_len) = anyfiles::audio::id3v2_tag_len(data) {
        let rest = data.get(tag_len..).unwrap_or_default();
        let len = rest.len().min(anyfiles::audio::DETECT_PREFIX_LEN);
        return async_task(DetectTask {
            prefix: rest[..len].to_vec(),
            after_id3v2: true,
        });
    }
    let len = anyfiles::audio::detect_prefix_len(data).min(data.len());
    async_task(DetectTask {
        prefix: data[..len].to_vec(),
        after_id3v2: false,
    })
}

/// Returns the identifiers of every format that `detect` can return.
#[napi(catch_unwind)]
pub fn supported_formats() -> Vec<&'static str> {
    AudioFormat::ALL
        .iter()
        .copied()
        .map(AudioFormat::as_str)
        .collect()
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyfiles::audio::detect_prefix_len(data)).unwrap_or(u32::MAX)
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

/// Identifies the audio format of the file at `path`. Reads only the leading
/// bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(env: Env, path: String) -> Result<Option<DetectedFormat>> {
    anyfiles::audio::detect_file(&path)
        .map(|format| format.map(DetectedFormat::from))
        .map_err(|error| io_error(&env, error, &path))
}

pub struct DetectFileTask {
    path: String,
}

impl Task for DetectFileTask {
    type Output = io::Result<Option<AudioFormat>>;
    type JsValue = Option<DetectedFormat>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles::audio::detect_file(&self.path))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        output
            .map(|format| format.map(DetectedFormat::from))
            .map_err(|error| io_error(&env, error, &self.path))
    }
}

/// Identifies the audio format of the file at `path` on the thread pool.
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
    Audio(AudioError),
    Argument(String),
}

impl From<AudioError> for BindingError {
    fn from(error: AudioError) -> Self {
        Self::Audio(error)
    }
}

type BindingResult<T> = std::result::Result<T, BindingError>;

fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument(message.into())
}

/// Makes a JavaScript `Error` with a `code` property, and a `format`
/// property when the format is known.
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let build = || -> Result<Error> {
        let (code, message) = match &error {
            BindingError::Audio(error) => (error.code(), error.to_string()),
            BindingError::Argument(message) => ("ERR_INVALID_ARG_VALUE", message.clone()),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_named_property("code", code)?;
        if let BindingError::Audio(error) = &error
            && let Some(format) = error.format()
        {
            object.set_named_property("format", format.as_str())?;
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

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
) -> BindingResult<T> {
    all.iter()
        .copied()
        .find(|candidate| as_str(*candidate) == value)
        .ok_or_else(|| {
            argument(format!(
                "{option} must be {}, not \"{value}\"",
                one_of(all, as_str)
            ))
        })
}

/// Options of `readAudioInfo`.
#[napi(object, object_to_js = false)]
pub struct ReadAudioInfoOptions {
    /// Accept only these formats.
    pub formats: Option<Vec<String>>,
    /// Read the tags.
    pub tags: Option<bool>,
    /// What to do with pictures: 'none', 'info', or 'data'.
    pub pictures: Option<String>,
    /// Load data only for this zero-based picture index.
    pub picture_index: Option<f64>,
    /// How to find a duration that the file does not store: 'fast' or
    /// 'exact'.
    pub duration: Option<String>,
    /// The maximum size of a tag block or a picture.
    pub max_tag_bytes: Option<f64>,
}

impl ReadAudioInfoOptions {
    fn to_core(options: Option<Self>) -> BindingResult<anyfiles_audio::ReadInfoOptions> {
        let mut core = anyfiles_audio::ReadInfoOptions::default();
        let Some(options) = options else {
            return Ok(core);
        };
        if let Some(names) = options.formats {
            core.formats = Some(
                names
                    .iter()
                    .map(|name| {
                        AudioFormat::ALL
                            .iter()
                            .copied()
                            .find(|format| format.as_str() == name)
                            .ok_or_else(|| argument(format!("unknown audio format \"{name}\"")))
                    })
                    .collect::<BindingResult<_>>()?,
            );
        }
        if let Some(tags) = options.tags {
            core.tags = tags;
        }
        if let Some(pictures) = options.pictures {
            core.pictures = parse_name(
                "options.pictures",
                &pictures,
                PictureMode::ALL,
                PictureMode::as_str,
            )?;
        }
        if let Some(index) = options.picture_index {
            if index.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&index) {
                return Err(argument(
                    "options.pictureIndex must be a non-negative 32-bit integer".to_owned(),
                ));
            }
            core.picture_index = Some(index as u32);
        }
        if let Some(duration) = options.duration {
            core.duration = parse_name(
                "options.duration",
                &duration,
                DurationMode::ALL,
                DurationMode::as_str,
            )?;
        }
        if let Some(max) = options.max_tag_bytes {
            if max.fract() != 0.0 || !(0.0..=9_007_199_254_740_991.0).contains(&max) {
                return Err(argument(format!(
                    "options.maxTagBytes must be a non-negative integer, not {max}"
                )));
            }
            core.max_tag_bytes = max as u64;
        }
        Ok(core)
    }
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// The first value of each common tag.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct CommonTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub track_total: Option<u32>,
    pub disc_number: Option<u32>,
    pub disc_total: Option<u32>,
    pub date: Option<String>,
    pub year: Option<u32>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub comment: Option<String>,
    pub lyrics: Option<String>,
    pub compilation: Option<bool>,
    pub bpm: Option<f64>,
    pub isrc: Option<String>,
    pub copyright: Option<String>,
    pub publisher: Option<String>,
    pub encoder: Option<String>,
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

/// A picture in a tag.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct Picture {
    pub picture_type: String,
    pub mime_type: String,
    pub description: String,
    pub size: f64,
    pub data: Option<Buffer>,
}

/// A text entry of a tag block.
#[napi(object, object_from_js = false)]
pub struct TagEntry {
    pub key: String,
    pub values: Vec<String>,
}

/// A tag block of the file.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct TagBlock {
    pub kind: String,
    pub version: Option<String>,
    pub entries: Vec<TagEntry>,
}

/// The properties of the audio stream and the tags of an audio file.
#[napi(object, object_from_js = false, use_nullable = true)]
pub struct AudioInfo {
    pub format: String,
    pub mime_type: String,
    pub codec: Option<String>,
    pub duration: Option<f64>,
    pub duration_exact: bool,
    pub sample_frames: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub bits_per_sample: Option<u32>,
    pub bitrate: Option<u32>,
    pub common: CommonTags,
    #[napi(ts_type = "Record<string, string[]>")]
    pub tags: BTreeMap<TagKey, Vec<String>>,
    pub pictures: Vec<Picture>,
    pub tag_blocks: Vec<TagBlock>,
    /// MP3: the MPEG version.
    pub mpeg_version: Option<String>,
    /// MP3: the layer.
    pub layer: Option<u32>,
    /// MP3: the channel mode.
    pub channel_mode: Option<String>,
    /// MP3: the header that stores the number of frames.
    pub vbr_header: Option<String>,
    /// MP3: the encoder in the LAME tag.
    pub encoder: Option<String>,
    /// FLAC: the MD5 hash of the decoded audio.
    pub md5: Option<String>,
}

/// Copies `data` into a buffer that V8 owns, as the image package does: V8
/// counts its memory, and a worker can receive it.
fn js_buffer(env: &Env, data: &[u8]) -> Result<Buffer> {
    BufferSlice::copy_from(env, data)?.into_buffer(env)
}

impl AudioInfo {
    fn from_core(env: &Env, info: anyfiles_audio::AudioInfo) -> Result<Self> {
        let common = info.common().into();
        let pictures = info
            .pictures
            .into_iter()
            .map(|picture| {
                Ok(Picture {
                    picture_type: picture.picture_type.as_str().to_owned(),
                    mime_type: picture.mime_type,
                    description: picture.description,
                    size: picture.size as f64,
                    data: picture.data.map(|data| js_buffer(env, &data)).transpose()?,
                })
            })
            .collect::<Result<_>>()?;
        let tag_blocks = info
            .tag_blocks
            .into_iter()
            .map(|block| TagBlock {
                kind: block.kind.as_str().to_owned(),
                version: block.version,
                entries: block
                    .entries
                    .into_iter()
                    .map(|entry| TagEntry {
                        key: entry.key,
                        values: entry.values,
                    })
                    .collect(),
            })
            .collect();
        let mut result = Self {
            format: info.format.as_str().to_owned(),
            mime_type: info.format.mime_type().to_owned(),
            codec: info.codec.map(|codec| codec.as_str().to_owned()),
            duration: info.duration,
            duration_exact: info.duration_exact,
            sample_frames: info.sample_frames.map(|n| n as f64),
            sample_rate: info.sample_rate,
            channels: info.channels.map(u32::from),
            bits_per_sample: info.bits_per_sample.map(u32::from),
            bitrate: info.bitrate,
            common,
            tags: info.tags,
            pictures,
            tag_blocks,
            mpeg_version: None,
            layer: None,
            channel_mode: None,
            vbr_header: None,
            encoder: None,
            md5: None,
        };
        match info.details {
            Some(FormatDetails::Mp3(mp3)) => {
                result.mpeg_version = Some(mp3.mpeg_version.as_str().to_owned());
                result.layer = Some(u32::from(mp3.layer));
                result.channel_mode = Some(mp3.channel_mode.as_str().to_owned());
                result.vbr_header = mp3.vbr_header.map(|h| h.as_str().to_owned());
                result.encoder = mp3.encoder;
            }
            Some(FormatDetails::Flac(flac)) => result.md5 = flac.md5,
            _ => {}
        }
        Ok(result)
    }
}

/// The operations that are available for a format.
#[napi(object)]
pub struct FormatSupport {
    /// The format.
    pub format: String,
    /// The MIME type of the format.
    pub mime_type: String,
    /// `readAudioInfo` can read files of the format.
    pub read_info: bool,
    /// The tags of files of the format can be written.
    pub write_tags: bool,
}

/// Returns the operations that are available for each format. The public
/// API exposes the result as the `formatSupport` constant.
#[napi(catch_unwind)]
pub fn list_format_support() -> Vec<FormatSupport> {
    AudioFormat::ALL
        .iter()
        .map(|&format| {
            let support = anyfiles_audio::format_support(format);
            FormatSupport {
                format: format.as_str().to_owned(),
                mime_type: format.mime_type().to_owned(),
                read_info: support.read_info,
                write_tags: support.write_tags,
            }
        })
        .collect()
}

/// The default value of `maxTagBytes`: 64 MiB.
#[napi]
pub const DEFAULT_MAX_TAG_BYTES: u32 = anyfiles_audio::DEFAULT_MAX_TAG_BYTES as u32;

// ---------------------------------------------------------------------------
// Read info
// ---------------------------------------------------------------------------

/// Reads the properties of the audio stream and the tags of an audio file.
/// Detects the format with `detect`. Does not decode the audio. When `detect`
/// finds no format, also reads an MP3 file with other data between the ID3v2
/// tag and the first frame, and an MPEG-4 file with another brand, for
/// example `isom`, that has a sound track and no video track.
///
/// A tag that is not valid does not make the function fail: the result keeps
/// the entries before the problem. A stream header that is not valid fails
/// with `ERR_AUDIO_DECODE`.
#[napi(catch_unwind)]
pub fn read_audio_info_sync(
    env: Env,
    data: &[u8],
    options: Option<ReadAudioInfoOptions>,
) -> Result<AudioInfo> {
    let options = sync_result(&env, ReadAudioInfoOptions::to_core(options))?;
    let info = sync_result(
        &env,
        anyfiles_audio::read_info(data, &options).map_err(BindingError::from),
    )?;
    AudioInfo::from_core(&env, info)
}

pub struct ReadAudioInfoTask {
    data: Vec<u8>,
    options: anyfiles_audio::ReadInfoOptions,
}

impl Task for ReadAudioInfoTask {
    type Output = std::result::Result<anyfiles_audio::AudioInfo, AudioError>;
    type JsValue = AudioInfo;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles_audio::read_info(&self.data, &self.options))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        let info = output.map_err(|error| to_js_error(&env, error.into()))?;
        AudioInfo::from_core(&env, info)
    }
}

/// Reads the properties of the audio stream and the tags of an audio file on
/// the thread pool.
/// Detects the format with `detect`. Does not decode the audio. When `detect`
/// finds no format, also reads an MP3 file with other data between the ID3v2
/// tag and the first frame, and an MPEG-4 file with another brand, for
/// example `isom`, that has a sound track and no video track.
///
/// A tag that is not valid does not make the function fail: the result keeps
/// the entries before the problem. A stream header that is not valid fails
/// with `ERR_AUDIO_DECODE`.
#[napi(catch_unwind, ts_return_type = "Promise<AudioInfo>")]
pub fn read_audio_info(
    env: Env,
    data: Uint8Array,
    options: Option<ReadAudioInfoOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadAudioInfoOptions::to_core(options))?;
    Ok(async_task(ReadAudioInfoTask {
        data: data.to_vec(),
        options,
    }))
}

/// Reads the properties of the audio stream and the tags of the audio file
/// at `path`. Reads only the byte ranges that it needs: the headers, the
/// tags, and for Ogg files the last page.
#[napi(catch_unwind)]
pub fn read_audio_info_file_sync(
    env: Env,
    path: String,
    options: Option<ReadAudioInfoOptions>,
) -> Result<AudioInfo> {
    let options = sync_result(&env, ReadAudioInfoOptions::to_core(options))?;
    match anyfiles_audio::read_info_file(&path, &options) {
        Ok(result) => {
            let info = sync_result(&env, result.map_err(BindingError::from))?;
            AudioInfo::from_core(&env, info)
        }
        Err(error) => Err(io_error(&env, error, &path)),
    }
}

pub struct ReadAudioInfoFileTask {
    path: String,
    options: anyfiles_audio::ReadInfoOptions,
}

impl Task for ReadAudioInfoFileTask {
    type Output = io::Result<std::result::Result<anyfiles_audio::AudioInfo, AudioError>>;
    type JsValue = AudioInfo;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(anyfiles_audio::read_info_file(&self.path, &self.options))
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        match output {
            Ok(result) => {
                let info = result.map_err(|error| to_js_error(&env, error.into()))?;
                AudioInfo::from_core(&env, info)
            }
            Err(error) => Err(io_error(&env, error, &self.path)),
        }
    }
}

/// Reads the properties of the audio stream and the tags of the audio file
/// at `path` on the thread pool. Reads only the byte ranges that it needs:
/// the headers, the tags, and for Ogg files the last page.
#[napi(catch_unwind, ts_return_type = "Promise<AudioInfo>")]
pub fn read_audio_info_file(
    env: Env,
    path: String,
    options: Option<ReadAudioInfoOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadAudioInfoOptions::to_core(options))?;
    Ok(async_task(ReadAudioInfoFileTask { path, options }))
}
