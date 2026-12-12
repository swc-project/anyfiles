"""Detect image formats, decode and encode PNG and JPEG, compare images,
calculate their SSIM, resize and crop images, compute perceptual hashes,
extract color palettes, and reduce the colors of images.

The comparison gives the same results as pixelmatch, the perceptual hashes
give the same results as imagehash, and the palette functions give the same
results as colorthief, node-vibrant, image-q, gifenc, Pillow, colorgram.py,
and extcolors. See
https://anyfiles.swc.rs/api/image for the API reference.
"""

# The native extension module `anyfiles_image._native` implements the
# processing operations. Optional feature packages will connect to the
# public API here.

from __future__ import annotations

from ._codecs import (
    decode,
    decode_file,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    encode,
    read_image_info,
    read_image_info_file,
    supported_formats,
)
from ._common import (
    DEFAULT_MAX_PIXELS,
    ColorDistance,
    DitherKernel,
    HashAlgorithm,
    HashWavelet,
    ImageDecodeError,
    ImageEncodeError,
    ImageFormat,
    ImageLimitError,
    ImageQualityError,
    ImageSizeMismatchError,
    InvalidImageError,
    PaletteAlgorithmName,
    Preset,
    ResizeFilter,
    ResizeFit,
    SwatchRole,
    UnsupportedFormatError,
    _rebuild_options,
)
from ._compare import CompareResult, SsimResult, compare_images, ssim
from ._hash import (
    HashSpec,
    ImageHash,
    _rebuild_hash_spec,
    _rebuild_image_hash,
    hash_distance,
    hash_image,
)
from ._palette import (
    apply_palette,
    extract_palette,
    extract_swatches,
    nearest_color,
    quantize,
    remap_palette,
    select_swatches,
)
from ._palette_options import (
    DitherOptions,
    ExtcolorsOptions,
    MmcqOptions,
    PaletteAlgorithm,
    PnnOptions,
    Posterize,
    RgbQuantOptions,
    SwatchTargets,
    WuOptions,
)
from ._palette_types import (
    SWATCH_ROLES,
    WEB_PALETTE,
    ColorInput,
    Hsl,
    IndexedImage,
    NearestColorResult,
    PaletteColor,
    Rgb,
    Swatch,
    Swatches,
    _indexed_image,
    _palette_color,
    _swatch,
    _swatches,
)
from ._transform import alpha_bounds, crop, resize, resize_dimensions
from ._types import (
    FORMAT_SUPPORT,
    DecodedImage,
    DecodeOptions,
    DetectedFormat,
    EncodeOptions,
    FormatSupport,
    ImageInfo,
    JpegEncodeOptions,
    JpegInfo,
    PngDecodeOptions,
    PngEncodeOptions,
    PngInfo,
    RawImage,
    Rect,
)

__all__ = [
    "DEFAULT_MAX_PIXELS",
    "FORMAT_SUPPORT",
    "SWATCH_ROLES",
    "WEB_PALETTE",
    "ColorDistance",
    "ColorInput",
    "CompareResult",
    "DecodedImage",
    "DecodeOptions",
    "DetectedFormat",
    "DitherKernel",
    "DitherOptions",
    "EncodeOptions",
    "ExtcolorsOptions",
    "FormatSupport",
    "HashAlgorithm",
    "HashSpec",
    "HashWavelet",
    "Hsl",
    "ImageFormat",
    "ImageDecodeError",
    "ImageEncodeError",
    "ImageHash",
    "ImageInfo",
    "ImageLimitError",
    "ImageQualityError",
    "ImageSizeMismatchError",
    "IndexedImage",
    "InvalidImageError",
    "JpegEncodeOptions",
    "JpegInfo",
    "MmcqOptions",
    "NearestColorResult",
    "PaletteAlgorithm",
    "PaletteAlgorithmName",
    "PaletteColor",
    "PngDecodeOptions",
    "PngEncodeOptions",
    "PngInfo",
    "PnnOptions",
    "Posterize",
    "Preset",
    "RawImage",
    "Rect",
    "ResizeFilter",
    "ResizeFit",
    "Rgb",
    "RgbQuantOptions",
    "SsimResult",
    "Swatch",
    "SwatchRole",
    "SwatchTargets",
    "Swatches",
    "UnsupportedFormatError",
    "WuOptions",
    "alpha_bounds",
    "apply_palette",
    "compare_images",
    "crop",
    "decode",
    "decode_file",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "encode",
    "extract_palette",
    "extract_swatches",
    "hash_distance",
    "hash_image",
    "nearest_color",
    "quantize",
    "read_image_info",
    "read_image_info_file",
    "remap_palette",
    "resize",
    "resize_dimensions",
    "select_swatches",
    "ssim",
    "supported_formats",
]

# Keep public classes, functions, exceptions, and pickle helpers reporting
# `anyfiles_image` as their defining module so `type(x).__module__`, error
# messages, and pickle wire compatibility remain unchanged.
for _export_name in (
    *__all__,
    "_indexed_image",
    "_palette_color",
    "_rebuild_hash_spec",
    "_rebuild_image_hash",
    "_rebuild_options",
    "_swatch",
    "_swatches",
):
    _export = globals()[_export_name]
    if (isinstance(_export, type) or callable(_export)) and getattr(
        _export, "__module__", ""
    ).startswith("anyfiles_image."):
        _export.__module__ = __name__
del _export_name, _export
