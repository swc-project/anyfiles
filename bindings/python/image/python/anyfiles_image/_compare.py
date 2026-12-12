"""Image comparison (pixelmatch) and SSIM classes and functions."""

from __future__ import annotations

from typing import Any, Literal, Sequence

from ._common import (
    _COMPARE_ALGORITHMS,
    _COMPARE_ALGORITHM_INDEX,
    _Frozen,
    _MAX_U32,
    _OP_COMPARE_IMAGES,
    _OP_SSIM,
    _bytes_of,
    _fraction,
    _invoke,
    _parse_bool,
    _parse_color,
    _parse_name,
    _positive_int,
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
