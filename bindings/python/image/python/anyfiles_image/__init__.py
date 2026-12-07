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

_NEW = object.__new__
_SETATTR = object.__setattr__
_DEFAULT_AA_COLOR = (255, 255, 0)
_DEFAULT_DIFF_COLOR = (255, 0, 0)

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
    if type(data) is bytes:
        return data
    if isinstance(data, bytes):
        return bytes(data)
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
    if type(options) is PngEncodeOptions or isinstance(options, PngEncodeOptions):
        return options._to_native()
    if type(options) is JpegEncodeOptions or isinstance(options, JpegEncodeOptions):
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
        return value._raw
    return value if type(value) is bytes else _bytes_of(value)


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
    def _make(cls, fmt: str, mime_type: str) -> DetectedFormat:
        obj = _NEW(cls)
        _SETATTR(obj, "_format", fmt)
        _SETATTR(obj, "_mime_type", mime_type)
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
    def _make(cls, fmt: str, mime_type: str, read_info: bool, decode: bool, encode: bool) -> FormatSupport:
        obj = _NEW(cls)
        _SETATTR(obj, "_format", fmt)
        _SETATTR(obj, "_mime_type", mime_type)
        _SETATTR(obj, "_read_info", read_info)
        _SETATTR(obj, "_decode", decode)
        _SETATTR(obj, "_encode", encode)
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

    __slots__ = ("_raw",)

    def __init__(
        self,
        width: int,
        height: int,
        data: Any,
        pixel_format: Literal["rgba8"] | None = "rgba8",
    ) -> None:
        w = _dimension("width", width)
        h = _dimension("height", height)
        if pixel_format is not None and pixel_format != "rgba8":
            _parse_name("pixel_format", pixel_format, _PIXEL_FORMATS, {"rgba8": 0})
        raw = data if type(data) is bytes else _bytes_of(data)
        expected = w * h * 4
        if len(raw) != expected:
            raise InvalidImageError(
                f"invalid image: the data of a {w}x{h} rgba8 image must have {expected} bytes, not {len(raw)}"
            )
        _SET_RAW_IMAGE(self, (w, h, raw))

    @property
    def width(self) -> int:
        """The width in pixels."""
        return self._raw[0]

    @property
    def height(self) -> int:
        """The height in pixels."""
        return self._raw[1]

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format."""
        return "rgba8"

    @property
    def data(self) -> bytes:
        """The pixel data."""
        return self._raw[2]

    def __repr__(self) -> str:
        w, h, _ = self._raw
        return f"RawImage(width={w}, height={h}, pixel_format='rgba8')"


_SET_RAW_IMAGE = RawImage._raw.__set__


def _raw_image_from_native(raw: tuple[int, int, bytes]) -> RawImage:
    obj = _NEW(RawImage)
    _SET_RAW_IMAGE(obj, raw)
    return obj


class ImageInfo(_Frozen):
    """The header and the metadata of an encoded image."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> ImageInfo:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def format(self) -> ImageFormat:
        """The format of the file."""
        return _FORMAT_NAMES[self._raw[0]]  # type: ignore[return-value]

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""
        return _FORMAT_MIMES[self._raw[0]]

    @property
    def width(self) -> int:
        """The width that the file stores, before the orientation is applied."""
        return self._raw[1]

    @property
    def height(self) -> int:
        """The height that the file stores, before the orientation is applied."""
        return self._raw[2]

    @property
    def has_alpha(self) -> bool:
        """The image has an alpha channel or a tRNS chunk."""
        return self._raw[3]

    @property
    def frame_count(self) -> int:
        """The number of frames, pages, or sub-images. 1 for a still image."""
        return self._raw[4]

    @property
    def orientation(self) -> int:
        """The EXIF orientation from 1 to 8. 1 when the file has no orientation."""
        return self._raw[5]

    @property
    def has_icc_profile(self) -> bool:
        """The file contains an ICC profile."""
        return self._raw[6]

    def __repr__(self) -> str:
        r = self._raw
        return f"ImageInfo(format='{_FORMAT_NAMES[r[0]]}', width={r[1]}, height={r[2]})"


