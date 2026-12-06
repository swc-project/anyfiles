import errno
import io
import math
import random
import sys
from pathlib import Path
from typing import Callable

import pytest

import anyformat_image
from anyformat_image import (
    DecodeOptions,
    PngDecodeOptions,
    PngEncodeOptions,
    RawImage,
    Rect,
    alpha_bounds,
    compare_images,
    crop,
    decode,
    encode,
    read_image_info,
    resize,
)

SAMPLE = b"\x89PNG\r\n\x1a\n"
PNGSUITE = Path(__file__).resolve().parents[4] / "crates/anyformat_image/tests/fixtures/pngsuite"


def solid(width: int, height: int, color: tuple[int, int, int, int]) -> RawImage:
    return RawImage(width, height, bytes(color) * (width * height))


def checkered(width: int, height: int) -> RawImage:
    data = bytearray()
    for y in range(height):
        for x in range(width):
            data += bytes((20, 40, 60, 128) if (x + y) % 2 else (255, 255, 255, 255))
    return RawImage(width, height, data)


def test_detects_png_header() -> None:
    result = anyformat_image.detect(SAMPLE)
    assert result is not None
    assert result.format == "png"
    assert result.mime_type == "image/png"


def test_results_compare_by_value() -> None:
    assert anyformat_image.detect(SAMPLE) == anyformat_image.detect(SAMPLE)
    assert "format='png'" in repr(anyformat_image.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyformat_image.detect(b"plain text") is None
    assert anyformat_image.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "png" in anyformat_image.supported_formats()


def test_reports_format_support() -> None:
    support = {entry.format: entry for entry in anyformat_image.FORMAT_SUPPORT}
    assert len(support) == len(anyformat_image.supported_formats())
    assert support["png"].decode and support["png"].encode and support["png"].read_info
    assert not support["jpeg"].decode
    assert anyformat_image.DEFAULT_MAX_PIXELS == 16384 * 16384


def test_encodes_and_decodes_png() -> None:
    image = checkered(7, 5)
    png = encode(image, PngEncodeOptions())
    assert isinstance(png, bytes)
    decoded = decode(png)
    assert isinstance(decoded, RawImage)
    assert (decoded.width, decoded.height, decoded.pixel_format) == (7, 5, "rgba8")
    assert decoded.data == image.data
    info = decoded.info
    assert isinstance(info, anyformat_image.PngInfo)
    assert isinstance(info, anyformat_image.ImageInfo)
    assert (info.format, info.mime_type, info.width, info.height) == ("png", "image/png", 7, 5)
    assert (info.bit_depth, info.color_type, info.interlaced, info.gamma) == (8, "rgba", False, None)
    assert (info.has_alpha, info.frame_count, info.orientation, info.has_icc_profile) == (
        True,
        1,
        1,
        False,
    )


def test_accepts_bytes_like_objects() -> None:
    image = checkered(2, 2)
    png = encode(image, PngEncodeOptions(color_type="auto"))
    for data in (png, bytearray(png), memoryview(png)):
        assert decode(data).data == image.data
    assert RawImage(2, 2, memoryview(bytearray(image.data))).data == image.data
    with pytest.raises(TypeError):
        decode("text")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        RawImage(1, 1, 4)  # type: ignore[arg-type]


def test_selects_png_color_types() -> None:
    gray = solid(3, 2, (9, 9, 9, 255))
    for image, color_type, expected in [
        (gray, "auto", "gray"),
        (checkered(4, 4), "auto", "indexed"),
        (gray, "rgb", "rgb"),
        (gray, "gray-alpha", "gray-alpha"),
    ]:
        options = PngEncodeOptions(color_type=color_type, compression="high", filter="paeth")
        png = encode(image, options)
        info = read_image_info(png)
        assert isinstance(info, anyformat_image.PngInfo)
        assert info.color_type == expected
        assert decode(png).data == image.data


def test_reports_errors() -> None:
    png = encode(checkered(8, 8), PngEncodeOptions())
    with pytest.raises(anyformat_image.ImageDecodeError) as decode_error:
        decode(png[:-20])
    assert decode_error.value.format == "png"
    with pytest.raises(anyformat_image.UnsupportedFormatError) as unsupported:
        decode(b"\xff\xd8\xff\xe0")
    assert unsupported.value.format == "jpeg"
    with pytest.raises(anyformat_image.UnsupportedFormatError):
        decode(png, formats=["jpeg"])
    with pytest.raises(anyformat_image.ImageLimitError):
        decode(png, max_pixels=63)
    with pytest.raises(ValueError):
        decode(png, orientation="sideways")  # type: ignore[arg-type]
    with pytest.raises(anyformat_image.InvalidImageError):
        RawImage(2, 2, bytes(15))
    with pytest.raises(anyformat_image.InvalidImageError):
        RawImage(0, 2, b"")
    with pytest.raises(ValueError):
        PngEncodeOptions(background=(0, 0, 256))
    with pytest.raises(TypeError):
        encode(checkered(1, 1), "png")  # type: ignore[arg-type]


def test_can_skip_the_crc_check() -> None:
    image = checkered(3, 3)
    png = bytearray(encode(image, PngEncodeOptions()))
    # The CRC of the IHDR chunk is at bytes 29 to 32.
    png[30] ^= 0xFF
    with pytest.raises(anyformat_image.ImageDecodeError):
        decode(png)
    assert decode(png, png=PngDecodeOptions(check_crc=False)).data == image.data


def test_compares_raw_images() -> None:
    a = solid(6, 4, (255, 255, 255, 255))
    data = bytearray(a.data)
    data[60:64] = bytes((0, 0, 0, 255))
    b = RawImage(6, 4, data)

    result = compare_images(a, b, diff="raw", window_size=3)
    assert result.diff_pixels == 1
    assert result.antialiased_pixels == 0
    assert result.window_diff_pixels == 1
    bounds = result.diff_bounds
    assert bounds is not None
    assert (bounds.x, bounds.y, bounds.width, bounds.height) == (3, 2, 1, 1)
    assert result.diff_encoded is None
    assert result.diff_image is not None
    assert result.diff_image.data[60:64] == bytes((255, 0, 0, 255))

    same = compare_images(a, a)
    assert same.diff_pixels == 0
    assert same.window_diff_pixels is None
    assert same.diff_bounds is None
    assert same.diff_image is None


def test_compares_encoded_files() -> None:
    a = solid(5, 5, (0, 0, 0, 255))
    b = solid(5, 5, (255, 255, 255, 255))
    a_png = encode(a, PngEncodeOptions())
    result = compare_images(
        a_png, b, diff=PngEncodeOptions(), diff_color_alt=(0, 255, 0), include_aa=True
    )
    assert result.diff_pixels == 25
    assert result.diff_encoded is not None
    assert decode(result.diff_encoded).data[:4] == bytes((255, 0, 0, 255))

    reverse = compare_images(b, a_png, diff="raw", diff_color_alt=(0, 255, 0))
    assert reverse.diff_image is not None
    assert reverse.diff_image.data[:4] == bytes((0, 255, 0, 255))

    same = compare_images(a_png, bytearray(a_png), decode=DecodeOptions(formats=["png"]))
    assert (same.diff_pixels, same.width) == (0, 5)


def test_returns_the_decoded_inputs() -> None:
    a = solid(3, 2, (0, 0, 0, 255))
    b = solid(3, 2, (255, 255, 255, 255))
    a_png = encode(a, PngEncodeOptions())
    b_png = encode(b, PngEncodeOptions())

    result = compare_images(a_png, b_png, diff="raw", decoded=True)
    assert result.diff_pixels == 6
    assert result.diff_image is not None
    for decoded, expected in ((result.decoded_a, a), (result.decoded_b, b)):
        assert decoded is not None
        assert (decoded.width, decoded.height, decoded.pixel_format) == (3, 2, "rgba8")
        assert isinstance(decoded.data, bytes)
        assert decoded.data == expected.data

    # A raw input is not copied into the result.
    mixed = compare_images(a, b_png, decoded=True)
    assert mixed.decoded_a is None
    assert mixed.decoded_b is not None
    assert mixed.decoded_b.data == b.data

    # Byte-identical files are decoded when `decoded` is True.
    same = compare_images(a_png, bytes(a_png), decoded=True)
    assert same.diff_pixels == 0
    assert same.decoded_a is not None and same.decoded_a.data == a.data
    assert same.decoded_b is not None and same.decoded_b.data == a.data

    without = compare_images(a_png, b_png, decoded=None)
    assert (without.decoded_a, without.decoded_b) == (None, None)


def test_reports_a_size_mismatch() -> None:
    with pytest.raises(anyformat_image.ImageSizeMismatchError) as error:
        compare_images(solid(2, 3, (0, 0, 0, 255)), solid(3, 2, (0, 0, 0, 255)))
    assert error.value.expected == (2, 3)
    assert error.value.actual == (3, 2)


@pytest.mark.parametrize(
    "options",
    [
        {"threshold": 1.5},
        {"algorithm": "pixelmatch9"},
        {"diff_color": (1, 2, 300)},
        {"diff": "png"},
        {"ignore_mask": bytes(3)},
        {"window_size": 0},
    ],
)
def test_validates_compare_options(options: dict) -> None:
    image = solid(2, 2, (0, 0, 0, 255))
    with pytest.raises(ValueError):
        compare_images(image, image, **options)


def test_decodes_pngsuite() -> None:
    count = 0
    for path in sorted(PNGSUITE.glob("*.png")):
        if path.name.startswith("x"):
            with pytest.raises(ValueError):
                decode(path.read_bytes())
            continue
        decoded = decode(path.read_bytes())
        assert len(decoded.data) == decoded.width * decoded.height * 4
        count += 1
    assert count == 162


@pytest.mark.parametrize("max_pixels", [0, -1, 2**70])
def test_reports_a_bad_max_pixels_as_value_error(max_pixels: int) -> None:
    png = encode(solid(2, 2, (0, 0, 0, 255)), PngEncodeOptions())
    with pytest.raises(ValueError, match="max_pixels"):
        decode(png, max_pixels=max_pixels)


def test_accepts_colors_as_sequences() -> None:
    image = solid(2, 2, (0, 0, 0, 128))
    png = encode(image, anyformat_image.EncodeOptions(color_type="rgb", background=[255, 0, 0]))
    assert decode(png).data[:4] == bytes((127, 0, 0, 255))
    other = solid(2, 2, (255, 255, 255, 255))
    result = compare_images(image, other, diff="raw", diff_color=[1, 2, 3], diff_color_alt=[1, 2, 3])
    assert result.diff_image is not None
    assert result.diff_image.data[:4] == bytes((1, 2, 3, 255))
    with pytest.raises(TypeError, match="aa_color"):
        compare_images(image, image, aa_color="red")
    with pytest.raises(ValueError, match="window_size"):
        compare_images(image, image, window_size=2**40)


def test_checks_the_header_of_identical_encoded_inputs() -> None:
    png = encode(solid(4, 4, (0, 0, 0, 255)), PngEncodeOptions())
    with pytest.raises(anyformat_image.ImageLimitError):
        compare_images(png, bytes(png), decode=DecodeOptions(max_pixels=8))


def test_detects_bytes_like_objects() -> None:
    for data in (bytearray(SAMPLE), memoryview(SAMPLE)):
        result = anyformat_image.detect(data)
        assert result is not None and result.format == "png"


def test_exports_the_image_format_type() -> None:
    from typing import get_args

    assert set(get_args(anyformat_image.ImageFormat)) == set(anyformat_image.supported_formats())


def test_names_the_input_of_a_comparison_that_failed() -> None:
    png = encode(solid(2, 2, (0, 0, 0, 255)), PngEncodeOptions())
    with pytest.raises(anyformat_image.ImageDecodeError) as error:
        compare_images(png, png[:-20])
    assert (error.value.input, error.value.format) == ("b", "png")
    with pytest.raises(anyformat_image.UnsupportedFormatError) as unsupported:
        compare_images(b"<html>", png)
    assert unsupported.value.input == "a"
    created = anyformat_image.ImageDecodeError("made in a test")
    assert (created.format, created.input) == (None, None)


def test_shows_the_default_values_in_the_signatures() -> None:
    import inspect

    decode_signature = inspect.signature(decode)
    assert decode_signature.parameters["max_pixels"].default == 268435456
    assert decode_signature.parameters["orientation"].default == "apply"
    compare_signature = inspect.signature(compare_images)
    assert compare_signature.parameters["aa_color"].default == (255, 255, 0)


def test_reports_clear_argument_errors() -> None:
    png = encode(solid(2, 2, (0, 0, 0, 255)), PngEncodeOptions())
    with pytest.raises(TypeError, match="formats must be a sequence"):
        decode(png, formats="png")  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="max_pixels must be an integer, not bool"):
        decode(png, max_pixels=True)
    with pytest.raises(ValueError, match="compression must be 'none', 'fastest'"):
        PngEncodeOptions(compression="max")  # type: ignore[arg-type]
    with pytest.raises(anyformat_image.InvalidImageError, match="^invalid image: ") as error:
        RawImage(0, 1, b"")
    assert (error.value.format, error.value.input) == (None, None)


