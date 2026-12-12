"""Resize, crop, and alpha bounds functions."""

from __future__ import annotations

from typing import Any, Literal

from ._common import (
    ResizeFilter,
    ResizeFit,
    _MAX_DIMENSION,
    _OP_ALPHA_BOUNDS,
    _OP_CROP,
    _OP_RESIZE,
    _RESIZE_FILTERS,
    _RESIZE_FILTER_INDEX,
    _RESIZE_FITS,
    _RESIZE_FIT_INDEX,
    _int_in_range,
    _invoke,
    _parse_name,
)
from ._types import (
    DecodeOptions,
    EncodeOptions,
    RawImage,
    Rect,
    _check_decode_options,
    _input_native,
    _parse_output_option,
)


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
