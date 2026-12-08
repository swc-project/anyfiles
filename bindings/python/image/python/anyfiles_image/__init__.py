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

import collections
import collections.abc
import io
import operator
import os
from typing import Any, BinaryIO, Literal, Sequence

from ._native import invoke as _invoke

_OP_DETECT = 0
_OP_DETECT_PREFIX_LEN = 1
_OP_DETECT_FILE = 2
_OP_FORMAT_SUPPORT = 3
_OP_READ_IMAGE_INFO = 4
_OP_READ_IMAGE_INFO_FILE = 5
_OP_DECODE = 6
_OP_DECODE_FILE = 7
_OP_ENCODE = 8
_OP_COMPARE_IMAGES = 9
_OP_SSIM = 10
_OP_RESIZE = 11
_OP_CROP = 12
_OP_ALPHA_BOUNDS = 13
_OP_HASH_IMAGE = 14
_OP_HASH_FROM_HEX = 15
_OP_HASH_DISTANCE = 16
_OP_EXTRACT_PALETTE = 17
_OP_EXTRACT_SWATCHES = 18
_OP_SELECT_SWATCHES = 19
_OP_APPLY_PALETTE = 20
_OP_QUANTIZE = 21
_OP_NEAREST_COLOR = 22
_OP_INDEXED_IMAGE = 23
_OP_REMAP_PALETTE = 24
_OP_ENCODE_INDEXED = 25

DEFAULT_MAX_PIXELS = 16384 * 16384
_MAX_DIMENSION = (1 << 31) - 1
_MAX_U32 = (1 << 32) - 1
_MAX_U64 = (1 << 64) - 1
_MAX_HASH_SIZE = 256
_MAX_HASH_IMAGE_SIZE = 4096
_MAX_BIN_BITS = 16
# The largest value of `colors` of the palette functions: 2^31 - 1.
_MAX_COLORS = (1 << 31) - 1

# Enum tables matching `T::ALL` in `crates/anyfiles_image`.
_PIXEL_FORMATS = ("rgba8",)
_ORIENTATIONS = ("apply", "ignore")
_PNG_COLOR_TYPES = ("rgba", "rgb", "gray", "gray-alpha", "auto", "indexed")
_PNG_COMPRESSIONS = ("none", "fastest", "fast", "balanced", "high")
_PNG_FILTERS = ("adaptive", "none", "sub", "up", "average", "paeth")
_JPEG_SUBSAMPLINGS = ("4:4:4", "4:2:2", "4:2:0")
_JPEG_COLOR_TYPES = ("rgb", "gray")
_COMPARE_ALGORITHMS = ("pixelmatch8", "pixelmatch7", "pixelmatch6")
_RESIZE_FITS = ("fill", "inside", "outside")
_RESIZE_FILTERS = ("box", "nearest", "jimp")
_HASH_ALGORITHMS = (
    "average_hash",
    "phash",
    "phash_simple",
    "dhash",
    "dhash_vertical",
    "whash",
    "colorhash",
)
_HASH_WAVELETS = ("haar", "db4")
_PRESETS = (
    "colorthief3",
    "colorthief2",
    "colorthief-py",
    "node-vibrant",
    "image-q",
    "gifenc",
    "pillow",
    "colorgram",
    "extcolors",
)
_COLOR_DISTANCES = (
    "euclidean",
    "euclidean-bt709",
    "euclidean-bt709-noalpha",
    "manhattan",
    "manhattan-bt709",
    "manhattan-nommyde",
    "cie94-textiles",
    "cie94-graphic-arts",
    "ciede2000",
    "color-metric",
    "pngquant",
)
_DITHER_KERNELS = (
    "none",
    "floyd-steinberg",
    "false-floyd-steinberg",
    "stucki",
    "atkinson",
    "jarvis",
    "burkes",
    "sierra",
    "two-sierra",
    "sierra-lite",
    "riemersma",
)
# The tables of `src/palette.rs`.
_PALETTE_SORTS = ("none", "population")
_QUANTIZE_SORTS = ("none", "population", "transparent-first")
_FALLBACKS = ("none", "colorthief")
_MAPPINGS = ("nearest", "algorithm")
_MMCQ_VARIANTS = ("colorthief", "colorthief-legacy", "colorthief-py", "node-vibrant")
_MMCQ_COLOR_SPACES = ("rgb", "oklch")
_RGBQUANT_HISTOGRAMS = ("min-pop", "top-pop")
_PNN_BINS = ("rgb565", "rgb444")
_PNG_FILE_COLOR_TYPES = ("gray", "gray-alpha", "rgb", "rgba", "indexed")
_SWATCH_GENERATORS = ("node-vibrant", "colorthief3")

_ORIENTATION_INDEX = {name: i for i, name in enumerate(_ORIENTATIONS)}
_PNG_COLOR_TYPE_INDEX = {name: i for i, name in enumerate(_PNG_COLOR_TYPES)}
_PNG_COMPRESSION_INDEX = {name: i for i, name in enumerate(_PNG_COMPRESSIONS)}
_PNG_FILTER_INDEX = {name: i for i, name in enumerate(_PNG_FILTERS)}
_JPEG_SUBSAMPLING_INDEX = {name: i for i, name in enumerate(_JPEG_SUBSAMPLINGS)}
_JPEG_COLOR_TYPE_INDEX = {name: i for i, name in enumerate(_JPEG_COLOR_TYPES)}
_COMPARE_ALGORITHM_INDEX = {name: i for i, name in enumerate(_COMPARE_ALGORITHMS)}
_RESIZE_FIT_INDEX = {name: i for i, name in enumerate(_RESIZE_FITS)}
_RESIZE_FILTER_INDEX = {name: i for i, name in enumerate(_RESIZE_FILTERS)}
_HASH_ALGORITHM_INDEX = {name: i for i, name in enumerate(_HASH_ALGORITHMS)}
_HASH_WAVELET_INDEX = {name: i for i, name in enumerate(_HASH_WAVELETS)}
_PRESET_INDEX = {name: i for i, name in enumerate(_PRESETS)}
_COLOR_DISTANCE_INDEX = {name: i for i, name in enumerate(_COLOR_DISTANCES)}
_DITHER_KERNEL_INDEX = {name: i for i, name in enumerate(_DITHER_KERNELS)}
_PALETTE_SORT_INDEX = {name: i for i, name in enumerate(_PALETTE_SORTS)}
_QUANTIZE_SORT_INDEX = {name: i for i, name in enumerate(_QUANTIZE_SORTS)}
_FALLBACK_INDEX = {name: i for i, name in enumerate(_FALLBACKS)}
_MAPPING_INDEX = {name: i for i, name in enumerate(_MAPPINGS)}
_MMCQ_VARIANT_INDEX = {name: i for i, name in enumerate(_MMCQ_VARIANTS)}
_MMCQ_COLOR_SPACE_INDEX = {name: i for i, name in enumerate(_MMCQ_COLOR_SPACES)}
_RGBQUANT_HISTOGRAM_INDEX = {name: i for i, name in enumerate(_RGBQUANT_HISTOGRAMS)}
_PNN_BIN_INDEX = {name: i for i, name in enumerate(_PNN_BINS)}
_PNG_FILE_COLOR_TYPE_INDEX = {name: i for i, name in enumerate(_PNG_FILE_COLOR_TYPES)}
_SWATCH_GENERATOR_INDEX = {name: i for i, name in enumerate(_SWATCH_GENERATORS)}


# ---------------------------------------------------------------------------
# Exceptions
# ---------------------------------------------------------------------------


class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None


class ImageDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None


class ImageEncodeError(ValueError):
    """The encoder cannot encode the image with the options."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None


class ImageLimitError(ValueError):
    """The image has more pixels than `max_pixels` allows, or an operation needs more memory than its limit, for example the tables of Wu's quantizer."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None


class InvalidImageError(ValueError):
    """The dimensions or the pixel data of a raw image are not valid."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None


class ImageSizeMismatchError(ValueError):
    """The two images have different dimensions."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None
    expected: tuple[int, int]
    actual: tuple[int, int]