def test_reads_back_decode_options() -> None:
    options = DecodeOptions(formats=["png"], max_pixels=5, png=PngDecodeOptions(check_crc=False))
    assert (options.formats, options.max_pixels, options.orientation) == (["png"], 5, "apply")
    assert options.png.check_crc is False
    assert repr(options) == (
        "DecodeOptions(formats=['png'], max_pixels=5, orientation='apply', "
        "pixel_format='rgba8', png=PngDecodeOptions(check_crc=False))"
    )
    assert repr(PngEncodeOptions(filter="up")) == (
        "PngEncodeOptions(color_type='rgba', compression='balanced', filter='up', background=None)"
    )


def test_uses_the_default_for_none() -> None:
    image = solid(2, 2, (0, 0, 0, 255))
    result = compare_images(
        image,
        image,
        algorithm=None,
        threshold=None,
        include_aa=None,
        alpha=None,
        diff_mask=None,
        checkerboard=None,
        diff="raw",
    )
    assert result.diff_pixels == 0
    png = encode(image, PngEncodeOptions(color_type=None, compression=None))
    assert decode(png, orientation=None, pixel_format=None, png=PngDecodeOptions(check_crc=None)).width == 2
    assert RawImage(2, 2, bytes(16), pixel_format=None).pixel_format == "rgba8"


