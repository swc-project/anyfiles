"""Palette extraction, swatch selection, quantization, and remapping functions."""

from __future__ import annotations

import collections.abc
import operator
from typing import Any, Literal, Sequence

from ._common import (
    ColorDistance,
    DitherKernel,
    Preset,
    _COLOR_DISTANCES,
    _COLOR_DISTANCE_INDEX,
    _DITHER_KERNELS,
    _DITHER_KERNEL_INDEX,
    _FALLBACKS,
    _FALLBACK_INDEX,
    _MAPPINGS,
    _MAPPING_INDEX,
    _MAX_U32,
    _OP_APPLY_PALETTE,
    _OP_EXTRACT_PALETTE,
    _OP_EXTRACT_SWATCHES,
    _OP_NEAREST_COLOR,
    _OP_QUANTIZE,
    _OP_REMAP_PALETTE,
    _OP_SELECT_SWATCHES,
    _PALETTE_SORTS,
    _PALETTE_SORT_INDEX,
    _PRESETS,
    _PRESET_INDEX,
    _QUANTIZE_SORTS,
    _QUANTIZE_SORT_INDEX,
    _SWATCH_GENERATORS,
    _SWATCH_GENERATOR_INDEX,
    _int_in_range,
    _invoke,
    _number,
    _number_in_range,
    _one_of,
    _opt_bool,
    _opt_name,
    _parse_name,
    _type_name,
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
    _ALGORITHM_DEFAULTS,
    _parse_colors,
)
from ._palette_types import (
    ColorInput,
    IndexedImage,
    NearestColorResult,
    PaletteColor,
    Swatches,
    _color_input,
    _colors_list,
    _palette_images,
    _palette_input,
    _palette_list,
)
from ._types import (
    DecodeOptions,
    EncodeOptions,
    RawImage,
    Rect,
    _check_decode_options,
    _encode_options_native,
)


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