class ImageQualityError(ValueError):
    """The result does not reach `quality_min`."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    index: int | None = None
    quality: float
    quality_min: float


# ---------------------------------------------------------------------------
# Validation helpers
# ---------------------------------------------------------------------------


def _one_of(names: tuple[str, ...]) -> str:
    quoted = [f"'{name}'" for name in names]
    if len(quoted) <= 1:
        return "".join(quoted)
    if len(quoted) == 2:
        return f"{quoted[0]} or {quoted[1]}"
    return f"{', '.join(quoted[:-1])}, or {quoted[-1]}"


def _parse_name(option: str, value: Any, names: tuple[str, ...], index: dict[str, int]) -> int:
    if not isinstance(value, str):
        raise TypeError(f"{option} must be a str, not {type(value).__name__}")
    code = index.get(value)
    if code is None:
        raise ValueError(f"{option} must be {_one_of(names)}, not '{value}'")
    return code


def _parse_bool(option: str, value: Any) -> bool:
    if not isinstance(value, bool):
        raise TypeError(f"{option} must be a bool, not {type(value).__name__}")
    return value


def _parse_int(option: str, value: Any) -> int:
    if isinstance(value, bool):
        raise TypeError(f"{option} must be an integer, not bool")
    return operator.index(value)


def _positive_int(option: str, value: Any, maximum: int) -> int:
    n = _parse_int(option, value)
    if not (1 <= n <= maximum):
        raise ValueError(f"{option} must be an integer from 1 to {maximum}")
    return n


def _int_in_range(option: str, value: Any, minimum: int, maximum: int) -> int:
    n = _parse_int(option, value)
    if not (minimum <= n <= maximum):
        raise ValueError(f"{option} must be an integer from {minimum} to {maximum}")
    return n


def _dimension(name: str, value: Any) -> int:
    n = _parse_int(name, value)
    if not (1 <= n <= _MAX_DIMENSION):
        raise InvalidImageError(
            f"invalid image: {name} must be an integer from 1 to {_MAX_DIMENSION}, not {n}"
        )
    return n


def _fraction(option: str, value: Any) -> float:
    if isinstance(value, (str, bytes, bytearray)):
        raise TypeError(f"{option} must be a number, not {type(value).__name__}")
    try:
        return float(value)
    except OverflowError:
        raise ValueError(f"{option} must be from 0 to 1") from None


def _bytes_of(data: Any) -> bytes:
    if isinstance(data, bytes):
        return data
    if isinstance(data, str):
        raise TypeError("expected a bytes-like object, not str")
    try:
        view = memoryview(data)
    except TypeError:
        raise TypeError(f"expected a bytes-like object, not {type(data).__name__}") from None
    try:
        return view.tobytes()
    finally:
        view.release()


def _parse_color(option: str, value: Any) -> tuple[int, int, int] | None:
    if value is None:
        return None
    message = f"{option} must be a sequence of three integers from 0 to 255"
    if isinstance(value, str):
        raise TypeError(message)
    try:
        iterator = iter(value)
    except TypeError:
        raise TypeError(message) from None
    channels: list[int] = []
    item_err: str | None = None
    for item in iterator:
        if len(channels) == 3:
            raise ValueError(message)
        if item_err is None:
            try:
                channel = operator.index(item)
            except TypeError:
                item_err = "type"
                channels.append(0)
            else:
                if 0 <= channel <= 255:
                    channels.append(channel)
                else:
                    item_err = "value"
                    channels.append(0)
        else:
            channels.append(0)
    if len(channels) != 3:
        raise ValueError(message)
    if item_err == "value":
        raise ValueError(message)
    if item_err == "type":
        raise TypeError(message)
    return (channels[0], channels[1], channels[2])


def _parse_formats(names: Any) -> tuple[int, ...] | None:
    if names is None:
        return None
    message = "formats must be a sequence of format names, for example ['png']"
    if isinstance(names, str):
        raise TypeError(f"{message}, not a string")
    try:
        iterator = iter(names)
    except TypeError:
        raise TypeError(message) from None
    codes: list[int] = []
    for item in iterator:
        if not isinstance(item, str):
            raise TypeError(message)
        code = _FORMAT_INDEX.get(item)
        if code is None:
            raise ValueError(f"unknown image format '{item}'")
        codes.append(code)
    return tuple(codes)


def _check_decode_options(decode: Any) -> tuple[Any, ...] | None:
    if decode is None:
        return None
    if not isinstance(decode, DecodeOptions):
        raise TypeError(f"decode must be a DecodeOptions, not {type(decode).__name__}")
    return decode._to_native()


def _encode_options_native(options: Any) -> tuple[Any, ...]:
    if isinstance(options, PngEncodeOptions):
        return options._to_native()
    if isinstance(options, JpegEncodeOptions):
        return options._to_native()
    raise TypeError(
        "options must be encode options, for example PngEncodeOptions() or JpegEncodeOptions()"
    )


def _parse_output_option(option: str, value: Any) -> Any:
    if value is None:
        return None
    if isinstance(value, str):
        if value != "raw":
            raise ValueError(f"{option} must be 'raw', encode options, or None, not '{value}'")
        return True
    return _encode_options_native(value)


def _item_format(view: memoryview) -> str:
    """The struct format of one item, without the byte order prefix."""
    return view.format.lstrip("@=<>!|")


def _pixels_of_view(name: str, view: memoryview) -> tuple[int, int, bytes]:
    """Converts a buffer with 2 or 3 dimensions, for example a NumPy image,
    to rgba8 pixels. The shape is `(height, width)` for gray, or
    `(height, width, channels)` for gray (1), gray and alpha (2), RGB (3),
    or RGBA (4). A missing alpha is 255."""
    shape = view.shape or ()
    channels = 1 if len(shape) == 2 else (shape[2] if len(shape) == 3 else 0)
    if channels not in (1, 2, 3, 4):
        raise InvalidImageError(
            f"invalid image: {name} must be an array with the shape (height, width) or "
            f"(height, width, channels) with 1 to 4 channels, not {tuple(shape)}"
        )
    if _item_format(view) != "B":
        raise TypeError(
            f"{name} must be an array of uint8 pixels, not an array with the buffer format "
            f"'{view.format}'; convert it with array.astype(numpy.uint8)"
        )
    h = _dimension("height", shape[0])
    w = _dimension("width", shape[1])
    # `tobytes` copies in row-major order, also for a strided array. The copy
    # also protects the pixels from a change while the GIL is released.
    data = view.tobytes()
    if channels == 4:
        return (w, h, data)
    out = bytearray(b"\xff") * (w * h * 4)
    if channels == 3:
        out[0::4] = data[0::3]
        out[1::4] = data[1::3]
        out[2::4] = data[2::3]
    else:
        gray = data[0::channels]
        out[0::4] = gray
        out[1::4] = gray
        out[2::4] = gray
        if channels == 2:
            out[3::4] = data[1::2]
    return (w, h, bytes(out))


def _array_pixels(name: str, value: Any) -> tuple[int, int, bytes] | None:
    """Returns the rgba8 pixels of an array with 2 or more dimensions, or
    None when `value` is not such an array."""
    if isinstance(value, (bytes, bytearray, str)):
        return None
    try:
        view = memoryview(value)
    except TypeError:
        return None
    try:
        if view.ndim < 2:
            return None
        return _pixels_of_view(name, view)
    finally:
        view.release()


def _input_native(value: Any, name: str = "image") -> Any:
    """Extracts an input image: a `RawImage`, an array of pixels, or the
    bytes of an encoded file."""
    if isinstance(value, RawImage):
        return (value._width, value._height, value._data)
    pixels = _array_pixels(name, value)
    if pixels is not None:
        return pixels
    return _bytes_of(value)


def _numpy_array(data: bytes, shape: tuple[int, ...], dtype: Any, copy: bool | None) -> Any:
    """Implements `__array__`: a read-only uint8 view of `data`, or a copy."""
    import numpy

    array = numpy.frombuffer(data, dtype=numpy.uint8).reshape(shape)
    if dtype is None or numpy.dtype(dtype) == array.dtype:
        return array.copy() if copy else array
    if copy is False:
        raise ValueError(f"the conversion of uint8 pixels to {numpy.dtype(dtype)} needs a copy")
    return array.astype(dtype)


# ---------------------------------------------------------------------------
# Classes
# ---------------------------------------------------------------------------


class _Frozen:
    __slots__ = ()

    def __setattr__(self, name: str, value: Any) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")


class DetectedFormat(_Frozen):
    """A format identified by `detect`."""

    __slots__ = ("_format", "_mime_type")

    def __new__(cls, *args: Any, **kwargs: Any) -> DetectedFormat:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_native(cls, raw: tuple[str, str]) -> DetectedFormat:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_format", raw[0])
        object.__setattr__(obj, "_mime_type", raw[1])
        return obj

    @property
    def format(self) -> ImageFormat:
        """The stable lowercase identifier of the format, for example `"png"`."""
        return self._format  # type: ignore[return-value]

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""
        return self._mime_type

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, DetectedFormat):
            return NotImplemented
        return self._format == other._format and self._mime_type == other._mime_type

    def __hash__(self) -> int:
        return hash((self._format, self._mime_type))

    def __repr__(self) -> str:
        return f"DetectedFormat(format='{self._format}', mime_type='{self._mime_type}')"


class FormatSupport(_Frozen):
    """The operations that are available for a format."""

    __slots__ = ("_format", "_mime_type", "_read_info", "_decode", "_encode")

    def __new__(cls, *args: Any, **kwargs: Any) -> FormatSupport:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_native(cls, raw: tuple[str, str, bool, bool, bool]) -> FormatSupport:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_format", raw[0])
        object.__setattr__(obj, "_mime_type", raw[1])
        object.__setattr__(obj, "_read_info", raw[2])
        object.__setattr__(obj, "_decode", raw[3])
        object.__setattr__(obj, "_encode", raw[4])
        return obj

    @property
    def format(self) -> ImageFormat:
        """The format."""
        return self._format  # type: ignore[return-value]

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
        return self._mime_type

    @property
    def read_info(self) -> bool:
        """`read_image_info` can read files of the format."""
        return self._read_info

    @property
    def decode(self) -> bool:
        """`decode` can decode files of the format."""
        return self._decode

    @property
    def encode(self) -> bool:
        """`encode` can encode files of the format."""
        return self._encode

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, FormatSupport):
            return NotImplemented
        return (
            self._format == other._format
            and self._mime_type == other._mime_type
            and self._read_info == other._read_info
            and self._decode == other._decode
            and self._encode == other._encode
        )

    def __repr__(self) -> str:
        return (
            f"FormatSupport(format='{self._format}', read_info={self._read_info}, "
            f"decode={self._decode}, encode={self._encode})"
        )


class RawImage(_Frozen):
    """A decoded image: pixels in memory, not an encoded file.

    "rgba8" is 8-bit RGBA, non-premultiplied, row-major, with no padding
    between rows. The constructor copies `data` unless it is `bytes`, and
    checks that it has `width * height * 4` bytes.
    """

    __slots__ = ("_width", "_height", "_pixel_format", "_data")

    def __init__(
        self,
        width: int,
        height: int,
        data: Any,
        pixel_format: Literal["rgba8"] | None = "rgba8",
    ) -> None:
        w = _dimension("width", width)
        h = _dimension("height", height)
        if pixel_format is not None:
            _parse_name("pixel_format", pixel_format, _PIXEL_FORMATS, {"rgba8": 0})
        raw = _bytes_of(data)
        expected = w * h * 4
        if len(raw) != expected:
            raise InvalidImageError(
                f"invalid image: the data of a {w}x{h} rgba8 image must have {expected} bytes, not {len(raw)}"
            )
        object.__setattr__(self, "_width", w)
        object.__setattr__(self, "_height", h)
        object.__setattr__(self, "_pixel_format", "rgba8")
        object.__setattr__(self, "_data", raw)

    @classmethod
    def _from_native(cls, raw: tuple[int, int, bytes]) -> RawImage:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_width", raw[0])
        object.__setattr__(obj, "_height", raw[1])
        object.__setattr__(obj, "_pixel_format", "rgba8")
        object.__setattr__(obj, "_data", raw[2])
        return obj

    @staticmethod
    def from_array(array: Any) -> RawImage:
        """Makes a raw image from an array of `uint8` pixels, for example a
        NumPy array. The shape is `(height, width)` or `(height, width, 1)`
        for gray, `(height, width, 2)` for gray and alpha,
        `(height, width, 3)` for RGB, or `(height, width, 4)` for RGBA. A
        missing alpha is 255. The array can be non-contiguous. The function
        copies the pixels.
        """
        try:
            view = memoryview(array)
        except TypeError:
            raise TypeError(
                f"array must be an array of pixels, for example a NumPy array, not {type(array).__name__}"
            ) from None
        try:
            return RawImage._from_native(_pixels_of_view("array", view))
        finally:
            view.release()

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the pixels as a NumPy array with the shape
        `(height, width, 4)` and the type `uint8`. Without a copy, the array
        is read-only and shares the memory of `data`."""
        return _numpy_array(self._data, (self._height, self._width, 4), dtype, copy)

    @property
    def width(self) -> int:
        """The width in pixels."""
        return self._width

    @property
    def height(self) -> int:
        """The height in pixels."""
        return self._height

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format."""
        return self._pixel_format  # type: ignore[return-value]

    @property
    def data(self) -> bytes:
        """The pixel data."""
        return self._data

    def __repr__(self) -> str:
        return f"RawImage(width={self._width}, height={self._height}, pixel_format='{self._pixel_format}')"


class ImageInfo(_Frozen):
    """The header and the metadata of an encoded image."""

    __slots__ = (
        "_format",
        "_mime_type",
        "_width",
        "_height",
        "_has_alpha",
        "_frame_count",
        "_orientation",
        "_has_icc_profile",
    )

    def __new__(cls, *args: Any, **kwargs: Any) -> ImageInfo:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def format(self) -> ImageFormat:
        """The format of the file."""
        return self._format  # type: ignore[return-value]

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
        return self._mime_type

    @property
    def width(self) -> int:
        """The width that the file stores, before the orientation is applied."""
        return self._width

    @property
    def height(self) -> int:
        """The height that the file stores, before the orientation is applied."""
        return self._height

    @property
    def has_alpha(self) -> bool:
        """The image has an alpha channel or a tRNS chunk."""
        return self._has_alpha

    @property
    def frame_count(self) -> int:
        """The number of frames, pages, or sub-images. 1 for a still image."""
        return self._frame_count

    @property
    def orientation(self) -> int:
        """The EXIF orientation from 1 to 8. 1 when the file has no orientation."""
        return self._orientation

    @property
    def has_icc_profile(self) -> bool:
        """The file contains an ICC profile."""
        return self._has_icc_profile

    def __repr__(self) -> str:
        return f"ImageInfo(format='{self._format}', width={self._width}, height={self._height})"


class PngInfo(ImageInfo):
    """The info of a PNG file."""

    __slots__ = ("_bit_depth", "_color_type", "_interlaced", "_gamma")

    @property
    def bit_depth(self) -> int:
        """The bit depth of each sample: 1, 2, 4, 8, or 16."""
        return self._bit_depth

    @property
    def color_type(self) -> Literal["gray", "gray-alpha", "rgb", "rgba", "indexed"]:
        """The color type of the file."""
        return self._color_type  # type: ignore[return-value]

    @property
    def interlaced(self) -> bool:
        """The file uses Adam7 interlacing."""
        return self._interlaced

    @property
    def gamma(self) -> float | None:
        """The value of the gAMA chunk, or None when there is none or its value is 0."""
        return self._gamma

    def __repr__(self) -> str:
        return (
            f"PngInfo(width={self._width}, height={self._height}, "
            f"bit_depth={self._bit_depth}, color_type='{self._color_type}')"
        )


class JpegInfo(ImageInfo):
    """The info of a JPEG file."""

    __slots__ = ("_progressive", "_color_space")

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""
        return self._progressive

    @property
    def color_space(self) -> Literal["gray", "ycbcr", "rgb", "cmyk", "ycck"]:
        """The color space of the samples: "gray", "ycbcr", "rgb", "cmyk", or "ycck"."""
        return self._color_space  # type: ignore[return-value]

    def __repr__(self) -> str:
        return (
            f"JpegInfo(width={self._width}, height={self._height}, "
            f"progressive={self._progressive}, color_space='{self._color_space}')"
        )


def _info_from_native(raw: tuple[Any, ...]) -> ImageInfo:
    fmt, mime_type, width, height, has_alpha, frame_count, orientation, has_icc_profile, details = raw
    if details is None:
        obj: ImageInfo = object.__new__(ImageInfo)
    elif details[0] == 0:
        obj = object.__new__(PngInfo)
        object.__setattr__(obj, "_bit_depth", details[1])
        object.__setattr__(obj, "_color_type", details[2])
        object.__setattr__(obj, "_interlaced", details[3])
        object.__setattr__(obj, "_gamma", details[4])
    else:
        obj = object.__new__(JpegInfo)
        object.__setattr__(obj, "_progressive", details[1])
        object.__setattr__(obj, "_color_space", details[2])
    object.__setattr__(obj, "_format", fmt)
    object.__setattr__(obj, "_mime_type", mime_type)
    object.__setattr__(obj, "_width", width)
    object.__setattr__(obj, "_height", height)
    object.__setattr__(obj, "_has_alpha", has_alpha)
    object.__setattr__(obj, "_frame_count", frame_count)
    object.__setattr__(obj, "_orientation", orientation)
    object.__setattr__(obj, "_has_icc_profile", has_icc_profile)
    return obj


class DecodedImage(RawImage):
    """A decoded image and the metadata of its file."""

    __slots__ = ("_info",)

    def __new__(cls, *args: Any, **kwargs: Any) -> DecodedImage:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_decoded_native(cls, raw: tuple[int, int, bytes, tuple[Any, ...]]) -> DecodedImage:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_width", raw[0])
        object.__setattr__(obj, "_height", raw[1])
        object.__setattr__(obj, "_pixel_format", "rgba8")
        object.__setattr__(obj, "_data", raw[2])
        object.__setattr__(obj, "_info", _info_from_native(raw[3]))
        return obj

    @property
    def info(self) -> ImageInfo:
        """The metadata of the file."""
        return self._info

    def __repr__(self) -> str:
        return f"DecodedImage(width={self._width}, height={self._height}, pixel_format='{self._pixel_format}')"


class PngDecodeOptions(_Frozen):
    """Decode options for PNG files."""

    __slots__ = ("_check_crc",)

    def __init__(self, *, check_crc: bool | None = True) -> None:
        value = True if check_crc is None else _parse_bool("check_crc", check_crc)
        object.__setattr__(self, "_check_crc", value)

    @property
    def check_crc(self) -> bool:
        """True: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
        chunk with a bad CRC. False: use every chunk without a CRC check."""
        return self._check_crc

    def __repr__(self) -> str:
        return f"PngDecodeOptions(check_crc={self._check_crc})"


def _build_decode_options(
    formats: Any,
    max_pixels: Any,
    orientation: Any,
    pixel_format: Any,
    png: Any,
) -> tuple[tuple[int, ...] | None, int, int | None, bool]:
    fmt_codes = _parse_formats(formats)
    mp = DEFAULT_MAX_PIXELS if max_pixels is None else _positive_int("max_pixels", max_pixels, _MAX_U64)
    # None is "apply", or "ignore" when a preset of a palette function sets it.
    orient = (
        None
        if orientation is None
        else _parse_name("orientation", orientation, _ORIENTATIONS, _ORIENTATION_INDEX)
    )
    if pixel_format is not None:
        _parse_name("pixel_format", pixel_format, _PIXEL_FORMATS, {"rgba8": 0})
    if png is None:
        check_crc = True
    elif isinstance(png, PngDecodeOptions):
        check_crc = png._check_crc
    else:
        raise TypeError(f"png must be a PngDecodeOptions, not {type(png).__name__}")
    return (fmt_codes, mp, orient, check_crc)


class DecodeOptions(_Frozen):
    """The options of `decode`, for the `decode` argument of `compare_images`."""

    __slots__ = ("_formats", "_max_pixels", "_orientation", "_check_crc")

    def __init__(
        self,
        *,
        formats: Sequence[ImageFormat] | None = None,
        max_pixels: int | None = DEFAULT_MAX_PIXELS,
        orientation: Literal["apply", "ignore"] | None = None,
        pixel_format: Literal["rgba8"] | None = "rgba8",
        png: PngDecodeOptions | None = None,
    ) -> None:
        fmt_codes, mp, orient, check_crc = _build_decode_options(
            formats, max_pixels, orientation, pixel_format, png
        )
        object.__setattr__(self, "_formats", fmt_codes)
        object.__setattr__(self, "_max_pixels", mp)
        object.__setattr__(self, "_orientation", orient)
        object.__setattr__(self, "_check_crc", check_crc)

    def _to_native(self) -> tuple[tuple[int, ...] | None, int, int | None, bool]:
        return (self._formats, self._max_pixels, self._orientation, self._check_crc)

    @property
    def formats(self) -> list[ImageFormat] | None:
        """The formats to accept, or None for every format that has a decoder."""
        if self._formats is None:
            return None
        return [_FORMAT_NAMES[code] for code in self._formats]  # type: ignore[misc]

    @property
    def max_pixels(self) -> int:
        """The maximum value of `width * height`."""
        return self._max_pixels

    @property
    def orientation(self) -> Literal["apply", "ignore"] | None:
        """"apply", "ignore", or None. None means "apply", or "ignore" when a
        preset of a palette function sets it."""
        if self._orientation is None:
            return None
        return _ORIENTATIONS[self._orientation]  # type: ignore[return-value]

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format of the result."""
        return "rgba8"

    @property
    def png(self) -> PngDecodeOptions:
        """The options for PNG files."""
        return PngDecodeOptions(check_crc=self._check_crc)

    def __repr__(self) -> str:
        formats = self.formats
        orientation = "None" if self._orientation is None else f"'{_ORIENTATIONS[self._orientation]}'"
        return (
            f"DecodeOptions(formats={formats!r}, max_pixels={self._max_pixels}, "
            f"orientation={orientation}, pixel_format='rgba8', "
            f"png=PngDecodeOptions(check_crc={self._check_crc}))"
        )


class PngEncodeOptions(_Frozen):
    """Encode options for PNG files."""

    __slots__ = ("_color_type", "_compression", "_filter", "_background")

    def __init__(
        self,
        *,
        color_type: Literal["rgba", "rgb", "gray", "gray-alpha", "auto", "indexed"] | None = None,
        compression: Literal["none", "fastest", "fast", "balanced", "high"] | None = "balanced",
        filter: Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None = None,
        background: Sequence[int] | None = None,
    ) -> None:
        ct = (
            None
            if color_type is None
            else _parse_name("color_type", color_type, _PNG_COLOR_TYPES, _PNG_COLOR_TYPE_INDEX)
        )
        comp = (
            3
            if compression is None
            else _parse_name("compression", compression, _PNG_COMPRESSIONS, _PNG_COMPRESSION_INDEX)
        )
        flt = (
            None
            if filter is None
            else _parse_name("filter", filter, _PNG_FILTERS, _PNG_FILTER_INDEX)
        )
        bg = _parse_color("background", background)
        object.__setattr__(self, "_color_type", ct)
        object.__setattr__(self, "_compression", comp)
        object.__setattr__(self, "_filter", flt)
        object.__setattr__(self, "_background", bg)

    def _to_native(self) -> tuple[Any, ...]:
        return (0, self._color_type, self._compression, self._filter, self._background)

    @property
    def format(self) -> Literal["png"]:
        """The output format, "png"."""
        return "png"

    @property
    def color_type(self) -> Literal["rgba", "rgb", "gray", "gray-alpha", "auto", "indexed"] | None:
        """The color type of the file, or None: "indexed" for an indexed image
        and for the output of `apply_palette` and `quantize`, "rgba" otherwise."""
        if self._color_type is None:
            return None
        return _PNG_COLOR_TYPES[self._color_type]  # type: ignore[return-value]

    @property
    def compression(self) -> Literal["none", "fastest", "fast", "balanced", "high"]:
        """The compression level."""
        return _PNG_COMPRESSIONS[self._compression]  # type: ignore[return-value]

    @property
    def filter(self) -> Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None:
        """The scanline filter, or None for the filter that suits the compression level."""
        return None if self._filter is None else _PNG_FILTERS[self._filter]  # type: ignore[return-value]

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color for an output without alpha, or None for white."""
        return self._background

    def __repr__(self) -> str:
        flt = "None" if self._filter is None else f"'{_PNG_FILTERS[self._filter]}'"
        ct = "None" if self._color_type is None else f"'{_PNG_COLOR_TYPES[self._color_type]}'"
        return (
            f"PngEncodeOptions(color_type={ct}, "
            f"compression='{_PNG_COMPRESSIONS[self._compression]}', filter={flt}, "
            f"background={self._background!r})"
        )


class JpegEncodeOptions(_Frozen):
    """Encode options for JPEG files."""

    __slots__ = ("_quality", "_progressive", "_chroma_subsampling", "_color_type", "_background")

    def __init__(
        self,
        *,
        quality: int | None = 80,
        progressive: bool | None = False,
        chroma_subsampling: Literal["4:4:4", "4:2:2", "4:2:0"] | None = "4:2:0",
        color_type: Literal["rgb", "gray"] | None = "rgb",
        background: Sequence[int] | None = None,
    ) -> None:
        q = 80 if quality is None else _positive_int("quality", quality, 100)
        prog = False if progressive is None else _parse_bool("progressive", progressive)
        sub = (
            2
            if chroma_subsampling is None
            else _parse_name(
                "chroma_subsampling", chroma_subsampling, _JPEG_SUBSAMPLINGS, _JPEG_SUBSAMPLING_INDEX
            )
        )
        ct = (
            0
            if color_type is None
            else _parse_name("color_type", color_type, _JPEG_COLOR_TYPES, _JPEG_COLOR_TYPE_INDEX)
        )
        bg = _parse_color("background", background)
        object.__setattr__(self, "_quality", q)
        object.__setattr__(self, "_progressive", prog)
        object.__setattr__(self, "_chroma_subsampling", sub)
        object.__setattr__(self, "_color_type", ct)
        object.__setattr__(self, "_background", bg)

    def _to_native(self) -> tuple[Any, ...]:
        return (
            1,
            self._quality,
            self._progressive,
            self._chroma_subsampling,
            self._color_type,
            self._background,
        )

    @property
    def format(self) -> Literal["jpeg"]:
        """The output format, "jpeg"."""
        return "jpeg"

    @property
    def quality(self) -> int:
        """The quality from 1 to 100."""
        return self._quality

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""
        return self._progressive

    @property
    def chroma_subsampling(self) -> Literal["4:4:4", "4:2:2", "4:2:0"]:
        """The chroma subsampling."""
        return _JPEG_SUBSAMPLINGS[self._chroma_subsampling]  # type: ignore[return-value]

    @property
    def color_type(self) -> Literal["rgb", "gray"]:
        """The color type of the file."""
        return _JPEG_COLOR_TYPES[self._color_type]  # type: ignore[return-value]

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color that replaces the alpha channel, or None for white."""
        return self._background

    def __repr__(self) -> str:
        return (
            f"JpegEncodeOptions(quality={self._quality}, progressive={self._progressive}, "
            f"chroma_subsampling='{_JPEG_SUBSAMPLINGS[self._chroma_subsampling]}', "
            f"color_type='{_JPEG_COLOR_TYPES[self._color_type]}', background={self._background!r})"
        )