def test_reports_huge_numbers_without_overflow_error() -> None:
    with pytest.raises(anyformat_image.InvalidImageError):
        RawImage(2**63, 1, b"")
    image = solid(1, 1, (0, 0, 0, 255))
    with pytest.raises(ValueError, match="threshold must be from 0 to 1"):
        compare_images(image, image, threshold=2**1100)


def test_rects_are_hashable() -> None:
    a = solid(2, 2, (0, 0, 0, 255))
    b = solid(2, 2, (255, 255, 255, 255))
    bounds = compare_images(a, b).diff_bounds
    assert bounds is not None
    assert {bounds} == {compare_images(a, b).diff_bounds}


def noise(rng: random.Random, width: int, height: int) -> RawImage:
    return RawImage(width, height, bytes(rng.randrange(256) for _ in range(width * height * 4)))


def reference_resize(image: RawImage, width: int, height: int) -> bytes:
    """The box filter of issue #17, with the floating-point boundaries of JavaScript."""
    source, sw, sh = image.data, image.width, image.height
    x_ratio, y_ratio = sw / width, sh / height
    target = bytearray(width * height * 4)
    for ty in range(height):
        y0 = math.floor(ty * y_ratio)
        y1 = min(sh, max(y0 + 1, math.floor((ty + 1) * y_ratio)))
        for tx in range(width):
            x0 = math.floor(tx * x_ratio)
            x1 = min(sw, max(x0 + 1, math.floor((tx + 1) * x_ratio)))
            sums = [0, 0, 0, 0]
            for y in range(y0, y1):
                for x in range(x0, x1):
                    for c in range(4):
                        sums[c] += source[(y * sw + x) * 4 + c]
            count = (y1 - y0) * (x1 - x0)
            for c in range(4):
                # Math.round: half up.
                target[(ty * width + tx) * 4 + c] = (2 * sums[c] + count) // (2 * count)
    return bytes(target)


