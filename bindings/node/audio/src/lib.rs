//! Node.js binding for the audio family of `anyfiles`.

#![deny(clippy::all)]

use std::io;

use anyfiles::audio::AudioFormat;
use anyfiles::source::errno_name;
use anyfiles_audio::{AudioError, DurationMode, FormatDetails, PictureMode};
use anyfiles_napi::async_task;
use napi::ScopedTask;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Array and value helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn set_str(object: &mut Object<'_>, field: &str, value: &str) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn null_value<'env>(env: &'env Env) -> Result<Unknown<'env>> {
    Null.into_unknown(env)
}

#[inline(never)]
fn js_str<'env>(env: &'env Env, value: &str) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_opt_str<'env>(env: &'env Env, value: Option<&str>) -> Result<Unknown<'env>> {
    match value {
        Some(value) => js_str(env, value),
        None => null_value(env),
    }
}

#[inline(never)]
fn js_u32<'env>(env: &'env Env, value: u32) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_opt_u32<'env>(env: &'env Env, value: Option<u32>) -> Result<Unknown<'env>> {
    match value {
        Some(value) => js_u32(env, value),
        None => null_value(env),
    }
}

#[inline(never)]
fn js_f64<'env>(env: &'env Env, value: f64) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_opt_f64<'env>(env: &'env Env, value: Option<f64>) -> Result<Unknown<'env>> {
    match value {
        Some(value) => js_f64(env, value),
        None => null_value(env),
    }
}

#[inline(never)]
fn js_bool<'env>(env: &'env Env, value: bool) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_opt_bool<'env>(env: &'env Env, value: Option<bool>) -> Result<Unknown<'env>> {
    match value {
        Some(value) => js_bool(env, value),
        None => null_value(env),
    }
}

#[inline(never)]
fn js_buffer<'env>(env: &'env Env, data: &[u8]) -> Result<Unknown<'env>> {
    BufferSlice::copy_from(env, data)?
        .into_buffer(env)?
        .into_unknown(env)
}

#[inline(never)]
fn js_array<'env>(env: &'env Env, items: &[Unknown<'env>]) -> Result<Unknown<'env>> {
    let mut array = env.create_array(items.len() as u32)?;
    for (index, &item) in items.iter().enumerate() {
        array.set(index as u32, item)?;
    }
    Ok(array.coerce_to_object()?.to_unknown())
}

#[inline(never)]
fn js_strings<'env>(env: &'env Env, values: &[String]) -> Result<Unknown<'env>> {
    let mut items = Vec::with_capacity(values.len());
    for value in values {
        items.push(js_str(env, value)?);
    }
    js_array(env, &items)
}

#[inline(never)]
fn arg_req_bytes(args: &Array<'_>, index: u32) -> Result<Uint8Array> {
    args.get::<Option<Uint8Array>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::ObjectExpected))
}

#[inline(never)]
fn arg_req_str(args: &Array<'_>, index: u32) -> Result<String> {
    args.get::<Option<String>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::StringExpected))
}

#[inline(never)]
fn arg_req_bool(args: &Array<'_>, index: u32) -> Result<bool> {
    args.get::<Option<bool>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::BooleanExpected))
}

#[inline(never)]
fn arg_req_u32(args: &Array<'_>, index: u32) -> Result<u32> {
    args.get::<Option<u32>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::NumberExpected))
}

#[inline(never)]
fn arg_req_f64(args: &Array<'_>, index: u32) -> Result<f64> {
    args.get::<Option<f64>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::NumberExpected))
}

#[inline(never)]
fn arg_opt_array<'env>(args: &Array<'env>, index: u32) -> Result<Option<Array<'env>>> {
    Ok(args.get::<Option<Array<'env>>>(index)?.flatten())
}

fn enum_at<T: Copy>(all: &[T], index: u32) -> Result<T> {
    all.get(index as usize)
        .copied()
        .ok_or_else(|| Error::from_status(Status::InvalidArg))
}