_SET_INFO_RAW = ImageInfo._raw.__set__


class PngInfo(ImageInfo):
    """The info of a PNG file."""

    __slots__ = ()

    @property
    def bit_depth(self) -> int:
        """The bit depth of each sample: 1, 2, 4, 8, or 16."""
        return self._raw[7]

    @property
    def color_type(self) -> Literal["gray", "gray-alpha", "rgb", "rgba", "indexed"]:
        """The color type of the file."""
        return self._raw[8]

    @property
    def interlaced(self) -> bool:
        """The file uses Adam7 interlacing."""
        return self._raw[9]

    @property
    def gamma(self) -> float | None:
        """The value of the gAMA chunk, or None when there is none or its value is 0."""
        return self._raw[10]

    def __repr__(self) -> str:
        r = self._raw
        return f"PngInfo(width={r[1]}, height={r[2]}, bit_depth={r[7]}, color_type='{r[8]}')"


class JpegInfo(ImageInfo):
    """The info of a JPEG file."""

    __slots__ = ()

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""
        return self._raw[7]

    @property
    def color_space(self) -> Literal["gray", "ycbcr", "rgb", "cmyk", "ycck"]:
        """The color space of the samples: "gray", "ycbcr", "rgb", "cmyk", or "ycck"."""
        return self._raw[8]

    def __repr__(self) -> str:
        r = self._raw
        return f"JpegInfo(width={r[1]}, height={r[2]}, progressive={r[7]}, color_space='{r[8]}')"


def _info_from_native(raw: tuple[Any, ...]) -> ImageInfo:
    n = len(raw)
    obj = _NEW(PngInfo if n == 11 else JpegInfo if n == 9 else ImageInfo)
    _SET_INFO_RAW(obj, raw)
    return obj


class DecodedImage(RawImage):
    """A decoded image and the metadata of its file."""

    __slots__ = ("_info",)

    def __new__(cls, *args: Any, **kwargs: Any) -> DecodedImage:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def info(self) -> ImageInfo:
        """The metadata of the file."""
        return self._info

    def __repr__(self) -> str:
        w, h, _ = self._raw
        return f"DecodedImage(width={w}, height={h}, pixel_format='rgba8')"


_SET_DECODED_INFO = DecodedImage._info.__set__


def _decoded_from_native(raw: tuple[int, int, bytes, tuple[Any, ...]]) -> DecodedImage:
    obj = _NEW(DecodedImage)
    _SET_RAW_IMAGE(obj, (raw[0], raw[1], raw[2]))
    _SET_DECODED_INFO(obj, _info_from_native(raw[3]))
    return obj


class PngDecodeOptions(_Frozen):
    """Decode options for PNG files."""

    __slots__ = ("_check_crc",)

    def __init__(self, *, check_crc: bool | None = True) -> None:
        value = True if check_crc is None else _parse_bool("check_crc", check_crc)
        _SET_PNG_DECODE_CRC(self, value)

    @property
    def check_crc(self) -> bool:
        """True: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
        chunk with a bad CRC. False: use every chunk without a CRC check."""
        return self._check_crc

    def __repr__(self) -> str:
        return f"PngDecodeOptions(check_crc={self._check_crc})"