def reference_alpha_bounds(image: RawImage, min_alpha: int = 255) -> Rect | None:
    found = [
        (x, y)
        for y in range(image.height)
        for x in range(image.width)
        if image.data[(y * image.width + x) * 4 + 3] >= min_alpha
    ]
    if not found:
        return None
    xs, ys = [x for x, _ in found], [y for _, y in found]
    return Rect(min(xs), min(ys), max(xs) - min(xs) + 1, max(ys) - min(ys) + 1)


def test_resizes_with_the_box_filter_as_the_reference_does() -> None:
    rng = random.Random(17)
    sizes = [((8, 6), (4, 3)), ((17, 13), (5, 4)), ((9, 9), (9, 9)), ((3, 2), (8, 7)), ((16, 3), (6, 9))]
    sizes += [
        ((rng.randrange(1, 30), rng.randrange(1, 30)), (rng.randrange(1, 30), rng.randrange(1, 30)))
        for _ in range(30)
    ]
    for (sw, sh), (tw, th) in sizes:
        image = noise(rng, sw, sh)
        result = resize(image, width=tw, height=th, filter="box")
        assert isinstance(result, RawImage)
        assert (result.width, result.height, result.pixel_format) == (tw, th, "rgba8")
        assert result.data == reference_resize(image, tw, th), f"{sw}x{sh} -> {tw}x{th}"


