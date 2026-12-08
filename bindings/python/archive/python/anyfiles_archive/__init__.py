"""High-performance archive processing.

This module is the public API of the anyfiles-archive package. The native
extension module `anyfiles_archive._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._native import (
    DetectedFormat,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    supported_formats,
)

__all__ = [
    "DetectedFormat",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "supported_formats",
]