class Rect(_Frozen):
    """A rectangle in pixels."""

    __slots__ = ("_x", "_y", "_width", "_height")

    def __init__(self, x: int, y: int, width: int, height: int) -> None:
        object.__setattr__(self, "_x", _int_in_range("x", x, 0, _MAX_DIMENSION))
        object.__setattr__(self, "_y", _int_in_range("y", y, 0, _MAX_DIMENSION))
        object.__setattr__(self, "_width", _int_in_range("width", width, 0, _MAX_DIMENSION))
        object.__setattr__(self, "_height", _int_in_range("height", height, 0, _MAX_DIMENSION))

    @classmethod
    def _from_native(cls, raw: tuple[int, int, int, int]) -> Rect:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_x", raw[0])
        object.__setattr__(obj, "_y", raw[1])
        object.__setattr__(obj, "_width", raw[2])
        object.__setattr__(obj, "_height", raw[3])
        return obj

    @property
    def x(self) -> int:
        return self._x

    @property
    def y(self) -> int:
        return self._y

    @property
    def width(self) -> int:
        return self._width

    @property
    def height(self) -> int:
        return self._height

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Rect):
            return NotImplemented
        return (
            self._x == other._x
            and self._y == other._y
            and self._width == other._width
            and self._height == other._height
        )

    def __hash__(self) -> int:
        return hash((self._x, self._y, self._width, self._height))

    def __repr__(self) -> str:
        return f"Rect(x={self._x}, y={self._y}, width={self._width}, height={self._height})"


class CompareResult(_Frozen):
    """The result of `compare_images`."""

    __slots__ = (
        "_width",
        "_height",
        "_diff_pixels",
        "_antialiased_pixels",
        "_window_diff_pixels",
        "_diff_bounds",
        "_diff_image",
        "_diff_encoded",
        "_decoded_a",
        "_decoded_b",
    )

    def __new__(cls, *args: Any, **kwargs: Any) -> CompareResult:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_native(cls, raw: tuple[Any, ...]) -> CompareResult:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_width", raw[0])
        object.__setattr__(obj, "_height", raw[1])
        object.__setattr__(obj, "_diff_pixels", raw[2])
        object.__setattr__(obj, "_antialiased_pixels", raw[3])
        object.__setattr__(obj, "_window_diff_pixels", raw[4])
        object.__setattr__(obj, "_diff_bounds", None if raw[5] is None else Rect._from_native(raw[5]))
        object.__setattr__(obj, "_diff_image", None if raw[6] is None else RawImage._from_native(raw[6]))
        object.__setattr__(obj, "_diff_encoded", raw[7])
        object.__setattr__(obj, "_decoded_a", None if raw[8] is None else RawImage._from_native(raw[8]))
        object.__setattr__(obj, "_decoded_b", None if raw[9] is None else RawImage._from_native(raw[9]))
        return obj

    @property
    def width(self) -> int:
        """The width of the images."""
        return self._width

    @property
    def height(self) -> int:
        """The height of the images."""
        return self._height

    @property
    def diff_pixels(self) -> int:
        """The number of different pixels."""
        return self._diff_pixels

    @property
    def antialiased_pixels(self) -> int:
        """The number of different pixels that the comparison ignored as anti-aliasing."""
        return self._antialiased_pixels

    @property
    def window_diff_pixels(self) -> int | None:
        """The largest number of different pixels in any window, or None."""
        return self._window_diff_pixels

    @property
    def diff_bounds(self) -> Rect | None:
        """The smallest rectangle that contains all different pixels, or None."""
        return self._diff_bounds

    @property
    def diff_image(self) -> RawImage | None:
        """The diff image when `diff` is "raw", otherwise None."""
        return self._diff_image

    @property
    def diff_encoded(self) -> bytes | None:
        """The encoded diff image when `diff` is encode options, otherwise None."""
        return self._diff_encoded

    @property
    def decoded_a(self) -> RawImage | None:
        """The decoded pixels of input a when `decoded` is True and input a is an encoded file, otherwise None."""
        return self._decoded_a

    @property
    def decoded_b(self) -> RawImage | None:
        """The decoded pixels of input b when `decoded` is True and input b is an encoded file, otherwise None."""
        return self._decoded_b

    def __repr__(self) -> str:
        return (
            f"CompareResult(width={self._width}, height={self._height}, "
            f"diff_pixels={self._diff_pixels})"
        )


class SsimResult(_Frozen):
    """The result of `ssim`."""

    __slots__ = ("_ssim", "_map")

    def __new__(cls, *args: Any, **kwargs: Any) -> SsimResult:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_native(cls, raw: tuple[float, tuple[int, int, bytes] | None]) -> SsimResult:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_ssim", raw[0])
        object.__setattr__(obj, "_map", None if raw[1] is None else RawImage._from_native(raw[1]))
        return obj

    @property
    def ssim(self) -> float:
        """The mean SSIM, from -1 to 1. Images with identical luma give 1."""
        return self._ssim

    @property
    def map(self) -> RawImage | None:
        """The SSIM map when `map` is True, otherwise None."""
        return self._map

    def __repr__(self) -> str:
        return f"SsimResult(ssim={self._ssim!r})"


def _build_hash_spec(
    algorithm: Any,
    hash_size: Any,
    high_freq_factor: Any,
    image_scale: Any,
    wavelet: Any,
    remove_max_haar_ll: Any,
    bin_bits: Any,
) -> tuple[int, int | None, int | None, int | None, int | None, bool | None, int | None]:
    alg = _parse_name("algorithm", algorithm, _HASH_ALGORITHMS, _HASH_ALGORITHM_INDEX)
    hs = None if hash_size is None else _int_in_range("hash_size", hash_size, 2, _MAX_HASH_SIZE)
    hff = (
        None
        if high_freq_factor is None
        else _int_in_range("high_freq_factor", high_freq_factor, 1, _MAX_HASH_IMAGE_SIZE)
    )
    scale = (
        None
        if image_scale is None
        else _int_in_range("image_scale", image_scale, 1, _MAX_HASH_IMAGE_SIZE)
    )
    wav = (
        None
        if wavelet is None
        else _parse_name("wavelet", wavelet, _HASH_WAVELETS, _HASH_WAVELET_INDEX)
    )
    rm = (
        None
        if remove_max_haar_ll is None
        else _parse_bool("remove_max_haar_ll", remove_max_haar_ll)
    )
    bb = None if bin_bits is None else _int_in_range("bin_bits", bin_bits, 1, _MAX_BIN_BITS)
    return (alg, hs, hff, scale, wav, rm, bb)


