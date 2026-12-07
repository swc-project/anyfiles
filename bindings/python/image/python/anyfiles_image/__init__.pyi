import os
from typing import BinaryIO, Final, Literal, Sequence, final, overload

# Any object that supports the buffer protocol: bytes, bytearray, memoryview,
# or an array, for example a NumPy array.
from typing_extensions import Buffer

ImageFormat = Literal[
    "png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"
]

class UnsupportedFormatError(ValueError):
    """The format is unknown, has no implementation of the operation, or is not allowed."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None

class ImageDecodeError(ValueError):
    """The data is not a valid file of its format."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None

class ImageEncodeError(ValueError):
    """The encoder cannot encode the image with the options."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None

class ImageLimitError(ValueError):
    """The image has more pixels than `max_pixels` allows."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None

class InvalidImageError(ValueError):
    """The dimensions or the pixel data of a raw image are not valid."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None

class ImageSizeMismatchError(ValueError):
    """The two images have different dimensions."""

    format: ImageFormat | None
    input: Literal["a", "b"] | None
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
        """The image has an alpha channel or a tRNS chunk."""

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
        orientation: Literal["apply", "ignore"] | None = "apply",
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
    def orientation(self) -> Literal["apply", "ignore"]:
        """"apply" or "ignore"."""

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
        color_type: Literal["rgba", "rgb", "gray", "gray-alpha", "auto"] | None = "rgba",
        compression: Literal["none", "fastest", "fast", "balanced", "high"] | None = "balanced",
        filter: Literal["adaptive", "none", "sub", "up", "average", "paeth"] | None = None,
        background: Sequence[int] | None = None,
    ) -> None: ...
    @property
    def format(self) -> Literal["png"]:
        """The output format, "png"."""

    @property
    def color_type(self) -> Literal["rgba", "rgb", "gray", "gray-alpha", "auto"]:
        """The color type of the file."""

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
    the format has a decoder and is in `formats`.
    """

def encode(image: RawImage, options: EncodeOptions) -> bytes:
    """Encodes a raw image in the format that `options` selects."""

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

    Each input is a `RawImage` or an encoded file.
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

    Each input is a `RawImage` or an encoded file. The images must have the
    same size, and each side must be 11 pixels or more.
    """

ResizeFit = Literal["fill", "inside", "outside"]
ResizeFilter = Literal["box", "nearest"]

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
    """Resizes an image that is a `RawImage` or an encoded file.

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
    """Copies the pixels in `rect` to a new image. The input is a `RawImage` or
    an encoded file.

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

    The input is a `RawImage` or an encoded file.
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

    The input is a `RawImage` or an encoded file.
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

__all__ = [
    "DEFAULT_MAX_PIXELS",
    "FORMAT_SUPPORT",
    "CompareResult",
    "DecodedImage",
    "DecodeOptions",
    "DetectedFormat",
    "EncodeOptions",
    "FormatSupport",
    "HashAlgorithm",
    "HashSpec",
    "HashWavelet",
    "ImageFormat",
    "ImageDecodeError",
    "ImageEncodeError",
    "ImageHash",
    "ImageInfo",
    "ImageLimitError",
    "ImageSizeMismatchError",
    "InvalidImageError",
    "JpegEncodeOptions",
    "JpegInfo",
    "PngDecodeOptions",
    "PngEncodeOptions",
    "PngInfo",
    "RawImage",
    "Rect",
    "ResizeFilter",
    "ResizeFit",
    "SsimResult",
    "UnsupportedFormatError",
    "alpha_bounds",
    "compare_images",
    "crop",
    "decode",
    "decode_file",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "encode",
    "hash_distance",
    "hash_image",
    "read_image_info",
    "read_image_info_file",
    "resize",
    "ssim",
    "supported_formats",
]
