"""Detect image formats, decode and encode PNG and JPEG, compare images,
calculate their SSIM, resize and crop images, and compute perceptual hashes.

The comparison gives the same results as pixelmatch, and the perceptual
hashes give the same results as imagehash. See
https://anyfiles.swc.rs/api/image for the API reference.
"""

# The native extension module `anyfiles_image._native` implements the
# processing operations. Optional feature packages will connect to the
# public API here.

from __future__ import annotations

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

DEFAULT_MAX_PIXELS = 16384 * 16384
_MAX_DIMENSION = (1 << 31) - 1
_MAX_U32 = (1 << 32) - 1
_MAX_U64 = (1 << 64) - 1
_MAX_HASH_SIZE = 256
_MAX_HASH_IMAGE_SIZE = 4096
_MAX_BIN_BITS = 16

# Enum tables matching `T::ALL` in `crates/anyfiles_image`.
_PIXEL_FORMATS = ("rgba8",)
_ORIENTATIONS = ("apply", "ignore")
_PNG_COLOR_TYPES = ("rgba", "rgb", "gray", "gray-alpha", "auto")
_PNG_COMPRESSIONS = ("none", "fastest", "fast", "balanced", "high")
_PNG_FILTERS = ("adaptive", "none", "sub", "up", "average", "paeth")
_JPEG_SUBSAMPLINGS = ("4:4:4", "4:2:2", "4:2:0")
_JPEG_COLOR_TYPES = ("rgb", "gray")
_COMPARE_ALGORITHMS = ("pixelmatch8", "pixelmatch7", "pixelmatch6")
_RESIZE_FITS = ("fill", "inside", "outside")
_RESIZE_FILTERS = ("box", "nearest")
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


# ---------------------------------------------------------------------------
# Exceptions
# ---------------------------------------------------------------------------


class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None


class ImageDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None


class ImageEncodeError(ValueError):
    """The encoder cannot encode the image with the options."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None


class ImageLimitError(ValueError):
    """The image has more pixels than `max_pixels` allows."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None


class InvalidImageError(ValueError):
    """The dimensions or the pixel data of a raw image are not valid."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None


class ImageSizeMismatchError(ValueError):
    """The two images have different dimensions."""

    format: ImageFormat | None = None
    input: Literal["a", "b"] | None = None
    expected: tuple[int, int]
    actual: tuple[int, int]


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


def _input_native(value: Any) -> Any:
    if isinstance(value, RawImage):
        return (value._width, value._height, value._data)
    return _bytes_of(value)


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
) -> tuple[tuple[int, ...] | None, int, int, bool]:
    fmt_codes = _parse_formats(formats)
    mp = DEFAULT_MAX_PIXELS if max_pixels is None else _positive_int("max_pixels", max_pixels, _MAX_U64)
    orient = (
        0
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
        orientation: Literal["apply", "ignore"] | None = "apply",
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

    def _to_native(self) -> tuple[tuple[int, ...] | None, int, int, bool]:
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
    def orientation(self) -> Literal["apply", "ignore"]:
        """"apply" or "ignore"."""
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
        return (
            f"DecodeOptions(formats={formats!r}, max_pixels={self._max_pixels}, "
            f"orientation='{_ORIENTATIONS[self._orientation]}', pixel_format='rgba8', "
            f"png=PngDecodeOptions(check_crc={self._check_crc}))"
        )


class PngEncodeOptions(_Frozen):
    """Encode options for PNG files."""

    __slots__ = ("_color_type", "_compression", "_filter", "_background")

    def __init__(
        self,
        *,
        color_type: Literal["rgba", "rgb", "gray", "gray-alpha", "auto"] | None = "rgba",
        compression: Literal["none", "fastest", "fast", "balanced", "high"] | None = "balanced",
        filter: Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None = None,
        background: Sequence[int] | None = None,
    ) -> None:
        ct = (
            0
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
    def color_type(self) -> Literal["rgba", "rgb", "gray", "gray-alpha", "auto"]:
        """The color type of the file."""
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
        return (
            f"PngEncodeOptions(color_type='{_PNG_COLOR_TYPES[self._color_type]}', "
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
    the format has a decoder and is in `formats`.
    """
    options = _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
    raw = _invoke(_OP_DECODE_FILE, (path, options))
    return DecodedImage._from_decoded_native(raw)


def encode(image: RawImage, options: EncodeOptions) -> bytes:
    """Encodes a raw image in the format that `options` selects."""
    if not isinstance(image, RawImage):
        raise TypeError(f"image must be a RawImage, not {type(image).__name__}")
    return _invoke(
        _OP_ENCODE,
        ((image._width, image._height, image._data), _encode_options_native(options)),
    )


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

    Each input is a `RawImage` or an encoded file.
    """
    ws = None if window_size is None else _positive_int("window_size", window_size, _MAX_U32)
    mask = None if ignore_mask is None else _bytes_of(ignore_mask)
    diff_opt = _parse_output_option("diff", diff)
    in_a = _input_native(a)
    in_b = _input_native(b)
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

    Each input is a `RawImage` or an encoded file. The images must have the
    same size, and each side must be 11 pixels or more.
    """
    in_a = _input_native(a)
    in_b = _input_native(b)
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
    """Resizes an image that is a `RawImage` or an encoded file.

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
    """Copies the pixels in `rect` to a new image. The input is a `RawImage` or
    an encoded file.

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

    The input is a `RawImage` or an encoded file.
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

    The input is a `RawImage` or an encoded file.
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


# The identifier of an image format, as `detect` returns it.
ImageFormat = Literal[
    "png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"
]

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