class HashSpec(_Frozen):
    """The algorithm and the options of one hash of `hash_image`."""

    __slots__ = (
        "_algorithm",
        "_hash_size",
        "_high_freq_factor",
        "_image_scale",
        "_wavelet",
        "_remove_max_haar_ll",
        "_bin_bits",
    )

    def __init__(
        self,
        algorithm: HashAlgorithm,
        *,
        hash_size: int | None = None,
        high_freq_factor: int | None = None,
        image_scale: int | None = None,
        wavelet: HashWavelet | None = None,
        remove_max_haar_ll: bool | None = None,
        bin_bits: int | None = None,
    ) -> None:
        alg, hs, hff, scale, wav, rm, bb = _build_hash_spec(
            algorithm, hash_size, high_freq_factor, image_scale, wavelet, remove_max_haar_ll, bin_bits
        )
        object.__setattr__(self, "_algorithm", alg)
        object.__setattr__(self, "_hash_size", hs)
        object.__setattr__(self, "_high_freq_factor", hff)
        object.__setattr__(self, "_image_scale", scale)
        object.__setattr__(self, "_wavelet", wav)
        object.__setattr__(self, "_remove_max_haar_ll", rm)
        object.__setattr__(self, "_bin_bits", bb)

    def _to_native(self) -> tuple[Any, ...]:
        return (
            self._algorithm,
            self._hash_size,
            self._high_freq_factor,
            self._image_scale,
            self._wavelet,
            self._remove_max_haar_ll,
            self._bin_bits,
        )

    @property
    def algorithm(self) -> HashAlgorithm:
        """The algorithm."""
        return _HASH_ALGORITHMS[self._algorithm]  # type: ignore[return-value]

    @property
    def hash_size(self) -> int | None:
        """The hash size, or `None` for the default."""
        return self._hash_size

    @property
    def high_freq_factor(self) -> int | None:
        """The high-frequency factor, or `None` for the default."""
        return self._high_freq_factor

    @property
    def image_scale(self) -> int | None:
        """The image scale, or `None` for the default."""
        return self._image_scale

    @property
    def wavelet(self) -> HashWavelet | None:
        """The wavelet, or `None` for the default."""
        return None if self._wavelet is None else _HASH_WAVELETS[self._wavelet]  # type: ignore[return-value]

    @property
    def remove_max_haar_ll(self) -> bool | None:
        """Whether to remove the lowest Haar frequency, or `None` for the default."""
        return self._remove_max_haar_ll

    @property
    def bin_bits(self) -> int | None:
        """The bits of each bin, or `None` for the default."""
        return self._bin_bits

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        return (
            (_HASH_ALGORITHMS[self._algorithm],),
            {
                "hash_size": self._hash_size,
                "high_freq_factor": self._high_freq_factor,
                "image_scale": self._image_scale,
                "wavelet": None if self._wavelet is None else _HASH_WAVELETS[self._wavelet],
                "remove_max_haar_ll": self._remove_max_haar_ll,
                "bin_bits": self._bin_bits,
            },
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (
            _rebuild_hash_spec,
            (
                _HASH_ALGORITHMS[self._algorithm],
                self._hash_size,
                self._high_freq_factor,
                self._image_scale,
                None if self._wavelet is None else _HASH_WAVELETS[self._wavelet],
                self._remove_max_haar_ll,
                self._bin_bits,
            ),
        )

    def __repr__(self) -> str:
        parts = [f"'{_HASH_ALGORITHMS[self._algorithm]}'"]
        if self._hash_size is not None:
            parts.append(f"hash_size={self._hash_size}")
        if self._high_freq_factor is not None:
            parts.append(f"high_freq_factor={self._high_freq_factor}")
        if self._image_scale is not None:
            parts.append(f"image_scale={self._image_scale}")
        if self._wavelet is not None:
            parts.append(f"wavelet='{_HASH_WAVELETS[self._wavelet]}'")
        if self._remove_max_haar_ll is not None:
            parts.append(f"remove_max_haar_ll={self._remove_max_haar_ll}")
        if self._bin_bits is not None:
            parts.append(f"bin_bits={self._bin_bits}")
        return f"HashSpec({', '.join(parts)})"


# Translates the bytes 0 and 1 to the digits "0" and "1".
_BIT_DIGITS = bytes.maketrans(b"\x00\x01", b"01")


class ImageHash(_Frozen):
    """A perceptual hash: a matrix of bits."""

    __slots__ = ("_algorithm", "_rows", "_columns", "_hex")

    def __init__(
        self,
        hex: str,
        *,
        rows: int | None = None,
        columns: int | None = None,
        algorithm: HashAlgorithm | None = None,
    ) -> None:
        if not isinstance(hex, str):
            raise TypeError(f"hex must be a str, not {type(hex).__name__}")
        r = None if rows is None else _int_in_range("rows", rows, 1, _MAX_U32)
        c = None if columns is None else _int_in_range("columns", columns, 1, _MAX_U32)
        alg = (
            None
            if algorithm is None
            else _parse_name("algorithm", algorithm, _HASH_ALGORITHMS, _HASH_ALGORITHM_INDEX)
        )
        raw = _invoke(_OP_HASH_FROM_HEX, (hex, r, c, alg))
        object.__setattr__(self, "_algorithm", raw[0])
        object.__setattr__(self, "_rows", raw[1])
        object.__setattr__(self, "_columns", raw[2])
        object.__setattr__(self, "_hex", raw[3])

    @classmethod
    def _from_native(cls, raw: tuple[str | None, int, int, str]) -> ImageHash:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_algorithm", raw[0])
        object.__setattr__(obj, "_rows", raw[1])
        object.__setattr__(obj, "_columns", raw[2])
        object.__setattr__(obj, "_hex", raw[3])
        return obj

    @staticmethod
    def from_array(bits: Any, *, algorithm: HashAlgorithm | None = None) -> ImageHash:
        """Makes a hash from a matrix of bits, for example the NumPy array
        `hash` of an imagehash `ImageHash`. `bits` has 2 dimensions, the rows
        and the columns, and the type `bool` or `uint8` with the values 0
        and 1."""
        try:
            view = memoryview(bits)
        except TypeError:
            raise TypeError(
                f"bits must be an array of bits, for example a NumPy array, not {type(bits).__name__}"
            ) from None
        try:
            if view.ndim != 2:
                raise ValueError(
                    f"bits must have 2 dimensions, the rows and the columns, not {view.ndim}"
                )
            if _item_format(view) not in ("?", "B"):
                raise TypeError(
                    f"bits must be an array of bool or uint8, not an array with the buffer format '{view.format}'"
                )
            rows, columns = view.shape  # type: ignore[misc]
            data = view.tobytes()
        finally:
            view.release()
        if rows < 1 or columns < 1:
            raise ValueError(f"bits must have at least 1 row and 1 column, not the shape {(rows, columns)}")
        if data.translate(None, b"\x00\x01"):
            raise ValueError("bits must contain only 0 and 1, or False and True")
        value = int(data.translate(_BIT_DIGITS), 2)
        digits = (rows * columns + 3) // 4
        return ImageHash(f"{value:0{digits}x}", rows=rows, columns=columns, algorithm=algorithm)

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the bits as a NumPy array with the shape `(rows, columns)`
        and the type `bool`, the same array as `hash` of an imagehash
        `ImageHash`. The array is a new array each time."""
        import numpy

        if copy is False:
            raise ValueError("an ImageHash makes a new array, so it cannot return an array without a copy")
        n = self._rows * self._columns
        value = int(self._hex, 16) & ((1 << n) - 1)
        packed = numpy.frombuffer(value.to_bytes((n + 7) // 8, "big"), dtype=numpy.uint8)
        array = numpy.unpackbits(packed)[-n:].astype(bool).reshape(self._rows, self._columns)
        return array if dtype is None else array.astype(dtype)

    def _to_operand(self) -> tuple[int, int, str, int | None]:
        alg = None if self._algorithm is None else _HASH_ALGORITHM_INDEX[self._algorithm]
        return (self._rows, self._columns, self._hex, alg)

    @property
    def algorithm(self) -> HashAlgorithm | None:
        """The algorithm that made the hash, or `None` when it is unknown."""
        return self._algorithm  # type: ignore[return-value]

    @property
    def rows(self) -> int:
        """The number of rows of the bit matrix."""
        return self._rows

    @property
    def columns(self) -> int:
        """The number of columns of the bit matrix."""
        return self._columns

    @property
    def hex(self) -> str:
        """The hexadecimal form, the same string as `str()` of an imagehash
        `ImageHash`.
        """
        return self._hex

    def distance(self, other: ImageHash | str) -> int:
        """Returns the number of bits that differ from `other`."""
        return _invoke(_OP_HASH_DISTANCE, (self._to_operand(), _hash_operand("other", other)))

    def __sub__(self, other: ImageHash | str) -> int:
        if not isinstance(other, (ImageHash, str)):
            return NotImplemented
        return self.distance(other)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, ImageHash):
            return NotImplemented
        return (self._rows, self._columns, self._hex) == (other._rows, other._columns, other._hex)

    def __hash__(self) -> int:
        return hash((self._rows, self._columns, self._hex))

    def __str__(self) -> str:
        return self._hex

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        return (
            (self._hex,),
            {"rows": self._rows, "columns": self._columns, "algorithm": self._algorithm},
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (_rebuild_image_hash, (self._hex, self._rows, self._columns, self._algorithm))

    def __repr__(self) -> str:
        alg = "None" if self._algorithm is None else f"'{self._algorithm}'"
        return f"ImageHash('{self._hex}', rows={self._rows}, columns={self._columns}, algorithm={alg})"


def _rebuild_hash_spec(
    algorithm: Any,
    hash_size: int | None,
    high_freq_factor: int | None,
    image_scale: int | None,
    wavelet: Any,
    remove_max_haar_ll: bool | None,
    bin_bits: int | None,
) -> HashSpec:
    return HashSpec(
        algorithm,
        hash_size=hash_size,
        high_freq_factor=high_freq_factor,
        image_scale=image_scale,
        wavelet=wavelet,
        remove_max_haar_ll=remove_max_haar_ll,
        bin_bits=bin_bits,
    )


def _rebuild_image_hash(
    hex: str, rows: int | None, columns: int | None, algorithm: Any
) -> ImageHash:
    return ImageHash(hex, rows=rows, columns=columns, algorithm=algorithm)


def _hash_operand(name: str, value: Any) -> Any:
    if isinstance(value, ImageHash):
        return value._to_operand()
    if isinstance(value, str):
        return value
    raise TypeError(f"{name} must be an ImageHash or a str, not {type(value).__name__}")


# ---------------------------------------------------------------------------
# Palette helpers
# ---------------------------------------------------------------------------


def _type_name(value: Any) -> str:
    return type(value).__name__


def _float_text(value: float) -> str:
    """Formats a float as Rust `Display` does in the messages of the
    family crate: no exponent, and no `.0` for an integer."""
    if value != value:
        return "NaN"
    if value in (float("inf"), float("-inf")):
        return "inf" if value > 0 else "-inf"
    if value == int(value):
        text = str(int(value))
        return "-0" if text == "0" and str(value).startswith("-") else text
    text = repr(value)
    if "e" not in text:
        return text
    # Only a value below 1e-4 has an exponent here.
    mantissa, exponent = text.split("e")
    sign = "-" if mantissa.startswith("-") else ""
    digits = mantissa.lstrip("-").replace(".", "")
    return f"{sign}0.{'0' * (-int(exponent) - 1)}{digits}"


def _number(option: str, value: Any) -> float:
    """Extracts a real number. An integer too large for a float raises
    `ValueError`, not `OverflowError`."""
    if isinstance(value, bool):
        raise TypeError(f"{option} must be a number, not bool")
    if isinstance(value, float):
        return value
    kind = type(value)
    if not (hasattr(kind, "__float__") or hasattr(kind, "__index__")):
        raise TypeError(f"{option} must be a number, not {kind.__name__}")
    try:
        return float(value)
    except OverflowError:
        raise ValueError(f"{option} is too large") from None


def _number_in_range(option: str, value: Any, minimum: float, maximum: float) -> float:
    n = _number(option, value)
    if not (minimum <= n <= maximum):
        raise ValueError(
            f"{option} must be from {_float_text(minimum)} to {_float_text(maximum)}, not {_float_text(n)}"
        )
    return n


def _opt_name(option: str, value: Any, names: tuple[str, ...], index: dict[str, int]) -> int | None:
    return None if value is None else _parse_name(option, value, names, index)


def _opt_bool(option: str, value: Any) -> bool | None:
    return None if value is None else _parse_bool(option, value)


def _parse_colors(value: Any) -> int:
    """Extracts `colors`: an integer of 1 or more. A value above 2^31 - 1 acts
    as 2^31 - 1."""
    if isinstance(value, bool):
        raise TypeError("colors must be an integer, not bool")
    n = operator.index(value)
    if n < 1:
        raise ValueError(f"colors must be an integer of 1 or more, not {n}")
    return min(n, _MAX_COLORS)


def _parse_one_bit_alpha(value: Any) -> bool | int:
    """False, True, or a threshold from 0 to 255."""
    if value is None:
        return False
    if isinstance(value, bool):
        return value
    return _int_in_range("one_bit_alpha", value, 0, 255)


def _one_bit_alpha_native(value: bool | int) -> int | None:
    if value is False:
        return None
    if value is True:
        return 127
    return value


def _one_bit_alpha_key(value: bool | int) -> tuple[bool, int]:
    # True and 1 are different values.
    return (isinstance(value, bool), int(value))


def _color_input(option: str, value: Any) -> bytes:
    """Extracts a color as `r, g, b, a` bytes: a `PaletteColor`, or a sequence
    of 3 or 4 integers from 0 to 255."""
    if isinstance(value, PaletteColor):
        return bytes((*value._rgb, value._a))
    message = f"{option} must be a PaletteColor or a sequence of 3 or 4 integers from 0 to 255"
    if isinstance(value, str):
        raise TypeError(f"{message}, not str")
    if not isinstance(value, collections.abc.Sequence):
        raise TypeError(f"{message}, not {_type_name(value)}")
    items = list(value)
    if len(items) not in (3, 4):
        raise ValueError(f"{message}, not {len(items)} values")
    channels = [255, 255, 255, 255]
    for i, item in enumerate(items):
        channel = None
        if not isinstance(item, bool):
            try:
                channel = operator.index(item)
            except TypeError:
                pass
        if channel is None or not (0 <= channel <= 255):
            raise ValueError(f"{option} has the channel {item!r}, which is not an integer from 0 to 255")
        channels[i] = channel
    return bytes(channels)


def _colors_list(option: str, value: Any) -> bytes:
    """Extracts a sequence of colors as `r, g, b, a` bytes."""
    if isinstance(value, str):
        raise TypeError(f"{option} must be a sequence of colors, not str")
    try:
        iterator = iter(value)
    except TypeError:
        raise TypeError(f"{option} must be a sequence of colors, not {_type_name(value)}") from None
    data = bytearray()
    for index, item in enumerate(iterator):
        data += _color_input(f"{option}[{index}]", item)
    return bytes(data)


def _has_buffer(value: Any) -> bool:
    try:
        memoryview(value).release()
    except TypeError:
        return False
    return True


def _palette_input(name: str, value: Any, index: int | None) -> Any:
    """Extracts one input image of a palette function. `name` is the name of
    the argument for the error messages, and `index` is the position in a
    list."""
    if isinstance(value, RawImage):
        color_type = None
        if isinstance(value, DecodedImage) and isinstance(value._info, PngInfo):
            color_type = _PNG_FILE_COLOR_TYPE_INDEX.get(value._info._color_type)
        return (value._width, value._height, value._data, color_type)
    if isinstance(value, bytes):
        return value
    expected = "a RawImage, an array of pixels, or the bytes of an encoded file"
    if isinstance(value, str):
        raise TypeError(f"{name} must be {expected}, not str; to read a file, pass Path(p).read_bytes()")
    try:
        view = memoryview(value)
    except TypeError:
        view = None
    if view is not None:
        try:
            if view.ndim >= 2:
                # An array of pixels, for example a NumPy image.
                return (*_pixels_of_view(name, view), None)
            # A copy: the caller can change a bytearray while the GIL is released.
            return view.tobytes()
        finally:
            view.release()
    if hasattr(value, "__fspath__"):
        raise TypeError(f"{name} must be {expected}, not a path; pass Path(p).read_bytes()")
    if hasattr(value, "read"):
        raise TypeError(
            f"{name} must be {expected}, not a file object; pass f.read(), or "
            "buf.getbuffer() for an io.BytesIO"
        )
    raise TypeError(f"{name} must be {expected}, not {_type_name(value)}")


def _palette_images(value: Any) -> tuple[tuple[Any, ...], bool]:
    """Extracts `images`: one image, or a sequence of images. Returns the
    inputs and whether `images` is a sequence."""
    single = (
        isinstance(value, (RawImage, bytes, str))
        or hasattr(value, "__fspath__")
        or hasattr(value, "read")
        or _has_buffer(value)
    )
    if single:
        return ((_palette_input("images", value, None),), False)
    try:
        iterator = iter(value)
    except TypeError:
        raise TypeError(
            "images must be a RawImage, an array of pixels, the bytes of an encoded file, "
            f"or a sequence of them, not {_type_name(value)}"
        ) from None
    inputs = tuple(
        _palette_input(f"images[{index}]", item, index) for index, item in enumerate(iterator)
    )
    return (inputs, True)


def _algorithm_native(value: Any) -> tuple[Any, ...]:
    if isinstance(value, str):
        native = _ALGORITHM_DEFAULTS.get(value)
        if native is None:
            raise ValueError(
                f"algorithm must be {_one_of(tuple(_ALGORITHM_DEFAULTS))}, or algorithm options "
                f"such as WuOptions(), not '{value}'"
            )
        return native
    if isinstance(value, (WuOptions, MmcqOptions, RgbQuantOptions, PnnOptions, ExtcolorsOptions)):
        return value._to_native()
    raise TypeError(
        f"algorithm must be a name or algorithm options such as WuOptions(), not {_type_name(value)}"
    )


def _dither_native(value: Any) -> tuple[Any, ...] | None:
    if value is None:
        return None
    if isinstance(value, str):
        kernel = _parse_name("dither", value, _DITHER_KERNELS, _DITHER_KERNEL_INDEX)
        return (kernel, 1.0, True, 0.0, False, 16, 1.0)
    if isinstance(value, DitherOptions):
        return value._to_native()
    raise TypeError(f"dither must be a kernel name or DitherOptions, not {_type_name(value)}")


def _posterize_native(value: Any) -> tuple[int, int, int | None] | None:
    if value is None:
        return None
    if not isinstance(value, Posterize):
        raise TypeError(f"posterize must be a Posterize, not {_type_name(value)}")
    return value._to_native()


def _fraction_rect(value: Any) -> tuple[bool, float, float, float, float]:
    """Extracts `region_fraction`: `(x, y, width, height)` as fractions."""
    message = "region_fraction must be a tuple (x, y, width, height) of four numbers"
    if isinstance(value, str) or not isinstance(value, collections.abc.Sequence):
        raise TypeError(message)
    items = list(value)
    if len(items) != 4:
        raise TypeError(message)
    return (
        True,
        _number("region_fraction x", items[0]),
        _number("region_fraction y", items[1]),
        _number("region_fraction width", items[2]),
        _number("region_fraction height", items[3]),
    )


def _palette_options(
    preset: Any,
    colors: Any,
    algorithm: Any,
    alpha: Any,
    distance: Any,
    fixed_colors: Any,
    kmeans: Any,
    region: Any,
    region_fraction: Any,
    downscale: Any,
    max_dimension: Any,
    clear_transparent: Any,
    posterize: Any,
    step: Any,
    min_alpha: Any,
    white_threshold: Any,
    black_threshold: Any,
    min_saturation: Any,
    decode: Any,
) -> tuple[Any, ...]:
    """Validates the palette options and the sample options, and returns
    their native form."""
    preset_code = _opt_name("preset", preset, _PRESETS, _PRESET_INDEX)
    colors_value = None if colors is None else _parse_colors(colors)
    algorithm_native = None if algorithm is None else _algorithm_native(algorithm)
    alpha_value = _opt_bool("alpha", alpha)
    distance_code = _opt_name("distance", distance, _COLOR_DISTANCES, _COLOR_DISTANCE_INDEX)
    fixed = None if fixed_colors is None else _colors_list("fixed_colors", fixed_colors)
    kmeans_value = None if kmeans is None else _int_in_range("kmeans", kmeans, 0, _MAX_U32)
    if region is not None and not isinstance(region, Rect):
        raise TypeError(f"region must be a Rect, not {_type_name(region)}")
    if region is not None and region_fraction is not None:
        raise ValueError("give region or region_fraction, not both")
    if region is not None:
        region_native: Any = (False, region._x, region._y, region._width, region._height)
    elif region_fraction is not None:
        region_native = _fraction_rect(region_fraction)
    else:
        region_native = None
    sample = (
        region_native,
        None if downscale is None else _number("downscale", downscale),
        None if max_dimension is None else _int_in_range("max_dimension", max_dimension, 0, _MAX_U32),
        _posterize_native(posterize),
        _opt_bool("clear_transparent", clear_transparent),
        None if step is None else _int_in_range("step", step, 1, _MAX_U32),
        None if min_alpha is None else _int_in_range("min_alpha", min_alpha, 0, 256),
        None if white_threshold is None else _int_in_range("white_threshold", white_threshold, 0, 255),
        None if black_threshold is None else _int_in_range("black_threshold", black_threshold, 0, 255),
        None if min_saturation is None else _number_in_range("min_saturation", min_saturation, 0.0, 1.0),
    )
    return (
        preset_code,
        colors_value,
        algorithm_native,
        alpha_value,
        distance_code,
        fixed,
        kmeans_value,
        sample,
        _check_decode_options(decode),
    )


def _palette_output(value: Any) -> Any:
    """Extracts `output`: "indexed", "raw", encode options, or None for
    "indexed"."""
    if value is None:
        return 0
    if isinstance(value, str):
        if value == "indexed":
            return 0
        if value == "raw":
            return 1
        raise ValueError(f"output must be 'indexed', 'raw', encode options, or None, not '{value}'")
    return _encode_options_native(value)


def _palette_result(raw: Any) -> Any:
    if isinstance(raw, bytes):
        return raw
    if len(raw) == 3:
        return RawImage._from_native(raw)
    return IndexedImage._from_native(raw)


def _generator_native(generator: Any, targets: Any) -> tuple[int, tuple[float, ...] | None]:
    if targets is not None and not isinstance(targets, SwatchTargets):
        raise TypeError(f"targets must be a SwatchTargets, not {_type_name(targets)}")
    code = (
        0
        if generator is None
        else _parse_name("generator", generator, _SWATCH_GENERATORS, _SWATCH_GENERATOR_INDEX)
    )
    if code == 1 and targets is not None:
        raise ValueError("targets apply only to the generator 'node-vibrant'")
    return (code, None if targets is None else targets._values)


# ---------------------------------------------------------------------------
# Palette classes
# ---------------------------------------------------------------------------


Rgb = collections.namedtuple("Rgb", ["r", "g", "b"], module="anyfiles_image")
Rgb.__doc__ = "The red, green, and blue channels of a color, from 0 to 255."

Hsl = collections.namedtuple("Hsl", ["h", "s", "l"], module="anyfiles_image")
Hsl.__doc__ = "The hue, the saturation, and the lightness of a color."
Hsl.h.__doc__ = "The hue in degrees from 0 up to 360 (0 for a gray)."
Hsl.s.__doc__ = "The saturation from 0 to 1."
Hsl.l.__doc__ = "The lightness from 0 to 1."


def _hsl(r: int, g: int, b: int) -> tuple[float, float, float]:
    """The formulas of `rgbToHsl` in node-vibrant 4 and colorthief 3, in the
    order of the operations of `hsl` in `crates/anyfiles_image`."""
    rf = r / 255.0
    gf = g / 255.0
    bf = b / 255.0
    high = max(rf, gf, bf)
    low = min(rf, gf, bf)
    lightness = (high + low) / 2.0
    if high == low:
        return (0.0, 0.0, lightness)
    d = high - low
    saturation = d / (2.0 - high - low) if lightness > 0.5 else d / (high + low)
    if high == rf:
        hue = (gf - bf) / d + (6.0 if gf < bf else 0.0)
    elif high == gf:
        hue = (bf - rf) / d + 2.0
    else:
        hue = (rf - gf) / d + 4.0
    return (hue / 6.0 * 360.0, saturation, lightness)


class PaletteColor(_Frozen):
    """A color of a palette. A sequence `(r, g, b)` (registered as
    `collections.abc.Sequence`; negative indexes and slices work as on a
    tuple, and a slice gives a tuple)
    for unpacking, indexing, `len`, and NumPy: `np.array(palette)` has the
    shape `(n, 3)`. Equal to another `PaletteColor` with the same channels and
    population, and hashable in agreement with `==`. It is not a tuple: use
    `.rgb` for Pillow colors (`fill=`, `Image.new`), `%` formatting, JSON, and
    comparison with a tuple, and `tuple(c)` for text (`str(c.rgb)` is
    `Rgb(r=..., g=..., b=...)`). `repr` shows the channels, the population,
    and the proportion. `index` and `count` work as on a tuple. It can be
    pickled and copied (`copy`, `deepcopy`, `multiprocessing`,
    `ProcessPoolExecutor`): `__reduce__` rebuilds the channels, `population`,
    and `proportion` with a private constructor in `anyfiles_image`. The
    name of that constructor stays, and it accepts the arguments of earlier
    versions, so a pickle made with an earlier version loads with a later
    version.
    """

    __slots__ = ("_rgb", "_a", "_population", "_proportion")

    def __init__(self, r: int, g: int, b: int, a: int = 255, *, population: int = 0) -> None:
        rgb = (
            _int_in_range("r", r, 0, 255),
            _int_in_range("g", g, 0, 255),
            _int_in_range("b", b, 0, 255),
        )
        alpha = 255 if a is None else _int_in_range("a", a, 0, 255)
        if population is None:
            pop = 0
        elif isinstance(population, bool):
            raise TypeError("population must be an integer, not bool")
        else:
            pop = operator.index(population)
            if not (0 <= pop <= _MAX_U64):
                raise ValueError("population must be an integer from 0 to 2^64 - 1")
        object.__setattr__(self, "_rgb", rgb)
        object.__setattr__(self, "_a", alpha)
        object.__setattr__(self, "_population", pop)
        object.__setattr__(self, "_proportion", 0.0)

    @property
    def r(self) -> int:
        """The red channel."""
        return self._rgb[0]

    @property
    def g(self) -> int:
        """The green channel."""
        return self._rgb[1]

    @property
    def b(self) -> int:
        """The blue channel."""
        return self._rgb[2]

    @property
    def a(self) -> int:
        """The alpha. 255 unless the palette has alpha."""
        return self._a

    @property
    def rgb(self) -> Rgb:
        """`(r, g, b)`. The form of colorthief `get_color` and of Pillow colors."""
        return Rgb(*self._rgb)

    @property
    def rgba(self) -> tuple[int, int, int, int]:
        """`(r, g, b, a)`."""
        return (*self._rgb, self._a)

    @property
    def hex(self) -> str:
        """`"#rrggbb"` in lowercase. Leaves out the alpha."""
        r, g, b = self._rgb
        return f"#{r:02x}{g:02x}{b:02x}"

    @property
    def hsl(self) -> Hsl:
        """`(h, s, l)`, not rounded, computed as in Node.js (the hue in
        degrees; s and l from 0 to 1, with the node-vibrant and colorthief
        saturation formula). colorgram.py gives each channel from 0 to 255:
        `int(h * 255 / 360 + 1e-9)`, `int(s * 255 + 1e-9)`, and
        `int(l * 255 + 1e-9)` give its values. colorsys
        `rgb_to_hls(*(v / 255 for v in c))` gives `(h / 360, l, s)`: another
        order and another hue scale, so use the names `c.hsl.s` and
        `c.hsl.l`, not unpacking. s and l are equal to colorsys on Python
        3.11.5 and later (3.10 and 3.11.0–3.11.4 compute s as
        `d / (2 - (max + min))`, which can differ by up to 7e-15). `h / 360`
        can differ from the colorsys hue by up to 4e-16, so compare with a
        tolerance, not `==`.
        """
        return Hsl(*_hsl(*self._rgb))

    @property
    def population(self) -> int:
        """The number of pixels that the color represents: the sampled pixels
        for `extract_palette`, the pixels of the result for `apply_palette`
        and `quantize`. 0 for a color that no pixel uses, for example an
        empty MMCQ box (the MMCQ variants can return duplicates) or padding.
        """
        return self._population

    @property
    def proportion(self) -> float:
        """`population` divided by the sum of the populations of the returned
        colors, from 0 to 1."""
        return self._proportion

    def __len__(self) -> int:
        return 3

    def __getitem__(self, index: Any) -> Any:
        return self._rgb[index]

    def __iter__(self) -> Any:
        return iter(self._rgb)

    def __contains__(self, value: object) -> bool:
        return value in self._rgb

    def __reversed__(self) -> Any:
        return reversed(self._rgb)

    def index(self, value: Any, start: Any = 0, stop: Any = None, /) -> int:
        """As `tuple.index` on `(r, g, b)`."""
        if stop is None:
            return self._rgb.index(value, start)
        return self._rgb.index(value, start, stop)

    def count(self, value: Any, /) -> int:
        """As `tuple.count` on `(r, g, b)`."""
        return self._rgb.count(value)

    def _key(self) -> tuple[tuple[int, int, int], int, int]:
        return (self._rgb, self._a, self._population)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, PaletteColor):
            return NotImplemented
        return self._key() == other._key()

    def __hash__(self) -> int:
        return hash(self._key())

    def _fields_repr(self) -> str:
        r, g, b = self._rgb
        alpha = "" if self._a == 255 else f", a={self._a}"
        return f"r={r}, g={g}, b={b}{alpha}, population={self._population}, proportion={self._proportion!r}"

    def __repr__(self) -> str:
        return f"PaletteColor({self._fields_repr()})"

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (_palette_color, (*self._rgb, self._a, self._population, self._proportion))


collections.abc.Sequence.register(PaletteColor)


def _new_color(cls: Any, rgb: tuple[int, int, int], a: int, population: int, proportion: float) -> Any:
    obj = object.__new__(cls)
    object.__setattr__(obj, "_rgb", rgb)
    object.__setattr__(obj, "_a", a)
    object.__setattr__(obj, "_population", population)
    object.__setattr__(obj, "_proportion", proportion)
    return obj


def _palette_list(palette_data: bytes, populations: tuple[int, ...]) -> list[PaletteColor]:
    """Makes the palette of a result, with the proportions."""
    total = float(sum(populations))
    colors = []
    for i, population in enumerate(populations):
        r, g, b, a = palette_data[4 * i : 4 * i + 4]
        proportion = 0.0 if total == 0 else float(population) / total
        colors.append(_new_color(PaletteColor, (r, g, b), a, population, proportion))
    return colors


def _palette_color(
    r: int, g: int, b: int, a: int = 255, population: int = 0, proportion: float = 0.0
) -> PaletteColor:
    """The private constructor of `PaletteColor` for `pickle`. Later versions
    keep the name and accept these arguments."""
    color = PaletteColor(r, g, b, a, population=population)
    object.__setattr__(color, "_proportion", float(proportion))
    return color


class _Options(_Frozen):
    """The equality, `repr`, and pickling of an option class."""

    __slots__ = ()

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        raise NotImplementedError

    def _key(self) -> Any:
        return self._args()

    def __eq__(self, other: object) -> bool:
        if type(other) is not type(self):
            return NotImplemented
        return self._key() == other._key()  # type: ignore[attr-defined]

    __hash__ = None  # type: ignore[assignment]

    def __getnewargs_ex__(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return self._args()

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        args, kwargs = self._args()
        return (_rebuild_options, (type(self), args, kwargs))

    def __repr__(self) -> str:
        args, kwargs = self._args()
        parts = [repr(arg) for arg in args]
        parts.extend(f"{name}={value!r}" for name, value in kwargs.items())
        return f"{type(self).__name__}({', '.join(parts)})"


def _rebuild_options(cls: Any, args: tuple[Any, ...], kwargs: dict[str, Any]) -> Any:
    """The private constructor of the option classes for `pickle`."""
    return cls(*args, **kwargs)


class WuOptions(_Options):
    """Xiaolin Wu's quantizer, as image-q `WuQuant`."""

    __slots__ = ("_bits",)

    def __init__(self, *, bits: int | None = None) -> None:
        object.__setattr__(self, "_bits", 5 if bits is None else _int_in_range("bits", bits, 1, 8))

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {"bits": self._bits})

    def _to_native(self) -> tuple[Any, ...]:
        return (0, self._bits)

    @property
    def name(self) -> Literal["wu"]:
        """"wu"."""
        return "wu"

    @property
    def bits(self) -> int:
        """The significant bits of each channel, from 1 to 8. jimp uses 4. The
        tables need about `6 * 8 * (2^bits + 1)^4` bytes with alpha and
        `6 * 8 * (2^bits + 1)^3` bytes without alpha (f64 moments, as image-q).
        More than 4 GiB raises `ImageLimitError`: with alpha, 7 and 8 bits
        fail."""
        return self._bits


