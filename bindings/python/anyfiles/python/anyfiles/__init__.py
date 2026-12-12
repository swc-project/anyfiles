"""Detect the format of any file that anyfiles supports.

`detect` tries the detection of each format family (image, video, audio,
font, archive, pdf, office) and returns the first match. See
https://anyfiles.swc.rs/api/anyfiles for the API reference.
"""

from ._capabilities import FormatCapabilities, format_capabilities

# The native extension module `anyfiles._native` implements the API.

from typing import Literal

from ._native import (
    SUPPORTED_FORMATS,
    DetectedFile,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
)

# The name of a format family.
Family = Literal["image", "audio", "video", "font", "archive", "pdf", "office"]

__all__ = [
    "SUPPORTED_FORMATS",
    "DetectedFile",
    "Family",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "FormatCapabilities",
    "format_capabilities",
]
