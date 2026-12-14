import errno
import io
import math
import random
import sys
import sysconfig
import threading
import tracemalloc
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_image
from anyfiles_image import (
    DecodeOptions,
    HashSpec,
    ImageHash,
    JpegEncodeOptions,
    PngDecodeOptions,
    PngEncodeOptions,
    RawImage,
    Rect,
    alpha_bounds,
    compare_images,
    crop,
    decode,
    encode,
    hash_distance,
    hash_image,
    read_image_info,
    resize,
    ssim,
)

# The dev group installs scikit-image only on the Python versions that have
# its wheels (see pyproject.toml). On these versions, a missing reference is
# an error, not a reason to skip the tests.
if (3, 11) <= sys.version_info[:2] < (3, 15):
    import numpy as np
    from skimage.metrics import structural_similarity
else:
    np = None  # type: ignore[assignment]
    structural_similarity = None  # type: ignore[assignment]

SAMPLE = b"\x89PNG\r\n\x1a\n"
PNGSUITE = Path(__file__).resolve().parents[4] / "crates/anyfiles_image/tests/fixtures/pngsuite"
IMAGEHASH = Path(__file__).resolve().parents[4] / "crates/anyfiles_image/tests/fixtures/imagehash"


def solid(width: int, height: int, color: tuple[int, int, int, int]) -> RawImage:
    return RawImage(width, height, bytes(color) * (width * height))


def checkered(width: int, height: int) -> RawImage:
    data = bytearray()
    for y in range(height):
        for x in range(width):
            data += bytes((20, 40, 60, 128) if (x + y) % 2 else (255, 255, 255, 255))
    return RawImage(width, height, data)


def test_detects_png_header() -> None:
    result = anyfiles_image.detect(SAMPLE)
    assert result is not None
    assert result.format == "png"
    assert result.mime_type == "image/png"


