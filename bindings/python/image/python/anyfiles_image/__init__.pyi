import os
from typing import (
    Any,
    BinaryIO,
    Final,
    Iterator,
    KeysView,
    Literal,
    Mapping,
    NamedTuple,
    Sequence,
    ItemsView,
    ValuesView,
    final,
    TypeVar,
    overload,
)

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# or an array, for example a NumPy array.
from typing_extensions import Buffer

_T = TypeVar("_T")

ImageFormat = Literal[
    "png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"
]

class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""

class ImageDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""

class ImageEncodeError(ValueError):
    """The encoder cannot encode the image with the options."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""

class ImageLimitError(ValueError):
    """The image has more pixels than `max_pixels` allows, or an operation
    needs more memory than its limit, for example the tables of Wu's
    quantizer."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""

class InvalidImageError(ValueError):
    """The dimensions or the pixel data of a raw image are not valid."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""

class ImageSizeMismatchError(ValueError):
    """The two images have different dimensions."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    """The position of the image in a list of images that caused the error,
    or None."""
    expected: tuple[int, int]
    """The size of the first image `a`."""
    actual: tuple[int, int]
    """The size of the second image `b`."""

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> ImageFormat:
        """The stable lowercase identifier of the format, for example `"png"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: Buffer) -> DetectedFormat | None:
    """Identifies the image format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: Buffer) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the image format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the image format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[ImageFormat]:
    """Returns the identifiers of every format that `detect` can return."""

@final
class FormatSupport:
    """The operations that are available for a format."""

    @property
    def format(self) -> ImageFormat:
        """The format."""

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""

    @property
    def read_info(self) -> bool:
        """`read_image_info` can read files of the format."""

    @property
    def decode(self) -> bool:
        """`decode` can decode files of the format."""

    @property
    def encode(self) -> bool:
        """`encode` can encode files of the format."""

FORMAT_SUPPORT: Final[tuple[FormatSupport, ...]]
"""The operations that are available for each format that `detect` identifies."""

DEFAULT_MAX_PIXELS: Final[int]
"""The default value of `max_pixels`: 16384 * 16384."""

class RawImage:
    """A decoded image: pixels in memory, not an encoded file.

    "rgba8" is 8-bit RGBA, non-premultiplied, row-major, with no padding
    between rows. The constructor copies `data` unless it is `bytes`, and
    checks that it has `width * height * 4` bytes.
    """

    def __init__(
        self,
        width: int,
        height: int,
        data: Buffer,
        pixel_format: Literal["rgba8"] | None = "rgba8",
    ) -> None: ...
    @property
    def width(self) -> int:
        """The width in pixels."""

    @property
    def height(self) -> int:
        """The height in pixels."""

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format."""

    @property
    def data(self) -> bytes:
        """The pixel data."""

    @staticmethod
    def from_array(array: Buffer) -> RawImage:
        """Makes a raw image from an array of `uint8` pixels, for example a
        NumPy array. The shape is `(height, width)` or `(height, width, 1)`
        for gray, `(height, width, 2)` for gray and alpha,
        `(height, width, 3)` for RGB, or `(height, width, 4)` for RGBA. A
        missing alpha is 255. The array can be non-contiguous. The function
        copies the pixels.
        """

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the pixels as a NumPy array with the shape
        `(height, width, 4)` and the type `uint8`. Without a copy, the array
        is read-only and shares the memory of `data`."""

class ImageInfo:
    """The header and the metadata of an encoded image."""

    @property
    def format(self) -> ImageFormat:
        """The format of the file."""

    @property
    def mime_type(self) -> str:
        """The MIME type of the format."""

    @property
    def width(self) -> int:
        """The width that the file stores, before the orientation is applied."""

    @property
    def height(self) -> int:
        """The height that the file stores, before the orientation is applied."""

    @property
    def has_alpha(self) -> bool:
        """The image has an alpha channel or a transparency flag."""

    @property
    def frame_count(self) -> int:
        """The number of frames, pages, or sub-images. 1 for a still image."""

    @property
    def orientation(self) -> int:
        """The EXIF orientation from 1 to 8. 1 when the file has no orientation."""

    @property
    def has_icc_profile(self) -> bool:
        """The file contains an ICC profile."""

@final
class PngInfo(ImageInfo):
    """The info of a PNG file."""

    @property
    def bit_depth(self) -> int:
        """The bit depth of each sample: 1, 2, 4, 8, or 16."""

    @property
    def color_type(self) -> Literal["gray", "gray-alpha", "rgb", "rgba", "indexed"]:
        """The color type of the file."""

    @property
    def interlaced(self) -> bool:
        """The file uses Adam7 interlacing."""

    @property
    def gamma(self) -> float | None:
        """The value of the gAMA chunk, or None when there is none or its value is 0."""

@final
class JpegInfo(ImageInfo):
    """The info of a JPEG file."""

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""

    @property
    def color_space(self) -> Literal["gray", "ycbcr", "rgb", "cmyk", "ycck"]:
        """The color space of the samples: "gray", "ycbcr", "rgb", "cmyk", or "ycck"."""

@final
class DecodedImage(RawImage):
    """A decoded image and the metadata of its file."""

    @property
    def info(self) -> ImageInfo:
        """The metadata of the file."""

@final
class PngDecodeOptions:
    """Decode options for PNG files."""

    def __init__(self, *, check_crc: bool | None = True) -> None: ...
    @property
    def check_crc(self) -> bool:
        """True: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
        chunk with a bad CRC. False: use every chunk without a CRC check."""

@final
class DecodeOptions:
    """The options of `decode`, for the `decode` argument of `compare_images`."""

    def __init__(
        self,
        *,
        formats: Sequence[ImageFormat] | None = None,
        max_pixels: int | None = 268435456,
        orientation: Literal["apply", "ignore"] | None = None,
        pixel_format: Literal["rgba8"] | None = "rgba8",
        png: PngDecodeOptions | None = None,
    ) -> None: ...
    @property
    def formats(self) -> list[ImageFormat] | None:
        """The formats to accept, or None for every format that has a decoder."""

    @property
    def max_pixels(self) -> int:
        """The maximum value of `width * height`."""

    @property
    def orientation(self) -> Literal["apply", "ignore"] | None:
        """"apply", "ignore", or None. None means "apply", or "ignore" when a
        preset of a palette function sets it."""

    @property
    def pixel_format(self) -> Literal["rgba8"]:
        """The pixel format of the result."""

    @property
    def png(self) -> PngDecodeOptions:
        """The options for PNG files."""

@final
class PngEncodeOptions:
    """Encode options for PNG files."""

    def __init__(
        self,
        *,
        color_type: Literal["rgba", "rgb", "gray", "gray-alpha", "auto", "indexed"] | None = None,
        compression: Literal["none", "fastest", "fast", "balanced", "high"] | None = "balanced",
        filter: Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None = None,
        background: Sequence[int] | None = None,
    ) -> None: ...
    @property
    def format(self) -> Literal["png"]:
        """The output format, "png"."""

    @property
    def color_type(self) -> Literal["rgba", "rgb", "gray", "gray-alpha", "auto", "indexed"] | None:
        """The color type of the file, or None: "indexed" for an indexed image
        and for the output of `apply_palette` and `quantize`, "rgba" otherwise.

        "indexed" writes PLTE (and tRNS when a color has alpha; tRNS ends at
        the last palette color with alpha below 255) with 1, 2, 4, or 8 bits
        for each index, by the palette size. For an indexed image, the palette
        order is kept. For a raw image, the colors are in the order of first
        appearance, and an image with more than 256 colors raises
        `ImageEncodeError`.
        """

    @property
    def compression(self) -> Literal["none", "fastest", "fast", "balanced", "high"]:
        """The compression level."""

    @property
    def filter(self) -> Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None:
        """The scanline filter, or None for the filter that suits the compression level."""

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color for an output without alpha, or None for white."""

@final
class JpegEncodeOptions:
    """Encode options for JPEG files."""

    def __init__(
        self,
        *,
        quality: int | None = 80,
        progressive: bool | None = False,
        chroma_subsampling: Literal["4:4:4", "4:2:2", "4:2:0"] | None = "4:2:0",
        color_type: Literal["rgb", "gray"] | None = "rgb",
        background: Sequence[int] | None = None,
    ) -> None: ...
    @property
    def format(self) -> Literal["jpeg"]:
        """The output format, "jpeg"."""

    @property
    def quality(self) -> int:
        """The quality from 1 to 100."""

    @property
    def progressive(self) -> bool:
        """The file uses progressive coding."""

    @property
    def chroma_subsampling(self) -> Literal["4:4:4", "4:2:2", "4:2:0"]:
        """The chroma subsampling."""

    @property
    def color_type(self) -> Literal["rgb", "gray"]:
        """The color type of the file."""

    @property
    def background(self) -> tuple[int, int, int] | None:
        """The background color that replaces the alpha channel, or None for white."""

EncodeOptions = PngEncodeOptions | JpegEncodeOptions

@final
class Rect:
    """A rectangle in pixels."""

    def __init__(self, x: int, y: int, width: int, height: int) -> None: ...
    @property
    def x(self) -> int: ...
    @property
    def y(self) -> int: ...
    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...

@final
class CompareResult:
    """The result of `compare_images`."""

    @property
    def width(self) -> int:
        """The width of the images."""

    @property
    def height(self) -> int:
        """The height of the images."""

    @property
    def diff_pixels(self) -> int:
        """The number of different pixels."""

    @property
    def antialiased_pixels(self) -> int:
        """The number of different pixels that the comparison ignored as anti-aliasing."""

    @property
    def window_diff_pixels(self) -> int | None:
        """The largest number of different pixels in any window, or None."""

    @property
    def diff_bounds(self) -> Rect | None:
        """The smallest rectangle that contains all different pixels, or None."""

    @property
    def diff_image(self) -> RawImage | None:
        """The diff image when `diff` is "raw", otherwise None."""

    @property
    def diff_encoded(self) -> bytes | None:
        """The encoded diff image when `diff` is encode options, otherwise None."""

    @property
    def decoded_a(self) -> RawImage | None:
        """The decoded pixels of input a when `decoded` is True and input a is an encoded file, otherwise None."""

    @property
    def decoded_b(self) -> RawImage | None:
        """The decoded pixels of input b when `decoded` is True and input b is an encoded file, otherwise None."""

def read_image_info(data: Buffer, *, formats: Sequence[ImageFormat] | None = None) -> ImageInfo:
    """Parses the header and the metadata of an encoded image. Does not
    decompress the pixel data.
    """

def read_image_info_file(
    path: str | os.PathLike[str], *, formats: Sequence[ImageFormat] | None = None
) -> ImageInfo:
    """Parses the header and the metadata of the image in the file at `path`.
    Reads only the byte ranges that it needs. For PNG, it stops at the first
    `IDAT` chunk. For JPEG, it stops at the end of the first `SOS` header.
    """

def decode(
    data: Buffer,
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = 268435456,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage:
    """Decodes an encoded image. Detects the format with `detect`."""

def decode_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = 268435456,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage:
    """Decodes the image in the file at `path`. Reads the whole file only when
    the format has a decoder and is in `formats`, and the image has no more
    pixels than `max_pixels`.
    """

def encode(image: RawImage | IndexedImage | Buffer, options: EncodeOptions) -> bytes:
    """Encodes a raw image or an indexed image in the format that `options`
    selects. An array of pixels, for example a NumPy array, is a raw image as
    `RawImage.from_array` makes it."""

def compare_images(
    a: RawImage | Buffer,
    b: RawImage | Buffer,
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
    ignore_mask: Buffer | None = None,
    decode: DecodeOptions | None = None,
    diff: Literal["raw"] | EncodeOptions | None = None,
    decoded: bool | None = False,
) -> CompareResult:
    """Compares two images pixel by pixel with the algorithm of pixelmatch.

    Each input is a `RawImage`, an array of pixels, or an encoded file.
    """

@final
class SsimResult:
    """The result of `ssim`."""

    @property
    def ssim(self) -> float:
        """The mean SSIM, from -1 to 1. Images with identical luma give 1."""

    @property
    def map(self) -> RawImage | None:
        """The SSIM map when `map` is True, otherwise None."""

def ssim(
    a: RawImage | Buffer,
    b: RawImage | Buffer,
    *,
    map: bool | None = False,
    decode: DecodeOptions | None = None,
) -> SsimResult:
    """Calculates the structural similarity (SSIM) of two images.

    Each input is a `RawImage`, an array of pixels, or an encoded file. The images must have the
    same size, and each side must be 11 pixels or more.
    """

ResizeFit = Literal["fill", "inside", "outside"]
ResizeFilter = Literal["box", "nearest", "jimp"]
"""'jimp': the default resizer of jimp 0.22 (area average), which node-vibrant uses."""

def resize_dimensions(
    source_width: int,
    source_height: int,
    *,
    width: int | None = None,
    height: int | None = None,
    fit: ResizeFit | None = "fill",
) -> tuple[int, int]:
    """Return the resized width and height without allocating pixels."""

@overload
def resize(
    image: RawImage | Buffer,
    *,
    width: int | None = None,
    height: int | None = None,
    fit: ResizeFit | None = "fill",
    filter: ResizeFilter | None = "box",
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | None = "raw",
) -> RawImage: ...
@overload
def resize(
    image: RawImage | Buffer,
    *,
    width: int | None = None,
    height: int | None = None,
    fit: ResizeFit | None = "fill",
    filter: ResizeFilter | None = "box",
    decode: DecodeOptions | None = None,
    output: EncodeOptions,
) -> bytes:
    """Resizes an image that is a `RawImage`, an array of pixels, or an encoded
    file.

    Set `width`, `height`, or both. When only one is set, the other keeps the
    aspect ratio. An image that already has the target size gives a copy of
    its pixels. Returns a `RawImage`, or `bytes` when `output` is encode
    options.
    """

@overload
def crop(
    image: RawImage | Buffer,
    rect: Rect,
    *,
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | None = "raw",
) -> RawImage: ...
@overload
def crop(
    image: RawImage | Buffer,
    rect: Rect,
    *,
    decode: DecodeOptions | None = None,
    output: EncodeOptions,
) -> bytes:
    """Copies the pixels in `rect` to a new image. The input is a `RawImage`,
    an array of pixels, or an encoded file.

    `rect` must be inside the image, and its width and height must be 1 or
    more. The result of `alpha_bounds` is a valid `rect`. Returns a
    `RawImage`, or `bytes` when `output` is encode options.
    """

def alpha_bounds(
    image: RawImage | Buffer,
    *,
    min_alpha: int | None = 255,
    decode: DecodeOptions | None = None,
) -> Rect | None:
    """Returns the smallest rectangle that contains every pixel whose alpha is
    `min_alpha` or more. Returns `None` when there is no such pixel.

    The input is a `RawImage`, an array of pixels, or an encoded file.
    """

HashAlgorithm = Literal[
    "average_hash", "phash", "phash_simple", "dhash", "dhash_vertical", "whash", "colorhash"
]
HashWavelet = Literal["haar", "db4"]

@final
class HashSpec:
    """The algorithm and the options of one hash of `hash_image`."""

    def __init__(
        self,
        algorithm: HashAlgorithm,
        *,
        hash_size: int | None = None,
        high_freq_factor: int | None = None,
        image_scale: int | None = None,
        wavelet: HashWavelet | None = None,
        remove_max_haar_ll: bool | None = None,
        bin_bits: int | None = None,
    ) -> None: ...
    @property
    def algorithm(self) -> HashAlgorithm:
        """The algorithm."""

    @property
    def hash_size(self) -> int | None:
        """The hash size, or `None` for the default."""

    @property
    def high_freq_factor(self) -> int | None:
        """The high-frequency factor, or `None` for the default."""

    @property
    def image_scale(self) -> int | None:
        """The image scale, or `None` for the default."""

    @property
    def wavelet(self) -> HashWavelet | None:
        """The wavelet, or `None` for the default."""

    @property
    def remove_max_haar_ll(self) -> bool | None:
        """Whether to remove the lowest Haar frequency, or `None` for the default."""

    @property
    def bin_bits(self) -> int | None:
        """The bits of each bin, or `None` for the default."""

@final
class ImageHash:
    """A perceptual hash: a matrix of bits."""

    def __init__(
        self,
        hex: str,
        *,
        rows: int | None = None,
        columns: int | None = None,
        algorithm: HashAlgorithm | None = None,
    ) -> None: ...
    @property
    def algorithm(self) -> HashAlgorithm | None:
        """The algorithm that made the hash, or `None` when it is unknown."""

    @property
    def rows(self) -> int:
        """The number of rows of the bit matrix."""

    @property
    def columns(self) -> int:
        """The number of columns of the bit matrix."""

    @property
    def hex(self) -> str:
        """The hexadecimal form, the same string as `str()` of an imagehash
        `ImageHash`.
        """

    def distance(self, other: ImageHash | str) -> int:
        """Returns the number of bits that differ from `other`."""

    @staticmethod
    def from_array(bits: Buffer, *, algorithm: HashAlgorithm | None = None) -> ImageHash:
        """Makes a hash from a matrix of bits, for example the NumPy array
        `hash` of an imagehash `ImageHash`. `bits` has 2 dimensions, the rows
        and the columns, and the type `bool` or `uint8` with the values 0
        and 1."""

    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the bits as a NumPy array with the shape `(rows, columns)`
        and the type `bool`, the same array as `hash` of an imagehash
        `ImageHash`. The array is a new array each time."""

    def __sub__(self, other: ImageHash | str) -> int: ...
    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...

@overload
def hash_image(
    image: RawImage | Buffer,
    *,
    algorithm: HashAlgorithm,
    hash_size: int | None = None,
    high_freq_factor: int | None = None,
    image_scale: int | None = None,
    wavelet: HashWavelet | None = None,
    remove_max_haar_ll: bool | None = None,
    bin_bits: int | None = None,
    hashes: None = None,
    decode: DecodeOptions | None = None,
) -> ImageHash:
    """Computes the perceptual hash of an image with the algorithm of
    imagehash, or several hashes with `hashes`.

    The input is a `RawImage`, an array of pixels, or an encoded file.
    """
@overload
def hash_image(
    image: RawImage | Buffer,
    *,
    algorithm: None = None,
    hash_size: None = None,
    high_freq_factor: None = None,
    image_scale: None = None,
    wavelet: None = None,
    remove_max_haar_ll: None = None,
    bin_bits: None = None,
    hashes: Sequence[HashSpec],
    decode: DecodeOptions | None = None,
) -> list[ImageHash]: ...

def hash_distance(a: ImageHash | str, b: ImageHash | str) -> int:
    """Returns the number of bits that differ between two hashes. Each hash is
    an `ImageHash` or its hexadecimal form.
    """

# ---------------------------------------------------------------------------
# Color quantization and palette extraction
# ---------------------------------------------------------------------------

Preset = Literal[
    "colorthief3",
    "colorthief2",
    "colorthief-py",
    "node-vibrant",
    "image-q",
    "gifenc",
    "pillow",
    "colorgram",
    "extcolors",
]
ColorDistance = Literal[
    "euclidean",
    "euclidean-bt709",
    "euclidean-bt709-noalpha",
    "manhattan",
    "manhattan-bt709",
    "manhattan-nommyde",
    "cie94-textiles",
    "cie94-graphic-arts",
    "ciede2000",
    "color-metric",
    "pngquant",
]
DitherKernel = Literal[
    "none",
    "floyd-steinberg",
    "false-floyd-steinberg",
    "stucki",
    "atkinson",
    "jarvis",
    "burkes",
    "sierra",
    "two-sierra",
    "sierra-lite",
    "riemersma",
]
SwatchRole = Literal["Vibrant", "DarkVibrant", "LightVibrant", "Muted", "DarkMuted", "LightMuted"]
PaletteAlgorithmName = Literal[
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
]

class Rgb(NamedTuple):
    """The red, green, and blue channels of a color, from 0 to 255."""

    r: int
    g: int
    b: int

class Hsl(NamedTuple):
    """The hue, the saturation, and the lightness of a color."""

    h: float
    """The hue in degrees from 0 up to 360 (0 for a gray)."""
    s: float
    """The saturation from 0 to 1."""
    l: float
    """The lightness from 0 to 1."""

class PaletteColor(Sequence[int]):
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
    version."""

    def __init__(self, r: int, g: int, b: int, a: int = 255, *, population: int = 0) -> None: ...
    @property
    def r(self) -> int: ...
    @property
    def g(self) -> int: ...
    @property
    def b(self) -> int: ...
    @property
    def a(self) -> int:
        """The alpha. 255 unless the palette has alpha."""
    @property
    def rgb(self) -> Rgb:
        """`(r, g, b)`. The form of colorthief `get_color` and of Pillow colors."""
    @property
    def rgba(self) -> tuple[int, int, int, int]:
        """`(r, g, b, a)`."""
    @property
    def hex(self) -> str:
        """`"#rrggbb"` in lowercase. Leaves out the alpha."""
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
        tolerance, not `==`."""
    @property
    def population(self) -> int:
        """The number of pixels that the color represents: the sampled pixels
        for `extract_palette`, the pixels of the result for `apply_palette`
        and `quantize`. 0 for a color that no pixel uses, for example an
        empty MMCQ box (the MMCQ variants can return duplicates) or padding."""
    @property
    def proportion(self) -> float:
        """`population` divided by the sum of the populations of the returned
        colors, from 0 to 1."""
    def __iter__(self) -> Iterator[int]:
        """Iterates over `(r, g, b)`. Leaves out the alpha."""
    @overload
    def __getitem__(self, index: int) -> int: ...
    @overload
    def __getitem__(self, index: slice) -> tuple[int, ...]: ...
    def __len__(self) -> int:
        """3."""
    def index(self, value: object, start: int = 0, stop: int = ..., /) -> int:  # type: ignore[override]
        """As `tuple.index` on `(r, g, b)`."""
    def count(self, value: object, /) -> int:  # type: ignore[override]
        """As `tuple.count` on `(r, g, b)`."""
    def __eq__(self, other: object) -> bool: ...
    def __hash__(self) -> int: ...
    def __reduce__(self) -> tuple[object, ...]: ...

ColorInput = PaletteColor | Sequence[int]
"""A color that the caller gives: a `PaletteColor`, or a sequence of 3 or 4
integers from 0 to 255. A channel that is not an integer from 0 to 255 raises
`ValueError`."""

WEB_PALETTE: Final[tuple[tuple[int, int, int], ...]]
"""The 226 colors of the Pillow WEB palette, in Pillow's order: 10 black
entries, then the 6x6x6 cube of the values 0, 51, 102, 153, 204, and 255
with red changing fastest."""

@final
class WuOptions:
    """Xiaolin Wu's quantizer, as image-q `WuQuant`."""

    def __init__(self, *, bits: int | None = None) -> None:
        """`bits` from 1 to 8; None means 5."""
    @property
    def name(self) -> Literal["wu"]: ...
    @property
    def bits(self) -> int:
        """The significant bits of each channel, from 1 to 8. jimp uses 4. The
        tables need about `6 * 8 * (2^bits + 1)^4` bytes with alpha and
        `6 * 8 * (2^bits + 1)^3` bytes without alpha (f64 moments, as image-q).
        More than 4 GiB raises `ImageLimitError`: with alpha, 7 and 8 bits
        fail."""

@final
class MmcqOptions:
    """Modified median cut quantization. `colors` must be from 2 to 256."""

    def __init__(
        self,
        *,
        variant: Literal["colorthief", "colorthief-legacy", "colorthief-py", "node-vibrant"] | None = None,
        color_space: Literal["rgb", "oklch"] | None = None,
    ) -> None:
        """None means "colorthief" and "rgb"."""
    @property
    def name(self) -> Literal["mmcq"]: ...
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
          returns `ceil(0.75 * colors)` colors."""
    @property
    def color_space(self) -> Literal["rgb", "oklch"]:
        """Only with "colorthief". "oklch" is the colorthief 3 default."""

@final
class RgbQuantOptions:
    """RgbQuant, as image-q `RGBQuant`."""

    def __init__(self, *, histogram: Literal["min-pop", "top-pop"] | None = None) -> None:
        """None means "min-pop"."""
    @property
    def name(self) -> Literal["rgbquant"]: ...
    @property
    def histogram(self) -> Literal["min-pop", "top-pop"]: ...

@final
class PnnOptions:
    """Pairwise nearest neighbor, as gifenc `quantize`."""

    def __init__(
        self,
        *,
        bins: Literal["rgb565", "rgb444"] | None = None,
        sqrt: bool | None = None,
        one_bit_alpha: bool | int | None = None,
        clear_alpha_threshold: int | None = None,
        clear_alpha_color: int | None = None,
    ) -> None:
        """None means "rgb565", True, False, 0, and 0."""
    @property
    def name(self) -> Literal["pnn"]: ...
    @property
    def bins(self) -> Literal["rgb565", "rgb444"]:
        """The bins of the histogram without alpha. With `alpha=True`, the bins
        are always gifenc's "rgba4444": "rgb444" raises `ValueError`, and
        "rgb565" (the default) is ignored."""
    @property
    def sqrt(self) -> bool:
        """Weight the bins by the square root of their counts, as gifenc
        `useSqrt`. As in gifenc, the weight is off anyway when `colors^2`
        divided by the number of non-empty bins (of all images together) is
        less than 0.022."""
    @property
    def one_bit_alpha(self) -> bool | int:
        """Only with `alpha=True`. True or a threshold from 0 to 255: an alpha
        at or below the threshold becomes 0, and a larger alpha becomes 255.
        True means 127. 0 is a real threshold here; gifenc reads 0 as off."""
    @property
    def clear_alpha_threshold(self) -> int:
        """Only with `alpha=True`. From 0 to 255. After `one_bit_alpha`, a
        palette color with alpha at or below this value becomes
        `clear_alpha_color` with alpha 0, and duplicates are merged. This step
        is gifenc's `clearAlpha: true`, which is always on; it is not the
        sample option `clear_transparent`."""
    @property
    def clear_alpha_color(self) -> int:
        """Only with `alpha=True`. The r, g, and b of a cleared color, from 0
        to 255."""

@final
class ExtcolorsOptions:
    """The tolerance grouping of extcolors 1.0."""

    def __init__(self, *, tolerance: float | None = None) -> None:
        """None means 32."""
    @property
    def name(self) -> Literal["extcolors"]: ...
    @property
    def tolerance(self) -> float:
        """The CIE76 tolerance in Lab, from 0 to 100. 0 gives every distinct
        color."""

PaletteAlgorithm = (
    PaletteAlgorithmName | WuOptions | MmcqOptions | RgbQuantOptions | PnnOptions | ExtcolorsOptions
)

@final
class Posterize:
    """Round the channels to multiples of a step before the palette and the
    remap: `min(255, round(v / step) * step)`. This is gifenc `prequantize`,
    except that gifenc does not clamp. The alpha step is applied before
    `one_bit_alpha`, as in gifenc."""

    def __init__(self, *, rgb: int | None = None, alpha: int | None = None, one_bit_alpha: bool | int | None = None) -> None:
        """None means 1, 1, and False."""
    @property
    def rgb(self) -> int:
        """The step of r, g, and b. gifenc's default is 5. 1 makes no change."""
    @property
    def alpha(self) -> int:
        """The step of the alpha. gifenc's default is 10. 1 makes no change."""
    @property
    def one_bit_alpha(self) -> bool | int:
        """True or a threshold, as `PnnOptions.one_bit_alpha`, but it needs no
        `alpha=True` and also works in `apply_palette`. With
        `clear_transparent`, a pixel that it makes transparent is cleared too."""

@final
class DitherOptions:
    """A dither kernel and its options. The kernels and the defaults are those
    of image-q 4."""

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
        """The rules of `DitherOptions` in Node.js: `strength` applies to
        every kernel except "none"; `serpentine`, `min_distance`, and
        `gimp_error` to every kernel except "none" and "riemersma";
        `queue_size` and `propagation` only to "riemersma". An option that
        does not apply raises `ValueError`."""
    @property
    def kernel(self) -> DitherKernel: ...
    @property
    def strength(self) -> float:
        """Multiply the diffused error by this value, from 0 to 1. This is not
        the curve of imagequant `dithering_level`; for about its result, pass
        `(1 - (1 - level) ** 2) * 15 / 16`. Default: 1."""
    @property
    def serpentine(self) -> bool:
        """Alternate the scan direction of rows. Default: True."""
    @property
    def min_distance(self) -> float:
        """Do not diffuse the error of a pixel whose distance to its palette
        color is less than this value. The distance is between the original
        pixel and its palette color, divided by the distance from
        (0, 0, 0, 0) to (255, 255, 255, 255): from 0 to 1, as image-q
        `minimumColorDistanceToDither`. Default: 0."""
    @property
    def gimp_error(self) -> bool:
        """Compute the error as GIMP does (image-q `calculateErrorLikeGIMP`).
        Default: False."""
    @property
    def queue_size(self) -> int:
        """"riemersma" only. An integer of 2 or more. Default: 16."""
    @property
    def propagation(self) -> float:
        """"riemersma" only. 0 or more. Default: 1."""

def extract_palette(
    images: RawImage | Buffer | Sequence[RawImage | Buffer],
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

@final
class NearestColorResult:
    """The result of `nearest_color`."""

    @property
    def index(self) -> int:
        """The index of the nearest palette color. A tie goes to the lowest
        index."""
    @property
    def distance(self) -> float:
        """The raw value of the distance formula, as image-q `calculateRaw`:
        for "euclidean", the square root of the sum of squared differences of
        r, g, b, and a. gifenc gives the squared value."""

def nearest_color(palette: Sequence[ColorInput], color: ColorInput, *, distance: ColorDistance | None = None) -> NearestColorResult:
    """Finds the palette color nearest to `color`. `palette` has 1 or more
    colors. A color with 3 channels has alpha 255, and the distance always
    includes alpha (except "euclidean-bt709-noalpha"). gifenc ignores alpha
    for an `[r, g, b]` color; pass `[c.rgb for c in palette]` for its result.
    """

SWATCH_ROLES: Final[tuple[SwatchRole, ...]]
"""The roles in the order of `Swatches`: the order of node-vibrant 3.2 and 4.
node-vibrant 3.1 iterates in the selection order."""

class Swatch(PaletteColor):
    """A color selected for a role. It can be pickled and copied, as
    `PaletteColor`; `__reduce__` also keeps the text colors and `derived`."""

    @property
    def title_text_color(self) -> str:
        """The color for title text on this color. "node-vibrant": `"#fff"` or
        `"#000"`. "colorthief3": `"#ffffff"` or `"#000000"`."""
    @property
    def body_text_color(self) -> str:
        """The color for body text on this color, in the same form."""
    @property
    def derived(self) -> bool:
        """True when node-vibrant derived the swatch from another role because
        no palette color fit. A derived swatch has population 0 and proportion
        0, and its channels are integers as in node-vibrant's `hex`; its `hsl`
        and text colors come from the unrounded channels, as in node-vibrant."""

@final
class Swatches(Mapping[SwatchRole, Swatch | None]):
    """The swatches. A mapping from the role names, in the order of
    `SWATCH_ROLES`, and also properties with snake_case names. A role is None
    when no color fits it and none can be derived."""

    def __getitem__(self, key: SwatchRole) -> Swatch | None: ...
    def __iter__(self) -> Iterator[SwatchRole]: ...
    def __len__(self) -> int: ...
    def keys(self) -> KeysView[SwatchRole]: ...
    def values(self) -> ValuesView[Swatch | None]: ...
    def items(self) -> ItemsView[SwatchRole, Swatch | None]: ...
    @overload
    def get(self, key: str, default: None = None, /) -> Swatch | None: ...
    @overload
    def get(self, key: str, default: _T, /) -> Swatch | _T: ...
    @property
    def vibrant(self) -> Swatch | None: ...
    @property
    def dark_vibrant(self) -> Swatch | None: ...
    @property
    def light_vibrant(self) -> Swatch | None: ...
    @property
    def muted(self) -> Swatch | None: ...
    @property
    def dark_muted(self) -> Swatch | None: ...
    @property
    def light_muted(self) -> Swatch | None: ...
    def __reduce__(self) -> tuple[object, ...]: ...

@final
class SwatchTargets:
    """The targets and weights of the node-vibrant generator. The defaults are
    those of node-vibrant 4. `target_mutes_saturation` is also the lightness of
    derived muted swatches, as in node-vibrant."""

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
        """None means the node-vibrant 4 default: 0.26, 0.45, 0.55, 0.74,
        0.3, 0.5, 0.7, 0.3, 0.4, 1.0, 0.35, 3, 6.5, 0.5."""
    @property
    def target_dark_luma(self) -> float: ...
    @property
    def max_dark_luma(self) -> float: ...
    @property
    def min_light_luma(self) -> float: ...
    @property
    def target_light_luma(self) -> float: ...
    @property
    def min_normal_luma(self) -> float: ...
    @property
    def target_normal_luma(self) -> float: ...
    @property
    def max_normal_luma(self) -> float: ...
    @property
    def target_mutes_saturation(self) -> float: ...
    @property
    def max_mutes_saturation(self) -> float: ...
    @property
    def target_vibrant_saturation(self) -> float: ...
    @property
    def min_vibrant_saturation(self) -> float: ...
    @property
    def weight_saturation(self) -> float: ...
    @property
    def weight_luma(self) -> float: ...
    @property
    def weight_population(self) -> float: ...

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

def extract_swatches(
    images: RawImage | Buffer | Sequence[RawImage | Buffer],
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

class IndexedImage:
    """An image whose pixels are palette indices."""

    def __init__(self, width: int, height: int, data: Buffer, palette: Sequence[ColorInput]) -> None:
        """`palette` has one item for each color. An index that is not less
        than the palette length raises `InvalidImageError`. The populations
        of `palette` are counted from `data`."""
    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...
    @property
    def palette(self) -> list[PaletteColor]:
        """1 to 256 colors. `population` counts the pixels of this image."""
    @property
    def palette_data(self) -> bytes:
        """r, g, b, a for each color."""
    @property
    def data(self) -> bytes:
        """`width * height` bytes, row-major: the palette index of each pixel."""
    @property
    def quality(self) -> float | None:
        """The quality when `quantize` had `quality_min` or `quality_target`, otherwise None."""
    def __array__(self, dtype: Any = None, copy: bool | None = None) -> Any:
        """Returns the palette indices as a NumPy array with the shape
        `(height, width)` and the type `uint8`. Without a copy, the array is
        read-only and shares the memory of `data`."""
    def __reduce__(self) -> tuple[object, ...]:
        """Pickling and copying keep the pixels, the palette with its
        populations, and `quality`, so a result can come back from a process
        pool. The same version rule as `PaletteColor` applies."""

def remap_palette(image: IndexedImage, order: Sequence[int]) -> IndexedImage:
    """Reorders the palette, as Pillow `remap_palette`: `order[new] = old`.

    - Entries that are not less than the palette length are allowed only
      after the last valid entry, and are ignored (so `list(range(256))` is
      the identity); in another position they raise `ValueError`.
    - A duplicate entry repeats the color, with the pixels at the last
      position, as in Pillow. At most 256 entries.
    - The colors that `order` leaves out are dropped; a pixel that uses one
      raises `ValueError` (Pillow maps it to index 0).

    A caller-made `IndexedImage` gets populations counted from its pixels."""

class ImageQualityError(ValueError):
    """The result does not reach `quality_min`."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
    index: int | None
    quality: float
    """The quality that the result reached, from 0 to 100."""
    quality_min: float
    """The `quality_min` argument."""

@overload
def apply_palette(
    image: RawImage | Buffer,
    palette: Sequence[ColorInput],
    *,
    preset: Preset | None = None,
    dither: DitherKernel | DitherOptions | None = None,
    distance: ColorDistance | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    decode: DecodeOptions | None = None,
    output: Literal["indexed"] | None = None,
) -> IndexedImage:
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
@overload
def apply_palette(
    image: RawImage | Buffer,
    palette: Sequence[ColorInput],
    *,
    preset: Preset | None = None,
    dither: DitherKernel | DitherOptions | None = None,
    distance: ColorDistance | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    decode: DecodeOptions | None = None,
    output: Literal["raw"],
) -> RawImage: ...
@overload
def apply_palette(
    image: RawImage | Buffer,
    palette: Sequence[ColorInput],
    *,
    preset: Preset | None = None,
    dither: DitherKernel | DitherOptions | None = None,
    distance: ColorDistance | None = None,
    clear_transparent: bool | None = None,
    posterize: Posterize | None = None,
    decode: DecodeOptions | None = None,
    output: EncodeOptions,
) -> bytes: ...
@overload
def quantize(
    image: RawImage | Buffer,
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
    output: Literal["indexed"] | None = None,
) -> IndexedImage:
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
@overload
def quantize(
    image: RawImage | Buffer,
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
    output: Literal["raw"],
) -> RawImage: ...
@overload
def quantize(
    image: RawImage | Buffer,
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
    output: EncodeOptions,
) -> bytes: ...

def _palette_color(r: int, g: int, b: int, a: int = 255, population: int = 0, proportion: float = 0.0) -> PaletteColor: ...
def _swatch(
    r: int,
    g: int,
    b: int,
    population: int,
    proportion: float,
    h: float,
    s: float,
    l: float,
    title_text_color: str,
    body_text_color: str,
    derived: bool,
) -> Swatch: ...
def _swatches(items: Sequence[Swatch | None]) -> Swatches: ...
def _indexed_image(width: int, height: int, data: bytes, palette_data: bytes, quality: float | None = None) -> IndexedImage: ...

__all__ = [
    "DEFAULT_MAX_PIXELS",
    "FORMAT_SUPPORT",
    "SWATCH_ROLES",
    "WEB_PALETTE",
    "ColorDistance",
    "ColorInput",
    "CompareResult",
    "DecodedImage",
    "DecodeOptions",
    "DetectedFormat",
    "DitherKernel",
    "DitherOptions",
    "EncodeOptions",
    "ExtcolorsOptions",
    "FormatSupport",
    "HashAlgorithm",
    "HashSpec",
    "HashWavelet",
    "Hsl",
    "ImageFormat",
    "ImageDecodeError",
    "ImageEncodeError",
    "ImageHash",
    "ImageInfo",
    "ImageLimitError",
    "ImageQualityError",
    "ImageSizeMismatchError",
    "IndexedImage",
    "InvalidImageError",
    "JpegEncodeOptions",
    "JpegInfo",
    "MmcqOptions",
    "NearestColorResult",
    "PaletteAlgorithm",
    "PaletteAlgorithmName",
    "PaletteColor",
    "PngDecodeOptions",
    "PngEncodeOptions",
    "PngInfo",
    "PnnOptions",
    "Posterize",
    "Preset",
    "RawImage",
    "Rect",
    "ResizeFilter",
    "ResizeFit",
    "Rgb",
    "RgbQuantOptions",
    "SsimResult",
    "Swatch",
    "SwatchRole",
    "SwatchTargets",
    "Swatches",
    "UnsupportedFormatError",
    "WuOptions",
    "alpha_bounds",
    "apply_palette",
    "compare_images",
    "crop",
    "decode",
    "decode_file",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "encode",
    "extract_palette",
    "extract_swatches",
    "hash_distance",
    "hash_image",
    "nearest_color",
    "quantize",
    "read_image_info",
    "read_image_info_file",
    "remap_palette",
    "resize",
    "resize_dimensions",
    "select_swatches",
    "ssim",
    "supported_formats",
]
