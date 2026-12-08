"""NumPy arrays as inputs, and `numpy.asarray` of the results."""

import sys

import pytest

import anyfiles_image as ai

# The dev group installs scikit-image, and with it NumPy, only on the Python
# versions that have its wheels (see pyproject.toml). On these versions, a
# missing package is an error, not a reason to skip the tests.
if (3, 11) <= sys.version_info[:2] < (3, 15):
    import numpy as np
    from skimage.metrics import structural_similarity
else:
    np = None  # type: ignore[assignment]
    structural_similarity = None  # type: ignore[assignment]

pytestmark = pytest.mark.skipif(np is None, reason="NumPy has no wheels for this Python version")


def random_rgba(seed: int, height: int, width: int) -> "np.ndarray":
    rng = np.random.default_rng(seed)
    return rng.integers(0, 256, size=(height, width, 4), dtype=np.uint8)


# ---------------------------------------------------------------------------
# RawImage
# ---------------------------------------------------------------------------


def test_asarray_of_a_raw_image_is_a_read_only_view() -> None:
    pixels = random_rgba(1, 3, 5)
    image = ai.RawImage(5, 3, pixels)
    array = np.asarray(image)
    assert array.shape == (3, 5, 4)
    assert array.dtype == np.uint8
    assert np.array_equal(array, pixels)
    assert not array.flags.writeable
    assert np.shares_memory(array, np.frombuffer(image.data, np.uint8))


def test_array_of_a_raw_image_is_a_writable_copy() -> None:
    image = ai.RawImage(2, 1, bytes(range(8)))
    array = np.array(image)
    assert array.flags.writeable
    array[0, 0, 0] = 255
    assert image.data == bytes(range(8))


def test_asarray_of_a_raw_image_converts_the_type() -> None:
    image = ai.RawImage(2, 1, bytes(range(8)))
    array = np.asarray(image, dtype=np.float32)
    assert array.dtype == np.float32
    assert array.tolist() == [[[0, 1, 2, 3], [4, 5, 6, 7]]]
    if int(np.__version__.split(".")[0]) >= 2:
        assert np.asarray(image, copy=False).base is not None
        with pytest.raises(ValueError):
            np.asarray(image, dtype=np.float32, copy=False)


def test_decoded_image_converts_to_an_array() -> None:
    pixels = random_rgba(2, 4, 6)
    png = ai.encode(ai.RawImage(6, 4, pixels), ai.PngEncodeOptions())
    decoded = ai.decode(png)
    assert np.array_equal(np.asarray(decoded), pixels)


@pytest.mark.parametrize(
    ("shape", "expected"),
    [
        ((2, 3), lambda a: np.stack([a, a, a, np.full_like(a, 255)], axis=-1)),
        ((2, 3, 1), lambda a: np.concatenate([a, a, a, np.full_like(a, 255)], axis=-1)),
        ((2, 3, 2), lambda a: np.stack([a[..., 0]] * 3 + [a[..., 1]], axis=-1)),
        ((2, 3, 3), lambda a: np.concatenate([a, np.full_like(a[..., :1], 255)], axis=-1)),
        ((2, 3, 4), lambda a: a),
    ],
)
def test_from_array_converts_each_channel_count(shape: tuple, expected) -> None:
    rng = np.random.default_rng(3)
    array = rng.integers(0, 256, size=shape, dtype=np.uint8)
    image = ai.RawImage.from_array(array)
    assert (image.width, image.height, image.pixel_format) == (3, 2, "rgba8")
    assert np.array_equal(np.asarray(image), expected(array))


def test_from_array_reads_a_non_contiguous_array() -> None:
    pixels = random_rgba(4, 8, 10)
    view = pixels[::2, 1::3]
    assert not view.flags.c_contiguous
    image = ai.RawImage.from_array(view)
    assert (image.width, image.height) == (3, 4)
    assert np.array_equal(np.asarray(image), view)
    # A BGR array of OpenCV, as a view that reverses the channels.
    bgr = pixels[..., :3]
    assert np.array_equal(np.asarray(ai.RawImage.from_array(bgr[..., ::-1]))[..., 2], bgr[..., 0])