_SET_PNG_DECODE_CRC = PngDecodeOptions._check_crc.__set__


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
        if orientation is None or orientation == "apply"
        else _parse_name("orientation", orientation, _ORIENTATIONS, _ORIENTATION_INDEX)
    )
    if pixel_format is not None and pixel_format != "rgba8":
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

    __slots__ = ("_native",)

    def __init__(
        self,
        *,
        formats: Sequence[ImageFormat] | None = None,
        max_pixels: int | None = DEFAULT_MAX_PIXELS,
        orientation: Literal["apply", "ignore"] | None = "apply",
        pixel_format: Literal["rgba8"] | None = "rgba8",
        png: PngDecodeOptions | None = None,
    ) -> None:
        _SET_DECODE_OPTS(
            self, _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
        )

    def _to_native(self) -> tuple[tuple[int, ...] | None, int, int, bool]:
        return self._native

    @property
    def formats(self) -> list[ImageFormat] | None:
        """The formats to accept, or None for every format that has a decoder."""
        fmts = self._native[0]
        if fmts is None:
            return None
        return [_FORMAT_NAMES[code] for code in fmts]  # type: ignore[misc]

    @property
    def max_pixels(self) -> int:
        """The maximum value of `width * height`."""
        return self._native[1]

    @property
    def orientation(self) -> Literal["apply", "ignore"]:
        """"apply" or "ignore"."""
        return _ORIENTATIONS[self._native[2]]  # type: ignore[return-value]

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format of the result."""
        return "rgba8"

    @property
    def png(self) -> PngDecodeOptions:
        """The options for PNG files."""
        return PngDecodeOptions(check_crc=self._native[3])

    def __repr__(self) -> str:
        _, mp, orient, check_crc = self._native
        return (
            f"DecodeOptions(formats={self.formats!r}, max_pixels={mp}, "
            f"orientation='{_ORIENTATIONS[orient]}', pixel_format='rgba8', "
            f"png=PngDecodeOptions(check_crc={check_crc}))"
        )


_SET_DECODE_OPTS = DecodeOptions._native.__set__


class PngEncodeOptions(_Frozen):
    """Encode options for PNG files."""

    __slots__ = ("_native",)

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
            if color_type is None or color_type == "rgba"
            else _parse_name("color_type", color_type, _PNG_COLOR_TYPES, _PNG_COLOR_TYPE_INDEX)
        )
        comp = (
            3
            if compression is None or compression == "balanced"
            else _parse_name("compression", compression, _PNG_COMPRESSIONS, _PNG_COMPRESSION_INDEX)
        )
        flt = (
            None
            if filter is None
            else _parse_name("filter", filter, _PNG_FILTERS, _PNG_FILTER_INDEX)
        )
        bg = None if background is None else _parse_color("background", background)
        _SET_PNG_ENCODE_OPTS(self, (0, ct, comp, flt, bg))

    def _to_native(self) -> tuple[Any, ...]:
        return self._native

    @property
    def format(self) -> Literal["png"]:
        """The output format, "png"."""
        return "png"

    @property
    def color_type(self) -> Literal["rgba", "rgb", "gray", "gray-alpha", "auto"]:
        """The color type of the file."""
        return _PNG_COLOR_TYPES[self._native[1]]  # type: ignore[return-value]

    @property
    def compression(self) -> Literal["none", "fastest", "fast", "balanced", "high"]:
        """The compression level."""
        return _PNG_COMPRESSIONS[self._native[2]]  # type: ignore[return-value]

    @property
    def filter(self) -> Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None:
        """The scanline filter, or None for the filter that suits the compression level."""
        flt = self._native[3]
        return None if flt is None else _PNG_FILTERS[flt]  # type: ignore[return-value]

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color for an output without alpha, or None for white."""
        return self._native[4]

    def __repr__(self) -> str:
        _, ct, comp, flt, bg = self._native
        flt_s = "None" if flt is None else f"'{_PNG_FILTERS[flt]}'"
        return (
            f"PngEncodeOptions(color_type='{_PNG_COLOR_TYPES[ct]}', "
            f"compression='{_PNG_COMPRESSIONS[comp]}', filter={flt_s}, "
            f"background={bg!r})"
        )


_SET_PNG_ENCODE_OPTS = PngEncodeOptions._native.__set__