class MmcqOptions(_Options):
    """Modified median cut quantization. `colors` must be from 2 to 256."""

    __slots__ = ("_variant", "_color_space")

    def __init__(
        self,
        *,
        variant: Literal["colorthief", "colorthief-legacy", "colorthief-py", "node-vibrant"] | None = None,
        color_space: Literal["rgb", "oklch"] | None = None,
    ) -> None:
        v = 0 if variant is None else _parse_name("variant", variant, _MMCQ_VARIANTS, _MMCQ_VARIANT_INDEX)
        cs = (
            0
            if color_space is None
            else _parse_name("color_space", color_space, _MMCQ_COLOR_SPACES, _MMCQ_COLOR_SPACE_INDEX)
        )
        if cs == 1 and v != 0:
            raise ValueError("color_space 'oklch' needs the variant 'colorthief'")
        object.__setattr__(self, "_variant", v)
        object.__setattr__(self, "_color_space", cs)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {"variant": self.variant, "color_space": self.color_space})

    def _to_native(self) -> tuple[Any, ...]:
        return (1, self._variant, self._color_space)

    @property
    def name(self) -> Literal["mmcq"]:
        """"mmcq"."""
        return "mmcq"

    @property
    def variant(self) -> Literal["colorthief", "colorthief-legacy", "colorthief-py", "node-vibrant"]:
        """- "colorthief": quantize 1.4.0, as colorthief 2.6 and later, and
          colorthief 2.2.1–2.4.0 installed with quantize 1.4.0. With `colors` or
          fewer distinct r, g, b values, it returns them in the order of first
          appearance. With "oklch", this test is on r, g, b before the
          conversion, and MMCQ on the OKLCH values has no short cut, as in
          colorthief 3.5.
        - "colorthief-legacy": quantize 1.2.0 (git) and 1.3.0, as colorthief
          2.2.1–2.4.0 with a lockfile from before 2024-10-04: the "colorthief"
          rules without the distinct-color short cut, and a one-cell box gives
          `(r1 << 3) + 4` (the center of the cell), not `r1 << 3`.
        - "colorthief-py": colorthief 0.2.1 on PyPI (color-thief-py) and
          quantize 1.0.2. It can return one color more or fewer than `colors`.
        - "node-vibrant": the quantizer of node-vibrant 3.2 and 4. It usually
          returns `ceil(0.75 * colors)` colors.
        """
        return _MMCQ_VARIANTS[self._variant]  # type: ignore[return-value]

    @property
    def color_space(self) -> Literal["rgb", "oklch"]:
        """Only with "colorthief". "oklch" is the colorthief 3 default."""
        return _MMCQ_COLOR_SPACES[self._color_space]  # type: ignore[return-value]


class RgbQuantOptions(_Options):
    """RgbQuant, as image-q `RGBQuant`."""

    __slots__ = ("_histogram",)

    def __init__(self, *, histogram: Literal["min-pop", "top-pop"] | None = None) -> None:
        h = (
            0
            if histogram is None
            else _parse_name("histogram", histogram, _RGBQUANT_HISTOGRAMS, _RGBQUANT_HISTOGRAM_INDEX)
        )
        object.__setattr__(self, "_histogram", h)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {"histogram": self.histogram})

    def _to_native(self) -> tuple[Any, ...]:
        return (4, self._histogram)

    @property
    def name(self) -> Literal["rgbquant"]:
        """"rgbquant"."""
        return "rgbquant"

    @property
    def histogram(self) -> Literal["min-pop", "top-pop"]:
        """The histogram: "min-pop" or "top-pop"."""
        return _RGBQUANT_HISTOGRAMS[self._histogram]  # type: ignore[return-value]


class PnnOptions(_Options):
    """Pairwise nearest neighbor, as gifenc `quantize`."""

    __slots__ = ("_bins", "_sqrt", "_one_bit_alpha", "_clear_alpha_threshold", "_clear_alpha_color")

    def __init__(
        self,
        *,
        bins: Literal["rgb565", "rgb444"] | None = None,
        sqrt: bool | None = None,
        one_bit_alpha: bool | int | None = None,
        clear_alpha_threshold: int | None = None,
        clear_alpha_color: int | None = None,
    ) -> None:
        b = 0 if bins is None else _parse_name("bins", bins, _PNN_BINS, _PNN_BIN_INDEX)
        s = True if sqrt is None else _parse_bool("sqrt", sqrt)
        oba = _parse_one_bit_alpha(one_bit_alpha)
        threshold = (
            0
            if clear_alpha_threshold is None
            else _int_in_range("clear_alpha_threshold", clear_alpha_threshold, 0, 255)
        )
        color = (
            0 if clear_alpha_color is None else _int_in_range("clear_alpha_color", clear_alpha_color, 0, 255)
        )
        object.__setattr__(self, "_bins", b)
        object.__setattr__(self, "_sqrt", s)
        object.__setattr__(self, "_one_bit_alpha", oba)
        object.__setattr__(self, "_clear_alpha_threshold", threshold)
        object.__setattr__(self, "_clear_alpha_color", color)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return (
            (),
            {
                "bins": self.bins,
                "sqrt": self._sqrt,
                "one_bit_alpha": self._one_bit_alpha,
                "clear_alpha_threshold": self._clear_alpha_threshold,
                "clear_alpha_color": self._clear_alpha_color,
            },
        )

    def _key(self) -> Any:
        return (
            self._bins,
            self._sqrt,
            _one_bit_alpha_key(self._one_bit_alpha),
            self._clear_alpha_threshold,
            self._clear_alpha_color,
        )

    def _to_native(self) -> tuple[Any, ...]:
        return (
            5,
            self._bins,
            self._sqrt,
            _one_bit_alpha_native(self._one_bit_alpha),
            self._clear_alpha_threshold,
            self._clear_alpha_color,
        )

    @property
    def name(self) -> Literal["pnn"]:
        """"pnn"."""
        return "pnn"

    @property
    def bins(self) -> Literal["rgb565", "rgb444"]:
        """The bins of the histogram without alpha. With `alpha=True`, the bins
        are always gifenc's "rgba4444": "rgb444" raises `ValueError`, and
        "rgb565" (the default) is ignored."""
        return _PNN_BINS[self._bins]  # type: ignore[return-value]

    @property
    def sqrt(self) -> bool:
        """Weight the bins by the square root of their counts, as gifenc
        `useSqrt`. As in gifenc, the weight is off anyway when `colors^2`
        divided by the number of non-empty bins (of all images together) is
        less than 0.022."""
        return self._sqrt

    @property
    def one_bit_alpha(self) -> bool | int:
        """Only with `alpha=True`. True or a threshold from 0 to 255: an alpha
        at or below the threshold becomes 0, and a larger alpha becomes 255.
        True means 127. 0 is a real threshold here; gifenc reads 0 as off."""
        return self._one_bit_alpha

    @property
    def clear_alpha_threshold(self) -> int:
        """Only with `alpha=True`. From 0 to 255. After `one_bit_alpha`, a
        palette color with alpha at or below this value becomes
        `clear_alpha_color` with alpha 0, and duplicates are merged. This step
        is gifenc's `clearAlpha: true`, which is always on; it is not the
        sample option `clear_transparent`."""
        return self._clear_alpha_threshold

    @property
    def clear_alpha_color(self) -> int:
        """Only with `alpha=True`. The r, g, and b of a cleared color, from 0
        to 255."""
        return self._clear_alpha_color


class ExtcolorsOptions(_Options):
    """The tolerance grouping of extcolors 1.0."""

    __slots__ = ("_tolerance",)

    def __init__(self, *, tolerance: float | None = None) -> None:
        value = 32.0 if tolerance is None else _number_in_range("tolerance", tolerance, 0.0, 100.0)
        object.__setattr__(self, "_tolerance", value)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {"tolerance": self._tolerance})

    def _to_native(self) -> tuple[Any, ...]:
        return (11, self._tolerance)

    @property
    def name(self) -> Literal["extcolors"]:
        """"extcolors"."""
        return "extcolors"

    @property
    def tolerance(self) -> float:
        """The CIE76 tolerance in Lab, from 0 to 100. 0 gives every distinct
        color."""
        return self._tolerance


