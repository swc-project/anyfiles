# Design: image codec and image comparison

Status: PNG is implemented in the Rust crate and in both bindings (steps 1
to 6 of "Implementation order"). The other formats are proposals.

This document designs the decode, encode, and comparison API of the image
family. The first version replaces two npm packages:

- [`pngjs`](https://github.com/pngjs/pngjs) 7.0.0: a PNG decoder and encoder
  in JavaScript.
- [`pixelmatch`](https://github.com/mapbox/pixelmatch) 8.0.0: a pixel-level
  image comparison library in JavaScript.

The first version supports PNG only. Later versions add most of the formats
that `detect` identifies today: JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, TIFF,
BMP, ICO, and QOI. For this reason, the API is not specific to PNG. A new
format adds no function. It adds a value of the `format` option and,
when necessary, a set of options for that format.

Visual regression tools use pngjs and pixelmatch together. A typical test
reads two PNG files, compares the pixels, and writes a diff image:

```js
import fs from 'node:fs'
import { PNG } from 'pngjs'
import pixelmatch from 'pixelmatch'

const img1 = PNG.sync.read(fs.readFileSync('expected.png'))
const img2 = PNG.sync.read(fs.readFileSync('actual.png'))
const { width, height } = img1
const diff = new PNG({ width, height })

const count = pixelmatch(img1.data, img2.data, diff.data, width, height, {
  threshold: 0.1,
})

fs.writeFileSync('diff.png', PNG.sync.write(diff))
```

With the proposed API, the same test is one native call that does not block
the event loop:

```js
import fs from 'node:fs/promises'
import { compareImages } from '@swc/anyformat-image'

const result = await compareImages(
  await fs.readFile('expected.png'),
  await fs.readFile('actual.png'),
  { threshold: 0.1, diff: { format: 'png' } },
)

if (result.diffEncoded) await fs.writeFile('diff.png', result.diffEncoded)
```

When the library supports WebP, the same call compares a PNG baseline with a
WebP screenshot. The code does not change.

## Goals

1. Decode an image file to pixels and encode pixels to an image file, with
   one API for all formats.
2. Compare two images with the algorithm of pixelmatch. The diff count and
   the diff image are byte-identical to the selected pixelmatch version.
3. Compare two encoded files in one native call: decode, compare, and encode
   the diff image.
4. Run the work off the JavaScript main thread. Every Node.js function has an
   asynchronous form.
5. Give the same API in Node.js and Python.
6. Make the migration from pngjs and pixelmatch mechanical: the comparison
   options have the same names and defaults as pixelmatch 8.
7. Add a format, a pixel format, or animation support later without a
   breaking change.

## Non-goals for the first version

- Formats other than PNG. The API is ready for them, and "Format roadmap"
  lists them.
- The stream API of pngjs (`new PNG()` as a `Stream`, `parse`, `pack`,
  events). Node.js users can read the full file with `fs.readFile`.
- `bitblt` and `adjustGamma` of pngjs. See "Later work".
- Pixel formats other than 8-bit RGBA, for example 16-bit output
  (`skipRescale` in pngjs) or RGB input (`inputHasAlpha: false`).
- Animation frames. The decoder returns the primary image only.
- Color management. The decoder does not convert ICC profiles.
- A drop-in shim with the pngjs or pixelmatch call signature. See "Open
  questions".
- A browser or WebAssembly build.

## Overview of the API

| Purpose                      | Node.js (async / sync)                | Python             | Replaces                  |
| ---------------------------- | ------------------------------------- | ------------------ | ------------------------- |
| Read the header and metadata | `readImageInfo` / `readImageInfoSync` | `read_image_info`  | `metadata` event of pngjs |
| Decode a file to pixels      | `decode` / `decodeSync`               | `decode`           | `PNG.sync.read`, `parse`  |
| Encode pixels to a file      | `encode` / `encodeSync`               | `encode`           | `PNG.sync.write`, `pack`  |
| Compare two images or files  | `compareImages` / `compareImagesSync` | `compare_images`   | pngjs + pixelmatch        |
| List the supported formats   | `formatSupport` (constant)            | `FORMAT_SUPPORT`   |                           |

The existing `detect` stays. `detect` checks only the signature in the first
bytes. `readImageInfo` parses the headers and validates them.

The names follow the rules of the repository:

- A Node.js function without the `Sync` suffix returns a `Promise`. The
  `Sync` form returns the value directly.
- Python has one synchronous function for each pair. The function releases
  the GIL while it works, so `asyncio.to_thread` and thread pools can run it in
  parallel.
- Node.js names use camelCase. Python names use snake_case.

### Format identifiers

The `format` values are the stable identifiers of `ImageFormat` that `detect`
returns: `'png'`, `'jpeg'`, `'gif'`, `'webp'`, `'avif'`, `'heic'`, `'jxl'`,
`'tiff'`, `'bmp'`, `'ico'`, and `'qoi'`. The API uses no other names for
formats.

```ts
export type ImageFormat =
  | 'png' | 'jpeg' | 'gif' | 'webp' | 'avif' | 'heic'
  | 'jxl' | 'tiff' | 'bmp' | 'ico' | 'qoi'
```

### Format support

A format can have detection without a decoder or an encoder. The support can
also depend on the installed packages (see "Optional codec packages").
`formatSupport` tells which operations are available at run time:

```ts
export interface FormatSupport {
  format: ImageFormat
  mimeType: string
  readInfo: boolean
  decode: boolean
  encode: boolean
}

export const formatSupport: readonly FormatSupport[]
```

The list contains every format that `detect` identifies. In the first
version, only `png` has `readInfo`, `decode`, and `encode` set to `true`.

## Data model

### `RawImage`

A `RawImage` is a decoded image: pixels in memory, not an encoded file.

```ts
export type PixelFormat = 'rgba8'

export interface RawImage<D extends Uint8Array | Uint8ClampedArray = Uint8Array | Uint8ClampedArray> {
  width: number
  height: number
  /** Default: 'rgba8'. */
  pixelFormat?: PixelFormat
  data: D
}
```

`rgba8` is 8-bit RGBA, non-premultiplied, sRGB, row-major, with no padding
between rows. The length of `data` is `width * height * 4`.

The interface is structural, not a class. This shape has three advantages:

- A pngjs `PNG` object matches it, so a migration can be gradual.
- A browser or `node-canvas` `ImageData` object matches it.
- `Buffer` is a `Uint8Array`, so a `Buffer` is valid `data`.

`pixelFormat` is optional, so that objects without it are `rgba8`. Functions
that return pixels always set `pixelFormat` and return `data` as a `Buffer`
(`RawImage<Buffer>`). `width` and `height` must be integers from 1 to
2^31 - 1.

Later versions can add pixel formats, for example `'rgba16'`
(`Uint16Array`) or `'rgbaf32'` (`Float32Array`) for HDR images. The default
stays `'rgba8'`, so this is not a breaking change. See "Later work".

In Python, `RawImage` is a frozen class:

```python
@final
class RawImage:
    def __init__(
        self, width: int, height: int, data: Buffer, pixel_format: Literal["rgba8"] = "rgba8"
    ) -> None: ...
    width: int
    height: int
    pixel_format: Literal["rgba8"]
    data: bytes
```

In the stubs of this document, `Buffer` is any object that supports the
buffer protocol: `bytes`, `bytearray`, `memoryview`, or a C-contiguous NumPy
`uint8` array. The functions use `bytes` without a copy. They copy other
objects once with `memoryview(obj).tobytes()`, because the limited API of
Python 3.10 (`abi3-py310`) has no buffer protocol functions. The constructor
validates the length. A Pillow image converts with
`RawImage(img.width, img.height, img.convert("RGBA").tobytes())`.

### `ImageInfo`

`ImageInfo` describes an encoded file. It has fields that all formats have,
and fields for one format. The `format` field selects the type:

```ts
interface ImageInfoBase {
  format: ImageFormat
  mimeType: string
  /** The width that the file stores, before the orientation is applied. */
  width: number
  /** The height that the file stores, before the orientation is applied. */
  height: number
  /** True when the image has an alpha channel or transparent pixels. */
  hasAlpha: boolean
  /** The number of frames, pages, or sub-images. 1 for a still image. */
  frameCount: number
  /** The EXIF orientation from 1 to 8. 1 when the file has no orientation. */
  orientation: number
  /** True when the file contains an ICC profile. */
  hasIccProfile: boolean
}

export type PngColorType = 'gray' | 'gray-alpha' | 'rgb' | 'rgba' | 'indexed'

export interface PngInfo extends ImageInfoBase {
  format: 'png'
  /** The bit depth of each sample: 1, 2, 4, 8, or 16. */
  bitDepth: number
  colorType: PngColorType
  interlaced: boolean
  /** The value of the gAMA chunk, or null when the file has no gAMA chunk. */
  gamma: number | null
}

/** The info of a format that has no format-specific fields yet. */
export interface OtherImageInfo extends ImageInfoBase {
  format: Exclude<ImageFormat, 'png'>
}

export type ImageInfo = PngInfo | OtherImageInfo
```

When a format gets its own fields, for example `JpegInfo` with
`progressive` and `colorModel`, the format moves from `OtherImageInfo` to
its own interface. Code that narrows with `info.format === 'png'` continues
to work.

In Python, `ImageInfo` is a frozen class, and `PngInfo` is a subclass of it.
Code narrows with `isinstance(info, PngInfo)`.

## Decode and encode

### Read the header and metadata

```ts
export interface ReadImageInfoOptions {
  /** Accept only these formats. Default: every format that `detect` identifies. */
  formats?: ImageFormat[]
}

export function readImageInfo(data: Uint8Array, options?: ReadImageInfoOptions): Promise<ImageInfo>
export function readImageInfoSync(data: Uint8Array, options?: ReadImageInfoOptions): ImageInfo
```

The function parses the headers and the metadata. It does not decompress
the pixel data. It can read the full file to count frames, for example the
frames of a GIF file. Use it to check the format and the dimensions before
a full decode.

The goal is that `readImageInfo` reads every format that `detect`
identifies, also formats that have no decoder. Then it also replaces packages
such as `image-size`. The first version reads PNG only.

### Decode

```ts
export interface DecodeOptions {
  /**
   * Accept only these formats. A file of another format fails with
   * ERR_UNSUPPORTED_FORMAT. Use this option for untrusted input, to limit the
   * code that parses it. Default: every format that has a decoder.
   */
  formats?: ImageFormat[]
  /**
   * The maximum value of width * height. A larger image fails with
   * ERR_IMAGE_LIMIT before the decoder allocates the pixel buffer.
   * Default: 268435456 (16384 * 16384).
   */
  maxPixels?: number
  /**
   * 'apply' rotates and flips the pixels as the EXIF orientation tells, as
   * browsers do. 'ignore' returns the pixels as the file stores them.
   * Default: 'apply'.
   */
  orientation?: 'apply' | 'ignore'
  /** Default: 'rgba8'. Only 'rgba8' is available in the first version. */
  pixelFormat?: PixelFormat
  /** Options for PNG files. The decoder ignores them for other formats. */
  png?: {
    /** Verify the CRC of each chunk. Default: true. Same as `checkCRC` of pngjs. */
    checkCrc?: boolean
  }
}

export interface DecodedImage extends RawImage<Buffer> {
  pixelFormat: PixelFormat
  info: ImageInfo
}

export function decode(data: Uint8Array, options?: DecodeOptions): Promise<DecodedImage>
export function decodeSync(data: Uint8Array, options?: DecodeOptions): DecodedImage
```

The decoder detects the format with `detect`. The caller does not give the
format. Options for one format are under the key of that format, because the
caller can decode a file without knowledge of its format.

`DecodedImage` matches `RawImage`, so the result goes directly to `encode` or
`compareImages`. The file metadata is in `info`, not on the top level, so it
does not mix with the pixel data. When the decoder applies an orientation
from 5 to 8, the `width` and `height` of the result are the `height` and
`width` of `info`.

For a file with more than one frame, page, or sub-image, the decoder returns
the primary image:

| Format              | Primary image                                  |
| ------------------- | ---------------------------------------------- |
| APNG, GIF, WebP     | The default image or the first frame           |
| TIFF                | The first page                                 |
| ICO                 | The largest image; at equal size, the deepest  |
| AVIF, HEIC          | The primary item                               |

#### Conversion to `rgba8`

All decoders convert to `rgba8` with the same rules. For PNG, the rules give
the same pixels as `PNG.sync.read` of pngjs:

- Gray, gray-alpha, RGB, and indexed pixels expand to RGBA. Transparency
  information, for example the PNG `tRNS` chunk, sets the alpha. In a gray or
  RGB PNG image, a pixel that `tRNS` makes transparent becomes `0, 0, 0, 0`,
  as in pngjs.
- A sample with N bits scales to 8 bits with
  `floor(v * 255 / (2^N - 1) + 0.5)`. For 16-bit samples, this rounds; it
  does not take the high byte.
- CMYK pixels (JPEG and TIFF) convert to RGB without a color profile.
- Premultiplied alpha (for example, some TIFF files) converts to
  non-premultiplied alpha.
- The decoder does not apply gamma or ICC profiles. The PNG `gAMA` value is
  in `info.gamma`, and `info.hasIccProfile` tells if a profile exists.

PNG result: for each of the 162 valid files of PngSuite,
`decodeSync(file).data` is byte-identical to `PNG.sync.read(file).data`. The
corrupted file `xdtn0g01.png` has no `IDAT` chunk. pngjs returns zero pixels
for it, and this decoder reports `ERR_IMAGE_DECODE`.

### Encode

The caller selects the format of the output, so the encode options are one
object for each format. The `format` field selects the type:

```ts
interface EncodeOptionsBase {
  /**
   * The background color for an output without alpha. The encoder blends
   * each pixel with this color. Default: [255, 255, 255]. Same as `bgColor`
   * of pngjs.
   */
  background?: [number, number, number]
}

export interface PngEncodeOptions extends EncodeOptionsBase {
  format: 'png'
  /**
   * The color type of the file. Default: 'rgba', as in pngjs.
   * 'auto' selects the smallest color type that keeps every pixel unchanged.
   */
  colorType?: 'rgba' | 'rgb' | 'gray' | 'gray-alpha' | 'auto'
  /** Default: 'balanced'. */
  compression?: 'none' | 'fastest' | 'fast' | 'balanced' | 'high'
  /** The scanline filter. Default: the filter that suits the compression level. */
  filter?: 'adaptive' | 'none' | 'sub' | 'up' | 'average' | 'paeth'
}

export type EncodeOptions = PngEncodeOptions

export function encode(image: RawImage, options: EncodeOptions): Promise<Buffer>
export function encodeSync(image: RawImage, options: EncodeOptions): Buffer
```

A new format adds a member to the `EncodeOptions` union, for example:

```ts
export interface JpegEncodeOptions extends EncodeOptionsBase {
  format: 'jpeg'
  /** From 1 to 100. */
  quality?: number
  progressive?: boolean
  chromaSubsampling?: '4:4:4' | '4:2:2' | '4:2:0'
}

export interface WebpEncodeOptions extends EncodeOptionsBase {
  format: 'webp'
  lossless?: boolean
  quality?: number
}
```

PNG notes:

- `'rgb'`, `'gray'`, and `'gray-alpha'` can lose data. They use the same
  formulas as pngjs: alpha removal is
  `round((1 - a) * background + a * color)`, and gray is
  `trunc((r + g + b) / 3)`. A file that pngjs and this encoder make from the
  same pixels decodes to the same pixels.
- `'auto'` never loses data. It selects `'indexed'` when the image has 256
  colors or fewer, `'gray'` or `'gray-alpha'` when `r == g == b` for every
  pixel, and `'rgb'` when every alpha is 255. Otherwise it selects `'rgba'`.
- The encoded bytes are not identical to the bytes of pngjs, because the
  deflate implementation is different. The decoded pixels are identical.
- `compression` selects a zlib level: `'none'` 0, `'fastest'` 1, `'fast'` 3,
  `'balanced'` 6, and `'high'` 9. The encoder compresses chunks of the data
  on several threads (see "Implementation notes"). The output does not
  depend on the number of threads.
- The option names are not the pngjs names (`deflateLevel`,
  `deflateStrategy`, `filterType`). The zlib parameters of pngjs do not map
  directly to the Rust deflate implementation. The migration table below maps
  the common values.

## Comparison API

### Algorithms

pixelmatch changed its color metric in version 8. Snapshot thresholds that a
project tuned for one version do not give the same results with another
version. The `algorithm` option selects the behavior of one pixelmatch
version, so a project can migrate without new baselines.

| `algorithm`     | Same results as        | Color metric | Background of semi-transparent pixels |
| --------------- | ---------------------- | ------------ | ------------------------------------- |
| `'pixelmatch8'` | pixelmatch 8.0.0       | OKLab HyAB   | Checkerboard (hash), or white         |
| `'pixelmatch7'` | pixelmatch 7.2.0       | YIQ          | Checkerboard (pattern), or white      |
| `'pixelmatch6'` | pixelmatch 5.x and 6.x | YIQ          | White                                 |

The default is `'pixelmatch8'`. pixelmatch 7.0 and 7.1 have the same results
as `'pixelmatch7'` with `checkerboard: true`, but this must be confirmed by
the parity tests.

### Inputs

```ts
export type ImageInput = RawImage | Uint8Array
```

Each input of `compareImages` is a `RawImage` or an encoded file. The
function tells them apart with `ArrayBuffer.isView`: a typed array is an
encoded file, and other objects are `RawImage` objects. The function decodes
an encoded file with the `decode` option. The two inputs can have different
formats, for example a PNG baseline and a WebP screenshot.

When both inputs are encoded files, the decoded pixels stay in Rust memory.
No pixel buffer goes to JavaScript.

### Options and result

The comparison option names and defaults are the names and defaults of
pixelmatch 8. Code can pass an existing pixelmatch options object without
changes.

```ts
export interface CompareOptions {
  /** Default: 'pixelmatch8'. */
  algorithm?: 'pixelmatch8' | 'pixelmatch7' | 'pixelmatch6'
  /** From 0 to 1. Default: 0.1. */
  threshold?: number
  /** Count anti-aliased pixels as differences. Default: false. */
  includeAA?: boolean
  /** The opacity of unchanged pixels in the diff image. Default: 0.1. */
  alpha?: number
  /** Default: [255, 255, 0]. */
  aaColor?: [number, number, number]
  /** Default: [255, 0, 0]. */
  diffColor?: [number, number, number]
  /** The color of pixels that are darker in the second image. Default: diffColor. */
  diffColorAlt?: [number, number, number] | null
  /** Draw the diff on a transparent background. Default: false. */
  diffMask?: boolean
  /** Ignored by 'pixelmatch6'. Default: true. */
  checkerboard?: boolean
  /** Also calculate the largest diff count in any N x N window. Default: null. */
  windowSize?: number | null
  /** One byte for each pixel. The comparison skips pixels with a non-zero value. */
  ignoreMask?: Uint8Array | Uint8ClampedArray | null
  /** The decode options for inputs that are encoded files. */
  decode?: DecodeOptions
  /**
   * The diff output. 'raw' returns the diff image in `diffImage`. Encode
   * options return an encoded file in `diffEncoded`. Default: null (no diff
   * output).
   */
  diff?: 'raw' | EncodeOptions | null
}

export interface Rect {
  x: number
  y: number
  width: number
  height: number
}

export interface CompareResult {
  width: number
  height: number
  /** The number of different pixels. This is the return value of pixelmatch without windowSize. */
  diffPixels: number
  /** The number of different pixels that the comparison ignored as anti-aliasing. */
  antialiasedPixels: number
  /**
   * The largest number of different pixels in any windowSize x windowSize
   * window. This is the return value of pixelmatch with windowSize.
   * null when windowSize is not set.
   */
  windowDiffPixels: number | null
  /** The smallest rectangle that contains all different pixels, or null when diffPixels is 0. */
  diffBounds: Rect | null
  /** The diff image when `diff` is 'raw'. Otherwise null. */
  diffImage: RawImage<Buffer> | null
  /** The encoded diff image when `diff` is encode options. Otherwise null. */
  diffEncoded: Buffer | null
}

export function compareImages(a: ImageInput, b: ImageInput, options?: CompareOptions): Promise<CompareResult>
export function compareImagesSync(a: ImageInput, b: ImageInput, options?: CompareOptions): CompareResult
```

Differences from pixelmatch:

- The function takes images or encoded files, not raw buffers with a
  separate width and height. The function checks that `data.length` is
  `width * height * 4`.
- The function returns a result object, not a number. `diffPixels` always
  holds the total count. The windowed count is in `windowDiffPixels`, so one
  call gives both values.
- The function makes the diff image. It does not write into a buffer of the
  caller. The asynchronous form runs on another thread, and a write into a
  JavaScript buffer from that thread is not safe. One allocation for each call
  is small compared with the comparison. The Rust API can write into a buffer
  of the caller (see "Rust API").
- `antialiasedPixels` and `diffBounds` are new. The comparison calculates them
  at almost no cost. `diffBounds` lets a tool crop the diff image or put a
  frame around the change.

The values of `diffPixels`, `windowDiffPixels`, and the bytes of `diffImage`
are identical to the selected pixelmatch version when pixelmatch writes into a
`Uint8Array` or a `Buffer`. pixelmatch can write different values into a
`Uint8ClampedArray`, because JavaScript rounds and clamps for that type but
truncates for `Uint8Array`. The diff image of this API follows the
`Uint8Array` behavior, which is the behavior with pngjs.

When both inputs are byte-identical encoded files and `diff` is null, the
function reads only the header of one file and returns `diffPixels: 0`. In
this case, it does not find errors in the image data.

## Errors

Node.js errors have a `code` property. Python errors are subclasses of
`ValueError`. Decode and encode errors also have a `format` property
(`format` attribute in Python).

| Condition                                                       | Node.js `code`            | Python exception          |
| --------------------------------------------------------------- | ------------------------- | ------------------------- |
| The format is unknown, has no decoder or encoder, or is not in `formats` | `ERR_UNSUPPORTED_FORMAT` | `UnsupportedFormatError` |
| The data is not a valid file of its format, or a check fails    | `ERR_IMAGE_DECODE`        | `ImageDecodeError`        |
| The encoder cannot encode the image with the options            | `ERR_IMAGE_ENCODE`        | `ImageEncodeError`        |
| The image is larger than `maxPixels`                            | `ERR_IMAGE_LIMIT`         | `ImageLimitError`         |
| `data.length` does not match the size, or a bad size            | `ERR_INVALID_IMAGE`       | `InvalidImageError`       |
| The two images have different dimensions                        | `ERR_IMAGE_SIZE_MISMATCH` | `ImageSizeMismatchError`  |
| An option has a bad value                                       | `ERR_INVALID_ARG_VALUE`   | `ValueError`              |
| An argument has a bad type                                      | `ERR_INVALID_ARG_TYPE` (a `TypeError`) | `TypeError`  |

`ERR_IMAGE_SIZE_MISMATCH` errors also have the properties `expected` and
`actual`, each with `width` and `height`. In Python, `expected` and `actual`
are `(width, height)` tuples. A test tool can show the two sizes without
parsing the message.

The asynchronous Node.js functions report every error as a rejected promise,
also an argument error that the function finds before it starts the work.

## Python API

The Python API has the same functions, options, and results. The options are
keyword-only arguments.

```python
from pathlib import Path

from anyformat_image import PngEncodeOptions, compare_images

result = compare_images(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
    threshold=0.1,
    diff=PngEncodeOptions(),
)

if result.diff_encoded is not None:
    Path("diff.png").write_bytes(result.diff_encoded)
```

The type stub:

```python
ImageFormat = Literal["png", "jpeg", "gif", "webp", "avif", "heic", "jxl", "tiff", "bmp", "ico", "qoi"]

FORMAT_SUPPORT: tuple[FormatSupport, ...]

def read_image_info(data: Buffer, *, formats: Sequence[ImageFormat] | None = None) -> ImageInfo: ...

def decode(
    data: Buffer,
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int = 268435456,
    orientation: Literal["apply", "ignore"] = "apply",
    pixel_format: Literal["rgba8"] = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage: ...

def encode(image: RawImage, options: PngEncodeOptions) -> bytes: ...

def compare_images(
    a: RawImage | Buffer,
    b: RawImage | Buffer,
    *,
    algorithm: Literal["pixelmatch8", "pixelmatch7", "pixelmatch6"] = "pixelmatch8",
    threshold: float = 0.1,
    include_aa: bool = False,
    alpha: float = 0.1,
    aa_color: tuple[int, int, int] = (255, 255, 0),
    diff_color: tuple[int, int, int] = (255, 0, 0),
    diff_color_alt: tuple[int, int, int] | None = None,
    diff_mask: bool = False,
    checkerboard: bool = True,
    window_size: int | None = None,
    ignore_mask: Buffer | None = None,
    decode: DecodeOptions | None = None,
    diff: Literal["raw"] | PngEncodeOptions | None = None,
) -> CompareResult: ...
```

Differences from Node.js, as the binding rules require:

- `null` is `None`. Objects are frozen classes with the same fields in
  snake_case.
- Nested option objects are frozen classes with keyword-only constructors:
  `DecodeOptions` (for the `decode` argument of `compare_images`),
  `PngDecodeOptions`, and `PngEncodeOptions`. The class
  selects the format, so `PngEncodeOptions` has no `format` field. A new
  format adds a class, for example `JpegEncodeOptions`, and `encode` accepts
  a union of the classes.
- `DecodedImage` is a subclass of `RawImage` (PyO3 `extends`), so
  `compare_images` and `encode` accept it directly.
- `compare_images` tells the inputs apart with `isinstance(x, RawImage)`.
  Any other object must support the buffer protocol and is an encoded file.

## Rust API

The family crate `anyformat_image` holds all logic. The bindings only convert
types.

```rust
/// A pixel format of a raw image.
#[non_exhaustive]
pub enum PixelFormat {
    /// 8-bit RGBA, non-premultiplied.
    Rgba8,
}

/// An owned raw image.
pub struct RawImage {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Vec<u8>,
}

/// A borrowed raw image.
#[derive(Clone, Copy)]
pub struct RawImageRef<'a> {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: &'a [u8],
}

impl<'a> RawImageRef<'a> {
    /// Checks the dimensions and the length of `data`.
    pub fn new(width: u32, height: u32, pixel_format: PixelFormat, data: &'a [u8]) -> Result<Self, ImageError>;
}

pub fn read_info(data: &[u8], options: &ReadInfoOptions) -> Result<ImageInfo, ImageError>;
pub fn decode(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError>;
pub fn encode(image: RawImageRef<'_>, options: &EncodeOptions) -> Result<Vec<u8>, ImageError>;

/// Encode options for one format.
#[non_exhaustive]
pub enum EncodeOptions {
    Png(png::PngEncodeOptions),
}

pub mod compare {
    /// Compares two raw images.
    pub fn compare(
        a: RawImageRef<'_>,
        b: RawImageRef<'_>,
        output: Option<&mut [u8]>,
        options: &CompareOptions<'_>,
    ) -> Result<CompareResult, ImageError>;

    /// Compares raw images or encoded files, and makes the diff output.
    /// Both bindings call this function.
    pub fn compare_images(
        a: ImageInput<'_>,
        b: ImageInput<'_>,
        options: &CompareImagesOptions<'_>,
    ) -> Result<CompareImagesResult, ImageError>;
}
```

- Each format has a public module for its option and info types and its
  codec (`anyformat_image::png`). The codec functions are `pub(crate)`.
- `decode` dispatches on the result of `detect`. `encode` dispatches on the
  `EncodeOptions` variant.
- Later, each codec can be behind a Cargo feature of the same name (`png`,
  `jpeg`, ...). The bindings enable the features of the formats that they
  ship, and `formatSupport` reports the enabled features. PNG has no feature
  yet.
- The options structs and enums are `#[non_exhaustive]`, so a new option or
  format is not a breaking change. The options structs implement `Default`.
- `compare` writes into `output` when it is `Some`. The bindings allocate the
  buffer. Rust callers can reuse one buffer for many comparisons.
- `ImageError` is an enum that the bindings map to the codes in "Errors".

### Implementation notes

- **Codec crates.** Use the codec crate of each format directly, not the
  `image` crate. Direct use gives control over the conversion rules (for
  example the 16-bit rounding of pngjs), over the Cargo features, and over the
  binary size.
- **PNG codec.** Decode with the [`png`](https://crates.io/crates/png) crate
  of the image-rs project (0.18 at the time of writing). It supports every
  color type, bit depth, and interlace mode, it is fuzzed, and it sets
  `#![forbid(unsafe_code)]`. Do not use `Transformations::STRIP_16`,
  because that transformation takes the high byte and does not round.
  Compare `zune-png` in the benchmarks before the final decision. The
  decoder spends most of its time in `fdeflate`, which was as fast as
  libdeflate on the measured files.
- **PNG encoder.** The encoder writes the chunks itself, because the encoder
  of the `png` crate runs on one thread. The scanline filters run in bands of
  rows on the thread pool. The adaptive filter selects, for each row, the
  filter with the smallest sum of absolute values, as libpng and the `png`
  crate do. The zlib stream is made in 256 KiB chunks on the thread pool with
  [`zlib-rs`](https://crates.io/crates/zlib-rs) through `flate2`, with the
  method of pigz: each chunk uses the last 32 KiB of the previous chunk as
  its dictionary and ends with a sync flush.
- **Comparison.** Port pixelmatch (ISC license) to Rust. Keep the license
  notice in the source file. Each algorithm is a separate module, because the
  three versions differ in the color metric, the background, and the
  anti-aliasing detector.
- **Bit-exact floating point.** pixelmatch 8 uses `f64` lookup tables, which
  JavaScript fills with `Math.pow` and `Math.cbrt`. The result of these
  functions can differ by one ULP between platforms. Generate the tables once
  with a script that runs pixelmatch in Node.js, and commit them as Rust
  constants. For `cbrt` of small values, which pixelmatch calculates at run
  time, use the [`libm`](https://crates.io/crates/libm) crate. V8 and `libm`
  both use the FreeBSD implementation; the parity tests must confirm that the
  results are identical. Keep the order of the arithmetic operations of the
  JavaScript code, and convert to integers with the same truncation as
  `| 0` and `>>>`.
- **SIMD.** The filters and the row comparisons are plain loops that the
  compiler vectorizes. If a profile shows that explicit SIMD is necessary,
  use `swc_next_simd`, for example for the gray background of the diff image
  or the YIQ metric. The OKLab metric uses a cache and lookup tables, so it
  stays scalar.
- **Threads.** The Node.js asynchronous functions use napi-rs `AsyncTask` on
  the libuv thread pool. Inside one call, the Rust code uses the global
  rayon thread pool, which has one thread for each CPU core:
  - `compare` splits the image into bands of 16384 pixels. The
    anti-aliasing detector only reads the inputs, so the bands are
    independent. Each thread has its own metric cache, and the counts and
    the bounds are merged at the end. Images with one band run on the
    calling thread.
  - The PNG encoder filters and compresses in parallel (see above).
  - `compareImages` decodes two encoded inputs on two threads.
  - Inflate is sequential, so one decode uses one thread.

  The `RAYON_NUM_THREADS` environment variable limits the pool. See "Open
  questions".
- **Input buffers of asynchronous calls.** The asynchronous functions do not
  copy the input buffers. The caller must not change an input buffer before
  the `Promise` settles. `fs.write` of Node.js has the same rule.
- **Python.** The functions run the Rust code inside `Python::detach` (the
  GIL release API of PyO3 0.30).

## Format roadmap

The table lists candidate codecs. Each format needs an evaluation of
correctness, speed, binary size, license, and unsafe code before the
decision.

| Format  | Decode candidates           | Encode candidates                  | Notes                                     |
| ------- | --------------------------- | ---------------------------------- | ----------------------------------------- |
| PNG     | `png`, `zune-png`           | `png`                              | First version                             |
| JPEG    | `zune-jpeg`                 | `jpeg-encoder`, mozjpeg (C)        | EXIF orientation, CMYK                    |
| GIF     | `gif`                       | `gif`                              | Frames; encode needs color quantization   |
| WebP    | `image-webp`                | `image-webp` (lossless), libwebp (C) for lossy | Frames                        |
| AVIF    | `rav1d`, dav1d (C)          | `ravif` (`rav1e`)                  | High bit depth, large binaries            |
| HEIC    | libheif (C)                 | libheif (C)                        | Patent licenses; optional package         |
| JPEG XL | `jxl-oxide`                 | libjxl (C)                         | High bit depth                            |
| TIFF    | `tiff`                      | `tiff`                             | Pages, CMYK, premultiplied alpha          |
| BMP     | in-crate                    | in-crate                           | Small format                              |
| ICO     | in-crate, with PNG and BMP  | in-crate                           | Sub-images                                |
| QOI     | `qoi`                       | `qoi`                              | Small format                              |

### Optional codec packages

Some codecs are large or have license problems, for example HEIC. These
codecs can ship in optional packages, for example
`@swc/anyformat-image-heic` and the Python extra `anyformat-image[heic]`. The
hand-written layer (`index.js` and `__init__.py`) loads an optional package
when it is installed:

- `formatSupport` includes the formats of the installed optional packages.
- `decode` and `encode` send a format to the optional package when the main
  binding has no codec for it.
- `compareImages` decodes an input in the optional package and compares the
  raw images in the main binding. This path copies the pixels to JavaScript
  once, so it is slower than a format of the main binding.

The design of the interface between the main package and the optional
packages is not part of this document.

## Migration from pngjs and pixelmatch

| pngjs and pixelmatch                                    | This API                                                       |
| ------------------------------------------------------- | -------------------------------------------------------------- |
| `PNG.sync.read(buf)`                                    | `decodeSync(buf)` or `await decode(buf)`                       |
| `PNG.sync.read(buf, { checkCRC: false })`               | `decodeSync(buf, { png: { checkCrc: false } })`                |
| `png.gamma`, `png.interlace`, `png.alpha`               | `decoded.info.gamma`, `.interlaced`, `.hasAlpha`               |
| `new PNG({ width, height })`                            | `{ width, height, data: Buffer.alloc(width * height * 4) }`    |
| `PNG.sync.write(png)`                                   | `encodeSync(png, { format: 'png' })`                           |
| `PNG.sync.write(png, { colorType: 2 })`                 | `encodeSync(png, { format: 'png', colorType: 'rgb' })`         |
| `PNG.sync.write(png, { colorType: 0 })`                 | `encodeSync(png, { format: 'png', colorType: 'gray' })`        |
| `PNG.sync.write(png, { colorType: 4 })`                 | `encodeSync(png, { format: 'png', colorType: 'gray-alpha' })`  |
| `bgColor: { red, green, blue }`                         | `background: [red, green, blue]`                               |
| `deflateLevel: 0`                                       | `compression: 'none'`                                          |
| `deflateLevel: 1` to `3`                                | `compression: 'fastest'` or `'fast'`                           |
| `deflateLevel: 9` (pngjs default)                       | `compression: 'high'`                                          |
| `filterType: 4`                                         | `filter: 'paeth'`                                              |
| `pixelmatch(a.data, b.data, null, w, h, opts)`          | `(await compareImages(a, b, opts)).diffPixels`                 |
| `pixelmatch(a.data, b.data, out.data, w, h, opts)`      | `compareImages(a, b, { ...opts, diff: 'raw' })`                |
| `pixelmatch(..., { windowSize: 16 })`                   | `result.windowDiffPixels`                                      |
| pixelmatch 6 or 7 pinned in `package.json`              | `algorithm: 'pixelmatch6'` or `'pixelmatch7'`                  |
| pngjs + pixelmatch + pngjs                              | `compareImages(bufA, bufB, { ...opts, diff: { format: 'png' } })` |

## Tests

- **pngjs parity.** `bindings/node/image/__test__/parity.test.mjs` decodes
  PngSuite with pngjs 7.0.0 and with `decodeSync`, and compares the pixels.
  It also checks that the PNG encoder and pngjs give the same pixels for each
  color type. pngjs is a development dependency only.
- **pixelmatch parity.** The same test file runs pixelmatch 8.0.0, 7.2.0, and
  6.0.0 (as development dependencies) on three pixelmatch fixtures and on
  random image pairs with anti-aliased edges and semi-transparent pixels. It
  compares `diffPixels`, `windowDiffPixels`, and the diff image bytes. The
  tests run on all CI platforms, so they find floating-point differences.
- **Round trip.** For random images and every lossless setting of every
  encoder, `decode(encode(image))` returns the same pixels.
- **Reference decoders.** For each new format, compare the decoded pixels with
  a reference decoder, for example libpng, libjpeg-turbo, or the reference
  decoder of the format. Lossy decoders can have a small tolerance.
- **Robustness.** Truncated files, bad checksums, oversized dimensions, and
  decompression bombs give an error, not a panic or a large allocation.
  Add a `cargo fuzz` target for `decode` and `read_info`.
- **Bindings.** Each Node.js and Python function has a test, including the
  error codes and the input types `Buffer`, `Uint8Array`,
  `Uint8ClampedArray`, `bytes`, `bytearray`, and `memoryview`.

## Benchmarks

Measure with screenshots at 1280 x 720, 1920 x 1080, and 3840 x 2160, for
identical images, images with a small change, and images with a large change.

- `decodeSync` against `PNG.sync.read`.
- `encodeSync` against `PNG.sync.write`, with output size.
- `compareImagesSync` on raw images against `pixelmatch`, for each
  `algorithm`.
- `compareImages` on PNG files against the full pngjs + pixelmatch + pngjs
  sequence.
- Event-loop delay during 16 concurrent `compareImages` calls.

For each new format, compare with `sharp` in Node.js and Pillow in Python.

A measurement on one Apple Silicon Mac (18 cores) with Node.js 24 and a
release build, with one synthetic 1920 x 1080 screenshot and a changed copy.
The PNG input files were written by pngjs. The last column limits the
thread pool with `RAYON_NUM_THREADS=1`.

| Operation                                  | pngjs / pixelmatch 8 | This package | One thread |
| ------------------------------------------ | -------------------- | ------------ | ---------- |
| Decode PNG                                 | 34.8 ms              | 9.1 ms       | 8.8 ms     |
| Encode PNG (`'balanced'`)                  | 72.3 ms              | 2.5 ms       | 22.4 ms    |
| Compare raw images with a diff image       | 14.3 ms              | 1.0 ms       | 3.9 ms     |
| Decode two files, compare, encode the diff | 135.0 ms             | 11.8 ms      | 42.4 ms    |

The diff counts were identical. pngjs writes with zlib level 9 and the RLE
strategy, which gives many short matches and makes the inflate slow. A file
from this encoder decodes in 2.5 ms (pngjs: 16 ms). The encoder made a file
of 208 KiB at `'balanced'` and 175 KiB in 11 ms at `'high'`; pngjs made
1118 KiB.

## Implementation order

Each step adds the Rust code, both bindings, and their tests. Steps 1 to 6
are done.

1. `RawImage`, `ImageInfo`, `formatSupport`, and `readImageInfo` for PNG.
2. `decode` for PNG.
3. `encode` for PNG.
4. `compareImages` with `'pixelmatch8'`, raw and encoded inputs, and diff
   output.
5. `'pixelmatch7'` and `'pixelmatch6'`.
6. Benchmarks and parallel encoding and comparison.
7. `readImageInfo` for the other formats that `detect` identifies.
8. One pull request for each new format: the decoder first, then the encoder.

## Later work

- More pixel formats: `'rgba16'` and `'rgbaf32'` for high bit depth and HDR
  images (AVIF, JPEG XL, 16-bit PNG and TIFF), for `skipRescale` of pngjs.
- Frames: a `decodeFrames` function that returns the composited frames of
  APNG, GIF, and WebP with their durations, and the pages of TIFF.
- Color management: conversion from the ICC profile of the file to sRGB.
- `crop`, `copyRect` (the `bitblt` of pngjs), and `resize`.
- A size-mismatch mode for `compareImages` that pads the smaller image and
  counts the padding as different.

## Open questions

1. Is the default `algorithm` `'pixelmatch8'`? Many tools vendor an old
   pixelmatch. Playwright, for example, has its own copy. A default of
   `'pixelmatch6'` changes fewer test results for these users.
2. Are compatibility shims necessary, for example
   `@swc/anyformat-image/pngjs` with `PNG.sync.read` and `PNG.sync.write`,
   and `@swc/anyformat-image/pixelmatch` with the pixelmatch signature? Only
   the synchronous forms can have the original signatures.
3. Is the default PNG compression `'balanced'` or `'high'`? pngjs uses
   level 9. Smaller diff files are less important than speed in a test run.
   In the measurement above, `'balanced'` made a file of 208 KiB in 2.5 ms
   and `'high'` 175 KiB in 11 ms. pngjs made 1118 KiB. The implementation
   uses `'balanced'`.
4. One call uses the whole rayon thread pool. This makes one call several
   times faster, but many concurrent calls (for example, test workers in
   separate processes) compete for the cores. Is `RAYON_NUM_THREADS` enough,
   or does the API need a `threads` option?
5. Is `maxPixels` = 16384 * 16384 a good default? It allows a 1 GiB pixel
   buffer.
6. Is the default `orientation` `'apply'`? Browsers apply the EXIF
   orientation. `sharp` does not apply it unless the code asks for it.
7. The existing `detect` and `supportedFormats` are synchronous and have no
   `Sync` suffix. Do they get the suffix, so that the package follows one
   rule? This is a breaking change before the first release.