class JpegEncodeOptions(_Frozen):
    """Encode options for JPEG files."""

    __slots__ = ("_native",)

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
            if chroma_subsampling is None or chroma_subsampling == "4:2:0"
            else _parse_name(
                "chroma_subsampling", chroma_subsampling, _JPEG_SUBSAMPLINGS, _JPEG_SUBSAMPLING_INDEX
            )
        )
        ct = (
            0
            if color_type is None or color_type == "rgb"
            else _parse_name("color_type", color_type, _JPEG_COLOR_TYPES, _JPEG_COLOR_TYPE_INDEX)
        )
        bg = None if background is None else _parse_color("background", background)
        _SET_JPEG_ENCODE_OPTS(self, (1, q, prog, sub, ct, bg))

    def _to_native(self) -> tuple[Any, ...]:
        return self._native

    @property
    def format(self) -> Literal["jpeg"]:
        """The output format, "jpeg"."""
        return "jpeg"

    @property
    def quality(self) -> int:
        """The quality from 1 to 100."""
        return self._native[1]

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""
        return self._native[2]

    @property
    def chroma_subsampling(self) -> Literal["4:4:4", "4:2:2", "4:2:0"]:
        """The chroma subsampling."""
        return _JPEG_SUBSAMPLINGS[self._native[3]]  # type: ignore[return-value]

    @property
    def color_type(self) -> Literal["rgb", "gray"]:
        """The color type of the file."""
        return _JPEG_COLOR_TYPES[self._native[4]]  # type: ignore[return-value]

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color that replaces the alpha channel, or None for white."""
        return self._native[5]

    def __repr__(self) -> str:
        _, q, prog, sub, ct, bg = self._native
        return (
            f"JpegEncodeOptions(quality={q}, progressive={prog}, "
            f"chroma_subsampling='{_JPEG_SUBSAMPLINGS[sub]}', "
            f"color_type='{_JPEG_COLOR_TYPES[ct]}', background={bg!r})"
        )


_SET_JPEG_ENCODE_OPTS = JpegEncodeOptions._native.__set__


class Rect(_Frozen):
    """A rectangle in pixels."""

    __slots__ = ("_raw",)

    def __init__(self, x: int, y: int, width: int, height: int) -> None:
        _SET_RECT_RAW(
            self,
            (
                _int_in_range("x", x, 0, _MAX_DIMENSION),
                _int_in_range("y", y, 0, _MAX_DIMENSION),
                _int_in_range("width", width, 0, _MAX_DIMENSION),
                _int_in_range("height", height, 0, _MAX_DIMENSION),
            ),
        )

    @property
    def x(self) -> int:
        return self._raw[0]

    @property
    def y(self) -> int:
        return self._raw[1]

    @property
    def width(self) -> int:
        return self._raw[2]

    @property
    def height(self) -> int:
        return self._raw[3]

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Rect):
            return NotImplemented
        return self._raw == other._raw

    def __hash__(self) -> int:
        return hash(self._raw)

    def __repr__(self) -> str:
        x, y, w, h = self._raw
        return f"Rect(x={x}, y={y}, width={w}, height={h})"


_SET_RECT_RAW = Rect._raw.__set__


def _rect_from_native(raw: tuple[int, int, int, int]) -> Rect:
    obj = _NEW(Rect)
    _SET_RECT_RAW(obj, raw)
    return obj


class CompareResult(_Frozen):
    """The result of `compare_images`."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> CompareResult:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def width(self) -> int:
        """The width of the images."""
        return self._raw[0]

    @property
    def height(self) -> int:
        """The height of the images."""
        return self._raw[1]

    @property
    def diff_pixels(self) -> int:
        """The number of different pixels."""
        return self._raw[2]

    @property
    def antialiased_pixels(self) -> int:
        """The number of different pixels that the comparison ignored as anti-aliasing."""
        return self._raw[3]

    @property
    def window_diff_pixels(self) -> int | None:
        """The largest number of different pixels in any window, or None."""
        return self._raw[4]

    @property
    def diff_bounds(self) -> Rect | None:
        """The smallest rectangle that contains all different pixels, or None."""
        b = self._raw[5]
        return None if b is None else _rect_from_native(b)

    @property
    def diff_image(self) -> RawImage | None:
        """The diff image when `diff` is "raw", otherwise None."""
        img = self._raw[6]
        return None if img is None else _raw_image_from_native(img)

    @property
    def diff_encoded(self) -> bytes | None:
        """The encoded diff image when `diff` is encode options, otherwise None."""
        return self._raw[7]

    @property
    def decoded_a(self) -> RawImage | None:
        """The decoded pixels of input a when `decoded` is True and input a is an encoded file, otherwise None."""
        img = self._raw[8]
        return None if img is None else _raw_image_from_native(img)

    @property
    def decoded_b(self) -> RawImage | None:
        """The decoded pixels of input b when `decoded` is True and input b is an encoded file, otherwise None."""
        img = self._raw[9]
        return None if img is None else _raw_image_from_native(img)

    def __repr__(self) -> str:
        r = self._raw
        return f"CompareResult(width={r[0]}, height={r[1]}, diff_pixels={r[2]})"