# The native form of each algorithm name, with the default options.
_ALGORITHM_DEFAULTS: dict[str, tuple[Any, ...]] = {
    "wu": (0, 5),
    "mmcq": (1, 0, 0),
    "neuquant": (2,),
    "neuquant-float": (3,),
    "rgbquant": (4, 0),
    "pnn": (5, 0, True, None, 0, 0),
    "median-cut": (6,),
    "max-coverage": (7,),
    "octree": (8,),
    "exact": (9,),
    "colorgram": (10,),
    "extcolors": (11, 32.0),
}


class Posterize(_Options):
    """Round the channels to multiples of a step before the palette and the
    remap: `min(255, round(v / step) * step)`. This is gifenc `prequantize`,
    except that gifenc does not clamp. The alpha step is applied before
    `one_bit_alpha`, as in gifenc."""

    __slots__ = ("_rgb", "_alpha", "_one_bit_alpha")

    def __init__(
        self,
        *,
        rgb: int | None = None,
        alpha: int | None = None,
        one_bit_alpha: bool | int | None = None,
    ) -> None:
        r = 1 if rgb is None else _int_in_range("rgb", rgb, 1, 255)
        a = 1 if alpha is None else _int_in_range("alpha", alpha, 1, 255)
        oba = _parse_one_bit_alpha(one_bit_alpha)
        object.__setattr__(self, "_rgb", r)
        object.__setattr__(self, "_alpha", a)
        object.__setattr__(self, "_one_bit_alpha", oba)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {"rgb": self._rgb, "alpha": self._alpha, "one_bit_alpha": self._one_bit_alpha})

    def _key(self) -> Any:
        return (self._rgb, self._alpha, _one_bit_alpha_key(self._one_bit_alpha))

    def _to_native(self) -> tuple[int, int, int | None]:
        return (self._rgb, self._alpha, _one_bit_alpha_native(self._one_bit_alpha))

    @property
    def rgb(self) -> int:
        """The step of r, g, and b. gifenc's default is 5. 1 makes no change."""
        return self._rgb

    @property
    def alpha(self) -> int:
        """The step of the alpha. gifenc's default is 10. 1 makes no change."""
        return self._alpha

    @property
    def one_bit_alpha(self) -> bool | int:
        """True or a threshold, as `PnnOptions.one_bit_alpha`, but it needs no
        `alpha=True` and also works in `apply_palette`. With
        `clear_transparent`, a pixel that it makes transparent is cleared too."""
        return self._one_bit_alpha


class DitherOptions(_Options):
    """A dither kernel and its options. The kernels and the defaults are those
    of image-q 4."""

    __slots__ = (
        "_kernel",
        "_strength",
        "_serpentine",
        "_min_distance",
        "_gimp_error",
        "_queue_size",
        "_propagation",
    )

    def __init__(
        self,
        kernel: DitherKernel,
        *,
        strength: float | None = None,
        serpentine: bool | None = None,
        min_distance: float | None = None,
        gimp_error: bool | None = None,
        queue_size: int | None = None,
        propagation: float | None = None,
    ) -> None:
        code = _parse_name("kernel", kernel, _DITHER_KERNELS, _DITHER_KERNEL_INDEX)
        s = 1.0 if strength is None else _number_in_range("strength", strength, 0.0, 1.0)
        serp = True if serpentine is None else _parse_bool("serpentine", serpentine)
        md = 0.0 if min_distance is None else _number_in_range("min_distance", min_distance, 0.0, 1.0)
        ge = False if gimp_error is None else _parse_bool("gimp_error", gimp_error)
        qs = 16 if queue_size is None else _int_in_range("queue_size", queue_size, 2, _MAX_U32)
        prop = 1.0
        if propagation is not None:
            prop = _number("propagation", propagation)
            if not (prop >= 0.0 and prop != float("inf")):
                raise ValueError(f"propagation must be a finite number of 0 or more, not {_float_text(prop)}")
        # An option that does not apply to the kernel fails, unless it is
        # equal to the default.
        none = code == 0
        riemersma = code == _DITHER_KERNEL_INDEX["riemersma"]
        not_applied = [
            ("strength", none and s != 1.0),
            ("serpentine", (none or riemersma) and not serp),
            ("min_distance", (none or riemersma) and md != 0.0),
            ("gimp_error", (none or riemersma) and ge),
            ("queue_size", not riemersma and qs != 16),
            ("propagation", not riemersma and prop != 1.0),
        ]
        for name, failed in not_applied:
            if failed:
                raise ValueError(f"{name} does not apply to the kernel '{_DITHER_KERNELS[code]}'")
        object.__setattr__(self, "_kernel", code)
        object.__setattr__(self, "_strength", s)
        object.__setattr__(self, "_serpentine", serp)
        object.__setattr__(self, "_min_distance", md)
        object.__setattr__(self, "_gimp_error", ge)
        object.__setattr__(self, "_queue_size", qs)
        object.__setattr__(self, "_propagation", prop)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return (
            (_DITHER_KERNELS[self._kernel],),
            {
                "strength": self._strength,
                "serpentine": self._serpentine,
                "min_distance": self._min_distance,
                "gimp_error": self._gimp_error,
                "queue_size": self._queue_size,
                "propagation": self._propagation,
            },
        )

    def _to_native(self) -> tuple[Any, ...]:
        return (
            self._kernel,
            self._strength,
            self._serpentine,
            self._min_distance,
            self._gimp_error,
            self._queue_size,
            self._propagation,
        )

    @property
    def kernel(self) -> DitherKernel:
        """The kernel."""
        return _DITHER_KERNELS[self._kernel]  # type: ignore[return-value]

    @property
    def strength(self) -> float:
        """Multiply the diffused error by this value, from 0 to 1. This is not
        the curve of imagequant `dithering_level`; for about its result, pass
        `(1 - (1 - level) ** 2) * 15 / 16`. Default: 1."""
        return self._strength

    @property
    def serpentine(self) -> bool:
        """Alternate the scan direction of rows. Default: True."""
        return self._serpentine

    @property
    def min_distance(self) -> float:
        """Do not diffuse the error of a pixel whose distance to its palette
        color is less than this value. The distance is between the original
        pixel and its palette color, divided by the distance from
        (0, 0, 0, 0) to (255, 255, 255, 255): from 0 to 1, as image-q
        `minimumColorDistanceToDither`. Default: 0."""
        return self._min_distance

    @property
    def gimp_error(self) -> bool:
        """Compute the error as GIMP does (image-q `calculateErrorLikeGIMP`).
        Default: False."""
        return self._gimp_error

    @property
    def queue_size(self) -> int:
        """"riemersma" only. An integer of 2 or more. Default: 16."""
        return self._queue_size

    @property
    def propagation(self) -> float:
        """"riemersma" only. 0 or more. Default: 1."""
        return self._propagation


_SWATCH_TARGET_FIELDS = (
    ("target_dark_luma", 0.26),
    ("max_dark_luma", 0.45),
    ("min_light_luma", 0.55),
    ("target_light_luma", 0.74),
    ("min_normal_luma", 0.3),
    ("target_normal_luma", 0.5),
    ("max_normal_luma", 0.7),
    ("target_mutes_saturation", 0.3),
    ("max_mutes_saturation", 0.4),
    ("target_vibrant_saturation", 1.0),
    ("min_vibrant_saturation", 0.35),
    ("weight_saturation", 3.0),
    ("weight_luma", 6.5),
    ("weight_population", 0.5),
)


class SwatchTargets(_Options):
    """The targets and weights of the node-vibrant generator. The defaults are
    those of node-vibrant 4. `target_mutes_saturation` is also the lightness of
    derived muted swatches, as in node-vibrant."""

    __slots__ = ("_values",)

    def __init__(
        self,
        *,
        target_dark_luma: float | None = None,
        max_dark_luma: float | None = None,
        min_light_luma: float | None = None,
        target_light_luma: float | None = None,
        min_normal_luma: float | None = None,
        target_normal_luma: float | None = None,
        max_normal_luma: float | None = None,
        target_mutes_saturation: float | None = None,
        max_mutes_saturation: float | None = None,
        target_vibrant_saturation: float | None = None,
        min_vibrant_saturation: float | None = None,
        weight_saturation: float | None = None,
        weight_luma: float | None = None,
        weight_population: float | None = None,
    ) -> None:
        given = (
            target_dark_luma,
            max_dark_luma,
            min_light_luma,
            target_light_luma,
            min_normal_luma,
            target_normal_luma,
            max_normal_luma,
            target_mutes_saturation,
            max_mutes_saturation,
            target_vibrant_saturation,
            min_vibrant_saturation,
            weight_saturation,
            weight_luma,
            weight_population,
        )
        values = tuple(
            default if value is None else _number(name, value)
            for (name, default), value in zip(_SWATCH_TARGET_FIELDS, given)
        )
        object.__setattr__(self, "_values", values)

    def _args(self) -> tuple[tuple[Any, ...], dict[str, Any]]:
        return ((), {name: value for (name, _), value in zip(_SWATCH_TARGET_FIELDS, self._values)})


def _swatch_target_property(index: int) -> property:
    return property(lambda self: self._values[index])


# The properties of the fields. `__init__.pyi` types them.
for _index, (_name, _default) in enumerate(_SWATCH_TARGET_FIELDS):
    setattr(SwatchTargets, _name, _swatch_target_property(_index))
del _index, _name, _default


class NearestColorResult(_Frozen):
    """The result of `nearest_color`."""

    __slots__ = ("_index", "_distance")

    def __new__(cls, *args: Any, **kwargs: Any) -> NearestColorResult:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def index(self) -> int:
        """The index of the nearest palette color. A tie goes to the lowest
        index."""
        return self._index

    @property
    def distance(self) -> float:
        """The raw value of the distance formula, as image-q `calculateRaw`:
        for "euclidean", the square root of the sum of squared differences of
        r, g, b, and a. gifenc gives the squared value."""
        return self._distance

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, NearestColorResult):
            return NotImplemented
        return (self._index, self._distance) == (other._index, other._distance)

    __hash__ = None  # type: ignore[assignment]

    def __repr__(self) -> str:
        return f"NearestColorResult(index={self._index}, distance={self._distance!r})"


class Swatch(PaletteColor):
    """A color selected for a role. It can be pickled and copied, as
    `PaletteColor`; `__reduce__` also keeps the text colors and `derived`."""

    __slots__ = ("_hsl", "_title_text_color", "_body_text_color", "_derived")

    def __new__(cls, *args: Any, **kwargs: Any) -> Swatch:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def hsl(self) -> Hsl:
        """`(h, s, l)` of the unrounded channels, as in node-vibrant."""
        return Hsl(*self._hsl)

    @property
    def title_text_color(self) -> str:
        """The color for title text on this color. "node-vibrant": `"#fff"` or
        `"#000"`. "colorthief3": `"#ffffff"` or `"#000000"`."""
        return self._title_text_color

    @property
    def body_text_color(self) -> str:
        """The color for body text on this color, in the same form."""
        return self._body_text_color

    @property
    def derived(self) -> bool:
        """True when node-vibrant derived the swatch from another role because
        no palette color fit. A derived swatch has population 0 and proportion
        0, and its channels are integers as in node-vibrant's `hex`; its `hsl`
        and text colors come from the unrounded channels, as in node-vibrant."""
        return self._derived

    def __repr__(self) -> str:
        return (
            f"Swatch({self._fields_repr()}, title_text_color='{self._title_text_color}', "
            f"body_text_color='{self._body_text_color}', derived={self._derived})"
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (
            _swatch,
            (
                *self._rgb,
                self._population,
                self._proportion,
                *self._hsl,
                self._title_text_color,
                self._body_text_color,
                self._derived,
            ),
        )


def _swatch(
    r: int,
    g: int,
    b: int,
    population: int,
    proportion: float,
    h: float,
    s: float,
    l: float,  # noqa: E741
    title_text_color: str,
    body_text_color: str,
    derived: bool,
) -> Swatch:
    """The private constructor of `Swatch` for `pickle`. Later versions keep
    the name and accept these arguments."""
    color = PaletteColor(r, g, b, population=population)
    swatch = _new_color(Swatch, color._rgb, 255, color._population, float(proportion))
    object.__setattr__(swatch, "_hsl", (float(h), float(s), float(l)))
    object.__setattr__(swatch, "_title_text_color", str(title_text_color))
    object.__setattr__(swatch, "_body_text_color", str(body_text_color))
    object.__setattr__(swatch, "_derived", bool(derived))
    return swatch


SWATCH_ROLES: tuple[SwatchRole, ...] = (
    "Vibrant",
    "DarkVibrant",
    "LightVibrant",
    "Muted",
    "DarkMuted",
    "LightMuted",
)
_SWATCH_ROLE_INDEX = {name: i for i, name in enumerate(SWATCH_ROLES)}


class Swatches(_Frozen):
    """The swatches. A mapping from the role names, in the order of
    `SWATCH_ROLES`, and also properties with snake_case names. A role is None
    when no color fits it and none can be derived."""

    __slots__ = ("_items",)

    def __new__(cls, *args: Any, **kwargs: Any) -> Swatches:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @classmethod
    def _from_items(cls, items: tuple[Swatch | None, ...]) -> Swatches:
        obj = object.__new__(cls)
        object.__setattr__(obj, "_items", items)
        return obj

    @classmethod
    def _from_native(cls, raw: tuple[Any, ...]) -> Swatches:
        return cls._from_items(tuple(None if item is None else _swatch(*item) for item in raw))

    def _role(self, key: Any) -> int | None:
        return _SWATCH_ROLE_INDEX.get(key) if isinstance(key, str) else None

    def __getitem__(self, key: Any) -> Swatch | None:
        role = self._role(key)
        if role is None:
            raise KeyError(key)
        return self._items[role]

    def __len__(self) -> int:
        return len(SWATCH_ROLES)

    def __iter__(self) -> Any:
        return iter(SWATCH_ROLES)

    def __contains__(self, key: object) -> bool:
        return self._role(key) is not None

    def get(self, key: Any, default: Any = None, /) -> Any:
        """Returns the swatch of the role `key`, or `default` when `key` is not
        a role."""
        role = self._role(key)
        return default if role is None else self._items[role]

    def keys(self) -> collections.abc.KeysView[SwatchRole]:
        """The role names."""
        return collections.abc.KeysView(self)  # type: ignore[arg-type]

    def values(self) -> collections.abc.ValuesView[Swatch | None]:
        """The swatches."""
        return collections.abc.ValuesView(self)  # type: ignore[arg-type]

    def items(self) -> collections.abc.ItemsView[SwatchRole, Swatch | None]:
        """The pairs of a role name and its swatch."""
        return collections.abc.ItemsView(self)  # type: ignore[arg-type]

    @property
    def vibrant(self) -> Swatch | None:
        """The swatch of the role Vibrant."""
        return self._items[0]

    @property
    def dark_vibrant(self) -> Swatch | None:
        """The swatch of the role DarkVibrant."""
        return self._items[1]

    @property
    def light_vibrant(self) -> Swatch | None:
        """The swatch of the role LightVibrant."""
        return self._items[2]

    @property
    def muted(self) -> Swatch | None:
        """The swatch of the role Muted."""
        return self._items[3]

    @property
    def dark_muted(self) -> Swatch | None:
        """The swatch of the role DarkMuted."""
        return self._items[4]

    @property
    def light_muted(self) -> Swatch | None:
        """The swatch of the role LightMuted."""
        return self._items[5]

    def _dict(self) -> dict[str, Swatch | None]:
        return dict(zip(SWATCH_ROLES, self._items))

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, collections.abc.Mapping):
            return NotImplemented
        return self._dict() == dict(other)

    __hash__ = None  # type: ignore[assignment]

    def __repr__(self) -> str:
        return f"Swatches({self._dict()!r})"

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        return (_swatches, (self._items,))


collections.abc.Mapping.register(Swatches)


def _swatches(items: Sequence[Swatch | None]) -> Swatches:
    """The private constructor of `Swatches` for `pickle`: the swatch of each
    role in the order of `SWATCH_ROLES`."""
    swatches: list[Swatch | None] = [None] * len(SWATCH_ROLES)
    for i, item in zip(range(len(SWATCH_ROLES)), items):
        if item is not None and not isinstance(item, Swatch):
            raise TypeError(f"each item must be a Swatch or None, not {_type_name(item)}")
        swatches[i] = item
    return Swatches._from_items(tuple(swatches))


