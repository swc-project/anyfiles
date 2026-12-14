"""Tests of the palette API: color quantization, palette extraction, and
swatches."""

import collections.abc
import colorsys
import copy
import inspect
import io
import pickle
import struct
import sys
import threading
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_image as ai

# The dev group installs scikit-image, and with it NumPy and Pillow, only on
# the Python versions that have its wheels (see pyproject.toml). On these
# versions, a missing package is an error, not a reason to skip the tests.
if (3, 11) <= sys.version_info[:2] < (3, 15):
    import numpy as np
    from PIL import Image
else:
    np = None  # type: ignore[assignment]
    Image = None  # type: ignore[assignment]


# ---------------------------------------------------------------------------
# Test images: the same pixels as `crates/anyfiles_image/src/palette/test_support.rs`
# and `crates/anyfiles_image/tests/palette-reference/test_image.py`, so that
# the values of the Rust tests apply.
# ---------------------------------------------------------------------------


def xorshift(seed: int):
    state = [0x9E3779B9 if seed == 0 else seed & 0xFFFFFFFF]

    def next_value() -> int:
        x = state[0]
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        state[0] = x
        return x

    return next_value


def test_pixels(seed: int, width: int, height: int, kind: str) -> bytes:
    """Returns the RGBA bytes of a test image. `kind` is "photo", "alpha", or
    "few-colors"."""
    rng = xorshift(seed)
    palette = []
    for _ in range(12):
        v = rng()
        palette.append((v & 255, (v >> 8) & 255, (v >> 16) & 255))
    data = bytearray()
    for y in range(height):
        for x in range(width):
            noise = rng()
            block = (x // 8 + (y // 8) * 7) % 12
            a = 255
            if kind == "few-colors":
                rgb = palette[block]
            else:
                if (x // 8 + y // 8) % 5 == 0:
                    rgb = palette[block]
                else:
                    gx = x * 255 // max(width - 1, 1)
                    gy = y * 255 // max(height - 1, 1)

                    def n(shift: int) -> int:
                        return ((noise >> shift) & 31) - 16

                    def clamp(v: int) -> int:
                        return min(255, max(0, v))

                    rgb = (clamp(gx + n(0)), clamp(gy + n(5)), clamp((gx + gy) // 2 + n(10)))
                if kind == "alpha":
                    band = [0, 64, 128, 200, 255][(x * 5 // max(width, 1)) % 5]
                    a = 255 if ((noise >> 20) & 7) == 0 else band
            data += bytes((rgb[0], rgb[1], rgb[2], a))
    return bytes(data)


# Make pytest not collect the helper above as a test.
test_pixels.__test__ = False  # type: ignore[attr-defined]


def image_of(seed: int, width: int, height: int, kind: str) -> ai.RawImage:
    return ai.RawImage(width, height, test_pixels(seed, width, height, kind))


def png_of(seed: int, width: int, height: int, kind: str) -> bytes:
    return ai.encode(image_of(seed, width, height, kind), ai.PngEncodeOptions())


def fnv(data: bytes) -> int:
    value = 0x811C9DC5
    for byte in data:
        value = ((value ^ byte) * 0x01000193) & 0xFFFFFFFF
    return value


def with_orientation(png: bytes, orientation: int) -> bytes:
    """Inserts an eXIf chunk with `orientation` after IHDR."""
    exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0" + bytes([orientation]) + b"\0\0\0\0\0\0"
    body = b"eXIf" + exif
    chunk = struct.pack(">I", len(exif)) + body + struct.pack(">I", zlib.crc32(body))
    return png[:33] + chunk + png[33:]


def pixels(*colors: tuple[int, int, int, int]) -> ai.RawImage:
    """A one-row image with the given pixels."""
    return ai.RawImage(len(colors), 1, b"".join(bytes(c) for c in colors))


PHOTO = png_of(7, 120, 90, "photo")


# ---------------------------------------------------------------------------
# Constants and colors
# ---------------------------------------------------------------------------


def test_web_palette_is_the_pillow_web_palette() -> None:
    assert len(ai.WEB_PALETTE) == 226
    assert ai.WEB_PALETTE[:10] == ((0, 0, 0),) * 10
    assert ai.WEB_PALETTE[11] == (51, 0, 0)
    assert ai.WEB_PALETTE[16] == (0, 51, 0)
    assert ai.WEB_PALETTE[225] == (255, 255, 255)
    assert isinstance(ai.WEB_PALETTE, tuple)


def test_swatch_roles_are_in_the_node_vibrant_order() -> None:
    assert ai.SWATCH_ROLES == ("Vibrant", "DarkVibrant", "LightVibrant", "Muted", "DarkMuted", "LightMuted")


def test_palette_color_is_a_sequence() -> None:
    color = ai.PaletteColor(36, 36, 234, population=5)
    assert isinstance(color, collections.abc.Sequence)
    assert not isinstance(color, tuple)
    r, g, b = color
    assert (r, g, b) == (36, 36, 234)
    assert list(color) == [36, 36, 234]
    assert len(color) == 3
    assert color[-1] == 234
    assert color[0:2] == (36, 36)
    assert color[::-1] == (234, 36, 36)
    assert list(reversed(color)) == [234, 36, 36]
    assert 234 in color and 7 not in color
    assert color.index(36) == 0
    assert color.index(36, 1) == 1
    assert color.count(36) == 2
    with pytest.raises(ValueError):
        color.index(7)
    with pytest.raises(IndexError):
        color[3]
    assert tuple(color) == (36, 36, 234)
    assert color != (36, 36, 234)
    assert color.rgb == (36, 36, 234)
    assert isinstance(color.rgb, ai.Rgb)
    assert str(color.rgb) == "Rgb(r=36, g=36, b=234)"
    assert color.rgba == (36, 36, 234, 255)
    assert color.a == 255
    assert color.hex == "#2424ea"
    assert (color.population, color.proportion) == (5, 0.0)
    assert repr(color) == "PaletteColor(r=36, g=36, b=234, population=5, proportion=0.0)"
    assert "a=7" in repr(ai.PaletteColor(1, 2, 3, 7))


def test_palette_color_hsl_matches_node_vibrant_and_colorsys() -> None:
    hsl = ai.PaletteColor(36, 36, 234).hsl
    assert isinstance(hsl, ai.Hsl)
    assert hsl.s == 0.8249999999999997
    assert hsl.h == 240.0
    assert hsl.l == (36 / 255 + 234 / 255) / 2
    assert ai.PaletteColor(7, 7, 7).hsl == (0.0, 0.0, 7 / 255)
    for rgb in [(255, 0, 1), (12, 200, 99), (240, 240, 10), (1, 2, 3)]:
        color = ai.PaletteColor(*rgb)
        h, l, s = colorsys.rgb_to_hls(*(v / 255 for v in color))
        assert color.hsl.h / 360 == pytest.approx(h, abs=1e-12)
        assert color.hsl.l == pytest.approx(l, abs=1e-12)
        assert color.hsl.s == pytest.approx(s, abs=1e-12)
    assert ai.Hsl.h.__doc__ == "The hue in degrees from 0 up to 360 (0 for a gray)."


def test_palette_colors_compare_and_hash_by_channels_and_population() -> None:
    a = ai.PaletteColor(1, 2, 3, population=4)
    assert a == ai.PaletteColor(1, 2, 3, 255, population=4)
    assert a != ai.PaletteColor(1, 2, 3, population=5)
    assert a != ai.PaletteColor(1, 2, 3, 254, population=4)
    assert hash(a) == hash(ai.PaletteColor(1, 2, 3, population=4))
    assert len({a, ai.PaletteColor(1, 2, 3, population=4)}) == 1


def test_palette_colors_can_be_pickled_and_copied() -> None:
    palette = ai.extract_palette(image_of(1, 32, 32, "photo"), colors=4)
    for color in palette:
        for restored in (pickle.loads(pickle.dumps(color)), copy.copy(color), copy.deepcopy(color)):
            assert restored == color
            assert restored.proportion == color.proportion
            assert restored.rgba == color.rgba
    data = pickle.dumps(palette[0])
    assert b"anyfiles_image" in data and b"_palette_color" in data
    # The private constructor accepts the arguments of earlier versions.
    assert ai._palette_color(1, 2, 3) == ai.PaletteColor(1, 2, 3)


@pytest.mark.skipif(np is None, reason="NumPy has no wheels for this Python version")
def test_numpy_reads_a_palette_as_an_array() -> None:
    palette = ai.extract_palette(image_of(1, 32, 32, "photo"), colors=4)
    array = np.array(palette)
    assert array.shape == (len(palette), 3)
    assert array.tolist() == [list(c) for c in palette]


def test_palette_color_validates_its_channels() -> None:
    with pytest.raises(ValueError):
        ai.PaletteColor(256, 0, 0)
    with pytest.raises(ValueError):
        ai.PaletteColor(0, 0, 0, population=-1)
    with pytest.raises(TypeError):
        ai.PaletteColor(1.5, 0, 0)  # type: ignore[arg-type]
    assert inspect.signature(ai.PaletteColor).parameters["a"].default == 255


# ---------------------------------------------------------------------------
# extract_palette
# ---------------------------------------------------------------------------


def test_extracts_a_palette_sorted_by_population() -> None:
    palette = ai.extract_palette(PHOTO, colors=5)
    assert 1 <= len(palette) <= 5
    populations = [c.population for c in palette]
    assert populations == sorted(populations, reverse=True)
    assert sum(c.proportion for c in palette) == pytest.approx(1.0)
    assert all(c.a == 255 for c in palette)
    assert ai.extract_palette(PHOTO) == ai.extract_palette(ai.decode(PHOTO))
    assert len(ai.extract_palette(PHOTO)) <= 10


def test_gifenc_preset_matches_gifenc() -> None:
    # `api.mjs`: gifenc 1.0.3 `quantize(data, 32)`.
    palette = ai.extract_palette(image_of(12, 64, 48, "photo"), preset="gifenc", colors=32)
    assert len(palette) == 32
    assert [c.rgba for c in palette[:3]] == [(17, 53, 29, 255), (15, 91, 51, 255), (22, 122, 76, 255)]


def test_every_preset_runs() -> None:
    image = png_of(3, 40, 30, "alpha")
    for preset in [
        "colorthief3",
        "colorthief2",
        "colorthief-py",
        "node-vibrant",
        "image-q",
        "gifenc",
        "pillow",
        "colorgram",
        "extcolors",
    ]:
        palette = ai.extract_palette(image, preset=preset)  # type: ignore[arg-type]
        assert palette, preset
        assert isinstance(palette[0], ai.PaletteColor)


def test_every_algorithm_runs() -> None:
    image = image_of(4, 32, 24, "photo")
    for name in [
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
    ]:
        palette = ai.extract_palette(image, algorithm=name, colors=8)  # type: ignore[arg-type]
        assert palette, name
    for options in [
        ai.WuOptions(bits=4),
        ai.MmcqOptions(variant="node-vibrant"),
        ai.MmcqOptions(color_space="oklch"),
        ai.MmcqOptions(variant="colorthief-legacy"),
        ai.MmcqOptions(variant="colorthief-py"),
        ai.RgbQuantOptions(histogram="top-pop"),
        ai.PnnOptions(bins="rgb444", sqrt=False),
        ai.ExtcolorsOptions(tolerance=12),
    ]:
        assert ai.extract_palette(image, algorithm=options, colors=8), repr(options)  # type: ignore[arg-type]


def test_presets_are_replaced_by_explicit_options() -> None:
    image = image_of(5, 40, 30, "photo")
    # The preset 'colorgram' sets 12 colors; an explicit value replaces it.
    assert len(ai.extract_palette(image, preset="colorgram")) == 12
    assert len(ai.extract_palette(image, preset="colorgram", colors=3)) == 3
    # An explicit value equal to the generic default also replaces the preset.
    by_algorithm = ai.extract_palette(image, preset="colorthief2", sort="population")
    populations = [c.population for c in by_algorithm]
    assert populations == sorted(populations, reverse=True)


def test_fixed_colors_come_first() -> None:
    image = image_of(1, 32, 32, "few-colors")
    first = image.data[:4]
    count = sum(1 for i in range(0, len(image.data), 4) if image.data[i : i + 4] == first)
    palette = ai.extract_palette(image, colors=4, fixed_colors=[(1, 2, 3), ai.PaletteColor(*first[:3])])
    assert len(palette) == 4
    assert palette[0] == ai.PaletteColor(1, 2, 3, population=0)
    assert palette[1] == ai.PaletteColor(*first[:3], population=count)
    assert palette[2].population >= palette[3].population
    with pytest.raises(ValueError, match="fixed_colors"):
        ai.extract_palette(image, colors=1, fixed_colors=[(1, 2, 3), (4, 5, 6)])
    with pytest.raises(ValueError, match="not an integer from 0 to 255"):
        ai.extract_palette(image, fixed_colors=[(1, 2, 3.5)])  # type: ignore[list-item]
    with pytest.raises(ValueError):
        ai.extract_palette(image, fixed_colors=[(1, 2)])
    with pytest.raises(TypeError):
        ai.extract_palette(image, fixed_colors=["red"])  # type: ignore[list-item]


def test_colorthief_fallback_averages_the_pixels() -> None:
    white = ai.RawImage(2, 1, bytes([255, 255, 255, 0, 252, 254, 255, 0]))
    palette = ai.extract_palette(white, preset="colorthief2")
    assert [c.rgba for c in palette] == [(255, 255, 255, 255)]
    assert ai.extract_palette(white, preset="colorthief2", fallback="none") == []
    assert ai.extract_palette(white) == []


def test_samples_a_region() -> None:
    image = pixels((255, 0, 0, 255), (0, 0, 255, 255), (0, 255, 0, 255), (0, 255, 0, 255))
    assert [c.rgb for c in ai.extract_palette(image, region=ai.Rect(1, 0, 1, 1))] == [(0, 0, 255)]
    assert [c.rgb for c in ai.extract_palette(image, region_fraction=(0.5, 0, 0.5, 1))] == [(0, 255, 0)]
    with pytest.raises(ValueError, match="region"):
        ai.extract_palette(image, region=ai.Rect(0, 0, 1, 1), region_fraction=(0, 0, 1, 1))
    with pytest.raises(ValueError, match="region_fraction"):
        ai.extract_palette(image, region_fraction=(0, 0, 2, 1))
    with pytest.raises(ValueError):
        ai.extract_palette(image, region=ai.Rect(10, 0, 1, 1))
    with pytest.raises(TypeError):
        ai.Rect(1.5, 0, 1, 1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ai.extract_palette(image, region_fraction=(0, 0, 1))  # type: ignore[arg-type]


def test_sample_options() -> None:
    image = pixels((255, 255, 255, 255), (10, 10, 10, 255), (200, 0, 0, 100), (0, 0, 200, 255))
    rgb = lambda **options: sorted(c.rgb for c in ai.extract_palette(image, **options))  # noqa: E731
    # min_alpha 125 skips the third pixel without alpha.
    assert rgb() == [(0, 0, 200), (10, 10, 10), (255, 255, 255)]
    assert rgb(min_alpha=0) == [(0, 0, 200), (10, 10, 10), (200, 0, 0), (255, 255, 255)]
    assert rgb(white_threshold=250) == [(0, 0, 200), (10, 10, 10)]
    assert rgb(black_threshold=20) == [(0, 0, 200), (255, 255, 255)]
    assert rgb(min_saturation=0.5) == [(0, 0, 200)]
    assert rgb(step=2) == [(255, 255, 255)]
    # The steps round to multiples of 100 and clamp to 255.
    assert rgb(posterize=ai.Posterize(rgb=100), min_alpha=0) == [(0, 0, 0), (0, 0, 200), (200, 0, 0), (255, 255, 255)]
    assert ai.extract_palette(image_of(2, 40, 30, "photo"), downscale=5, max_dimension=0)
    assert ai.extract_palette(image_of(2, 40, 30, "photo"), max_dimension=8)
    with pytest.raises(ValueError, match="step"):
        ai.extract_palette(image, step=0)
    with pytest.raises(ValueError, match="min_alpha"):
        ai.extract_palette(image, min_alpha=257)
    with pytest.raises(ValueError, match="kmeans"):
        ai.extract_palette(image, kmeans=-1)
    with pytest.raises(TypeError):
        ai.extract_palette(image, step=1.5)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ai.extract_palette(image, kmeans="2")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="downscale"):
        ai.extract_palette(image, downscale=float("nan"))
    assert ai.extract_palette(image_of(2, 40, 30, "photo"), algorithm="median-cut", kmeans=3, colors=4)


def test_alpha_and_clear_transparent() -> None:
    image = pixels((10, 20, 30, 0), (10, 20, 30, 255), (200, 0, 0, 128))
    palette = ai.extract_palette(image, alpha=True, sort="none", algorithm="exact")
    assert sorted(c.rgba for c in palette) == [(0, 0, 0, 0), (10, 20, 30, 255), (200, 0, 0, 128)]
    kept = ai.extract_palette(image, alpha=True, clear_transparent=False, algorithm="exact")
    assert (10, 20, 30, 0) in [c.rgba for c in kept]
    with pytest.raises(ValueError, match="alpha=False"):
        ai.extract_palette(image, alpha=True, algorithm="mmcq")


def test_colors_limits() -> None:
    image = image_of(6, 16, 16, "photo")
    assert ai.extract_palette(image, colors=2**100, algorithm="exact")
    assert ai.extract_palette(image, preset="extcolors", colors=2**31)
    with pytest.raises(ValueError, match="colors"):
        ai.extract_palette(image, colors=0)
    with pytest.raises(ValueError, match="colors"):
        ai.extract_palette(image, colors=-(2**100))
    with pytest.raises(TypeError):
        ai.extract_palette(image, colors=2.0)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ai.extract_palette(image, colors=True)
    with pytest.raises(ValueError, match="mmcq"):
        ai.extract_palette(image, algorithm="mmcq", colors=1)
    with pytest.raises(ValueError, match="256"):
        ai.extract_palette(image, algorithm="octree", colors=257)
    with pytest.raises(ValueError, match="65536"):
        ai.extract_palette(image, algorithm="rgbquant", colors=65537)


def test_validates_algorithm_options() -> None:
    image = image_of(6, 16, 16, "photo")
    with pytest.raises(ai.ImageLimitError) as limit:
        ai.extract_palette(image, algorithm=ai.WuOptions(bits=7), alpha=True)
    assert limit.value.index is None
    assert ai.extract_palette(image, algorithm=ai.WuOptions(bits=7))
    for make in [
        lambda: ai.WuOptions(bits=0),
        lambda: ai.WuOptions(bits=9),
        lambda: ai.MmcqOptions(variant="node-vibrant", color_space="oklch"),
        lambda: ai.MmcqOptions(variant="other"),  # type: ignore[arg-type]
        lambda: ai.ExtcolorsOptions(tolerance=101),
        lambda: ai.PnnOptions(one_bit_alpha=256),
        lambda: ai.Posterize(rgb=0),
    ]:
        with pytest.raises(ValueError):
            make()
    # An option that does not apply fails, unless it is None, False, or the default.
    with pytest.raises(ValueError, match="one_bit_alpha"):
        ai.extract_palette(image, algorithm=ai.PnnOptions(one_bit_alpha=128))
    with pytest.raises(ValueError, match="rgb444"):
        ai.extract_palette(image, algorithm=ai.PnnOptions(bins="rgb444"), alpha=True)
    assert ai.extract_palette(image, algorithm=ai.PnnOptions(one_bit_alpha=False, clear_alpha_threshold=0))
    assert ai.extract_palette(image, algorithm=ai.PnnOptions(one_bit_alpha=0), alpha=True)
    with pytest.raises(ValueError, match="algorithm must be"):
        ai.extract_palette(image, algorithm="kmeans")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ai.extract_palette(image, algorithm=5)  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="preset"):
        ai.extract_palette(image, preset="vibrant")  # type: ignore[arg-type]
    with pytest.raises(ValueError, match="distance"):
        ai.extract_palette(image, distance="cie76")  # type: ignore[arg-type]


def test_option_classes_have_properties_reprs_and_pickles() -> None:
    options = [
        ai.WuOptions(),
        ai.MmcqOptions(color_space="oklch"),
        ai.RgbQuantOptions(),
        ai.PnnOptions(one_bit_alpha=True, clear_alpha_threshold=3),
        ai.ExtcolorsOptions(tolerance=12),
        ai.Posterize(rgb=5, alpha=10, one_bit_alpha=64),
        ai.DitherOptions("riemersma", queue_size=8),
        ai.SwatchTargets(target_dark_luma=0.2),
    ]
    for option in options:
        assert pickle.loads(pickle.dumps(option)) == option, repr(option)
    assert (ai.WuOptions().name, ai.WuOptions().bits) == ("wu", 5)
    mmcq = ai.MmcqOptions()
    assert (mmcq.name, mmcq.variant, mmcq.color_space) == ("mmcq", "colorthief", "rgb")
    assert ai.RgbQuantOptions().histogram == "min-pop"
    pnn = ai.PnnOptions()
    assert (pnn.name, pnn.bins, pnn.sqrt, pnn.one_bit_alpha, pnn.clear_alpha_threshold, pnn.clear_alpha_color) == (
        "pnn",
        "rgb565",
        True,
        False,
        0,
        0,
    )
    assert ai.PnnOptions(one_bit_alpha=True).one_bit_alpha is True
    assert ai.PnnOptions(one_bit_alpha=9).one_bit_alpha == 9
    assert ai.ExtcolorsOptions().tolerance == 32
    assert (ai.Posterize().rgb, ai.Posterize().alpha, ai.Posterize().one_bit_alpha) == (1, 1, False)
    assert repr(ai.WuOptions(bits=4)) == "WuOptions(bits=4)"
    assert repr(ai.Posterize(rgb=5)) == "Posterize(rgb=5, alpha=1, one_bit_alpha=False)"
    targets = ai.SwatchTargets()
    assert (targets.target_dark_luma, targets.weight_luma, targets.weight_population) == (0.26, 6.5, 0.5)


def test_lists_of_images_share_one_palette() -> None:
    red = pixels((255, 0, 0, 255), (255, 0, 0, 255))
    blue = ai.encode(pixels((0, 0, 255, 255)), ai.PngEncodeOptions())
    palette = ai.extract_palette([red, blue], colors=4)
    assert [(c.rgb, c.population) for c in palette] == [((255, 0, 0), 2), ((0, 0, 255), 1)]
    assert ai.extract_palette((red, bytearray(blue)), colors=4) == palette
    with pytest.raises(ValueError, match="at least one image"):
        ai.extract_palette([])


def test_errors_of_one_image_of_a_list_have_its_index() -> None:
    red = pixels((255, 0, 0, 255))
    png = ai.encode(red, ai.PngEncodeOptions())
    with pytest.raises(ai.ImageDecodeError) as decode_error:
        ai.extract_palette([red, png, png[:-20]])
    assert decode_error.value.index == 2
    assert decode_error.value.format == "png"
    assert str(decode_error.value).startswith("image 2: ")
    with pytest.raises(ai.UnsupportedFormatError) as unsupported:
        ai.extract_swatches([red, b"plain text"])
    assert unsupported.value.index == 1
    # One image, not a list: no index.
    with pytest.raises(ai.ImageDecodeError) as single:
        ai.extract_palette(png[:-20])
    assert single.value.index is None
    assert not str(single.value).startswith("image ")
    # Every exception class has the attribute.
    assert ai.ImageDecodeError("made in a test").index is None
    assert ai.InvalidImageError("made in a test").index is None


def test_rejects_paths_files_and_arrays() -> None:
    with pytest.raises(TypeError, match="read_bytes"):
        ai.extract_palette("photo.png")  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="read_bytes"):
        ai.extract_palette(Path("photo.png"))  # type: ignore[arg-type]
    with pytest.raises(TypeError, match=r"f\.read\(\)"):
        ai.extract_palette(io.BytesIO(PHOTO))  # type: ignore[arg-type]
    with pytest.raises(TypeError, match=r"images\[1\]"):
        ai.extract_palette([PHOTO, 5])  # type: ignore[list-item]
    with pytest.raises(TypeError):
        ai.quantize("photo.png")  # type: ignore[call-overload]
    # A buffer with two or more dimensions is an array of pixels, not a file.
    pixels = test_pixels(1, 8, 8, "photo")
    view = memoryview(pixels).cast("B", (8, 8, 4))
    assert ai.extract_palette(view, colors=4) == ai.extract_palette(
        ai.RawImage(8, 8, pixels), colors=4
    )
    with pytest.raises(ai.InvalidImageError, match=r"images\[1\].*\(2, 2, 5\)"):
        ai.extract_palette([view, memoryview(bytes(20)).cast("B", (2, 2, 5))])


def test_shows_none_defaults_in_the_signatures() -> None:
    for function in (ai.extract_palette, ai.extract_swatches, ai.quantize, ai.apply_palette):
        parameters = inspect.signature(function).parameters
        for name in ("preset", "decode"):
            assert parameters[name].default is None, (function, name)
    parameters = inspect.signature(ai.extract_palette).parameters
    for name in ("colors", "algorithm", "alpha", "sort", "step", "min_alpha", "white_threshold"):
        assert parameters[name].default is None
    assert inspect.signature(ai.DecodeOptions).parameters["orientation"].default is None
    assert inspect.signature(ai.PngEncodeOptions).parameters["color_type"].default is None


def test_presets_ignore_the_orientation_unless_decode_sets_it() -> None:
    png = with_orientation(ai.encode(pixels((255, 0, 0, 255), (0, 0, 255, 255)), ai.PngEncodeOptions()), 6)
    assert ai.read_image_info(png).orientation == 6
    size = lambda result: (result.width, result.height)  # noqa: E731
    assert size(ai.quantize(png)) == (1, 2)
    assert size(ai.quantize(png, preset="image-q")) == (2, 1)
    assert size(ai.quantize(png, preset="image-q", decode=ai.DecodeOptions(max_pixels=100))) == (2, 1)
    assert size(ai.quantize(png, preset="image-q", decode=ai.DecodeOptions(orientation="apply"))) == (1, 2)
    assert size(ai.apply_palette(png, [(0, 0, 0)], preset="gifenc")) == (2, 1)
    assert size(ai.apply_palette(png, [(0, 0, 0)], decode=ai.DecodeOptions(orientation="ignore"))) == (2, 1)
    # A region is in pixels of the image after the orientation.
    top = ai.extract_palette(png, region=ai.Rect(0, 0, 1, 1))
    assert [c.rgb for c in top] == [(255, 0, 0)]
    assert [c.rgb for c in ai.extract_palette(png, region=ai.Rect(1, 0, 1, 1), preset="colorgram")] == [(0, 0, 255)]


def test_pillow_preset_reads_alpha_from_the_file() -> None:
    png = png_of(3, 40, 30, "alpha")
    assert any(c.a < 255 for c in ai.extract_palette(png, preset="pillow"))
    # A DecodedImage keeps the color type of its file.
    assert any(c.a < 255 for c in ai.extract_palette(ai.decode(png), preset="pillow"))
    # A RawImage has no color type: median cut without alpha.
    raw = image_of(3, 40, 30, "alpha")
    assert all(c.a == 255 for c in ai.extract_palette(raw, preset="pillow"))
    assert any(c.a < 255 for c in ai.extract_palette(raw, preset="pillow", alpha=True))


# ---------------------------------------------------------------------------
# Swatches
# ---------------------------------------------------------------------------


def test_node_vibrant_swatches_match_node_vibrant() -> None:
    # `api.mjs`: node-vibrant 4.0.4 `Vibrant.from(png).getPalette()`.
    swatches = ai.extract_swatches(PHOTO)
    expected: dict[ai.SwatchRole, tuple[tuple[int, int, int], int]] = {
        "Vibrant": ((228, 32, 112), 18),
        "DarkVibrant": ((144, 14, 90), 15),
        "LightVibrant": ((241, 81, 161), 6),
        "Muted": ((151, 93, 162), 13),
        "DarkMuted": ((108, 79, 82), 17),
        "LightMuted": ((178, 204, 166), 4),
    }
    for role, (rgb, population) in expected.items():
        swatch = swatches[role]
        assert swatch is not None
        assert (swatch.rgb, swatch.population) == (rgb, population), role
        assert not swatch.derived
        assert swatch.title_text_color in ("#fff", "#000")
    assert swatches.vibrant == swatches["Vibrant"]
    assert swatches.dark_vibrant == swatches["DarkVibrant"]
    assert swatches.light_vibrant == swatches["LightVibrant"]
    assert swatches.muted == swatches["Muted"]
    assert swatches.dark_muted == swatches["DarkMuted"]
    assert swatches.light_muted == swatches["LightMuted"]
    # The same as extract_palette with the preset and select_swatches.
    palette = ai.extract_palette(PHOTO, preset="node-vibrant")
    assert ai.select_swatches(palette) == swatches


def test_swatches_are_a_mapping() -> None:
    swatches = ai.extract_swatches(PHOTO)
    assert isinstance(swatches, collections.abc.Mapping)
    assert list(swatches) == list(ai.SWATCH_ROLES)
    assert list(swatches.keys()) == list(ai.SWATCH_ROLES)
    assert len(swatches) == 6
    assert "Vibrant" in swatches and "vibrant" not in swatches
    assert list(swatches.values()) == [swatches[role] for role in ai.SWATCH_ROLES]
    assert dict(swatches.items()) == dict(swatches)
    assert swatches.get("Nope", 1) == 1
    with pytest.raises(KeyError):
        swatches["vibrant"]  # type: ignore[index]
    assert swatches == dict(swatches)
    restored = pickle.loads(pickle.dumps(swatches))
    assert restored == swatches
    vibrant = swatches.vibrant
    assert vibrant is not None and isinstance(vibrant, ai.Swatch) and isinstance(vibrant, ai.PaletteColor)
    copied = copy.deepcopy(vibrant)
    assert (copied.title_text_color, copied.body_text_color, copied.derived) == (
        vibrant.title_text_color,
        vibrant.body_text_color,
        vibrant.derived,
    )
    assert copied.hsl == vibrant.hsl and copied.proportion == vibrant.proportion
    assert "derived=False" in repr(vibrant)


def test_selects_swatches_from_a_palette() -> None:
    empty = ai.select_swatches([])
    assert all(swatch is None for swatch in empty.values())
    palette = [ai.PaletteColor(200, 30, 60, population=10)]
    swatches = ai.select_swatches(palette)
    derived = [role for role, swatch in swatches.items() if swatch is not None and swatch.derived]
    assert derived, "node-vibrant derives the empty roles"
    for role in derived:
        swatch = swatches[role]
        assert swatch is not None and (swatch.population, swatch.proportion) == (0, 0.0)
    darker = ai.select_swatches(
        ai.extract_palette(PHOTO, preset="node-vibrant"), targets=ai.SwatchTargets(target_dark_luma=0.2)
    )
    assert isinstance(darker, ai.Swatches)
    colorthief = ai.select_swatches(ai.extract_palette(PHOTO, preset="colorthief3", colors=16), generator="colorthief3")
    assert ai.extract_swatches(PHOTO, generator="colorthief3") == colorthief
    assert all(s is None or s.title_text_color in ("#ffffff", "#000000") for s in colorthief.values())
    with pytest.raises(ValueError, match="targets"):
        ai.select_swatches(palette, generator="colorthief3", targets=ai.SwatchTargets())
    with pytest.raises(ValueError, match="generator"):
        ai.select_swatches(palette, generator="vibrant")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ai.select_swatches([(1, 2, 3)])  # type: ignore[list-item]


# ---------------------------------------------------------------------------
# apply_palette, quantize, and IndexedImage
# ---------------------------------------------------------------------------


def test_apply_palette_clears_transparent_pixels() -> None:
    image = pixels((250, 0, 0, 0), (250, 0, 0, 255))
    palette = [(255, 0, 0), (0, 0, 0, 0)]
    indexed = ai.apply_palette(image, palette)
    assert isinstance(indexed, ai.IndexedImage)
    assert indexed.data == bytes([1, 0])
    assert [c.population for c in indexed.palette] == [1, 1]
    raw = ai.apply_palette(image, palette, output="raw")
    assert isinstance(raw, ai.RawImage)
    assert raw.data == bytes([0, 0, 0, 0, 255, 0, 0, 255])
    # (255, 0, 0, 0) is as far from red as from (0, 0, 0, 0): a tie goes to
    # the lowest index unless the pixel is cleared.
    hidden = pixels((255, 0, 0, 0))
    assert ai.apply_palette(hidden, palette).data == bytes([1])
    assert ai.apply_palette(hidden, palette, clear_transparent=False).data == bytes([0])


def test_apply_palette_limits_the_riemersma_queue_size() -> None:
    image = pixels((200, 200, 200, 255))
    palette = [(0, 0, 0), (255, 255, 255)]
    # A queue over the limit fails before it allocates, whatever the image.
    for queue_size in (1048577, 2**32 - 1):
        with pytest.raises(ValueError):
            ai.apply_palette(image, palette, dither=ai.DitherOptions("riemersma", queue_size=queue_size))
    for queue_size in (16, 1048576):
        result = ai.apply_palette(image, palette, dither=ai.DitherOptions("riemersma", queue_size=queue_size))
        assert result.data == bytes([1])


def test_quantize_uses_one_color_when_it_reaches_the_quality_target() -> None:
    near = pixels((100, 100, 100, 255), (104, 104, 104, 255))
    result = ai.quantize(near, algorithm="wu", colors=2, quality_target=80, alpha=True, dither="none")
    assert len(result.palette) == 1
    assert result.quality is not None and result.quality >= 80
    # One color does not reach the target for black and white.
    far = pixels((0, 0, 0, 255), (255, 255, 255, 255))
    result = ai.quantize(far, algorithm="wu", colors=2, quality_target=80, alpha=True, dither="none")
    assert len(result.palette) == 2
    assert result.quality is not None and result.quality >= 80


def test_apply_palette_outputs_and_dithering() -> None:
    image = image_of(8, 24, 16, "photo")
    gray = [(v, v, v) for v in range(0, 256, 85)]
    png = ai.apply_palette(image, gray, output=ai.PngEncodeOptions())
    info = ai.read_image_info(png)
    assert isinstance(info, ai.PngInfo) and info.color_type == "indexed"
    rgba = ai.apply_palette(image, gray, output=ai.PngEncodeOptions(color_type="rgba"))
    assert ai.read_image_info(rgba).color_type == "rgba"  # type: ignore[attr-defined]
    plain = ai.apply_palette(image, gray, output="indexed")
    dithered = ai.apply_palette(image, gray, dither="floyd-steinberg")
    options = ai.apply_palette(image, gray, dither=ai.DitherOptions("floyd-steinberg", strength=1))
    assert dithered.data == options.data != plain.data
    weaker = ai.apply_palette(image, gray, dither=ai.DitherOptions("atkinson", strength=0.5, serpentine=False))
    assert weaker.width == 24
    assert ai.apply_palette(image, gray, dither="riemersma", distance="manhattan").height == 16
    assert ai.apply_palette(image, ai.WEB_PALETTE, preset="pillow").data
    # A raw output takes more than 256 colors.
    many = [(v, v, 0) for v in range(256)] + [(0, 0, 1)]
    assert ai.apply_palette(image, many, output="raw").width == 24
    with pytest.raises(ValueError, match="256"):
        ai.apply_palette(image, many)
    with pytest.raises(ValueError, match="at least one color"):
        ai.apply_palette(image, [])
    with pytest.raises(ValueError, match="channel"):
        ai.apply_palette(image, [(0, 0, 256)])
    with pytest.raises(ValueError, match="output"):
        ai.apply_palette(image, gray, output="png")  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        ai.apply_palette(image, gray, dither=1)  # type: ignore[call-overload]


def test_dither_options_reject_options_that_do_not_apply() -> None:
    for kernel, options in [
        ("none", {"strength": 0.5}),
        ("none", {"min_distance": 0.1}),
        ("none", {"gimp_error": True}),
        ("riemersma", {"gimp_error": True}),
        ("riemersma", {"min_distance": 0.1}),
        ("floyd-steinberg", {"queue_size": 8}),
        ("floyd-steinberg", {"propagation": 0.5}),
        ("floyd-steinberg", {"strength": 2}),
        ("riemersma", {"queue_size": 1}),
        ("riemersma", {"propagation": float("inf")}),
        ("riemersma", {"serpentine": False}),
        ("none", {"serpentine": False}),
        ("other", {}),
    ]:
        with pytest.raises(ValueError):
            ai.DitherOptions(kernel, **options)  # type: ignore[arg-type]
    # None and a value equal to the default never fail.
    ai.DitherOptions("none", strength=1, serpentine=True, min_distance=0, gimp_error=False, queue_size=16, propagation=1)
    ai.DitherOptions("riemersma", serpentine=True, gimp_error=False, queue_size=None)
    dither = ai.DitherOptions("riemersma", queue_size=8, propagation=0.5, strength=0.75)
    assert (dither.kernel, dither.queue_size, dither.propagation, dither.strength) == ("riemersma", 8, 0.5, 0.75)
    assert (dither.serpentine, dither.min_distance, dither.gimp_error) == (True, 0.0, False)


def test_image_q_preset_matches_image_q() -> None:
    # `api.mjs`: image-q 4.0.0 Wu, EuclideanBT709, and Floyd-Steinberg.
    result = ai.quantize(image_of(11, 64, 48, "alpha"), preset="image-q", colors=16)
    assert [c.rgba for c in result.palette[:4]] == [
        (90, 30, 35, 40),
        (255, 222, 158, 32),
        (238, 216, 202, 243),
        (67, 179, 51, 237),
    ]
    rgba = b"".join(bytes(result.palette[i].rgba) for i in result.data)
    assert fnv(rgba) == 3_966_375_527
    assert result.palette_data[:8] == bytes([90, 30, 35, 40, 255, 222, 158, 32])


def test_quantize_keeps_few_colors() -> None:
    image = image_of(2, 24, 24, "few-colors")
    first = ai.quantize(image, colors=16)
    raw = ai.quantize(image, colors=16, output="raw")
    assert raw.data == image.data
    assert ai.quantize(raw, colors=16).data == first.data
    assert first.quality is None
    assert sum(c.population for c in first.palette) == 24 * 24


def test_quantize_outputs_an_indexed_png() -> None:
    image = image_of(4, 48, 32, "alpha")
    png = ai.quantize(image, colors=32, output=ai.PngEncodeOptions())
    info = ai.read_image_info(png)
    assert isinstance(info, ai.PngInfo) and info.color_type == "indexed"
    indexed = ai.quantize(image, colors=32)
    assert ai.decode(png).data == ai.quantize(image, colors=32, output="raw").data
    # 'transparent-first': the colors with alpha below 255 come first.
    alphas = [c.a < 255 for c in indexed.palette]
    assert alphas == sorted(alphas, reverse=True)
    with pytest.raises(ValueError, match="256"):
        ai.quantize(image, colors=300)
    assert ai.quantize(image, colors=300, output="raw").width == 48


def test_quantize_reports_quality() -> None:
    image = image_of(4, 48, 32, "photo")
    result = ai.quantize(image, quality_target=50)
    assert result.quality is not None and result.quality >= 50
    assert len(result.palette) < 256
    assert pickle.loads(pickle.dumps(result)).quality == result.quality
    with pytest.raises(ai.ImageQualityError) as error:
        ai.quantize(image, colors=2, quality_min=99.9)
    assert isinstance(error.value, ValueError)
    assert error.value.quality_min == 99.9
    assert 0 <= error.value.quality < 99.9
    assert (error.value.index, error.value.format, error.value.input) == (None, None, None)
    with pytest.raises(ValueError, match="quality_min"):
        ai.quantize(image, quality_min=101)
    with pytest.raises(ValueError, match="quality_min"):
        ai.quantize(image, quality_min=80, quality_target=60)
    with pytest.raises(TypeError):
        ai.quantize(image, quality_min="80")  # type: ignore[call-overload]


def test_quantize_options() -> None:
    image = image_of(5, 16, 16, "photo")
    with pytest.raises(ValueError, match="mapping"):
        ai.quantize(image, algorithm="median-cut", mapping="algorithm", dither="floyd-steinberg")
    with pytest.raises(ValueError, match="step"):
        ai.quantize(image, algorithm="median-cut", mapping="algorithm", step=2)
    # The preset gives way.
    assert ai.quantize(image, preset="pillow", dither="floyd-steinberg").width == 16
    assert ai.quantize(image, algorithm="octree", mapping="algorithm", dither="none").width == 16
    population = ai.quantize(image, colors=8, sort="population", alpha=False)
    populations = [c.population for c in population.palette]
    assert populations == sorted(populations, reverse=True)
    fixed = ai.quantize(image, colors=4, fixed_colors=[(1, 2, 3)], sort="population")
    assert fixed.palette[0].rgb == (1, 2, 3)
    assert ai.quantize(image, colors=4, posterize=ai.Posterize(rgb=50), clear_transparent=True).width == 16
    assert ai.quantize(png_of(5, 16, 16, "photo"), colors=4, region_fraction=(0, 0, 0.5, 0.5)).width == 16
    with pytest.raises(ValueError, match="sort"):
        ai.quantize(image, sort="hue")  # type: ignore[call-overload]


def test_indexed_images() -> None:
    image = ai.IndexedImage(2, 2, bytes([0, 1, 1, 1]), [(255, 0, 0), ai.PaletteColor(0, 0, 255), (0, 255, 0, 128)])
    assert (image.width, image.height, image.data, image.quality) == (2, 2, bytes([0, 1, 1, 1]), None)
    assert [(c.rgba, c.population, c.proportion) for c in image.palette] == [
        ((255, 0, 0, 255), 1, 0.25),
        ((0, 0, 255, 255), 3, 0.75),
        ((0, 255, 0, 128), 0, 0.0),
    ]
    assert image.palette_data == bytes([255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 128])
    assert repr(image) == "IndexedImage(width=2, height=2, colors=3)"
    restored = pickle.loads(pickle.dumps(image))
    assert (restored.data, restored.palette, restored.width) == (image.data, image.palette, 2)
    # encode keeps the palette order in an indexed PNG.
    png = ai.encode(image, ai.PngEncodeOptions())
    info = ai.read_image_info(png)
    assert isinstance(info, ai.PngInfo) and info.color_type == "indexed"
    assert ai.decode(png).data == bytes([255, 0, 0, 255, 0, 0, 255, 255] + [0, 0, 255, 255] * 2)
    assert ai.read_image_info(ai.encode(image, ai.JpegEncodeOptions())).format == "jpeg"
    with pytest.raises(ai.InvalidImageError):
        ai.IndexedImage(1, 1, bytes([3]), [(0, 0, 0)])
    with pytest.raises(ai.InvalidImageError):
        ai.IndexedImage(2, 1, bytes([0]), [(0, 0, 0)])
    with pytest.raises(ValueError, match="palette"):
        ai.IndexedImage(1, 1, bytes([0]), [])
    with pytest.raises(ValueError, match="palette"):
        ai.IndexedImage(1, 1, bytes([0]), [(0, 0, 0)] * 257)
    with pytest.raises(TypeError, match="IndexedImage"):
        ai.encode(b"png", ai.PngEncodeOptions())  # type: ignore[arg-type]


@pytest.mark.skipif(Image is None, reason="Pillow has no wheels for this Python version")
def test_remap_palette_matches_pillow() -> None:
    image = ai.IndexedImage(4, 1, bytes([0, 1, 2, 1]), [(10, 0, 0), (20, 0, 0), (30, 0, 0)])
    for order in ([2, 1, 0], [1, 0, 2], [0, 1, 2] + list(range(3, 256)), [2, 0, 1, 1]):
        result = ai.remap_palette(image, order)
        pillow = Image.frombytes("P", (4, 1), image.data)
        pillow.putpalette(bytes(v for c in image.palette for v in c.rgb))
        remapped = pillow.remap_palette(order)
        assert result.data == remapped.tobytes(), order
        expected = remapped.getpalette()
        assert expected is not None
        assert bytes(v for c in result.palette for v in c.rgb) == bytes(expected[: 3 * len(result.palette)]), order
        assert sum(c.population for c in result.palette) == 4


def test_remap_palette_rules() -> None:
    image = ai.IndexedImage(3, 1, bytes([0, 1, 2]), [(10, 0, 0), (20, 0, 0), (30, 0, 0)])
    assert ai.remap_palette(image, list(range(256))).data == image.data
    duplicate = ai.remap_palette(image, [0, 1, 1, 2])
    assert duplicate.data == bytes([0, 2, 3])
    assert [c.population for c in duplicate.palette] == [1, 0, 1, 1]
    with pytest.raises(ValueError, match="leaves out"):
        ai.remap_palette(image, [0, 1])
    with pytest.raises(ValueError, match="valid entry follows"):
        ai.remap_palette(image, [0, 5, 1, 2])
    with pytest.raises(ValueError, match="256"):
        ai.remap_palette(image, list(range(257)))
    with pytest.raises(ValueError):
        ai.remap_palette(image, [-1, 0, 1, 2])
    quality = ai.quantize(image_of(4, 16, 16, "photo"), quality_target=50)
    order = list(range(len(quality.palette)))[::-1]
    assert ai.remap_palette(quality, order).quality == quality.quality


def test_nearest_color() -> None:
    palette = [(0, 0, 0), (10, 10, 10), (10, 10, 10)]
    result = ai.nearest_color(palette, (9, 9, 9))
    assert (result.index, result.distance) == (1, pytest.approx(3**0.5))
    assert repr(result).startswith("NearestColorResult(index=1, ")
    # A color with 3 channels has alpha 255, and the distance includes alpha.
    assert ai.nearest_color([(0, 0, 0, 0), (0, 0, 0, 255)], (0, 0, 0)).index == 1
    assert ai.nearest_color([(0, 0, 0, 0), (0, 0, 0, 255)], ai.PaletteColor(0, 0, 0, 0)).index == 0
    assert ai.nearest_color(ai.WEB_PALETTE, (250, 250, 250), distance="ciede2000").index == 225
    with pytest.raises(ValueError, match="at least one color"):
        ai.nearest_color([], (0, 0, 0))
    with pytest.raises(ValueError):
        ai.nearest_color([(0, 0, 0)], (0, 0, 300))


def test_resizes_with_the_jimp_filter() -> None:
    # `jimp_resize.mjs`: `Jimp.resize(w, h)` of jimp 0.22.12.
    for kind, seed, width, height, target_width, target_height, expected in [
        ("photo", 1, 37, 23, 12, 7, 0xCB37C30C),
        ("alpha", 9, 41, 29, 9, 6, 0xFFA33639),
        ("few-colors", 14, 50, 50, 7, 7, 0xC6EC8752),
    ]:
        image = image_of(seed, width, height, kind)
        result = ai.resize(image, width=target_width, height=target_height, filter="jimp")
        assert fnv(result.data) == expected, (kind, seed)


# ---------------------------------------------------------------------------
# The examples of the documentation
# ---------------------------------------------------------------------------


def test_documentation_examples() -> None:
    png = PHOTO

    hexes = [c.hex for c in ai.extract_palette(png, colors=5)]
    assert all(h.startswith("#") and len(h) == 7 for h in hexes)

    # colorthief (PyPI) get_color and get_palette.
    r, g, b = ai.extract_palette(png, preset="colorthief-py", colors=5)[0]
    palette = [c.rgb for c in ai.extract_palette(png, preset="colorthief-py")]
    assert all(isinstance(c, tuple) and len(c) == 3 for c in palette)
    assert 0 <= r <= 255 and 0 <= g <= 255 and 0 <= b <= 255

    # Pillow im.quantize(16), and a Pillow P image from the result.
    q = ai.quantize(png, preset="pillow", colors=16)
    assert len(q.palette) <= 16
    if Image is not None:
        p = Image.frombytes("P", (q.width, q.height), q.data)
        if any(c.a < 255 for c in q.palette):
            p.putpalette(q.palette_data, rawmode="RGBA")
        else:
            p.putpalette(bytes(v for c in q.palette for v in c.rgb))
        converted = p.convert("RGBA").tobytes()
        assert converted == b"".join(bytes(q.palette[i].rgba) for i in q.data)

    # imagequant quantize_pil_image(min_quality=65, max_quality=80, dithering_level=0.5).
    level = 0.5
    try:
        small = ai.quantize(
            png,
            quality_min=65,
            quality_target=80,
            dither=ai.DitherOptions("floyd-steinberg", strength=(1 - (1 - level) ** 2) * 15 / 16),
            output=ai.PngEncodeOptions(),
        )
    except ai.ImageQualityError:
        small = png
    assert ai.read_image_info(small).format == "png"

    # colorgram.extract(f, 6) and extcolors.extract_from_path(f, tolerance=12, limit=12).
    cg = ai.extract_palette(png, preset="colorgram", colors=6)
    ec = ai.extract_palette(png, preset="extcolors", algorithm=ai.ExtcolorsOptions(tolerance=12), colors=12)
    assert 1 <= len(cg) <= 6 and 1 <= len(ec) <= 12

    swatches = ai.extract_swatches(png)
    assert swatches.vibrant is not None
    vibrant = swatches["Vibrant"]
    assert vibrant is not None and vibrant.hex == "#e42070"
    assert swatches.vibrant.title_text_color == "#fff"


def test_documentation_gifenc_example() -> None:
    # The gifenc example of Node.js in Python: one palette for all frames,
    # one-bit alpha, and indices for each frame.
    frames = [image_of(seed, 16, 12, "alpha") for seed in (21, 22)]
    posterize = ai.Posterize(one_bit_alpha=True)
    shared = ai.extract_palette(
        frames,
        preset="gifenc",
        alpha=True,
        clear_transparent=True,
        posterize=posterize,
        algorithm=ai.PnnOptions(one_bit_alpha=True),
    )
    gif_palette = [c.rgba for c in shared]
    assert all(a in (0, 255) for *_, a in gif_palette)
    assert (0, 0, 0, 0) in gif_palette
    for frame in frames:
        indexed = ai.apply_palette(frame, gif_palette, posterize=posterize)
        assert len(indexed.data) == 16 * 12
        transparent = gif_palette.index((0, 0, 0, 0))
        alphas = frame.data[3::4]
        assert all((index == transparent) == (alpha <= 127) for index, alpha in zip(indexed.data, alphas))


def test_guide_recipe_for_pillow_convert_p() -> None:
    gray256 = [(v, v, v) for v in range(256)]
    for data in (png_of(1, 8, 8, "alpha"), ai.encode(image_of(1, 8, 8, "photo"), ai.PngEncodeOptions(color_type="rgb"))):
        info = ai.read_image_info(data)
        ct = info.color_type if isinstance(info, ai.PngInfo) else None
        if ct == "indexed":
            out = data
        elif ct == "rgba":
            out = ai.quantize(data, preset="pillow", output=ai.PngEncodeOptions())
        elif ct in ("gray", "gray-alpha"):
            out = ai.apply_palette(data, gray256, dither="none", clear_transparent=False, output=ai.PngEncodeOptions())
        else:
            out = ai.apply_palette(data, ai.WEB_PALETTE, preset="pillow", output=ai.PngEncodeOptions())
        assert ai.read_image_info(out).color_type == "indexed"  # type: ignore[attr-defined]


# ---------------------------------------------------------------------------
# Threads
# ---------------------------------------------------------------------------

T = TypeVar("T")


def _call_in_threads(function: Callable[[], T], threads: int = 8) -> list[T]:
    """Calls `function` from `threads` threads at the same time."""
    barrier = threading.Barrier(threads)

    def call(_: int) -> T:
        barrier.wait()
        return function()

    with ThreadPoolExecutor(max_workers=threads) as executor:
        return list(executor.map(call, range(threads)))


def test_palette_functions_work_from_many_threads() -> None:
    # The functions release the GIL; on a free-threaded Python the threads
    # run at the same time.
    data = bytearray(PHOTO)
    palette = ai.extract_palette(PHOTO, colors=8)
    assert _call_in_threads(lambda: ai.extract_palette(data, colors=8)) == [palette] * 8
    swatches = ai.extract_swatches(PHOTO)
    assert _call_in_threads(lambda: ai.extract_swatches(PHOTO)) == [swatches] * 8
    expected = ai.quantize(PHOTO, colors=16, dither="floyd-steinberg")
    results = _call_in_threads(lambda: ai.quantize(data, colors=16, dither="floyd-steinberg"))
    assert all((r.data, r.palette) == (expected.data, expected.palette) for r in results)
    applied = ai.apply_palette(PHOTO, palette, output="raw")
    assert all(r.data == applied.data for r in _call_in_threads(lambda: ai.apply_palette(PHOTO, palette, output="raw")))