def test_from_array_copies_the_pixels() -> None:
    pixels = random_rgba(5, 2, 2)
    image = ai.RawImage.from_array(pixels)
    pixels[:] = 0
    assert np.asarray(image).any()


def test_from_array_rejects_other_types_and_shapes() -> None:
    with pytest.raises(TypeError, match="uint8"):
        ai.RawImage.from_array(np.zeros((2, 2, 4), dtype=np.float64))
    with pytest.raises(TypeError, match="uint8"):
        ai.RawImage.from_array(np.zeros((2, 2), dtype=np.uint16))
    with pytest.raises(ai.InvalidImageError, match=r"\(2, 2, 5\)"):
        ai.RawImage.from_array(np.zeros((2, 2, 5), dtype=np.uint8))
    with pytest.raises(ai.InvalidImageError, match=r"\(16,\)"):
        ai.RawImage.from_array(np.zeros(16, dtype=np.uint8))
    with pytest.raises(ai.InvalidImageError):
        ai.RawImage.from_array(np.zeros((0, 2, 4), dtype=np.uint8))
    with pytest.raises(TypeError, match="NumPy"):
        ai.RawImage.from_array([[1, 2], [3, 4]])  # type: ignore[arg-type]


# ---------------------------------------------------------------------------
# Arrays as inputs
# ---------------------------------------------------------------------------


def test_functions_read_an_array_as_pixels() -> None:
    pixels = random_rgba(6, 16, 12)
    pixels[..., 3] = 255
    raw = ai.RawImage(12, 16, pixels)

    assert ai.compare_images(pixels, raw).diff_pixels == 0
    assert ai.ssim(pixels, raw).ssim == 1.0
    assert ai.hash_image(pixels, algorithm="phash") == ai.hash_image(raw, algorithm="phash")
    assert np.array_equal(
        np.asarray(ai.resize(pixels, width=6)), np.asarray(ai.resize(raw, width=6))
    )
    rect = ai.Rect(1, 2, 3, 4)
    assert np.array_equal(np.asarray(ai.crop(pixels, rect)), pixels[2:6, 1:4])
    assert ai.alpha_bounds(pixels) == ai.Rect(0, 0, 12, 16)
    assert ai.extract_palette(pixels, colors=4) == ai.extract_palette(raw, colors=4)
    assert ai.decode(ai.encode(pixels, ai.PngEncodeOptions())).data == raw.data


def test_functions_read_a_gray_array() -> None:
    rng = np.random.default_rng(7)
    gray = rng.integers(0, 256, size=(20, 30), dtype=np.uint8)
    png = ai.encode(gray, ai.PngEncodeOptions(color_type="gray"))
    assert ai.read_image_info(png).color_type == "gray"  # type: ignore[attr-defined]
    assert np.array_equal(np.asarray(ai.decode(png))[..., 0], gray)


def test_a_one_dimensional_array_is_an_encoded_file() -> None:
    pixels = random_rgba(8, 4, 4)
    png = ai.encode(pixels, ai.PngEncodeOptions())
    data = np.frombuffer(png, dtype=np.uint8)
    assert ai.hash_image(data, algorithm="dhash") == ai.hash_image(png, algorithm="dhash")
    assert ai.detect(data).format == "png"  # type: ignore[union-attr]


def test_an_array_with_a_bad_shape_names_the_argument() -> None:
    bad = np.zeros((11, 11, 5), dtype=np.uint8)
    good = np.zeros((11, 11, 4), dtype=np.uint8)
    with pytest.raises(ai.InvalidImageError, match=r"^invalid image: b must"):
        ai.ssim(good, bad)
    with pytest.raises(TypeError, match="IndexedImage, or an array"):
        ai.encode([1, 2, 3], ai.PngEncodeOptions())  # type: ignore[arg-type]


@pytest.mark.skipif(structural_similarity is None, reason="scikit-image is not installed")
def test_ssim_of_gray_arrays_matches_scikit_image() -> None:
    rng = np.random.default_rng(9)
    a = rng.integers(0, 256, size=(40, 50), dtype=np.uint8)
    b = np.clip(a.astype(np.int64) + rng.integers(-40, 40, size=a.shape), 0, 255).astype(np.uint8)
    expected = structural_similarity(
        a, b, gaussian_weights=True, sigma=1.5, use_sample_covariance=False, data_range=255
    )
    assert ai.ssim(a, b).ssim == pytest.approx(expected, abs=1e-6)


