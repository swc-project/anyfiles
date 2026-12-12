"""Core image data classes, codec option classes, and format support metadata."""

from __future__ import annotations

from typing import Any, Literal, Sequence

from ._common import (
    DEFAULT_MAX_PIXELS,
    ImageFormat,
    InvalidImageError,
    _Frozen,
    _JPEG_COLOR_TYPES,
    _JPEG_COLOR_TYPE_INDEX,
    _JPEG_SUBSAMPLINGS,
    _JPEG_SUBSAMPLING_INDEX,
    _MAX_DIMENSION,
    _MAX_U64,
    _OP_FORMAT_SUPPORT,
    _ORIENTATIONS,
    _ORIENTATION_INDEX,
    _PIXEL_FORMATS,
    _PNG_COLOR_TYPES,
    _PNG_COLOR_TYPE_INDEX,
    _PNG_COMPRESSIONS,
    _PNG_COMPRESSION_INDEX,
    _PNG_FILTERS,
    _PNG_FILTER_INDEX,
    _array_pixels,
    _bytes_of,
    _dimension,
    _int_in_range,
    _invoke,
    _numpy_array,
    _parse_bool,
    _parse_color,
    _parse_name,
    _pixels_of_view,
    _positive_int,
)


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


# Module constants derived from the native crate
_SUPPORT_RAW: tuple[tuple[str, str, bool, bool, bool], ...] = _invoke(_OP_FORMAT_SUPPORT, ())
FORMAT_SUPPORT: tuple[FormatSupport, ...] = tuple(
    FormatSupport._from_native(item) for item in _SUPPORT_RAW
)
_FORMAT_NAMES: tuple[str, ...] = tuple(item[0] for item in _SUPPORT_RAW)
_FORMAT_INDEX: dict[str, int] = {name: i for i, name in enumerate(_FORMAT_NAMES)}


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
        """The image has an alpha channel or a transparency flag."""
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


# The encode options. The class selects the output format.
EncodeOptions = PngEncodeOptions | JpegEncodeOptions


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


def _input_native(value: Any, name: str = "image") -> Any:
    """Extracts an input image: a `RawImage`, an array of pixels, or the
    bytes of an encoded file."""
    if isinstance(value, RawImage):
        return (value._width, value._height, value._data)
    pixels = _array_pixels(name, value)
    if pixels is not None:
        return pixels
    return _bytes_of(value)
