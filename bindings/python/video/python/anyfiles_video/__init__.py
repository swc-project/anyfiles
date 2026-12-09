"""High-performance video processing.

This module is the public API of the anyfiles-video package. The native
extension module `anyfiles_video._native` implements it. Optional feature
packages will connect to the public API here.
"""

from typing import Literal, Protocol, Union

from ._native import (
    DEFAULT_MAX_HEADER_BYTES,
    DEFAULT_PROBE_SIZE,
    FORMAT_SUPPORT,
    Attachment,
    AttachmentStream,
    AudioStream,
    Chapter,
    ContentLightLevel,
    DataStream,
    DetectedFile,
    DetectedFormat,
    Disposition,
    DolbyVisionConfig,
    FormatSupport,
    Location,
    MasteringDisplay,
    MatroskaInfo,
    Mp4Info,
    Spherical,
    Stereo3d,
    Stream,
    SubtitleStream,
    UnsupportedFormatError,
    VideoDecodeError,
    VideoError,
    VideoInfo,
    VideoLimitError,
    VideoStream,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    read_video_info,
    read_video_info_file,
    read_video_info_source,
    read_video_info_stream,
    supported_formats,
)

# The type aliases and the protocol of the type stub, also at run time.

VideoFormat = Literal["mp4", "mov", "3gp", "webm", "mkv", "avi", "flv", "ts", "mpg"]
StreamKind = Literal["video", "audio", "subtitle", "data", "attachment"]
HdrFormat = Literal["hdr10", "hdr10+", "hlg", "dolby-vision"]
FieldOrder = Literal["progressive", "tt", "bb", "tb", "bt"]
Stereo3dView = Literal["packed", "left", "right", "unspecified"]
Stereo3dEye = Literal["none", "left", "right"]
Stereo3dType = Literal[
    "2D",
    "side by side",
    "top and bottom",
    "frame alternate",
    "checkerboard",
    "side by side (quincunx subsampling)",
    "interleaved lines",
    "interleaved columns",
    "unspecified",
]
AnyStream = Union[VideoStream, AudioStream, SubtitleStream, DataStream, AttachmentStream]


class ReadableBinary(Protocol):
    """A binary file object. `seek`, `tell`, and `seekable` are optional."""

    def read(self, size: int = ..., /) -> bytes: ...


__all__ = [
    "DEFAULT_MAX_HEADER_BYTES",
    "DEFAULT_PROBE_SIZE",
    "FORMAT_SUPPORT",
    "AnyStream",
    "Attachment",
    "AttachmentStream",
    "AudioStream",
    "Chapter",
    "ContentLightLevel",
    "DataStream",
    "DetectedFile",
    "DetectedFormat",
    "Disposition",
    "DolbyVisionConfig",
    "FieldOrder",
    "FormatSupport",
    "HdrFormat",
    "Location",
    "MasteringDisplay",
    "MatroskaInfo",
    "Mp4Info",
    "ReadableBinary",
    "Spherical",
    "Stereo3d",
    "Stereo3dEye",
    "Stereo3dType",
    "Stereo3dView",
    "Stream",
    "StreamKind",
    "SubtitleStream",
    "UnsupportedFormatError",
    "VideoDecodeError",
    "VideoError",
    "VideoFormat",
    "VideoInfo",
    "VideoLimitError",
    "VideoStream",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "read_video_info",
    "read_video_info_file",
    "read_video_info_source",
    "read_video_info_stream",
    "supported_formats",
]