_SET_COMPARE_RAW = CompareResult._raw.__set__


def _compare_result_from_native(raw: tuple[Any, ...]) -> CompareResult:
    obj = _NEW(CompareResult)
    _SET_COMPARE_RAW(obj, raw)
    return obj


class SsimResult(_Frozen):
    """The result of `ssim`."""

    __slots__ = ("_raw",)

    def __new__(cls, *args: Any, **kwargs: Any) -> SsimResult:
        raise TypeError(f"cannot create '{cls.__module__}.{cls.__name__}' instances")

    @property
    def ssim(self) -> float:
        """The mean SSIM, from -1 to 1. Images with identical luma give 1."""
        return self._raw[0]

    @property
    def map(self) -> RawImage | None:
        """The SSIM map when `map` is True, otherwise None."""
        m = self._raw[1]
        return None if m is None else _raw_image_from_native(m)

    def __repr__(self) -> str:
        return f"SsimResult(ssim={self._raw[0]!r})"


_SET_SSIM_RAW = SsimResult._raw.__set__


def _ssim_result_from_native(raw: tuple[float, tuple[int, int, bytes] | None]) -> SsimResult:
    obj = _NEW(SsimResult)
    _SET_SSIM_RAW(obj, raw)
    return obj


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

    __slots__ = ("_native",)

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
        _SET_HASH_SPEC_NATIVE(
            self,
            _build_hash_spec(
                algorithm, hash_size, high_freq_factor, image_scale, wavelet, remove_max_haar_ll, bin_bits
            ),
        )

    def _to_native(self) -> tuple[Any, ...]:
        return self._native

    @property
    def algorithm(self) -> HashAlgorithm:
        """The algorithm."""
        return _HASH_ALGORITHMS[self._native[0]]  # type: ignore[return-value]

    @property
    def hash_size(self) -> int | None:
        """The hash size, or `None` for the default."""
        return self._native[1]

    @property
    def high_freq_factor(self) -> int | None:
        """The high-frequency factor, or `None` for the default."""
        return self._native[2]

    @property
    def image_scale(self) -> int | None:
        """The image scale, or `None` for the default."""
        return self._native[3]

    @property
    def wavelet(self) -> HashWavelet | None:
        """The wavelet, or `None` for the default."""
        w = self._native[4]
        return None if w is None else _HASH_WAVELETS[w]  # type: ignore[return-value]

    @property
    def remove_max_haar_ll(self) -> bool | None:
        """Whether to remove the lowest Haar frequency, or `None` for the default."""
        return self._native[5]

    @property
    def bin_bits(self) -> int | None:
        """The bits of each bin, or `None` for the default."""
        return self._native[6]

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        alg, hs, hff, scale, wav, rm, bb = self._native
        return (
            (_HASH_ALGORITHMS[alg],),
            {
                "hash_size": hs,
                "high_freq_factor": hff,
                "image_scale": scale,
                "wavelet": None if wav is None else _HASH_WAVELETS[wav],
                "remove_max_haar_ll": rm,
                "bin_bits": bb,
            },
        )

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        alg, hs, hff, scale, wav, rm, bb = self._native
        return (
            _rebuild_hash_spec,
            (
                _HASH_ALGORITHMS[alg],
                hs,
                hff,
                scale,
                None if wav is None else _HASH_WAVELETS[wav],
                rm,
                bb,
            ),
        )

    def __repr__(self) -> str:
        alg, hs, hff, scale, wav, rm, bb = self._native
        parts = [f"'{_HASH_ALGORITHMS[alg]}'"]
        if hs is not None:
            parts.append(f"hash_size={hs}")
        if hff is not None:
            parts.append(f"high_freq_factor={hff}")
        if scale is not None:
            parts.append(f"image_scale={scale}")
        if wav is not None:
            parts.append(f"wavelet='{_HASH_WAVELETS[wav]}'")
        if rm is not None:
            parts.append(f"remove_max_haar_ll={rm}")
        if bb is not None:
            parts.append(f"bin_bits={bb}")
        return f"HashSpec({', '.join(parts)})"


