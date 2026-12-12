"""Shared constants, exceptions, base classes, and validation helpers for anyfiles_image."""

from __future__ import annotations

import operator
from typing import Any, Literal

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
_OP_RESIZE_DIMENSIONS = 26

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
# Literal type aliases
# ---------------------------------------------------------------------------

# The identifier of an image format, as `detect` returns it.
ImageFormat = Literal[
    "png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"
]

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
# Base classes
# ---------------------------------------------------------------------------


class _Frozen:
    __slots__ = ()

    def __setattr__(self, name: str, value: Any) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError(f"attribute '{name}' of '{type(self).__name__}' objects is not writable")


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


# ---------------------------------------------------------------------------
# Validation and array helpers
# ---------------------------------------------------------------------------


def _type_name(value: Any) -> str:
    return type(value).__name__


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


def _opt_name(option: str, value: Any, names: tuple[str, ...], index: dict[str, int]) -> int | None:
    return None if value is None else _parse_name(option, value, names, index)


def _opt_bool(option: str, value: Any) -> bool | None:
    return None if value is None else _parse_bool(option, value)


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


def _numpy_array(data: bytes, shape: tuple[int, ...], dtype: Any, copy: bool | None) -> Any:
    """Implements `__array__`: a read-only uint8 view of `data`, or a copy."""
    import numpy

    array = numpy.frombuffer(data, dtype=numpy.uint8).reshape(shape)
    if dtype is None or numpy.dtype(dtype) == array.dtype:
        return array.copy() if copy else array
    if copy is False:
        raise ValueError(f"the conversion of uint8 pixels to {numpy.dtype(dtype)} needs a copy")
    return array.astype(dtype)


__all__ = [
    "_invoke",
]
