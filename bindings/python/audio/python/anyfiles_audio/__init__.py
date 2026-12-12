"""High-performance audio processing.

This module is the public API of the anyfiles-audio package. The native
extension module `anyfiles_audio._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._native import (
    DEFAULT_MAX_TAG_BYTES,
    FORMAT_SUPPORT,
    AudioDecodeError,
    AudioInfo,
    AudioLimitError,
    CommonTags,
    DetectedFormat,
    FlacInfo,
    FormatSupport,
    Mp3Info,
    Picture,
    TagBlock,
    TagEntry,
    UnsupportedFormatError,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    read_audio_info,
    read_audio_info_file,
    supported_formats,
)

from ._types import AudioCodec, AudioFormat, PictureType, TagBlockKind, TagKey

__all__ = [
    "AudioCodec",
    "AudioFormat",
    "PictureType",
    "TagBlockKind",
    "TagKey",
    "DEFAULT_MAX_TAG_BYTES",
    "FORMAT_SUPPORT",
    "AudioDecodeError",
    "AudioInfo",
    "AudioLimitError",
    "CommonTags",
    "DetectedFormat",
    "FlacInfo",
    "FormatSupport",
    "Mp3Info",
    "Picture",
    "TagBlock",
    "TagEntry",
    "UnsupportedFormatError",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "read_audio_info",
    "read_audio_info_file",
    "supported_formats",
]
