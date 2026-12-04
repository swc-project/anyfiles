"""High-performance image processing.

This module is the public API of the anyformat-image package. The native
extension module `anyformat_image._native` implements it. Optional feature
packages will connect to the public API here.
"""

from typing import Literal

from ._native import (
    DEFAULT_MAX_PIXELS,
    FORMAT_SUPPORT,
    CompareResult,
    DecodedImage,
    DecodeOptions,
    DetectedFormat,
    FormatSupport,
    ImageDecodeError,
    ImageEncodeError,
    ImageInfo,
    ImageLimitError,
    ImageSizeMismatchError,
    InvalidImageError,
    PngDecodeOptions,
    PngEncodeOptions,
    PngInfo,
    RawImage,
    Rect,
    UnsupportedFormatError,
    compare_images,
    decode,
    detect,
    encode,
    read_image_info,
    supported_formats,
)

# The identifier of an image format, as `detect` returns it.
ImageFormat = Literal["png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"]

# The encode options. A union of the option classes when there is more than
# one output format.
EncodeOptions = PngEncodeOptions

__all__ = [
    "DEFAULT_MAX_PIXELS",
    "FORMAT_SUPPORT",
    "CompareResult",
    "DecodedImage",
    "DecodeOptions",
    "DetectedFormat",
    "EncodeOptions",
    "FormatSupport",
    "ImageFormat",
    "ImageDecodeError",
    "ImageEncodeError",
    "ImageInfo",
    "ImageLimitError",
    "ImageSizeMismatchError",
    "InvalidImageError",
    "PngDecodeOptions",
    "PngEncodeOptions",
    "PngInfo",
    "RawImage",
    "Rect",
    "UnsupportedFormatError",
    "compare_images",
    "decode",
    "detect",
    "encode",
    "read_image_info",
    "supported_formats",
]