class IndexedImage(_Frozen):
    """An image whose pixels are palette indices."""

    __slots__ = ("_width", "_height", "_data", "_palette_data", "_populations", "_quality")

    def __init__(self, width: int, height: int, data: Any, palette: Any) -> None:
        """`palette` has one item for each color. An index that is not less
        than the palette length raises `InvalidImageError`. The populations
        of `palette` are counted from `data`."""
        w = _dimension("width", width)
        h = _dimension("height", height)
        raw = _bytes_of(data)
        palette_data = _colors_list("palette", palette)
        populations = _invoke(_OP_INDEXED_IMAGE, ((w, h, raw, palette_data),))
        self._set(w, h, raw, palette_data, populations, None)

    def _set(
        self,
        width: int,
        height: int,
        data: bytes,
        palette_data: bytes,
        populations: tuple[int, ...],
        quality: float | None,
    ) -> None:
        object.__setattr__(self, "_width", width)
        object.__setattr__(self, "_height", height)
        object.__setattr__(self, "_data", data)
        object.__setattr__(self, "_palette_data", palette_data)
        object.__setattr__(self, "_populations", populations)
        object.__setattr__(self, "_quality", quality)

    @classmethod
    def _from_native(cls, raw: tuple[Any, ...], quality: float | None = None) -> IndexedImage:
        obj = object.__new__(cls)
        obj._set(raw[0], raw[1], raw[2], raw[3], raw[4], raw[5] if quality is None else quality)
        return obj

    def _to_native(self) -> tuple[int, int, bytes, bytes]:
        return (self._width, self._height, self._data, self._palette_data)

    @property
    def width(self) -> int:
        """The width in pixels."""
        return self._width

    @property
    def height(self) -> int:
        """The height in pixels."""
        return self._height

    @property
    def palette(self) -> list[PaletteColor]:
        """1 to 256 colors. `population` counts the pixels of this image."""
        return _palette_list(self._palette_data, self._populations)

    @property
    def palette_data(self) -> bytes:
        """r, g, b, a for each color."""
        return self._palette_data

    @property
    def data(self) -> bytes:
        """`width * height` bytes, row-major: the palette index of each pixel."""
        return self._data

    @property
    def quality(self) -> float | None:
        """The quality when `quantize` had `quality_min` or `quality_target`, otherwise None."""
        return self._quality

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the palette indices as a NumPy array with the shape
        `(height, width)` and the type `uint8`. Without a copy, the array is
        read-only and shares the memory of `data`."""
        return _numpy_array(self._data, (self._height, self._width), dtype, copy)

    def __repr__(self) -> str:
        return f"IndexedImage(width={self._width}, height={self._height}, colors={len(self._populations)})"

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        """Pickling and copying keep the pixels, the palette with its
        populations, and `quality`, so a result can come back from a process
        pool. The same version rule as `PaletteColor` applies."""
        return (
            _indexed_image,
            (self._width, self._height, self._data, self._palette_data, self._quality),
        )


def _indexed_image(
    width: int, height: int, data: bytes, palette_data: bytes, quality: float | None = None
) -> IndexedImage:
    """The private constructor of `IndexedImage` for `pickle`. Later versions
    keep the name and accept these arguments."""
    w = _dimension("width", width)
    h = _dimension("height", height)
    raw = _bytes_of(data)
    palette = _bytes_of(palette_data)
    # Whole colors only, as the native constructor reads them.
    palette = palette[: len(palette) - len(palette) % 4]
    populations = _invoke(_OP_INDEXED_IMAGE, ((w, h, raw, palette),))
    image = object.__new__(IndexedImage)
    image._set(w, h, raw, palette, populations, None if quality is None else float(quality))
    return image


# The 226 colors of the Pillow WEB palette, in Pillow's order: 10 black
# entries, then the 6x6x6 cube of the values 0, 51, 102, 153, 204, and 255
# with red changing fastest.
WEB_PALETTE: tuple[tuple[int, int, int], ...] = ((0, 0, 0),) * 10 + tuple(
    (i % 6 * 51, i // 6 % 6 * 51, i // 36 * 51) for i in range(216)
)


# ---------------------------------------------------------------------------
# Module constants derived from the native crate
# ---------------------------------------------------------------------------

_SUPPORT_RAW: tuple[tuple[str, str, bool, bool, bool], ...] = _invoke(_OP_FORMAT_SUPPORT, ())
FORMAT_SUPPORT: tuple[FormatSupport, ...] = tuple(
    FormatSupport._from_native(item) for item in _SUPPORT_RAW
)
_FORMAT_NAMES: tuple[str, ...] = tuple(item[0] for item in _SUPPORT_RAW)
_FORMAT_INDEX: dict[str, int] = {name: i for i, name in enumerate(_FORMAT_NAMES)}


# ---------------------------------------------------------------------------
# Functions
# ---------------------------------------------------------------------------


def detect(data: Any) -> DetectedFormat | None:
    """Identifies the image format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """
    raw = _invoke(_OP_DETECT, (_bytes_of(data),))
    return None if raw is None else DetectedFormat._from_native(raw)


def detect_prefix_len(data: Any) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """
    return _invoke(_OP_DETECT_PREFIX_LEN, (_bytes_of(data),))


def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the image format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """
    raw = _invoke(_OP_DETECT_FILE, (path,))
    return None if raw is None else DetectedFormat._from_native(raw)


def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the image format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """
    if not f.seekable():
        raise io.UnsupportedOperation(
            "the file object is not seekable; read a prefix of detect_prefix_len(data) bytes and call detect"
        )
    position = f.tell()
    data = bytearray()
    try:
        while True:
            needed = detect_prefix_len(bytes(data))
            if len(data) >= needed:
                break
            while len(data) < needed:
                chunk = f.read(needed - len(data))
                if chunk is None:
                    raise BlockingIOError("the file object is in non-blocking mode and has no data")
                if not isinstance(chunk, bytes):
                    raise TypeError(f"expected bytes from read(), not {type(chunk).__name__}")
                if not chunk:
                    return detect(bytes(data))
                data += chunk
    finally:
        f.seek(position)
    return detect(bytes(data))


def supported_formats() -> list[ImageFormat]:
    """Returns the identifiers of every format that `detect` can return."""
    return list(_FORMAT_NAMES)  # type: ignore[return-value]


def read_image_info(data: Any, *, formats: Sequence[ImageFormat] | None = None) -> ImageInfo:
    """Parses the header and the metadata of an encoded image. Does not
    decompress the pixel data.
    """
    fmt_codes = _parse_formats(formats)
    return _info_from_native(_invoke(_OP_READ_IMAGE_INFO, (_bytes_of(data), fmt_codes)))


def read_image_info_file(
    path: str | os.PathLike[str], *, formats: Sequence[ImageFormat] | None = None
) -> ImageInfo:
    """Parses the header and the metadata of the image in the file at `path`.
    Reads only the byte ranges that it needs. For PNG, it stops at the first
    `IDAT` chunk. For JPEG, it stops at the end of the first `SOS` header.
    """
    fmt_codes = _parse_formats(formats)
    return _info_from_native(_invoke(_OP_READ_IMAGE_INFO_FILE, (path, fmt_codes)))


