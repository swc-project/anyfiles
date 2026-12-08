//! Converts the results of `anyfiles_video` to the result classes.

use anyfiles_video as av;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyTuple};

use crate::record::{
    Attachment, AttachmentStream, AudioStream, Chapter, ContentLightLevel, DataStream, Disposition,
    DolbyVisionConfig, Location, MasteringDisplay, MatroskaInfo, Mp4Info, Spherical, Stereo3d,
    Stream, SubtitleStream, VideoInfo, VideoStream, datetime, fraction, items, values,
};

fn rational<'py>(py: Python<'py>, value: Option<av::Rational>) -> PyResult<Bound<'py, PyAny>> {
    match value {
        Some(value) => fraction(py, value.numerator, value.denominator),
        None => Ok(py.None().into_bound(py)),
    }
}

fn time<'py>(py: Python<'py>, millis: Option<i64>) -> PyResult<Bound<'py, PyAny>> {
    match millis {
        Some(millis) => datetime(py, millis),
        None => Ok(py.None().into_bound(py)),
    }
}

fn tags<'py>(py: Python<'py>, tags: &av::Tags) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (key, value) in tags.iter() {
        dict.set_item(key, value)?;
    }
    Ok(dict)
}

fn optional<'py, T>(
    py: Python<'py>,
    value: Option<T>,
    convert: impl FnOnce(Python<'py>, T) -> PyResult<Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    match value {
        Some(value) => convert(py, value),
        None => Ok(py.None().into_bound(py)),
    }
}

fn disposition(py: Python<'_>, value: av::Disposition) -> PyResult<Bound<'_, PyAny>> {
    let items = value
        .flags()
        .into_iter()
        .map(|(name, flag)| Ok((name, pyo3::IntoPyObjectExt::into_bound_py_any(flag, py)?)))
        .collect::<PyResult<Vec<_>>>()?;
    let values = values::<Disposition>(py, items)?;
    Ok(Bound::new(py, Disposition::from_values(values)?)?.into_any())
}

fn attachment(py: Python<'_>, value: av::Attachment) -> PyResult<Bound<'_, PyAny>> {
    let data = value.data.map(|data| PyBytes::new(py, &data));
    let values = values::<Attachment>(
        py,
        items![py;
            "file_name" => value.file_name,
            "mime_type" => value.mime_type,
            "description" => value.description,
            "size" => value.size,
            "data" => data,
        ],
    )?;
    Ok(Bound::new(py, Attachment::from_values(values)?)?.into_any())
}

fn mastering_display(py: Python<'_>, value: av::MasteringDisplay) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<MasteringDisplay>(
        py,
        items![py;
            "red" => value.red,
            "green" => value.green,
            "blue" => value.blue,
            "white_point" => value.white_point,
            "min_luminance" => value.min_luminance,
            "max_luminance" => value.max_luminance,
        ],
    )?;
    Ok(Bound::new(py, MasteringDisplay::from_values(values)?)?.into_any())
}

fn content_light_level(py: Python<'_>, value: av::ContentLightLevel) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<ContentLightLevel>(
        py,
        items![py;
            "max_cll" => value.max_cll,
            "max_fall" => value.max_fall,
        ],
    )?;
    Ok(Bound::new(py, ContentLightLevel::from_values(values)?)?.into_any())
}

fn dolby_vision(py: Python<'_>, value: av::DolbyVisionConfig) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<DolbyVisionConfig>(
        py,
        items![py;
            "profile" => value.profile,
            "level" => value.level,
            "rpu_present" => value.rpu_present,
            "el_present" => value.el_present,
            "bl_present" => value.bl_present,
            "bl_signal_compatibility_id" => value.bl_signal_compatibility_id,
        ],
    )?;
    Ok(Bound::new(py, DolbyVisionConfig::from_values(values)?)?.into_any())
}

fn stereo3d(py: Python<'_>, value: av::Stereo3d) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<Stereo3d>(
        py,
        items![py;
            "type" => value.kind,
            "inverted" => value.inverted,
            "view" => value.view,
            "primary_eye" => value.primary_eye,
            "baseline" => value.baseline,
            "horizontal_disparity_adjustment" => rational(py, value.horizontal_disparity_adjustment)?,
            "horizontal_field_of_view" => rational(py, value.horizontal_field_of_view)?,
        ],
    )?;
    Ok(Bound::new(py, Stereo3d::from_values(values)?)?.into_any())
}