def test_resizes_an_encoded_file_to_an_encoded_file() -> None:
    image = noise(random.Random(3), 40, 30)
    png = encode(image, PngEncodeOptions())
    output = resize(png, width=20, output=PngEncodeOptions(compression="fastest"))
    assert isinstance(output, bytes)
    decoded = decode(output)
    assert (decoded.width, decoded.height) == (20, 15)
    assert decoded.data == reference_resize(image, 20, 15)
    raw = resize(png, width=20, height=15, output="raw", decode=DecodeOptions(formats=["png"]))
    assert raw.data == decoded.data


def test_resize_copies_an_image_of_the_requested_size() -> None:
    image = noise(random.Random(4), 6, 5)
    for resize_filter in ("box", "nearest"):
        assert resize(image, width=6, height=5, filter=resize_filter).data == image.data


def test_resize_keeps_the_aspect_ratio() -> None:
    image = solid(2880, 1800, (1, 2, 3, 4))

    def size(**options: object) -> tuple[int, int]:
        result = resize(image, filter="nearest", **options)  # type: ignore[call-overload]
        return (result.width, result.height)

    assert size(width=768) == (768, 480)
    assert size(height=480) == (768, 480)
    assert size(width=768, height=768, fit="inside") == (768, 480)
    assert size(width=768, height=768, fit="outside") == (1229, 768)
    assert size(width=100, height=100) == (100, 100)


def test_resizes_with_the_nearest_filter() -> None:
    image = RawImage(4, 1, bytes(range(16)))
    assert resize(image, width=2, height=1, filter="nearest").data == bytes([4, 5, 6, 7, 12, 13, 14, 15])


def test_validates_resize_options() -> None:
    image = solid(4, 4, (0, 0, 0, 255))
    for options in (
        {},
        {"width": 0},
        {"width": 2**31},
        {"width": 2**100},
        {"width": 2, "filter": "lanczos"},
        {"width": 2, "fit": "cover"},
        {"width": 2, "output": "png"},
    ):
        with pytest.raises(ValueError):
            resize(image, **options)  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        resize(image, width=1.5)  # type: ignore[call-overload]
    with pytest.raises(TypeError):
        resize(image, width=True)  # type: ignore[call-overload]
    with pytest.raises(anyformat_image.UnsupportedFormatError) as error:
        resize(b"plain text", width=2)
    assert error.value.input is None


def test_crops_an_image() -> None:
    image = noise(random.Random(5), 7, 6)
    rect = Rect(2, 1, 4, 3)
    expected = b"".join(image.data[((y + 1) * 7 + 2) * 4 : ((y + 1) * 7 + 6) * 4] for y in range(3))
    result = crop(image, rect)
    assert (result.width, result.height) == (4, 3)
    assert result.data == expected
    png = encode(image, PngEncodeOptions())
    assert decode(crop(png, rect, output=PngEncodeOptions())).data == expected
    for bad in (Rect(4, 1, 4, 3), Rect(2, 1, 0, 3), Rect(2, 4, 4, 3)):
        with pytest.raises(ValueError, match="is not inside"):
            crop(image, bad)
    with pytest.raises(ValueError):
        Rect(-1, 0, 1, 1)
    with pytest.raises(TypeError):
        crop(image, (2, 1, 4, 3))  # type: ignore[arg-type]
    assert Rect(1, 2, 3, 4) == Rect(1, 2, 3, 4)
    assert repr(Rect(1, 2, 3, 4)) == "Rect(x=1, y=2, width=3, height=4)"


