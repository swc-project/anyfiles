"""Detect image formats, decode and encode PNG and JPEG, compare images,
calculate their SSIM, and resize and crop images.

The comparison gives the same results as pixelmatch. See
https://anyformat.swc.rs/api/image for the API reference.
"""

# The native extension module `anyformat_image._native` implements the API.
# Optional feature packages will connect to the public API here.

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
    JpegEncodeOptions,
    JpegInfo,
    PngDecodeOptions,
    PngEncodeOptions,
    PngInfo,
    RawImage,
    Rect,
    SsimResult,
    UnsupportedFormatError,
    alpha_bounds,
    compare_images,
    crop,
    decode,
    decode_file,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    encode,
    read_image_info,
    read_image_info_file,
    resize,
    ssim,
    supported_formats,
)

# The identifier of an image format, as `detect` returns it.
ImageFormat = Literal["png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"]

# The encode options. The class selects the output format.
EncodeOptions = PngEncodeOptions | JpegEncodeOptions

# The `fit` of `resize`.
ResizeFit = Literal["fill", "inside", "outside"]

# The `filter` of `resize`.
ResizeFilter = Literal["box", "nearest"]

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
    "JpegEncodeOptions",
    "JpegInfo",
    "PngDecodeOptions",
    "PngEncodeOptions",
    "PngInfo",
    "RawImage",
    "Rect",
    "ResizeFilter",
    "ResizeFit",
    "SsimResult",
    "UnsupportedFormatError",
    "alpha_bounds",
    "compare_images",
    "crop",
    "decode",
    "decode_file",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "encode",
    "read_image_info",
    "read_image_info_file",
    "resize",
    "ssim",
    "supported_formats",
]