fn format_index(format: AudioFormat) -> u32 {
    AudioFormat::ALL
        .iter()
        .position(|&candidate| candidate == format)
        .unwrap_or(0) as u32
}

// ---------------------------------------------------------------------------
// Native entry point
// ---------------------------------------------------------------------------

const OP_DETECT: u32 = 0;
const OP_DETECT_PREFIX_LEN: u32 = 1;
const OP_DETECT_FILE: u32 = 2;
const OP_FORMAT_SUPPORT: u32 = 3;
const OP_READ_AUDIO_INFO: u32 = 4;
const OP_READ_AUDIO_INFO_FILE: u32 = 5;

#[napi(catch_unwind)]
pub fn invoke<'env>(
    env: &'env Env,
    op: u32,
    is_async: bool,
    args: Array<'env>,
) -> Result<Unknown<'env>> {
    match op {
        OP_DETECT => {
            let data = arg_req_bytes(&args, 0)?;
            if is_async {
                let len = anyfiles::audio::detect_prefix_len(&data).min(data.len());
                spawn_unknown(env, Job::Detect(data[..len].to_vec()))
            } else {
                resolve_job_output(
                    env,
                    Ok(Ok(JobOutput::Detect(anyfiles::audio::detect(&data)))),
                    "",
                )
            }
        }
        OP_DETECT_PREFIX_LEN => {
            let data = arg_req_bytes(&args, 0)?;
            let len = u32::try_from(anyfiles::audio::detect_prefix_len(&data)).unwrap_or(u32::MAX);
            js_u32(env, len)
        }
        OP_DETECT_FILE => {
            let path = arg_req_str(&args, 0)?;
            dispatch_job(env, is_async, Job::DetectFile(path))
        }
        OP_FORMAT_SUPPORT => js_str(env, &list_format_support()),
        OP_READ_AUDIO_INFO => {
            let data = arg_req_bytes(&args, 0)?;
            let options = parse_read_info_options(arg_opt_array(&args, 1)?)?;
            if is_async {
                spawn_unknown(
                    env,
                    Job::ReadInfo {
                        data: data.to_vec(),
                        options,
                    },
                )
            } else {
                let output =
                    Ok(anyfiles_audio::read_info(&data, &options).map(JobOutput::ReadInfo));
                resolve_job_output(env, output, "")
            }
        }
        OP_READ_AUDIO_INFO_FILE => {
            let path = arg_req_str(&args, 0)?;
            let options = parse_read_info_options(arg_opt_array(&args, 1)?)?;
            dispatch_job(env, is_async, Job::ReadInfoFile { path, options })
        }
        _ => Err(Error::from_status(Status::InvalidArg)),
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[cold]
#[inline(never)]
fn to_js_error(env: &Env, error: AudioError) -> Error {
    let build = || -> Result<Error> {
        let mut object = env.create_error(Error::from_reason(error.to_string()))?;
        set_str(&mut object, "code", error.code())?;
        if let Some(format) = error.format() {
            set_str(&mut object, "format", format.as_str())?;
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

#[cold]
#[inline(never)]
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        set_str(&mut object, "code", code.unwrap_or("ERR_IO"))?;
        set_str(&mut object, "path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

// ---------------------------------------------------------------------------
// Options and results
// ---------------------------------------------------------------------------

#[inline(never)]
fn parse_read_info_options(options: Option<Array<'_>>) -> Result<anyfiles_audio::ReadInfoOptions> {
    let mut core = anyfiles_audio::ReadInfoOptions::default();
    let Some(options) = options else {
        return Ok(core);
    };
    if let Some(formats) = arg_opt_array(&options, 0)? {
        let len = formats.len();
        let mut out = Vec::with_capacity(len as usize);
        for index in 0..len {
            out.push(enum_at(AudioFormat::ALL, arg_req_u32(&formats, index)?)?);
        }
        core.formats = Some(out);
    }
    core.tags = arg_req_bool(&options, 1)?;
    core.pictures = enum_at(PictureMode::ALL, arg_req_u32(&options, 2)?)?;
    core.duration = enum_at(DurationMode::ALL, arg_req_u32(&options, 3)?)?;
    core.max_tag_bytes = arg_req_f64(&options, 4)? as u64;
    Ok(core)
}

#[inline(never)]
fn list_format_support() -> String {
    let mut out = String::new();
    for (index, &format) in AudioFormat::ALL.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let support = anyfiles_audio::format_support(format);
        let flags = u8::from(support.read_info) | (u8::from(support.write_tags) << 1);
        out.push_str(format.as_str());
        out.push('\t');
        out.push_str(format.mime_type());
        out.push('\t');
        out.push(char::from(b'0' + flags));
    }
    out
}

#[inline(never)]
fn audio_info_to_js<'env>(
    env: &'env Env,
    info: anyfiles_audio::AudioInfo,
) -> Result<Unknown<'env>> {
    let common = info.common();
    let common_js = js_array(
        env,
        &[
            js_opt_str(env, common.title.as_deref())?,
            js_opt_str(env, common.artist.as_deref())?,
            js_opt_str(env, common.album.as_deref())?,
            js_opt_str(env, common.album_artist.as_deref())?,
            js_opt_u32(env, common.track_number)?,
            js_opt_u32(env, common.track_total)?,
            js_opt_u32(env, common.disc_number)?,
            js_opt_u32(env, common.disc_total)?,
            js_opt_str(env, common.date.as_deref())?,
            js_opt_u32(env, common.year)?,
            js_opt_str(env, common.genre.as_deref())?,
            js_opt_str(env, common.composer.as_deref())?,
            js_opt_str(env, common.comment.as_deref())?,
            js_opt_str(env, common.lyrics.as_deref())?,
            js_opt_bool(env, common.compilation)?,
            js_opt_f64(env, common.bpm)?,
            js_opt_str(env, common.isrc.as_deref())?,
            js_opt_str(env, common.copyright.as_deref())?,
            js_opt_str(env, common.publisher.as_deref())?,
            js_opt_str(env, common.encoder.as_deref())?,
        ],
    )?;

    let mut tag_pairs = Vec::with_capacity(info.tags.len());
    for (key, values) in &info.tags {
        tag_pairs.push(js_array(
            env,
            &[js_str(env, key.as_str())?, js_strings(env, values)?],
        )?);
    }
    let tags_js = js_array(env, &tag_pairs)?;

    let mut pictures = Vec::with_capacity(info.pictures.len());
    for picture in &info.pictures {
        let data = match &picture.data {
            Some(data) => js_buffer(env, data)?,
            None => null_value(env)?,
        };
        pictures.push(js_array(
            env,
            &[
                js_str(env, picture.picture_type.as_str())?,
                js_str(env, &picture.mime_type)?,
                js_str(env, &picture.description)?,
                js_f64(env, picture.size as f64)?,
                data,
            ],
        )?);
    }
    let pictures_js = js_array(env, &pictures)?;

    let mut blocks = Vec::with_capacity(info.tag_blocks.len());
    for block in &info.tag_blocks {
        let mut entries = Vec::with_capacity(block.entries.len());
        for entry in &block.entries {
            entries.push(js_array(
                env,
                &[js_str(env, &entry.key)?, js_strings(env, &entry.values)?],
            )?);
        }
        blocks.push(js_array(
            env,
            &[
                js_str(env, block.kind.as_str())?,
                js_opt_str(env, block.version.as_deref())?,
                js_array(env, &entries)?,
            ],
        )?);
    }
    let blocks_js = js_array(env, &blocks)?;

    let details_js = match info.details {
        Some(FormatDetails::Mp3(mp3)) => js_array(
            env,
            &[
                js_u32(env, 0)?,
                js_str(env, mp3.mpeg_version.as_str())?,
                js_u32(env, u32::from(mp3.layer))?,
                js_str(env, mp3.channel_mode.as_str())?,
                js_opt_str(env, mp3.vbr_header.map(|h| h.as_str()))?,
                js_opt_str(env, mp3.encoder.as_deref())?,
            ],
        )?,
        Some(FormatDetails::Flac(flac)) => js_array(
            env,
            &[js_u32(env, 1)?, js_opt_str(env, flac.md5.as_deref())?],
        )?,
        _ => null_value(env)?,
    };

    js_array(
        env,
        &[
            js_u32(env, format_index(info.format))?,
            js_opt_str(env, info.codec.map(|c| c.as_str()))?,
            js_opt_f64(env, info.duration)?,
            js_bool(env, info.duration_exact)?,
            js_opt_f64(env, info.sample_frames.map(|n| n as f64))?,
            js_opt_u32(env, info.sample_rate)?,
            js_opt_u32(env, info.channels.map(u32::from))?,
            js_opt_u32(env, info.bits_per_sample.map(u32::from))?,
            js_opt_u32(env, info.bitrate)?,
            common_js,
            tags_js,
            pictures_js,
            blocks_js,
            details_js,
        ],
    )
}

// ---------------------------------------------------------------------------
// Jobs on the thread pool
// ---------------------------------------------------------------------------

enum Job {
    Detect(Vec<u8>),
    DetectFile(String),
    ReadInfo {
        data: Vec<u8>,
        options: anyfiles_audio::ReadInfoOptions,
    },
    ReadInfoFile {
        path: String,
        options: anyfiles_audio::ReadInfoOptions,
    },
}

enum JobOutput {
    Detect(Option<AudioFormat>),
    ReadInfo(anyfiles_audio::AudioInfo),
}

impl Job {
    #[inline(never)]
    fn run(&self) -> io::Result<std::result::Result<JobOutput, AudioError>> {
        Ok(match self {
            Self::Detect(prefix) => Ok(JobOutput::Detect(anyfiles::audio::detect(prefix))),
            Self::DetectFile(path) => Ok(JobOutput::Detect(anyfiles::audio::detect_file(path)?)),
            Self::ReadInfo { data, options } => {
                anyfiles_audio::read_info(data, options).map(JobOutput::ReadInfo)
            }
            Self::ReadInfoFile { path, options } => {
                anyfiles_audio::read_info_file(path, options)?.map(JobOutput::ReadInfo)
            }
        })
    }

    fn path(&self) -> &str {
        match self {
            Self::DetectFile(path) | Self::ReadInfoFile { path, .. } => path,
            _ => "",
        }
    }
}

#[inline(never)]
fn resolve_job_output<'env>(
    env: &'env Env,
    output: io::Result<std::result::Result<JobOutput, AudioError>>,
    path: &str,
) -> Result<Unknown<'env>> {
    let output = match output {
        Ok(result) => result.map_err(|error| to_js_error(env, error))?,
        Err(error) => return Err(io_error(env, error, path)),
    };
    match output {
        JobOutput::Detect(Some(format)) => js_u32(env, format_index(format)),
        JobOutput::Detect(None) => null_value(env),
        JobOutput::ReadInfo(info) => audio_info_to_js(env, info),
    }
}

struct JobTask {
    job: Job,
}

impl<'env> ScopedTask<'env> for JobTask {
    type Output = io::Result<std::result::Result<JobOutput, AudioError>>;
    type JsValue = Unknown<'env>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(self.job.run())
    }

    fn resolve(&mut self, env: &'env Env, output: Self::Output) -> Result<Self::JsValue> {
        resolve_job_output(env, output, self.job.path())
    }
}

#[inline(never)]
fn spawn_unknown<'env>(env: &'env Env, job: Job) -> Result<Unknown<'env>> {
    async_task(JobTask { job }).into_unknown(env)
}

#[inline(never)]
fn dispatch_job<'env>(env: &'env Env, is_async: bool, job: Job) -> Result<Unknown<'env>> {
    if is_async {
        spawn_unknown(env, job)
    } else {
        let output = job.run();
        resolve_job_output(env, output, job.path())
    }
}