def test_ssim_map_converts_to_an_array() -> None:
    a = random_rgba(10, 16, 16)
    a[..., 3] = 255
    result = ai.ssim(a, a, map=True)
    assert result.map is not None
    array = np.asarray(result.map)
    assert array.shape == (16, 16, 4)


# ---------------------------------------------------------------------------
# IndexedImage
# ---------------------------------------------------------------------------


def test_asarray_of_an_indexed_image_is_the_label_map() -> None:
    labels = np.array([[0, 1, 2], [2, 1, 0]], dtype=np.uint8)
    indexed = ai.IndexedImage(3, 2, labels, [(255, 0, 0), (0, 255, 0), (0, 0, 255)])
    array = np.asarray(indexed)
    assert array.shape == (2, 3)
    assert array.dtype == np.uint8
    assert np.array_equal(array, labels)
    assert not array.flags.writeable

    quantized = ai.quantize(random_rgba(11, 8, 8), colors=4)
    assert isinstance(quantized, ai.IndexedImage)
    assert np.asarray(quantized).shape == (8, 8)
    assert int(np.asarray(quantized).max()) < len(quantized.palette)


# ---------------------------------------------------------------------------
# ImageHash
# ---------------------------------------------------------------------------


def to_bits(h: ai.ImageHash) -> "np.ndarray":
    """The function of the migration guide from imagehash, before NumPy
    support."""
    n = h.rows * h.columns
    value = int(h.hex, 16)
    bits = [(value >> (n - 1 - i)) & 1 for i in range(n)]
    return np.array(bits, dtype=bool).reshape(h.rows, h.columns)


@pytest.mark.parametrize(
    "spec",
    [
        {"algorithm": "phash"},
        {"algorithm": "dhash", "hash_size": 5},
        {"algorithm": "colorhash", "bin_bits": 3},
        {"algorithm": "average_hash", "hash_size": 3},
    ],
)
def test_asarray_of_a_hash_is_the_bit_matrix(spec: dict) -> None:
    h = ai.hash_image(random_rgba(12, 32, 32), **spec)
    array = np.asarray(h)
    assert array.dtype == np.bool_
    assert array.shape == (h.rows, h.columns)
    assert np.array_equal(array, to_bits(h))
    assert ai.ImageHash.from_array(array, algorithm=h.algorithm) == h
    assert ai.ImageHash.from_array(array.astype(np.uint8)).hex == h.hex
    assert np.asarray(h, dtype=np.uint8).dtype == np.uint8


def test_hash_from_array_keeps_the_shape_and_the_algorithm() -> None:
    bits = np.zeros((14, 3), dtype=bool)
    bits[0, 0] = True
    bits[13, 2] = True
    h = ai.ImageHash.from_array(bits, algorithm="colorhash")
    assert (h.rows, h.columns, h.algorithm) == (14, 3, "colorhash")
    assert h.hex == "20000000001"
    assert np.array_equal(np.asarray(h), bits)
    # A transposed view is not contiguous.
    assert np.array_equal(np.asarray(ai.ImageHash.from_array(bits.T)), bits.T)


def test_hash_from_array_rejects_bad_bits() -> None:
    with pytest.raises(ValueError, match="2 dimensions"):
        ai.ImageHash.from_array(np.zeros(64, dtype=bool))
    with pytest.raises(ValueError, match="0 and 1"):
        ai.ImageHash.from_array(np.full((8, 8), 2, dtype=np.uint8))
    with pytest.raises(TypeError, match="bool or uint8"):
        ai.ImageHash.from_array(np.zeros((8, 8), dtype=np.float32))
    with pytest.raises(ValueError, match="at least 1 row"):
        ai.ImageHash.from_array(np.zeros((0, 8), dtype=bool))
    with pytest.raises(TypeError, match="NumPy"):
        ai.ImageHash.from_array([[True]])  # type: ignore[arg-type]