fn spherical(py: Python<'_>, value: av::Spherical) -> PyResult<Bound<'_, PyAny>> {
    let bounds = value
        .bounds
        .map(|bounds| PyTuple::new(py, bounds))
        .transpose()?;
    let values = values::<Spherical>(
        py,
        items![py;
            "projection" => value.projection,
            "yaw" => value.yaw,
            "pitch" => value.pitch,
            "roll" => value.roll,
            "bounds" => bounds,
            "padding" => value.padding,
        ],
    )?;
    Ok(Bound::new(py, Spherical::from_values(values)?)?.into_any())
}

fn location(py: Python<'_>, value: av::Location) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<Location>(
        py,
        items![py;
            "latitude" => value.latitude,
            "longitude" => value.longitude,
            "altitude" => value.altitude,
        ],
    )?;
    Ok(Bound::new(py, Location::from_values(values)?)?.into_any())
}

fn chapter(py: Python<'_>, value: av::Chapter) -> PyResult<Bound<'_, PyAny>> {
    let values = values::<Chapter>(
        py,
        items![py;
            "id" => value.id,
            "start" => value.start,
            "end" => value.end,
            "title" => value.title,
            "tags" => tags(py, &value.tags)?,
        ],
    )?;
    Ok(Bound::new(py, Chapter::from_values(values)?)?.into_any())
}

fn stream(py: Python<'_>, value: av::Stream) -> PyResult<Bound<'_, PyAny>> {
    let kind = value.kind();
    let base = values::<Stream>(
        py,
        items![py;
            "index" => value.index,
            "id" => value.id,
            "kind" => kind.as_str(),
            "codec" => value.codec,
            "codec_long_name" => value.codec_long_name,
            "codec_tag" => value.codec_tag,
            "codec_string" => value.codec_string,
            "profile" => value.profile,
            "level" => value.level,
            "level_idc" => value.level_idc,
            "time_base" => rational(py, value.time_base)?,
            "start_time" => value.start_time,
            "start_pts" => value.start_pts,
            "duration" => value.duration,
            "duration_ts" => value.duration_ts,
            "bitrate" => value.bitrate,
            "frame_count" => value.frame_count,
            "size" => value.size,
            "language" => value.language,
            "language_tag" => value.language_tag,
            "title" => value.title,
            "disposition" => disposition(py, value.disposition)?,
            "encrypted" => value.encrypted,
            "attachment" => optional(py, value.attachment, attachment)?,
            "tags" => tags(py, &value.tags)?,
        ],
    )?;
    let base = PyClassInitializer::from(Stream::from_values(base)?);
    let object = match value.details {
        av::StreamDetails::Video(video) => {
            let video = *video;
            let hdr_formats = PyTuple::new(py, video.hdr_formats.iter().map(|f| f.as_str()))?;
            let own = values::<VideoStream>(
                py,
                items![py;
                    "width" => video.width,
                    "height" => video.height,
                    "display_width" => video.display_width,
                    "display_height" => video.display_height,
                    "sample_aspect_ratio" => rational(py, video.sample_aspect_ratio)?,
                    "display_aspect_ratio" => rational(py, video.display_aspect_ratio)?,
                    "rotation" => video.rotation,
                    "mirrored" => video.mirrored,
                    "frame_rate" => video.frame_rate.map(av::Rational::as_f64),
                    "frame_rate_rational" => rational(py, video.frame_rate)?,
                    "base_frame_rate" => rational(py, video.base_frame_rate)?,
                    "guessed_frame_rate" => rational(py, video.guessed_frame_rate)?,
                    "variable_frame_rate" => video.variable_frame_rate,
                    "bit_depth" => video.bit_depth,
                    "chroma_subsampling" => video.chroma_subsampling.map(av::ChromaSubsampling::as_str),
                    "pixel_format" => video.pixel_format,
                    "color_primaries" => video.color_primaries,
                    "color_transfer" => video.color_transfer,
                    "color_space" => video.color_space,
                    "color_range" => video.color_range.map(av::ColorRange::as_str),
                    "hdr_formats" => hdr_formats,
                    "mastering_display" => optional(py, video.mastering_display, mastering_display)?,
                    "content_light_level" => optional(py, video.content_light_level, content_light_level)?,
                    "dolby_vision" => optional(py, video.dolby_vision, dolby_vision)?,
                    "tier" => video.tier.map(av::Tier::as_str),
                    "has_b_frames" => video.has_b_frames,
                    "interlaced" => video.interlaced,
                    "field_order" => video.field_order.map(av::FieldOrder::as_str),
                    "has_alpha" => video.has_alpha,
                    "closed_captions" => video.closed_captions,
                    "stereo3d" => optional(py, video.stereo3d, stereo3d)?,
                    "spherical" => optional(py, video.spherical, spherical)?,
                ],
            )?;
            Bound::new(py, base.add_subclass(VideoStream::from_values(own)?))?.into_any()
        }
        av::StreamDetails::Audio(audio) => {
            let own = values::<AudioStream>(
                py,
                items![py;
                    "sample_rate" => audio.sample_rate,
                    "channels" => audio.channels,
                    "channel_layout" => audio.channel_layout,
                    "bits_per_sample" => audio.bits_per_sample,
                ],
            )?;
            Bound::new(py, base.add_subclass(AudioStream::from_values(own)?))?.into_any()
        }
        av::StreamDetails::Subtitle => {
            let own = PyTuple::empty(py);
            Bound::new(py, base.add_subclass(SubtitleStream::from_values(own)?))?.into_any()
        }
        av::StreamDetails::Data => {
            let own = PyTuple::empty(py);
            Bound::new(py, base.add_subclass(DataStream::from_values(own)?))?.into_any()
        }
        // `StreamDetails` has no other kinds; an attachment stream is the
        // only one left.
        av::StreamDetails::Attachment => {
            let own = PyTuple::empty(py);
            Bound::new(py, base.add_subclass(AttachmentStream::from_values(own)?))?.into_any()
        }
    };
    Ok(object)
}

/// Converts the result of a read function.
pub(crate) fn video_info(py: Python<'_>, info: av::VideoInfo) -> PyResult<Bound<'_, PyAny>> {
    let streams = info
        .streams
        .into_iter()
        .map(|value| stream(py, value))
        .collect::<PyResult<Vec<_>>>()?;
    let pick = |index: Option<usize>| match index.and_then(|index| streams.get(index)) {
        Some(stream) => stream.clone(),
        None => py.None().into_bound(py),
    };
    let video = pick(info.video);
    let audio = pick(info.audio);
    let chapters = info
        .chapters
        .into_iter()
        .map(|value| chapter(py, value))
        .collect::<PyResult<Vec<_>>>()?;
    let base = values::<VideoInfo>(
        py,
        items![py;
            "format" => info.format.as_str(),
            "format_long_name" => info.format_long_name,
            "mime_type" => info.mime_type,
            "codecs" => info.codecs,
            "size" => info.size,
            "truncated" => info.truncated,
            "duration" => info.duration,
            "duration_exact" => info.duration_exact,
            "start_time" => info.start_time,
            "bitrate" => info.bitrate,
            "streams" => PyTuple::new(py, streams)?,
            "video" => video,
            "audio" => audio,
            "tags" => tags(py, &info.tags)?,
            "creation_time" => time(py, info.creation_time)?,
            "modification_time" => time(py, info.modification_time)?,
            "location" => optional(py, info.location, location)?,
            "timecode" => info.timecode,
            "chapters" => PyTuple::new(py, chapters)?,
        ],
    )?;
    let base = PyClassInitializer::from(VideoInfo::from_values(base)?);
    let object = match info.details {
        av::ContainerDetails::Mp4(mp4) => {
            let own = values::<Mp4Info>(
                py,
                items![py;
                    "major_brand" => mp4.major_brand,
                    "minor_version" => mp4.minor_version,
                    "compatible_brands" => PyTuple::new(py, mp4.compatible_brands)?,
                    "fast_start" => mp4.fast_start,
                    "fragmented" => mp4.fragmented,
                    "all_fragments_read" => mp4.all_fragments_read,
                    "timescale" => mp4.timescale,
                ],
            )?;
            Bound::new(py, base.add_subclass(Mp4Info::from_values(own)?))?.into_any()
        }
        av::ContainerDetails::Matroska(mkv) => {
            let own = values::<MatroskaInfo>(
                py,
                items![py;
                    "doc_type" => mkv.doc_type,
                    "doc_type_version" => mkv.doc_type_version,
                    "muxing_app" => mkv.muxing_app,
                    "writing_app" => mkv.writing_app,
                ],
            )?;
            Bound::new(py, base.add_subclass(MatroskaInfo::from_values(own)?))?.into_any()
        }
        av::ContainerDetails::Other => Bound::new(py, base)?.into_any(),
    };
    Ok(object)
}