_SET_HASH_SPEC_NATIVE = HashSpec._native.__set__


class ImageHash(_Frozen):
    """A perceptual hash: a matrix of bits."""

    __slots__ = ("_raw",)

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
        _SET_HASH_RAW(self, _invoke(_OP_HASH_FROM_HEX, (hex, r, c, alg)))

    def _to_operand(self) -> tuple[int, int, str, int | None]:
        alg, rows, cols, hex_str = self._raw
        return (rows, cols, hex_str, None if alg is None else _HASH_ALGORITHM_INDEX[alg])

    @property
    def algorithm(self) -> HashAlgorithm | None:
        """The algorithm that made the hash, or `None` when it is unknown."""
        return self._raw[0]

    @property
    def rows(self) -> int:
        """The number of rows of the bit matrix."""
        return self._raw[1]

    @property
    def columns(self) -> int:
        """The number of columns of the bit matrix."""
        return self._raw[2]

    @property
    def hex(self) -> str:
        """The hexadecimal form, the same string as `str()` of an imagehash
        `ImageHash`.
        """
        return self._raw[3]

    def distance(self, other: ImageHash | str) -> int:
        """Returns the number of bits that differ from `other`."""
        return hash_distance(self, other)

    def __sub__(self, other: ImageHash | str) -> int:
        if not isinstance(other, (ImageHash, str)):
            return NotImplemented
        return hash_distance(self, other)

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, ImageHash):
            return NotImplemented
        a, b = self._raw, other._raw
        return a[1] == b[1] and a[2] == b[2] and a[3] == b[3]

    def __hash__(self) -> int:
        _, rows, cols, hex_str = self._raw
        return hash((rows, cols, hex_str))

    def __str__(self) -> str:
        return self._raw[3]

    def __getnewargs_ex__(self) -> tuple[tuple[str], dict[str, Any]]:
        alg, rows, cols, hex_str = self._raw
        return ((hex_str,), {"rows": rows, "columns": cols, "algorithm": alg})

    def __reduce__(self) -> tuple[Any, tuple[Any, ...]]:
        alg, rows, cols, hex_str = self._raw
        return (_rebuild_image_hash, (hex_str, rows, cols, alg))

    def __repr__(self) -> str:
        alg, rows, cols, hex_str = self._raw
        alg_s = "None" if alg is None else f"'{alg}'"
        return f"ImageHash('{hex_str}', rows={rows}, columns={cols}, algorithm={alg_s})"


_SET_HASH_RAW = ImageHash._raw.__set__


def _hash_from_native(raw: tuple[str | None, int, int, str]) -> ImageHash:
    obj = _NEW(ImageHash)
    _SET_HASH_RAW(obj, raw)
    return obj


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

