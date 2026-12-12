"""Palette algorithm, dithering, posterization, and swatch target option classes."""

from __future__ import annotations

import operator
from typing import Any, Literal

from ._common import (
    DitherKernel,
    PaletteAlgorithmName,
    _DITHER_KERNELS,
    _DITHER_KERNEL_INDEX,
    _MAX_COLORS,
    _MAX_U32,
    _MMCQ_COLOR_SPACES,
    _MMCQ_COLOR_SPACE_INDEX,
    _MMCQ_VARIANTS,
    _MMCQ_VARIANT_INDEX,
    _Options,
    _PNN_BINS,
    _PNN_BIN_INDEX,
    _RGBQUANT_HISTOGRAMS,
    _RGBQUANT_HISTOGRAM_INDEX,
    _float_text,
    _int_in_range,
    _number,
    _number_in_range,
    _parse_bool,
    _parse_name,
)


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

# The algorithm that builds a palette: a name, or the options of an algorithm.
PaletteAlgorithm = (
    PaletteAlgorithmName | WuOptions | MmcqOptions | RgbQuantOptions | PnnOptions | ExtcolorsOptions
)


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
