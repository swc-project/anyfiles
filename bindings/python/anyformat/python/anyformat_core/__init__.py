"""Detect the format of any file that anyformat supports.

`detect` tries the detection of each format family (image, video, audio,
font, pdf, office) and returns the first match. See
https://anyformat.swc.rs/api/anyformat for the API reference.
"""

# The native extension module `anyformat_core._native` implements the API.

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
Family = Literal["image", "audio", "video", "font", "pdf", "office"]

__all__ = [
    "SUPPORTED_FORMATS",
    "DetectedFile",
    "Family",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
]