def decode(
    data: Any,
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = DEFAULT_MAX_PIXELS,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage:
    """Decodes an encoded image. Detects the format with `detect`."""
    options = _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
    raw = _invoke(_OP_DECODE, (_bytes_of(data), options))
    return DecodedImage._from_decoded_native(raw)


def decode_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = DEFAULT_MAX_PIXELS,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage:
    """Decodes the image in the file at `path`. Reads the whole file only when
    the format has a decoder and is in `formats`, and the image has no more
    pixels than `max_pixels`.
    """
    options = _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
    raw = _invoke(_OP_DECODE_FILE, (path, options))
    return DecodedImage._from_decoded_native(raw)


def encode(image: RawImage | IndexedImage, options: EncodeOptions) -> bytes:
    """Encodes a raw image or an indexed image in the format that `options`
    selects. An array of pixels, for example a NumPy array, is a raw image as
    `RawImage.from_array` makes it."""
    native_options = _encode_options_native(options)
    if isinstance(image, IndexedImage):
        return _invoke(_OP_ENCODE_INDEXED, (image._to_native(), native_options))
    if isinstance(image, RawImage):
        return _invoke(_OP_ENCODE, ((image._width, image._height, image._data), native_options))
    pixels = _array_pixels("image", image)
    if pixels is None:
        raise TypeError(
            "image must be a RawImage, an IndexedImage, or an array of pixels, "
            f"not {type(image).__name__}"
        )
    return _invoke(_OP_ENCODE, (pixels, native_options))


def compare_images(
    a: Any,
    b: Any,
    *,
    algorithm: Literal["pixelmatch8", "pixelmatch7", "pixelmatch6"] | None = "pixelmatch8",
    threshold: float | None = 0.1,
    include_aa: bool | None = False,
    alpha: float | None = 0.1,
    aa_color: Sequence[int] | None = (255, 255, 0),
    diff_color: Sequence[int] | None = (255, 0, 0),
    diff_color_alt: Sequence[int] | None = None,
    diff_mask: bool | None = False,
    checkerboard: bool | None = True,
    window_size: int | None = None,
    ignore_mask: Any = None,
    decode: DecodeOptions | None = None,
    diff: Literal["raw"] | EncodeOptions | None = None,
    decoded: bool | None = False,
) -> CompareResult:
    """Compares two images pixel by pixel with the algorithm of pixelmatch.

    Each input is a `RawImage`, an array of pixels, or an encoded file.
    """
    ws = None if window_size is None else _positive_int("window_size", window_size, _MAX_U32)
    mask = None if ignore_mask is None else _bytes_of(ignore_mask)
    diff_opt = _parse_output_option("diff", diff)
    in_a = _input_native(a, "a")
    in_b = _input_native(b, "b")
    alg = (
        0
        if algorithm is None
        else _parse_name("algorithm", algorithm, _COMPARE_ALGORITHMS, _COMPARE_ALGORITHM_INDEX)
    )
    thresh = 0.1 if threshold is None else _fraction("threshold", threshold)
    inc_aa = False if include_aa is None else _parse_bool("include_aa", include_aa)
    alp = 0.1 if alpha is None else _fraction("alpha", alpha)
    aa_c = (255, 255, 0) if aa_color is None else _parse_color("aa_color", aa_color)
    diff_c = (255, 0, 0) if diff_color is None else _parse_color("diff_color", diff_color)
    diff_c_alt = _parse_color("diff_color_alt", diff_color_alt)
    dm = False if diff_mask is None else _parse_bool("diff_mask", diff_mask)
    cb = True if checkerboard is None else _parse_bool("checkerboard", checkerboard)
    dec_opts = _check_decode_options(decode)
    want_decoded = False if decoded is None else _parse_bool("decoded", decoded)
    raw = _invoke(
        _OP_COMPARE_IMAGES,
        (
            in_a,
            in_b,
            alg,
            thresh,
            inc_aa,
            alp,
            aa_c,
            diff_c,
            diff_c_alt,
            dm,
            cb,
            ws,
            mask,
            dec_opts,
            diff_opt,
            want_decoded,
        ),
    )
    return CompareResult._from_native(raw)


def ssim(
    a: Any,
    b: Any,
    *,
    map: bool | None = False,
    decode: DecodeOptions | None = None,
) -> SsimResult:
    """Calculates the structural similarity (SSIM) of two images.

    Each input is a `RawImage`, an array of pixels, or an encoded file. The images must have the
    same size, and each side must be 11 pixels or more.
    """
    in_a = _input_native(a, "a")
    in_b = _input_native(b, "b")
    want_map = False if map is None else _parse_bool("map", map)
    dec_opts = _check_decode_options(decode)
    return SsimResult._from_native(_invoke(_OP_SSIM, (in_a, in_b, want_map, dec_opts)))


def resize(
    image: Any,
    *,
    width: int | None = None,
    height: int | None = None,
    fit: ResizeFit | None = "fill",
    filter: ResizeFilter | None = "box",
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | EncodeOptions | None = "raw",
) -> RawImage | bytes:
    """Resizes an image that is a `RawImage`, an array of pixels, or an encoded
    file.

    Set `width`, `height`, or both. When only one is set, the other keeps the
    aspect ratio. An image that already has the target size gives a copy of
    its pixels. Returns a `RawImage`, or `bytes` when `output` is encode
    options.
    """
    w = None if width is None else _int_in_range("width", width, 1, _MAX_DIMENSION)
    h = None if height is None else _int_in_range("height", height, 1, _MAX_DIMENSION)
    fit_code = 0 if fit is None else _parse_name("fit", fit, _RESIZE_FITS, _RESIZE_FIT_INDEX)
    filter_code = (
        0 if filter is None else _parse_name("filter", filter, _RESIZE_FILTERS, _RESIZE_FILTER_INDEX)
    )
    out_opt = _parse_output_option("output", output)
    enc_opt = None if out_opt is None or out_opt is True else out_opt
    dec_opts = _check_decode_options(decode)
    result = _invoke(_OP_RESIZE, (_input_native(image), w, h, fit_code, filter_code, dec_opts, enc_opt))
    if isinstance(result, bytes):
        return result
    return RawImage._from_native(result)


def crop(
    image: Any,
    rect: Rect,
    *,
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | EncodeOptions | None = "raw",
) -> RawImage | bytes:
    """Copies the pixels in `rect` to a new image. The input is a `RawImage`,
    an array of pixels, or an encoded file.

    `rect` must be inside the image, and its width and height must be 1 or
    more. The result of `alpha_bounds` is a valid `rect`. Returns a
    `RawImage`, or `bytes` when `output` is encode options.
    """
    if not isinstance(rect, Rect):
        raise TypeError(f"rect must be a Rect, not {type(rect).__name__}")
    out_opt = _parse_output_option("output", output)
    enc_opt = None if out_opt is None or out_opt is True else out_opt
    dec_opts = _check_decode_options(decode)
    result = _invoke(
        _OP_CROP,
        (_input_native(image), rect._x, rect._y, rect._width, rect._height, dec_opts, enc_opt),
    )
    if isinstance(result, bytes):
        return result
    return RawImage._from_native(result)


def alpha_bounds(
    image: Any,
    *,
    min_alpha: int | None = 255,
    decode: DecodeOptions | None = None,
) -> Rect | None:
    """Returns the smallest rectangle that contains every pixel whose alpha is
    `min_alpha` or more. Returns `None` when there is no such pixel.

    The input is a `RawImage`, an array of pixels, or an encoded file.
    """
    alpha = 255 if min_alpha is None else _int_in_range("min_alpha", min_alpha, 0, 255)
    dec_opts = _check_decode_options(decode)
    raw = _invoke(_OP_ALPHA_BOUNDS, (_input_native(image), alpha, dec_opts))
    return None if raw is None else Rect._from_native(raw)


def hash_image(
    image: Any,
    *,
    algorithm: HashAlgorithm | None = None,
    hash_size: int | None = None,
    high_freq_factor: int | None = None,
    image_scale: int | None = None,
    wavelet: HashWavelet | None = None,
    remove_max_haar_ll: bool | None = None,
    bin_bits: int | None = None,
    hashes: Sequence[HashSpec] | None = None,
    decode: DecodeOptions | None = None,
) -> ImageHash | list[ImageHash]:
    """Computes the perceptual hash of an image with the algorithm of
    imagehash, or several hashes with `hashes`.

    The input is a `RawImage`, an array of pixels, or an encoded file.
    """
    single_options = (
        hash_size is not None
        or high_freq_factor is not None
        or image_scale is not None
        or wavelet is not None
        or remove_max_haar_ll is not None
        or bin_bits is not None
    )
    if algorithm is not None and hashes is not None:
        raise ValueError("give algorithm or hashes, not both")
    if algorithm is None and hashes is not None:
        if single_options:
            raise ValueError("with hashes, give the options of each hash in its HashSpec")
        if isinstance(hashes, (str, HashSpec)):
            raise TypeError("hashes must be a sequence of HashSpec")
        specs: list[tuple[Any, ...]] = []
        for item in hashes:
            if not isinstance(item, HashSpec):
                raise TypeError(f"each item of hashes must be a HashSpec, not {type(item).__name__}")
            specs.append(item._to_native())
        specs_tuple = tuple(specs)
    elif algorithm is None:
        raise ValueError("give algorithm or hashes")
    else:
        specs_tuple = (
            _build_hash_spec(
                algorithm,
                hash_size,
                high_freq_factor,
                image_scale,
                wavelet,
                remove_max_haar_ll,
                bin_bits,
            ),
        )
    dec_opts = _check_decode_options(decode)
    results = _invoke(_OP_HASH_IMAGE, (_input_native(image), specs_tuple, dec_opts))
    if hashes is None:
        return ImageHash._from_native(results[0])
    return [ImageHash._from_native(item) for item in results]


def hash_distance(a: ImageHash | str, b: ImageHash | str) -> int:
    """Returns the number of bits that differ between two hashes. Each hash is
    an `ImageHash` or its hexadecimal form.
    """
    return _invoke(_OP_HASH_DISTANCE, (_hash_operand("a", a), _hash_operand("b", b)))


# ---------------------------------------------------------------------------
# Palette functions
# ---------------------------------------------------------------------------


def extract_palette(
    images: Any,
    *,
    preset: Preset | None = None,
    colors: int | None = None,
    algorithm: PaletteAlgorithm | None = None,
    alpha: bool | None = None,
    distance: ColorDistance | None = None,
    fixed_colors: Sequence[ColorInput] | None = None,
    kmeans: int | None = None,
    sort: Literal["none", "population"] | None = None,
    fallback: Literal["none", "colorthief"] | None = None,
    region: Rect | None = None,
    region_fraction: tuple[float, float, float, float] | None = None,
    downscale: float | None = None,
    max_dimension: int | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    step: int | None = None,
    min_alpha: int | None = None,
    white_threshold: int | None = None,
    black_threshold: int | None = None,
    min_saturation: float | None = None,
    decode: DecodeOptions | None = None,
) -> list[PaletteColor]:
    """Builds a palette from one image or from several images.

    Each input is a `RawImage`, an array of pixels, or an encoded file; an
    object with the buffer protocol is one input, not a sequence. A buffer
    with `ndim >= 2`, for example a NumPy image, is an array of pixels, as
    `RawImage.from_array` reads it. A `str` or `PathLike` raises `TypeError`
    that suggests `Path(p).read_bytes()`. A file object raises `TypeError`
    that suggests `f.read()` or `buf.getbuffer()`. `region` is `Rect(x, y, width, height)`;
    for a Pillow box use `Rect(l, t, r - l, b - t)`. `Rect` takes integers;
    for fractions use `region_fraction`.

    Defaults without a preset: colors 10, algorithm "wu", alpha False,
    distance "euclidean", kmeans 0, sort "population", fallback "none",
    downscale 1, max_dimension 0, clear_transparent = alpha, step 1, min_alpha 125
    (0 when alpha is True), white_threshold 255, black_threshold 0,
    min_saturation 0. `region_fraction` is `(x, y, width, height)` as
    fractions.
    """
    options = _palette_options(
        preset,
        colors,
        algorithm,
        alpha,
        distance,
        fixed_colors,
        kmeans,
        region,
        region_fraction,
        downscale,
        max_dimension,
        clear_transparent,
        posterize,
        step,
        min_alpha,
        white_threshold,
        black_threshold,
        min_saturation,
        decode,
    )
    sort_code = _opt_name("sort", sort, _PALETTE_SORTS, _PALETTE_SORT_INDEX)
    fallback_code = _opt_name("fallback", fallback, _FALLBACKS, _FALLBACK_INDEX)
    inputs, is_list = _palette_images(images)
    raw = _invoke(_OP_EXTRACT_PALETTE, (inputs, options, sort_code, fallback_code, is_list))
    return _palette_list(raw[0], raw[1])


def nearest_color(
    palette: Sequence[ColorInput], color: ColorInput, *, distance: ColorDistance | None = None
) -> NearestColorResult:
    """Finds the palette color nearest to `color`. `palette` has 1 or more
    colors. A color with 3 channels has alpha 255, and the distance always
    includes alpha (except "euclidean-bt709-noalpha"). gifenc ignores alpha
    for an `[r, g, b]` color; pass `[c.rgb for c in palette]` for its result.
    """
    palette_data = _colors_list("palette", palette)
    color_data = _color_input("color", color)
    distance_code = _opt_name("distance", distance, _COLOR_DISTANCES, _COLOR_DISTANCE_INDEX)
    if not palette_data:
        raise ValueError("palette must have at least one color")
    index, value = _invoke(_OP_NEAREST_COLOR, (palette_data, color_data, distance_code))
    result = object.__new__(NearestColorResult)
    object.__setattr__(result, "_index", index)
    object.__setattr__(result, "_distance", value)
    return result


def select_swatches(
    palette: Sequence[PaletteColor],
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
) -> Swatches:
    """Selects the swatches from a palette that the caller has. An empty
    palette gives None for every role, as node-vibrant.

    `generator` is "node-vibrant" (the default generator of node-vibrant 4,
    including the derivation of empty roles; node-vibrant 3.2 differs only for
    palette colors or weights of 0) or "colorthief3" (`classifySwatches` of
    colorthief 3.5). None means "node-vibrant". `targets` applies only to
    "node-vibrant".
    """
    generator_native = _generator_native(generator, targets)
    message = "palette must be a sequence of PaletteColor"
    if isinstance(palette, str):
        raise TypeError(message)
    try:
        iterator = iter(palette)
    except TypeError:
        raise TypeError(message) from None
    data = bytearray()
    populations = []
    for index, item in enumerate(iterator):
        if not isinstance(item, PaletteColor):
            raise TypeError(f"palette[{index}] must be a PaletteColor, not {_type_name(item)}")
        data += bytes((*item._rgb, item._a))
        populations.append(item._population)
    raw = _invoke(_OP_SELECT_SWATCHES, (bytes(data), tuple(populations), generator_native))
    return Swatches._from_native(raw)


def extract_swatches(
    images: Any,
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
    preset: Preset | None = None,
    colors: int | None = None,
    algorithm: PaletteAlgorithm | None = None,
    alpha: bool | None = None,
    distance: ColorDistance | None = None,
    fixed_colors: Sequence[ColorInput] | None = None,
    kmeans: int | None = None,
    sort: Literal["none", "population"] | None = None,
    fallback: Literal["none", "colorthief"] | None = None,
    region: Rect | None = None,
    region_fraction: tuple[float, float, float, float] | None = None,
    downscale: float | None = None,
    max_dimension: int | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    step: int | None = None,
    min_alpha: int | None = None,
    white_threshold: int | None = None,
    black_threshold: int | None = None,
    min_saturation: float | None = None,
    decode: DecodeOptions | None = None,
) -> Swatches:
    """Builds a palette and selects the swatches: `extract_palette` and then
    `select_swatches`. With the defaults, gives the same swatches as
    node-vibrant 4 `Vibrant.from(png).getPalette()`.

    The keyword arguments of `extract_palette` default to the preset of the
    generator: "node-vibrant", or "colorthief3" with 16 colors.
    """
    generator_native = _generator_native(generator, targets)
    options = _palette_options(
        preset,
        colors,
        algorithm,
        alpha,
        distance,
        fixed_colors,
        kmeans,
        region,
        region_fraction,
        downscale,
        max_dimension,
        clear_transparent,
        posterize,
        step,
        min_alpha,
        white_threshold,
        black_threshold,
        min_saturation,
        decode,
    )
    sort_code = _opt_name("sort", sort, _PALETTE_SORTS, _PALETTE_SORT_INDEX)
    fallback_code = _opt_name("fallback", fallback, _FALLBACKS, _FALLBACK_INDEX)
    inputs, is_list = _palette_images(images)
    raw = _invoke(
        _OP_EXTRACT_SWATCHES,
        (inputs, options, sort_code, fallback_code, is_list, generator_native),
    )
    return Swatches._from_native(raw)


def remap_palette(image: IndexedImage, order: Sequence[int]) -> IndexedImage:
    """Reorders the palette, as Pillow `remap_palette`: `order[new] = old`.

    - Entries that are not less than the palette length are allowed only
      after the last valid entry, and are ignored (so `list(range(256))` is
      the identity); in another position they raise `ValueError`.
    - A duplicate entry repeats the color, with the pixels at the last
      position, as in Pillow. At most 256 entries.
    - The colors that `order` leaves out are dropped; a pixel that uses one
      raises `ValueError` (Pillow maps it to index 0).

    A caller-made `IndexedImage` gets populations counted from its pixels.
    """
    if not isinstance(image, IndexedImage):
        raise TypeError(f"image must be an IndexedImage, not {_type_name(image)}")
    message = "order must be a sequence of integers"
    if isinstance(order, str):
        raise TypeError(message)
    try:
        iterator = iter(order)
    except TypeError:
        raise TypeError(message) from None
    entries = []
    for item in iterator:
        if isinstance(item, bool):
            raise TypeError(message)
        entry = operator.index(item)
        if entry < 0:
            # A value below the range of a 64-bit integer shows as -1.
            shown = entry if entry >= -(1 << 63) else -1
            raise ValueError(f"the entries of order must be 0 or more, not {shown}")
        entries.append(min(entry, _MAX_U32))
    raw = _invoke(_OP_REMAP_PALETTE, (image._to_native(), tuple(entries)))
    return IndexedImage._from_native(raw, image._quality)


def apply_palette(
    image: Any,
    palette: Sequence[ColorInput],
    *,
    preset: Preset | None = None,
    dither: DitherKernel | DitherOptions | None = None,
    distance: ColorDistance | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    decode: DecodeOptions | None = None,
    output: Literal["indexed", "raw"] | EncodeOptions | None = None,
) -> IndexedImage | RawImage | bytes:
    """Maps each pixel of an image to a color of `palette`, and keeps the
    order of `palette`. The input is a raw image, an array of pixels, or an
    encoded file.
    `palette` has 1 or more colors, and 256 or fewer for "indexed" output and
    indexed PNG files. Returns an `IndexedImage`, a `RawImage` for "raw", or
    `bytes` for encode options; a PNG file is indexed in palette order unless
    `color_type` is set.

    `preset` sets the defaults of `dither`, `distance`, `clear_transparent`,
    and the orientation of `decode`. `clear_transparent` is as in
    `extract_palette`; image-q does not clear: pass False or its preset for
    its pixels. For a GIF transparent index, give that palette entry alpha 0
    (`(0, 0, 0, 0)`, not `(0, 0, 0)`).

    Defaults without a preset: dither "none", distance "euclidean",
    clear_transparent True when the palette has alpha, output "indexed".
    """
    palette_data = _colors_list("palette", palette)
    preset_code = _opt_name("preset", preset, _PRESETS, _PRESET_INDEX)
    dither_native = _dither_native(dither)
    distance_code = _opt_name("distance", distance, _COLOR_DISTANCES, _COLOR_DISTANCE_INDEX)
    clear = _opt_bool("clear_transparent", clear_transparent)
    posterize_native = _posterize_native(posterize)
    decode_native = _check_decode_options(decode)
    output_native = _palette_output(output)
    input_native = _palette_input("image", image, None)
    raw = _invoke(
        _OP_APPLY_PALETTE,
        (
            input_native,
            palette_data,
            preset_code,
            dither_native,
            distance_code,
            clear,
            posterize_native,
            decode_native,
            output_native,
        ),
    )
    return _palette_result(raw)


def quantize(
    image: Any,
    *,
    preset: Preset | None = None,
    colors: int | None = None,
    algorithm: PaletteAlgorithm | None = None,
    alpha: bool | None = None,
    distance: ColorDistance | None = None,
    fixed_colors: Sequence[ColorInput] | None = None,
    kmeans: int | None = None,
    sort: Literal["none", "population", "transparent-first"] | None = None,
    mapping: Literal["nearest", "algorithm"] | None = None,
    quality_min: float | None = None,
    quality_target: float | None = None,
    dither: DitherKernel | DitherOptions | None = None,
    region: Rect | None = None,
    region_fraction: tuple[float, float, float, float] | None = None,
    downscale: float | None = None,
    max_dimension: int | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    step: int | None = None,
    min_alpha: int | None = None,
    white_threshold: int | None = None,
    black_threshold: int | None = None,
    min_saturation: float | None = None,
    decode: DecodeOptions | None = None,
    output: Literal["indexed", "raw"] | EncodeOptions | None = None,
) -> IndexedImage | RawImage | bytes:
    """Reduces the colors of an image: builds a palette and maps the pixels to
    it, with one decode. The palette order follows `sort`: the order of the
    algorithm with a preset or `sort="none"`, otherwise "transparent-first".
    Without a preset and with `quality_target` 100 (the default), an image
    whose distinct colors that are not equal to a fixed color, plus the fixed
    colors, number `colors` or fewer keeps its colors, for every algorithm; a
    preset turns this off. The sample options apply only to the palette,
    except `clear_transparent` and `posterize`; every pixel is mapped.
    `distance` applies to both steps.

    `colors` also has the limit of the algorithm (see extract_palette).
    `sort` ("none", "population", "transparent-first") is as in Node.js.
    `mapping` "algorithm" uses the mapping of "median-cut", "max-coverage",
    and "octree" as Pillow `Image.quantize` does. `quality_min` raises
    `ImageQualityError` when the quality of the result is less than this
    value; `quality_target` uses the fewest colors, up to `colors`, whose
    quality reaches this value.

    Defaults without a preset: colors 256, algorithm "wu", alpha True
    when the algorithm supports it, sort "transparent-first", mapping "nearest", quality_min 0,
    quality_target 100, dither "none", min_alpha 0 with alpha, output
    "indexed"; the others as extract_palette.
    """
    options = _palette_options(
        preset,
        colors,
        algorithm,
        alpha,
        distance,
        fixed_colors,
        kmeans,
        region,
        region_fraction,
        downscale,
        max_dimension,
        clear_transparent,
        posterize,
        step,
        min_alpha,
        white_threshold,
        black_threshold,
        min_saturation,
        decode,
    )
    sort_code = _opt_name("sort", sort, _QUANTIZE_SORTS, _QUANTIZE_SORT_INDEX)
    mapping_code = _opt_name("mapping", mapping, _MAPPINGS, _MAPPING_INDEX)
    q_min = None if quality_min is None else _number("quality_min", quality_min)
    q_target = None if quality_target is None else _number("quality_target", quality_target)
    quality = None
    if q_min is not None or q_target is not None:
        quality = (0.0 if q_min is None else q_min, 100.0 if q_target is None else q_target)
    dither_native = _dither_native(dither)
    output_native = _palette_output(output)
    input_native = _palette_input("image", image, None)
    raw = _invoke(
        _OP_QUANTIZE,
        (input_native, options, sort_code, mapping_code, quality, dither_native, output_native),
    )
    return _palette_result(raw)


# The identifier of an image format, as `detect` returns it.
ImageFormat = Literal[
    "png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"
]

# The encode options. The class selects the output format.
EncodeOptions = PngEncodeOptions | JpegEncodeOptions

# The `fit` of `resize`.
ResizeFit = Literal["fill", "inside", "outside"]

# The `filter` of `resize`. "jimp": the default resizer of jimp 0.22 (area
# average), which node-vibrant uses.
ResizeFilter = Literal["box", "nearest", "jimp"]

# The `algorithm` of `hash_image`: the name of the imagehash function.
HashAlgorithm = Literal[
    "average_hash", "phash", "phash_simple", "dhash", "dhash_vertical", "whash", "colorhash"
]

# The `wavelet` of `whash`.
HashWavelet = Literal["haar", "db4"]

# The `preset` of the palette functions.
Preset = Literal[
    "colorthief3",
    "colorthief2",
    "colorthief-py",
    "node-vibrant",
    "image-q",
    "gifenc",
    "pillow",
    "colorgram",
    "extcolors",
]

# The color distance formula. The names and the formulas are those of image-q 4.
ColorDistance = Literal[
    "euclidean",
    "euclidean-bt709",
    "euclidean-bt709-noalpha",
    "manhattan",
    "manhattan-bt709",
    "manhattan-nommyde",
    "cie94-textiles",
    "cie94-graphic-arts",
    "ciede2000",
    "color-metric",
    "pngquant",
]

# The dither kernel. The kernels are those of image-q 4.
DitherKernel = Literal[
    "none",
    "floyd-steinberg",
    "false-floyd-steinberg",
    "stucki",
    "atkinson",
    "jarvis",
    "burkes",
    "sierra",
    "two-sierra",
    "sierra-lite",
    "riemersma",
]

# The role of a swatch, with the names of node-vibrant and colorthief.
SwatchRole = Literal["Vibrant", "DarkVibrant", "LightVibrant", "Muted", "DarkMuted", "LightMuted"]

# The name of an algorithm that builds a palette.
PaletteAlgorithmName = Literal[
    "wu",
    "mmcq",
    "neuquant",
    "neuquant-float",
    "rgbquant",
    "pnn",
    "median-cut",
    "max-coverage",
    "octree",
    "exact",
    "colorgram",
    "extcolors",
]

# A color that the caller gives: a `PaletteColor`, or a sequence of 3 or 4
# integers from 0 to 255.
ColorInput = PaletteColor | Sequence[int]

# The algorithm that builds a palette: a name, or the options of an algorithm.
PaletteAlgorithm = (
    PaletteAlgorithmName | WuOptions | MmcqOptions | RgbQuantOptions | PnnOptions | ExtcolorsOptions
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
    "select_swatches",
    "ssim",
    "supported_formats",
]
