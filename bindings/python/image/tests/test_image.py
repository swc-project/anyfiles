from pathlib import Path

import pytest

import anyformat_image
from anyformat_image import (
    DecodeOptions,
    PngDecodeOptions,
    PngEncodeOptions,
    RawImage,
    compare_images,
    decode,
    encode,
    read_image_info,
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
