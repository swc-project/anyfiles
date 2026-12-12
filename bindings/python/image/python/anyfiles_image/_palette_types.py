"""Palette color, swatch, indexed image types, constants, and input helpers."""

from __future__ import annotations

import collections
import collections.abc
import operator
from typing import Any, Sequence

from ._common import (
    SwatchRole,
    _Frozen,
    _MAX_U64,
    _OP_INDEXED_IMAGE,
    _PNG_FILE_COLOR_TYPE_INDEX,
    _bytes_of,
    _dimension,
    _int_in_range,
    _invoke,
    _numpy_array,
    _pixels_of_view,
    _type_name,
)
from ._types import DecodedImage, PngInfo, RawImage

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

# A color that the caller gives: a `PaletteColor`, or a sequence of 3 or 4
# integers from 0 to 255.
ColorInput = PaletteColor | Sequence[int]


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