def test_finds_the_bounds_of_pixels_with_a_minimum_alpha_as_the_reference_does() -> None:
    rng = random.Random(18)
    for _ in range(100):
        width, height = rng.randrange(1, 12), rng.randrange(1, 12)
        data = bytearray(noise(rng, width, height).data)
        density = rng.randrange(64)
        for p in range(3, len(data), 4):
            if rng.randrange(64) >= density:
                data[p] = rng.randrange(200)
        image = RawImage(width, height, data)
        for min_alpha in (0, 1, 128, 200, 255):
            assert alpha_bounds(image, min_alpha=min_alpha) == reference_alpha_bounds(image, min_alpha)
        assert alpha_bounds(image) == reference_alpha_bounds(image)


def test_finds_the_bounds_of_transparent_and_opaque_images() -> None:
    transparent = solid(5, 4, (10, 20, 30, 254))
    assert alpha_bounds(transparent) is None
    assert alpha_bounds(transparent, min_alpha=254) == Rect(0, 0, 5, 4)
    assert alpha_bounds(solid(5, 4, (10, 20, 30, 255))) == Rect(0, 0, 5, 4)

    # A window with a shadow, as an encoded file, then a crop to its bounds.
    data = bytearray(bytes((0, 0, 0, 60)) * (9 * 8))
    for y in range(2, 6):
        for x in range(3, 8):
            data[(y * 9 + x) * 4 : (y * 9 + x + 1) * 4] = bytes((200, 100, 50, 255))
    png = encode(RawImage(9, 8, data), PngEncodeOptions())
    bounds = alpha_bounds(png)
    assert bounds == Rect(3, 2, 5, 4)
    assert crop(png, bounds).data == bytes((200, 100, 50, 255)) * 20

    with pytest.raises(ValueError, match="min_alpha must be an integer from 0 to 255"):
        alpha_bounds(transparent, min_alpha=256)
    with pytest.raises(anyformat_image.UnsupportedFormatError):
        alpha_bounds(b"plain text")


MODULE = anyformat_image

_AVIF = b"\0\0\0\x60ftypmif1\0\0\0\0" + b"mif1" * 19 + b"avif"

# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
    b"\xff\xd8\xff\xe0\0\x10JFIF\0",
    b"GIF89a\x01\0\x01\0",
    b"RIFF\x1a\0\0\0WEBPVP8L",
    b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf",
    b"\0\0\0\x18ftypmif1\0\0\0\0mif1heic",
    b"\xff\x0a\xfa\x7f",
    b"II*\0\x08\0\0\0",
    b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
    b"\0\0\x01\0\x01\0\x10\x10",
    b"qoif\0\0\0\x01\0\0\0\x01\x04\0",
    _AVIF,
    b"plain text",
]


def test_detect_prefix_len_reads_a_whole_ftyp_box() -> None:
    assert MODULE.detect_prefix_len(_AVIF) == 96
    assert MODULE.detect(_AVIF[:64]) is None
    assert MODULE.detect_prefix_len(bytearray(_AVIF)) == 96


def _fields(value: object) -> object:
    """Returns the public attributes of an object of this package as a dict."""
    if type(value).__module__ != "anyformat_image":
        return value
    names = [name for name in dir(value) if not name.startswith("_")]
    return {name: _fields(getattr(value, name)) for name in names if not callable(getattr(value, name))}


def _outcome(fn: "Callable[[], object]") -> object:
    """Returns the fields of the result of `fn`, or the type and message of its
    exception.
    """
    try:
        return _fields(fn())
    except Exception as error:  # noqa: BLE001
        return (type(error), str(error))


def test_read_image_info_file_gives_the_result_of_read_image_info() -> None:
    paths = sorted(PNGSUITE.glob("*.png"))
    assert len(paths) > 100
    for path in paths:
        data = path.read_bytes()
        expected = _outcome(lambda: MODULE.read_image_info(data))
        assert _outcome(lambda: MODULE.read_image_info_file(path)) == expected, path.name


def test_read_image_info_file_checks_the_options(tmp_path: Path) -> None:
    png = PNGSUITE / "basn0g01.png"
    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.read_image_info_file(png, formats=["jpeg"])
    with pytest.raises(FileNotFoundError):
        MODULE.read_image_info_file(tmp_path / "missing.png")


