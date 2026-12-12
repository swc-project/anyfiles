"""Format detection, header reading, decoding, and encoding functions."""

from __future__ import annotations

import io
import os
from typing import Any, BinaryIO, Literal, Sequence

from ._common import (
    DEFAULT_MAX_PIXELS,
    ImageFormat,
    _OP_DECODE,
    _OP_DECODE_FILE,
    _OP_DETECT,
    _OP_DETECT_FILE,
    _OP_DETECT_PREFIX_LEN,
    _OP_ENCODE,
    _OP_ENCODE_INDEXED,
    _OP_READ_IMAGE_INFO,
    _OP_READ_IMAGE_INFO_FILE,
    _array_pixels,
    _bytes_of,
    _invoke,
)
from ._palette_types import IndexedImage
from ._types import (
    DecodedImage,
    DetectedFormat,
    EncodeOptions,
    ImageInfo,
    PngDecodeOptions,
    RawImage,
    _FORMAT_NAMES,
    _build_decode_options,
    _encode_options_native,
    _info_from_native,
    _parse_formats,
)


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