def _load_support() -> tuple[
    tuple[FormatSupport, ...],
    tuple[DetectedFormat, ...],
    tuple[str, ...],
    tuple[str, ...],
    dict[str, int],
]:
    support: list[FormatSupport] = []
    detected: list[DetectedFormat] = []
    names: list[str] = []
    mimes: list[str] = []
    index: dict[str, int] = {}
    for i, line in enumerate(_invoke(_OP_FORMAT_SUPPORT, ()).split("\n")):
        fmt, mime, flags_s = line.split("\t")
        bits = int(flags_s)
        support.append(
            FormatSupport._make(fmt, mime, bool(bits & 1), bool(bits & 2), bool(bits & 4))
        )
        detected.append(DetectedFormat._make(fmt, mime))
        names.append(fmt)
        mimes.append(mime)
        index[fmt] = i
    return tuple(support), tuple(detected), tuple(names), tuple(mimes), index


FORMAT_SUPPORT, _DETECTED_BY_INDEX, _FORMAT_NAMES, _FORMAT_MIMES, _FORMAT_INDEX = _load_support()


# ---------------------------------------------------------------------------
# Functions
# ---------------------------------------------------------------------------


def detect(data: Any) -> DetectedFormat | None:
    """Identifies the image format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """
    idx = _invoke(_OP_DETECT, (data if type(data) is bytes else _bytes_of(data),))
    return None if idx is None else _DETECTED_BY_INDEX[idx]


def detect_prefix_len(data: Any) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """
    return _invoke(_OP_DETECT_PREFIX_LEN, (data if type(data) is bytes else _bytes_of(data),))


def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the image format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """
    idx = _invoke(_OP_DETECT_FILE, (path,))
    return None if idx is None else _DETECTED_BY_INDEX[idx]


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
            needed = _invoke(_OP_DETECT_PREFIX_LEN, (bytes(data),))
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
    raw = data if type(data) is bytes else _bytes_of(data)
    fmt_codes = None if formats is None else _parse_formats(formats)
    return _info_from_native(_invoke(_OP_READ_IMAGE_INFO, (raw, fmt_codes)))


def read_image_info_file(
    path: str | os.PathLike[str], *, formats: Sequence[ImageFormat] | None = None
) -> ImageInfo:
    """Parses the header and the metadata of the image in the file at `path`.
    Reads only the byte ranges that it needs. For PNG, it stops at the first
    `IDAT` chunk. For JPEG, it stops at the end of the first `SOS` header.
    """
    fmt_codes = None if formats is None else _parse_formats(formats)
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
    raw = data if type(data) is bytes else _bytes_of(data)
    if (
        formats is None
        and max_pixels is DEFAULT_MAX_PIXELS
        and orientation is _ORIENTATIONS[0]
        and pixel_format is _PIXEL_FORMATS[0]
        and png is None
    ):
        options = None
    else:
        options = _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
    return _decoded_from_native(_invoke(_OP_DECODE, (raw, options)))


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
    if (
        formats is None
        and max_pixels is DEFAULT_MAX_PIXELS
        and orientation is _ORIENTATIONS[0]
        and pixel_format is _PIXEL_FORMATS[0]
        and png is None
    ):
        options = None
    else:
        options = _build_decode_options(formats, max_pixels, orientation, pixel_format, png)
    return _decoded_from_native(_invoke(_OP_DECODE_FILE, (path, options)))


def encode(image: RawImage, options: EncodeOptions) -> bytes:
    """Encodes a raw image in the format that `options` selects."""
    if not isinstance(image, RawImage):
        raise TypeError(f"image must be a RawImage, not {type(image).__name__}")
    return _invoke(_OP_ENCODE, (image._raw, _encode_options_native(options)))