def test_decode_file_gives_the_result_of_decode() -> None:
    paths = sorted(PNGSUITE.glob("*.png"))
    assert len(paths) > 100
    for path in paths:
        data = path.read_bytes()
        expected = _outcome(lambda: MODULE.decode(data))
        assert _outcome(lambda: MODULE.decode_file(path)) == expected, path.name
        assert _outcome(lambda: MODULE.decode_file(str(path))) == expected, path.name


def test_decode_file_checks_the_options(tmp_path: Path) -> None:
    png = PNGSUITE / "basn0g01.png"
    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.decode_file(png, formats=["jpeg"])
    with pytest.raises(MODULE.ImageLimitError):
        MODULE.decode_file(png, max_pixels=1)
    with pytest.raises(FileNotFoundError) as info:
        MODULE.decode_file(tmp_path / "missing.png")
    assert info.value.filename == tmp_path / "missing.png"
    with pytest.raises(TypeError):
        MODULE.decode_file(42)  # type: ignore[arg-type]


def test_detect_stream_reads_a_png_fixture() -> None:
    with (PNGSUITE / "basn0g01.png").open("rb") as f:
        f.seek(0)
        result = MODULE.detect_stream(f)
        assert result is not None
        assert result.format == "png"
        assert f.tell() == 0


class _CountingReader(io.BytesIO):
    """A binary file object that counts the bytes that `read` returns."""

    def __init__(self, data: bytes) -> None:
        super().__init__(data)
        self.bytes_read = 0

    def read(self, size: "int | None" = -1) -> bytes:
        chunk = super().read(size)
        self.bytes_read += len(chunk)
        return chunk


class _ByteReader(io.BytesIO):
    """A binary file object whose `read` returns one byte at a time."""

    def read(self, size: "int | None" = -1) -> bytes:
        return super().read(1)


class _Unseekable(io.RawIOBase):
    def readable(self) -> bool:
        return True

    def seekable(self) -> bool:
        return False


def test_detect_file_gives_the_result_of_detect(tmp_path: Path) -> None:
    for index, data in enumerate(SAMPLES):
        path = tmp_path / f"sample-{index}"
        path.write_bytes(data)
        expected = MODULE.detect(data)
        assert MODULE.detect_file(path) == expected, index
        assert MODULE.detect_file(str(path)) == expected, index


def test_detect_file_reports_a_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing"
    with pytest.raises(FileNotFoundError) as info:
        MODULE.detect_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_detect_file_reports_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        MODULE.detect_file(tmp_path)


def test_detect_file_rejects_a_path_of_a_wrong_type() -> None:
    with pytest.raises(TypeError):
        MODULE.detect_file(42)  # type: ignore[arg-type]


def test_detect_stream_gives_the_result_of_detect() -> None:
    for index, data in enumerate(SAMPLES):
        for f in (io.BytesIO(b"junk" + data), _ByteReader(b"junk" + data)):
            f.seek(4)
            assert MODULE.detect_stream(f) == MODULE.detect(data), index
            assert f.tell() == 4


def test_detect_stream_reads_only_the_prefix() -> None:
    for data in SAMPLES:
        f = _CountingReader(data + bytes(100_000))
        MODULE.detect_stream(f)
        assert f.bytes_read == MODULE.detect_prefix_len(f.getvalue())
        assert f.tell() == 0


def test_detect_stream_reads_a_real_file(tmp_path: Path) -> None:
    path = tmp_path / "sample"
    path.write_bytes(SAMPLES[0])
    with path.open("rb") as f:
        f.seek(0)
        assert MODULE.detect_stream(f) == MODULE.detect(SAMPLES[0])
        assert f.tell() == 0


def test_detect_stream_requires_a_seekable_file() -> None:
    with pytest.raises(io.UnsupportedOperation):
        MODULE.detect_stream(_Unseekable())


def test_detect_stream_rejects_a_text_file() -> None:
    f = io.StringIO("text")
    with pytest.raises(TypeError):
        MODULE.detect_stream(f)  # type: ignore[arg-type]
    assert f.tell() == 0


def test_detect_prefix_len_gives_the_bytes_that_detect_needs() -> None:
    for data in SAMPLES:
        assert MODULE.detect_prefix_len(data) >= 1
    assert MODULE.detect_prefix_len(b"") >= 1
