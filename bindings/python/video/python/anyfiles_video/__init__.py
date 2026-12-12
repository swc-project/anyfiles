"""High-performance video processing.

This module is the public API of the anyfiles-video package. The native
extension module `anyfiles_video._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._movie import VideoInfo, VideoTrack, read_video_info, read_video_info_file
from ._native import (
    DetectedFormat,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    supported_formats,
)

__all__ = [
    "VideoInfo",
    "VideoTrack",
    "read_video_info",
    "read_video_info_file",
    "DetectedFormat",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "supported_formats",
]