def compare_images(
    a: Any,
    b: Any,
    *,
    algorithm: Literal["pixelmatch8", "pixelmatch7", "pixelmatch6"] | None = "pixelmatch8",
    threshold: float | None = 0.1,
    include_aa: bool | None = False,
    alpha: float | None = 0.1,
    aa_color: Sequence[int] | None = _DEFAULT_AA_COLOR,
    diff_color: Sequence[int] | None = _DEFAULT_DIFF_COLOR,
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
    mask = None if ignore_mask is None else (ignore_mask if type(ignore_mask) is bytes else _bytes_of(ignore_mask))
    diff_opt = None if diff is None else (True if diff == "raw" else _parse_output_option("diff", diff))
    in_a = _input_native(a)
    in_b = _input_native(b)
    alg = (
        0
        if algorithm is None or algorithm == "pixelmatch8"
        else _parse_name("algorithm", algorithm, _COMPARE_ALGORITHMS, _COMPARE_ALGORITHM_INDEX)
    )
    thresh = 0.1 if threshold is None else (threshold if type(threshold) is float else _fraction("threshold", threshold))
    inc_aa = False if include_aa is None else _parse_bool("include_aa", include_aa)
    alp = 0.1 if alpha is None else (alpha if type(alpha) is float else _fraction("alpha", alpha))
    aa_c = _DEFAULT_AA_COLOR if aa_color is None or aa_color is _DEFAULT_AA_COLOR else _parse_color("aa_color", aa_color)
    diff_c = _DEFAULT_DIFF_COLOR if diff_color is None or diff_color is _DEFAULT_DIFF_COLOR else _parse_color("diff_color", diff_color)
    diff_c_alt = None if diff_color_alt is None else _parse_color("diff_color_alt", diff_color_alt)
    dm = False if diff_mask is None else _parse_bool("diff_mask", diff_mask)
    cb = True if checkerboard is None else _parse_bool("checkerboard", checkerboard)
    dec_opts = None if decode is None else _check_decode_options(decode)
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
    return _compare_result_from_native(raw)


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
    dec_opts = None if decode is None else _check_decode_options(decode)
    return _ssim_result_from_native(_invoke(_OP_SSIM, (in_a, in_b, want_map, dec_opts)))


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
    fit_code = (
        0
        if fit is None or fit == "fill"
        else _parse_name("fit", fit, _RESIZE_FITS, _RESIZE_FIT_INDEX)
    )
    filter_code = (
        0
        if filter is None or filter == "box"
        else _parse_name("filter", filter, _RESIZE_FILTERS, _RESIZE_FILTER_INDEX)
    )
    out_opt = None if output is None or output == "raw" else _parse_output_option("output", output)
    enc_opt = None if out_opt is None or out_opt is True else out_opt
    dec_opts = None if decode is None else _check_decode_options(decode)
    result = _invoke(_OP_RESIZE, (_input_native(image), w, h, fit_code, filter_code, dec_opts, enc_opt))
    return result if type(result) is bytes else _raw_image_from_native(result)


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
    out_opt = None if output is None or output == "raw" else _parse_output_option("output", output)
    enc_opt = None if out_opt is None or out_opt is True else out_opt
    dec_opts = None if decode is None else _check_decode_options(decode)
    x, y, w, h = rect._raw
    result = _invoke(_OP_CROP, (_input_native(image), x, y, w, h, dec_opts, enc_opt))
    return result if type(result) is bytes else _raw_image_from_native(result)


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
    dec_opts = None if decode is None else _check_decode_options(decode)
    raw = _invoke(_OP_ALPHA_BOUNDS, (_input_native(image), alpha, dec_opts))
    return None if raw is None else _rect_from_native(raw)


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
            specs.append(item._native)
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
    dec_opts = None if decode is None else _check_decode_options(decode)
    results = _invoke(_OP_HASH_IMAGE, (_input_native(image), specs_tuple, dec_opts))
    if hashes is None:
        return _hash_from_native(results[0])
    return [_hash_from_native(item) for item in results]


def hash_distance(a: ImageHash | str, b: ImageHash | str) -> int:
    """Returns the number of bits that differ between two hashes. Each hash is
    an `ImageHash` or its hexadecimal form.
    """
    if type(a) is ImageHash and type(b) is ImageHash:
        ar, br = a._raw, b._raw
        if ar[1] == br[1] and ar[2] == br[2] and (ar[0] is None or br[0] is None or ar[0] == br[0]):
            return (int(ar[3], 16) ^ int(br[3], 16)).bit_count()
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
