"""Detect image formats, decode and encode PNG and JPEG, compare images,
calculate their SSIM, resize and crop images, and compute perceptual hashes.

The comparison gives the same results as pixelmatch, and the perceptual
hashes give the same results as imagehash. See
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
    HashSpec,
    ImageDecodeError,
    ImageEncodeError,
    ImageHash,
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
    hash_distance,
    hash_image,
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

# The `algorithm` of `hash_image`: the name of the imagehash function.
HashAlgorithm = Literal[
    "average_hash", "phash", "phash_simple", "dhash", "dhash_vertical", "whash", "colorhash"
]

# The `wavelet` of `whash`.
HashWavelet = Literal["haar", "db4"]

__all__ = [
    "DEFAULT_MAX_PIXELS",
    "FORMAT_SUPPORT",
    "CompareResult",
    "DecodedImage",
    "DecodeOptions",
    "DetectedFormat",
    "EncodeOptions",
    "FormatSupport",
    "HashAlgorithm",
    "HashSpec",
    "HashWavelet",
    "ImageFormat",
    "ImageDecodeError",
    "ImageEncodeError",
    "ImageHash",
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
    "hash_distance",
    "hash_image",
    "read_image_info",
    "read_image_info_file",
    "resize",
    "ssim",
    "supported_formats",
]