def test_results_compare_by_value() -> None:
    assert anyfiles_image.detect(SAMPLE) == anyfiles_image.detect(SAMPLE)
    assert "format='png'" in repr(anyfiles_image.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_image.detect(b"plain text") is None
    assert anyfiles_image.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "png" in anyfiles_image.supported_formats()


def test_reports_format_support() -> None:
    support = {entry.format: entry for entry in anyfiles_image.FORMAT_SUPPORT}
    assert len(support) == len(anyfiles_image.supported_formats())
    assert support["png"].decode and support["png"].encode and support["png"].read_info
    assert not support["gif"].decode
    assert anyfiles_image.DEFAULT_MAX_PIXELS == 16384 * 16384


def test_encodes_and_decodes_png() -> None:
    image = checkered(7, 5)
    png = encode(image, PngEncodeOptions())
    assert isinstance(png, bytes)
    decoded = decode(png)
    assert isinstance(decoded, RawImage)
    assert (decoded.width, decoded.height, decoded.pixel_format) == (7, 5, "rgba8")
    assert decoded.data == image.data
    info = decoded.info
    assert isinstance(info, anyfiles_image.PngInfo)
    assert isinstance(info, anyfiles_image.ImageInfo)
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
        assert isinstance(info, anyfiles_image.PngInfo)
        assert info.color_type == expected
        assert decode(png).data == image.data


def test_reports_errors() -> None:
    png = encode(checkered(8, 8), PngEncodeOptions())
    with pytest.raises(anyfiles_image.ImageDecodeError) as decode_error:
        decode(png[:-20])
    assert decode_error.value.format == "png"
    with pytest.raises(anyfiles_image.UnsupportedFormatError) as unsupported:
        decode(b"GIF89a\x01\x00\x01\x00")
    assert unsupported.value.format == "gif"
    with pytest.raises(anyfiles_image.UnsupportedFormatError):
        decode(png, formats=["jpeg"])
    with pytest.raises(anyfiles_image.ImageLimitError):
        decode(png, max_pixels=63)
    with pytest.raises(ValueError):
        decode(png, orientation="sideways")  # type: ignore[arg-type]
    with pytest.raises(anyfiles_image.InvalidImageError):
        RawImage(2, 2, bytes(15))
    with pytest.raises(anyfiles_image.InvalidImageError):
        RawImage(0, 2, b"")
    with pytest.raises(ValueError):
        PngEncodeOptions(background=(0, 0, 256))
    with pytest.raises(TypeError):
        encode(checkered(1, 1), "png")  # type: ignore[arg-type]


def test_encodes_and_decodes_jpeg() -> None:
    image = solid(19, 7, (200, 100, 50, 255))
    jpeg = encode(image, JpegEncodeOptions(quality=95))
    assert anyfiles_image.detect(jpeg).format == "jpeg"  # type: ignore[union-attr]
    decoded = decode(jpeg)
    assert (decoded.width, decoded.height) == (19, 7)
    for index, value in enumerate(decoded.data):
        assert abs(value - image.data[index]) <= 3
    info = read_image_info(jpeg)
    assert isinstance(info, anyfiles_image.JpegInfo)
    assert info.format == "jpeg"
    assert info.mime_type == "image/jpeg"
    assert not info.has_alpha
    assert not info.progressive
    assert info.color_space == "ycbcr"
    assert "color_space='ycbcr'" in repr(info)


def test_applies_the_jpeg_encode_options() -> None:
    image = checkered(16, 16)
    options = JpegEncodeOptions(progressive=True, chroma_subsampling="4:4:4")
    assert options.format == "jpeg"
    assert options.quality == 80
    assert options.progressive
    assert options.chroma_subsampling == "4:4:4"
    assert options.color_type == "rgb"
    assert options.background is None
    info = read_image_info(encode(image, options))
    assert isinstance(info, anyfiles_image.JpegInfo)
    assert info.progressive
    gray = read_image_info(encode(image, JpegEncodeOptions(color_type="gray", background=(0, 0, 0))))
    assert isinstance(gray, anyfiles_image.JpegInfo)
    assert gray.color_space == "gray"
    low = encode(image, JpegEncodeOptions(quality=1))
    high = encode(image, JpegEncodeOptions(quality=100))
    assert len(low) < len(high)
    assert repr(JpegEncodeOptions()) == (
        "JpegEncodeOptions(quality=80, progressive=False, chroma_subsampling='4:2:0', "
        "color_type='rgb', background=None)"
    )


def test_rejects_invalid_jpeg_encode_options() -> None:
    for quality in (0, 101, -1, 2**70):
        with pytest.raises(ValueError):
            JpegEncodeOptions(quality=quality)
    with pytest.raises(TypeError):
        JpegEncodeOptions(quality=1.5)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        JpegEncodeOptions(quality=True)
    with pytest.raises(ValueError):
        JpegEncodeOptions(chroma_subsampling="4:1:1")  # type: ignore[arg-type]
    with pytest.raises(ValueError):
        JpegEncodeOptions(color_type="rgba")  # type: ignore[arg-type]


def test_can_skip_the_crc_check() -> None:
    image = checkered(3, 3)
    png = bytearray(encode(image, PngEncodeOptions()))
    # The CRC of the IHDR chunk is at bytes 29 to 32.
    png[30] ^= 0xFF
    with pytest.raises(anyfiles_image.ImageDecodeError):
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


def test_returns_a_raw_diff_image() -> None:
    a = solid(4, 3, (255, 255, 255, 255))
    data = bytearray(a.data)
    data[20:24] = bytes((0, 0, 0, 255))
    b = RawImage(4, 3, data)

    result = compare_images(a, encode(b, PngEncodeOptions()), diff="raw", diff_mask=True)
    diff = result.diff_image
    assert diff is not None
    assert (diff.width, diff.height, diff.pixel_format) == (4, 3, "rgba8")
    assert isinstance(diff.data, bytes)
    # With `diff_mask`, the pixels that are the same stay transparent black.
    expected = bytearray(4 * 3 * 4)
    expected[20:24] = bytes((255, 0, 0, 255))
    assert diff.data == expected

    with pytest.raises(anyfiles_image.ImageSizeMismatchError) as mismatch:
        compare_images(solid(2, 3, (0, 0, 0, 255)), solid(3, 2, (0, 0, 0, 255)), diff="raw")
    assert (mismatch.value.expected, mismatch.value.actual) == ((2, 3), (3, 2))
    png = encode(a, PngEncodeOptions())
    with pytest.raises(anyfiles_image.ImageDecodeError) as error:
        compare_images(png, png[:-20], diff="raw")
    assert error.value.input == "b"


def test_reports_a_size_mismatch() -> None:
    with pytest.raises(anyfiles_image.ImageSizeMismatchError) as error:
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
    png = encode(image, PngEncodeOptions(color_type="rgb", background=[255, 0, 0]))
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
    with pytest.raises(anyfiles_image.ImageLimitError):
        compare_images(png, bytes(png), decode=DecodeOptions(max_pixels=8))


def test_detects_bytes_like_objects() -> None:
    for data in (bytearray(SAMPLE), memoryview(SAMPLE)):
        result = anyfiles_image.detect(data)
        assert result is not None and result.format == "png"


def test_exports_the_image_format_type() -> None:
    from typing import get_args

    assert set(get_args(anyfiles_image.ImageFormat)) == set(anyfiles_image.supported_formats())


def test_names_the_input_of_a_comparison_that_failed() -> None:
    png = encode(solid(2, 2, (0, 0, 0, 255)), PngEncodeOptions())
    with pytest.raises(anyfiles_image.ImageDecodeError) as error:
        compare_images(png, png[:-20])
    assert (error.value.input, error.value.format) == ("b", "png")
    with pytest.raises(anyfiles_image.UnsupportedFormatError) as unsupported:
        compare_images(b"<html>", png)
    assert unsupported.value.input == "a"
    created = anyfiles_image.ImageDecodeError("made in a test")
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
    with pytest.raises(anyfiles_image.InvalidImageError, match="^invalid image: ") as error:
        RawImage(0, 1, b"")
    assert (error.value.format, error.value.input) == (None, None)


def test_reads_back_decode_options() -> None:
    options = DecodeOptions(formats=["png"], max_pixels=5, png=PngDecodeOptions(check_crc=False))
    # An orientation that is not set is None: "apply", or "ignore" with a
    # preset of a palette function.
    assert (options.formats, options.max_pixels, options.orientation) == (["png"], 5, None)
    assert DecodeOptions(orientation="apply").orientation == "apply"
    assert options.png.check_crc is False
    assert repr(options) == (
        "DecodeOptions(formats=['png'], max_pixels=5, orientation=None, "
        "pixel_format='rgba8', png=PngDecodeOptions(check_crc=False))"
    )
    assert repr(PngEncodeOptions(filter="up")) == (
        "PngEncodeOptions(color_type=None, compression='balanced', filter='up', background=None)"
    )
    assert PngEncodeOptions().color_type is None
    assert PngEncodeOptions(color_type="indexed").color_type == "indexed"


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
    with pytest.raises(anyfiles_image.InvalidImageError):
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
    with pytest.raises(anyfiles_image.UnsupportedFormatError) as error:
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
    with pytest.raises(anyfiles_image.UnsupportedFormatError):
        alpha_bounds(b"plain text")


MODULE = anyfiles_image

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
    if type(value).__module__ != "anyfiles_image":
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


def _peak_allocation(call: "Callable[[], object]") -> int:
    """Returns the most memory that `call` holds at once, in bytes."""
    tracemalloc.start()
    try:
        tracemalloc.reset_peak()
        before = tracemalloc.get_traced_memory()[0]
        call()
        return tracemalloc.get_traced_memory()[1] - before
    finally:
        tracemalloc.stop()


def _chunk(kind: bytes, body: bytes) -> bytes:
    crc = zlib.crc32(kind + body)
    return len(body).to_bytes(4, "big") + kind + body + crc.to_bytes(4, "big")


def _large_png(width: int, height: int) -> bytes:
    """An RGBA PNG with stored (level 0) rows, so the `IDAT` chunk is large."""
    header = width.to_bytes(4, "big") + height.to_bytes(4, "big") + bytes([8, 6, 0, 0, 0])
    rows = (b"\0" + bytes(4 * width)) * height
    return (
        b"\x89PNG\r\n\x1a\n"
        + _chunk(b"IHDR", header)
        + _chunk(b"IDAT", zlib.compress(rows, 0))
        + _chunk(b"IEND", b"")
    )


def _layouts(data: bytes) -> "list[object]":
    """The buffers that hold the logical bytes of `data`, other than `bytes`."""
    padded = bytearray(b"skip" + data + b"tail")
    strided = bytearray(2 * len(data))
    strided[::2] = data
    return [
        bytearray(data),
        memoryview(data),
        memoryview(padded)[4 : 4 + len(data)],
        memoryview(strided)[::2],
    ]


def test_detection_copies_only_the_prefix_of_large_buffers() -> None:
    data = _large_png(2048, 1024)
    assert len(data) > 8 << 20
    expected = MODULE.detect(data)
    assert expected is not None and expected.format == "png"
    prefix_len = MODULE.detect_prefix_len(data)
    for buffer in _layouts(data):
        assert MODULE.detect(buffer) == expected
        assert MODULE.detect_prefix_len(buffer) == prefix_len
        assert _peak_allocation(lambda: MODULE.detect(buffer)) < 1 << 20
        assert _peak_allocation(lambda: MODULE.detect_prefix_len(buffer)) < 1 << 20


def test_detection_of_buffers_gives_the_result_of_bytes() -> None:
    long_ftyp = b"\0\0\x13\x88ftypavif" + bytes(5000)
    for data in (b"", SAMPLE, _AVIF, long_ftyp, bytes(1 << 16), b"\xff\xd8\xff\xe0"):
        for buffer in _layouts(data):
            assert MODULE.detect(buffer) == MODULE.detect(data)
            assert MODULE.detect_prefix_len(buffer) == MODULE.detect_prefix_len(data)
    assert MODULE.detect_prefix_len(long_ftyp) == 5000
    assert MODULE.detect_prefix_len(bytearray(long_ftyp)) == 5000
    for call in (MODULE.detect, MODULE.detect_prefix_len, MODULE.read_image_info):
        with pytest.raises(TypeError, match="bytes-like object, not str"):
            call("text")
        with pytest.raises(TypeError, match="bytes-like object, not int"):
            call(12)


def test_read_image_info_copies_only_the_ranges_it_needs() -> None:
    data = _large_png(2048, 1024)
    expected = _outcome(lambda: MODULE.read_image_info(data))
    assert (expected["width"], expected["height"]) == (2048, 1024)  # type: ignore[index]
    for buffer in _layouts(data):
        assert _outcome(lambda: MODULE.read_image_info(buffer)) == expected
        assert _peak_allocation(lambda: MODULE.read_image_info(buffer)) < 1 << 20


def test_read_image_info_of_buffers_gives_the_result_of_bytes(tmp_path: Path) -> None:
    jpeg = encode(solid(19, 7, (200, 100, 50, 255)), JpegEncodeOptions(quality=95))
    large = _large_png(64, 64)
    samples = [jpeg, large, large[:40], large[:100], b"", b"not an image"]
    samples += [path.read_bytes() for path in sorted(PNGSUITE.glob("*.png"))]
    for data in samples:
        expected = _outcome(lambda: MODULE.read_image_info(data))
        for buffer in _layouts(data):
            assert _outcome(lambda: MODULE.read_image_info(buffer)) == expected
            assert _outcome(lambda: MODULE.read_image_info(buffer, formats=["jpeg"])) == _outcome(
                lambda: MODULE.read_image_info(data, formats=["jpeg"])
            )
    path = tmp_path / "large.png"
    path.write_bytes(large)
    assert _outcome(lambda: MODULE.read_image_info_file(path)) == _outcome(lambda: MODULE.read_image_info(large))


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


requires_skimage = pytest.mark.skipif(
    structural_similarity is None, reason="scikit-image has no wheels for this Python version"
)


def skimage_ssim(a: object, b: object) -> float:
    """The SSIM of two luma arrays with the settings of `ssim`."""
    return float(
        structural_similarity(
            a,
            b,
            gaussian_weights=True,
            sigma=1.5,
            use_sample_covariance=False,
            data_range=255,
        )
    )


def luma(image: RawImage) -> object:
    """The luma of the pixels over white, as `ssim` calculates it."""
    pixels = np.frombuffer(image.data, dtype=np.uint8).reshape(image.height, image.width, 4)
    pixels = pixels.astype(np.int64)
    alpha = pixels[..., 3:]
    # 255 times each channel over white.
    over_white = pixels[..., :3] * alpha + 255 * (255 - alpha)
    luma = 299 * over_white[..., 0] + 587 * over_white[..., 1] + 114 * over_white[..., 2]
    return luma / 255000.0


def gray_image(pixels: object) -> RawImage:
    height, width = pixels.shape
    rgba = np.repeat(pixels.astype(np.uint8)[..., None], 4, axis=2)
    rgba[..., 3] = 255
    return RawImage(width, height, rgba.tobytes())


@requires_skimage
def test_ssim_of_random_gray_images_matches_scikit_image() -> None:
    rng = np.random.default_rng(50)
    for _ in range(30):
        height, width = rng.integers(11, 80, size=2)
        a = rng.integers(0, 256, size=(height, width), dtype=np.uint8)
        # A mix of the first image and noise, so that the values cover the
        # range of SSIM.
        weight = rng.random()
        noise = rng.integers(0, 256, size=(height, width))
        b = np.round(a * weight + noise * (1 - weight)).astype(np.uint8)
        result = ssim(gray_image(a), gray_image(b))
        assert result.ssim == pytest.approx(skimage_ssim(a, b), abs=1e-6)


@requires_skimage
def test_ssim_of_pngsuite_images_matches_scikit_image() -> None:
    pairs = [
        ("basn0g08", "basn2c08"),
        ("basn3p08", "basn6a08"),
        ("basn4a08", "basn6a16"),
        ("basn0g16", "basn2c16"),
        ("basn4a16", "basn0g04"),
        ("basi0g08", "basi2c08"),
        ("basi3p08", "basi6a08"),
        ("basi4a08", "basn3p04"),
        ("basn0g01", "basn0g02"),
        ("tbrn2c08", "tbwn3p08"),
    ]
    for name_a, name_b in pairs:
        a = (PNGSUITE / f"{name_a}.png").read_bytes()
        b = (PNGSUITE / f"{name_b}.png").read_bytes()
        expected = skimage_ssim(luma(decode(a)), luma(decode(b)))
        assert ssim(a, b).ssim == pytest.approx(expected, abs=1e-6), (name_a, name_b)


@requires_skimage
def test_ssim_of_an_image_with_gaussian_noise_matches_scikit_image() -> None:
    rng = np.random.default_rng(10)
    y, x = np.mgrid[0:96, 0:128]
    a = ((x * 2 + y) % 256).astype(np.uint8)
    b = np.clip(np.round(a + rng.normal(0, 10, size=a.shape)), 0, 255).astype(np.uint8)
    result = ssim(gray_image(a), gray_image(b))
    assert result.ssim == pytest.approx(skimage_ssim(a, b), abs=1e-6)
    assert 0 < result.ssim < 1


@requires_skimage
def test_ssim_map_matches_scikit_image() -> None:
    rng = np.random.default_rng(71)
    y, x = np.mgrid[0:24, 0:32]
    a = ((x * 7 + y * 3) % 256).astype(np.uint8)
    b = np.clip(np.round(a + rng.normal(0, 40, size=a.shape)), 0, 255).astype(np.uint8)
    result = ssim(gray_image(a), gray_image(b), map=True)
    assert result.map is not None
    _, full = structural_similarity(
        a,
        b,
        gaussian_weights=True,
        sigma=1.5,
        use_sample_covariance=False,
        data_range=255,
        full=True,
    )
    expected = np.round(np.clip(full, 0, 1) * 255).astype(np.uint8)
    pixels = np.frombuffer(result.map.data, dtype=np.uint8).reshape(24, 32, 4)
    # Every pixel, including the border that the mean does not include.
    assert np.array_equal(pixels[..., 0], expected)
    assert np.array_equal(pixels[..., 1], expected)
    assert np.array_equal(pixels[..., 2], expected)
    assert (pixels[..., 3] == 255).all()


def test_ssim_of_identical_images_is_1() -> None:
    data = (PNGSUITE / "basn6a08.png").read_bytes()
    result = ssim(data, data, map=True)
    assert result.ssim == 1
    assert result.map is not None
    assert (result.map.width, result.map.height) == (32, 32)
    assert result.map.pixel_format == "rgba8"
    assert set(result.map.data) == {255}
    assert repr(result) == "SsimResult(ssim=1.0)"


def test_ssim_makes_a_gray_map() -> None:
    a = decode((PNGSUITE / "basn0g08.png").read_bytes())
    b = decode((PNGSUITE / "basn2c08.png").read_bytes())
    assert ssim(a, b).map is None
    result = ssim(a, b, map=True)
    assert result.map is not None
    data = result.map.data
    for i in range(0, len(data), 4):
        assert data[i] == data[i + 1] == data[i + 2]
        assert data[i + 3] == 255
    assert set(data) != {255}


def test_ssim_composites_transparent_pixels_over_white() -> None:
    rng = random.Random(50)
    transparent = bytearray()
    white = bytearray()
    for i in range(20 * 20):
        color = bytes(rng.randrange(256) for _ in range(3))
        if i % 3 == 0:
            transparent += color + b"\x00"
            white += b"\xff\xff\xff\xff"
        else:
            transparent += color + b"\xff"
            white += color + b"\xff"
    png = encode(RawImage(20, 20, bytes(transparent)), PngEncodeOptions())
    assert ssim(png, RawImage(20, 20, bytes(white))).ssim == 1


def test_ssim_checks_the_sizes() -> None:
    with pytest.raises(anyfiles_image.ImageSizeMismatchError) as info:
        ssim(solid(100, 100, (0, 0, 0, 255)), solid(100, 101, (0, 0, 0, 255)))
    assert info.value.expected == (100, 100)
    assert info.value.actual == (100, 101)

    image = solid(10, 10, (0, 0, 0, 255))
    with pytest.raises(ValueError, match="11x11") as error:
        ssim(image, image)
    assert type(error.value) is ValueError


def test_ssim_names_the_input_that_failed() -> None:
    image = solid(11, 11, (0, 0, 0, 255))
    with pytest.raises(anyfiles_image.UnsupportedFormatError) as info:
        ssim(image, b"not an image")
    assert info.value.input == "b"
    with pytest.raises(anyfiles_image.ImageLimitError):
        ssim(
            (PNGSUITE / "basn0g08.png").read_bytes(),
            image,
            decode=DecodeOptions(max_pixels=100),
        )


def imagehash_cases() -> dict[str, list[tuple[HashSpec, int, int, str]]]:
    """The expected hashes of imagehash, by file."""
    keys = {"highfreq_factor": "high_freq_factor", "mode": "wavelet", "binbits": "bin_bits"}
    cases: dict[str, list[tuple[HashSpec, int, int, str]]] = {}
    for line in (IMAGEHASH / "cases.tsv").read_text().splitlines():
        if line.startswith("#"):
            continue
        file, algorithm, text, rows, columns, hex = line.split("\t")
        options: dict[str, object] = {}
        if text != "-":
            for pair in text.split(";"):
                key, value = pair.split("=")
                options[keys.get(key, key)] = (
                    value if key == "mode" else value == "True" if key == "remove_max_haar_ll" else int(value)
                )
        cases.setdefault(file, []).append((HashSpec(algorithm, **options), int(rows), int(columns), hex))  # type: ignore[arg-type]
    return cases


def test_hash_image_matches_imagehash() -> None:
    for file, cases in imagehash_cases().items():
        data = (IMAGEHASH / file).read_bytes()
        hashes = hash_image(data, hashes=[spec for spec, _, _, _ in cases])
        for (spec, rows, columns, hex), result in zip(cases, hashes, strict=True):
            assert (result.rows, result.columns, result.hex) == (rows, columns, hex), (file, spec)
            assert result.algorithm == spec.algorithm


def test_hash_image_takes_one_algorithm() -> None:
    data = (IMAGEHASH / "smooth.png").read_bytes()
    expected = {
        (spec.algorithm, spec.hash_size, spec.high_freq_factor): hex
        for spec, _, _, hex in imagehash_cases()["smooth.png"]
        if spec.image_scale is None and spec.wavelet is None and spec.bin_bits is None
    }
    result = hash_image(data, algorithm="phash", hash_size=16)
    assert isinstance(result, ImageHash)
    assert result.hex == expected[("phash", 16, None)]
    assert str(result) == result.hex
    assert result.algorithm == "phash"
    assert repr(result) == f"ImageHash('{result.hex}', rows=16, columns=16, algorithm='phash')"
    raw = decode(data)
    assert hash_image(raw, algorithm="phash", hash_size=16) == result


def test_hash_image_checks_the_options() -> None:
    image = solid(4, 4, (1, 2, 3, 255))
    with pytest.raises(ValueError, match="give algorithm or hashes"):
        hash_image(image)
    with pytest.raises(ValueError, match="not both"):
        hash_image(image, algorithm="phash", hashes=[HashSpec("dhash")])
    with pytest.raises(ValueError, match="HashSpec"):
        hash_image(image, hashes=[HashSpec("dhash")], hash_size=8)
    with pytest.raises(ValueError, match="algorithm must be"):
        hash_image(image, algorithm="md5")  # type: ignore[call-overload]
    with pytest.raises(ValueError, match="hash_size must be an integer from 2 to 256"):
        hash_image(image, algorithm="phash", hash_size=1)
    with pytest.raises(TypeError):
        hash_image(image, algorithm="phash", hash_size=8.0)  # type: ignore[call-overload]
    with pytest.raises(ValueError, match="not an option of dhash"):
        hash_image(image, algorithm="dhash", high_freq_factor=4)  # type: ignore[call-overload]
    with pytest.raises(ValueError, match="power of 2"):
        hash_image(image, algorithm="whash", hash_size=12)
    with pytest.raises(ValueError, match="prime factor"):
        hash_image(image, algorithm="phash", hash_size=137)
    with pytest.raises(TypeError, match="HashSpec"):
        hash_image(image, hashes=["phash"])  # type: ignore[list-item]
    # The options are checked before the input is decoded.
    with pytest.raises(ValueError, match="prime factor"):
        hash_image(b"not an image", algorithm="phash", hash_size=137)
    assert hash_image(image, hashes=[]) == []


def test_hash_spec_keeps_the_options() -> None:
    spec = HashSpec("whash", hash_size=16, wavelet="db4", remove_max_haar_ll=False)
    assert spec.algorithm == "whash"
    assert spec.hash_size == 16
    assert spec.wavelet == "db4"
    assert spec.remove_max_haar_ll is False
    assert spec.image_scale is None
    assert repr(spec) == "HashSpec('whash', hash_size=16, wavelet='db4', remove_max_haar_ll=False)"


def test_image_hash_measures_the_distance() -> None:
    a = ImageHash("ff00", algorithm="phash")
    b = ImageHash("FF01")
    assert (a.rows, a.columns, b.hex) == (4, 4, "ff01")
    assert a - b == 1
    assert a.distance("0000") == 8
    assert hash_distance("ff00", b) == 1
    assert hash_distance("ff", "0f") == 4
    assert a == ImageHash("ff00")
    assert a != b
    assert len({a, ImageHash("ff00")}) == 1
    with pytest.raises(ValueError, match="different lengths"):
        hash_distance("ff", "fff")
    with pytest.raises(ValueError, match="different algorithms"):
        ImageHash("ff00", algorithm="phash") - ImageHash("ff00", algorithm="dhash")
    with pytest.raises(TypeError):
        hash_distance(a, 1)  # type: ignore[arg-type]
    color = ImageHash("07000000000", algorithm="colorhash")
    assert (color.rows, color.columns) == (14, 3)
    with pytest.raises(ValueError, match="square"):
        ImageHash("07000000000")
    with pytest.raises(ValueError, match="hexadecimal"):
        ImageHash("xyz")
    # A 3x3 hash has 3 padding bits. A string with other padding is not a 3x3 hash.
    odd = ImageHash("000", rows=3, columns=3)
    assert hash_distance(odd, "001") == 1
    with pytest.raises(ValueError, match="zero bits"):
        hash_distance(odd, "e00")
    with pytest.raises(ValueError, match="zero bits"):
        odd.distance("e00")


def test_the_package_publishes_the_third_party_notices_of_the_hash_code() -> None:
    package = Path(__file__).resolve().parents[1]
    source = package.parents[2] / "crates/anyfiles_image/THIRD_PARTY_NOTICES.md"
    assert (package / "THIRD_PARTY_NOTICES.md").read_text() == source.read_text()


def test_hashes_and_specs_can_be_pickled() -> None:
    import copy
    import pickle

    image = solid(16, 16, (200, 30, 30, 255))
    for value in (
        hash_image(image, algorithm="phash"),
        hash_image(image, algorithm="colorhash"),
        ImageHash("000", rows=3, columns=3),
    ):
        restored = pickle.loads(pickle.dumps(value))
        assert restored == value
        assert (restored.rows, restored.columns, restored.algorithm) == (value.rows, value.columns, value.algorithm)
        assert copy.copy(value) == value
    spec = HashSpec("whash", hash_size=16, wavelet="db4", remove_max_haar_ll=False)
    restored_spec = pickle.loads(pickle.dumps(spec))
    assert repr(restored_spec) == repr(spec)
    assert repr(pickle.loads(pickle.dumps(HashSpec("dhash")))) == "HashSpec('dhash')"


T = TypeVar("T")


def _call_in_threads(function: Callable[[], T], threads: int = 8) -> list[T]:
    """Calls `function` from `threads` threads at the same time."""
    barrier = threading.Barrier(threads)

    def call(_: int) -> T:
        barrier.wait()
        return function()

    with ThreadPoolExecutor(max_workers=threads) as executor:
        return list(executor.map(call, range(threads)))


@pytest.mark.skipif(
    not sysconfig.get_config_var("Py_GIL_DISABLED"),
    reason="needs a free-threaded build of Python",
)
def test_import_keeps_the_gil_disabled() -> None:
    # A free-threaded Python enables the GIL when it imports an extension
    # module that does not declare support for free threading.
    assert not sys._is_gil_enabled()


def test_decode_and_encode_work_from_many_threads() -> None:
    png = (PNGSUITE / "basn6a08.png").read_bytes()
    expected = decode(png)
    decoded = _call_in_threads(lambda: decode(png))
    assert all(
        (image.width, image.height, image.data) == (expected.width, expected.height, expected.data)
        for image in decoded
    )
    raw = checkered(32, 32)
    encoded = _call_in_threads(lambda: encode(raw, PngEncodeOptions()))
    assert encoded == [encode(raw, PngEncodeOptions())] * 8


@pytest.mark.parametrize(
    ("fmt", "data"),
    [
        ("gif", bytes.fromhex("47494638396102000300800000000000ffffff21f90401000000002c00000000010001000002024401003b")),
        ("webp", bytes.fromhex("5249464612000000574542505650384c050000002f0180001000")),
        ("qoi", bytes.fromhex("716f696600000002000000030400")),
    ],
)
def test_header_only_formats(tmp_path: Path, fmt: str, data: bytes) -> None:
    support = next(item for item in anyfiles_image.FORMAT_SUPPORT if item.format == fmt)
    assert support.read_info and not support.decode and not support.encode
    path = tmp_path / fmt
    path.write_bytes(data)
    for info in (anyfiles_image.read_image_info(data), anyfiles_image.read_image_info_file(path)):
        assert (info.format, info.width, info.height, info.has_alpha, info.frame_count) == (fmt, 2, 3, True, 1)
