# Design: PNG codec and image comparison

Status: proposal. Nothing in this document is implemented yet.

This document designs an API in the image family that replaces two npm
packages:

- [`pngjs`](https://github.com/pngjs/pngjs) 7.0.0: a PNG decoder and encoder
  in JavaScript.
- [`pixelmatch`](https://github.com/mapbox/pixelmatch) 8.0.0: a pixel-level
  image comparison library in JavaScript.

Visual regression tools use the two packages together. A typical test reads
two PNG files, compares the pixels, and writes a diff image:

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
import { comparePng } from '@swc/anyformat-image'

const result = await comparePng(
  await fs.readFile('expected.png'),
  await fs.readFile('actual.png'),
  { threshold: 0.1, diffPng: true },
)

if (result.diffPng) await fs.writeFile('diff.png', result.diffPng)
```

## Goals

1. Decode a PNG file to RGBA pixels and encode RGBA pixels to a PNG file.
2. Compare two RGBA images with the algorithm of pixelmatch. The diff count
   and the diff image are byte-identical to the selected pixelmatch version.
3. Give a fused `comparePng` function that decodes, compares, and encodes the
   diff in one native call.
4. Run the work off the JavaScript main thread. Every Node.js function has an
   asynchronous form.
5. Give the same API in Node.js and Python.
6. Make the migration from pngjs and pixelmatch mechanical: the comparison
   options have the same names and defaults as pixelmatch 8.

## Non-goals for the first version

- The stream API of pngjs (`new PNG()` as a `Stream`, `parse`, `pack`,
  events). Node.js users can read the full file with `fs.readFile`.
- `bitblt` and `adjustGamma` of pngjs. See "Later work".
- 16-bit output from the decoder (`skipRescale` in pngjs), and 16-bit or
  RGB-only input to the encoder (`bitDepth: 16`, `inputHasAlpha: false`).
- APNG frames. The decoder returns the default image only.
- A drop-in shim with the pngjs or pixelmatch call signature. See "Open
  questions".
- A browser or WebAssembly build.

## Overview of the API

| Purpose                    | Node.js (async / sync)                     | Python             | Replaces                  |
| -------------------------- | ------------------------------------------ | ------------------ | ------------------------- |
| Read the PNG header        | `readPngInfo` / `readPngInfoSync`          | `read_png_info`    | `metadata` event of pngjs |
| Decode PNG to RGBA         | `decodePng` / `decodePngSync`              | `decode_png`       | `PNG.sync.read`, `parse`  |
| Encode RGBA to PNG         | `encodePng` / `encodePngSync`              | `encode_png`       | `PNG.sync.write`, `pack`  |
| Compare two RGBA images    | `compareImages` / `compareImagesSync`      | `compare_images`   | `pixelmatch(...)`         |
| Compare two PNG files      | `comparePng` / `comparePngSync`            | `compare_png`      | pngjs + pixelmatch        |

The names follow the rules of the repository:

- A Node.js function without the `Sync` suffix returns a `Promise`. The
  `Sync` form returns the value directly.
- Python has one synchronous function for each pair. The function releases
  the GIL while it works, so `asyncio.to_thread` and thread pools can run it in
  parallel.
- Node.js names use camelCase. Python names use snake_case.

## Data model

### `RgbaImage`

All pixel data is 8-bit RGBA, non-premultiplied, row-major, with no padding
between rows. The length of `data` is `width * height * 4`.

In Node.js, `RgbaImage` is a structural interface, not a class:

```ts
export interface RgbaImage {
  width: number
  height: number
  data: Uint8Array | Uint8ClampedArray
}
```

This shape has three advantages:

- A pngjs `PNG` object matches it, so a migration can be gradual.
- A browser or `node-canvas` `ImageData` object matches it.
- `Buffer` is a `Uint8Array`, so a `Buffer` is valid `data`.

Functions that return pixels return `data` as a `Buffer`. `width` and
`height` must be integers from 1 to 2^31 - 1. A zero-size image is not valid,
because a PNG file cannot have a zero dimension.

In Python, `RgbaImage` is a frozen class:

```python
@final
class RgbaImage:
    def __init__(self, width: int, height: int, data: Buffer) -> None: ...
    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...
    @property
    def data(self) -> bytes: ...
```

The constructor accepts any object that supports the buffer protocol
(`bytes`, `bytearray`, `memoryview`, a C-contiguous NumPy `uint8` array). In
the stubs of this document, `Buffer` is this set of types. It
copies the data once and validates the length. A Pillow image converts with
`RgbaImage(img.width, img.height, img.convert("RGBA").tobytes())`.

### `PngInfo`

```ts
export type PngColorType = 'gray' | 'gray-alpha' | 'rgb' | 'rgba' | 'indexed'

export interface PngInfo {
  width: number
  height: number
  /** The bit depth of each sample in the file: 1, 2, 4, 8, or 16. */
  bitDepth: number
  colorType: PngColorType
  interlaced: boolean
  /** True when the file has an alpha channel or a tRNS chunk. */
  hasAlpha: boolean
  /** The value of the gAMA chunk, or null when the file has no gAMA chunk. */
  gamma: number | null
  /** True when the file is an APNG. The decoder returns the default image only. */
  animated: boolean
}
```

`PngInfo` describes the file, not the decoded pixels. The decoded pixels are
always RGBA with 8 bits for each sample.

## PNG API

### Read the header

```ts
export function readPngInfo(data: Uint8Array): Promise<PngInfo>
export function readPngInfoSync(data: Uint8Array): PngInfo
```

The function reads the chunks before the first `IDAT` chunk. It does not
decompress image data. Use it to check the dimensions before a full decode.

### Decode

```ts
export interface PngDecodeOptions {
  /** Verify the CRC of each chunk. Default: true. Same as `checkCRC` of pngjs. */
  checkCrc?: boolean
  /**
   * The maximum value of width * height. A larger image fails with
   * ERR_PNG_LIMIT before the decoder allocates the pixel buffer.
   * Default: 268435456 (16384 * 16384).
   */
  maxPixels?: number
}

/** An RGBA image that a function of this package returns. */
export interface RgbaImageBuffer {
  width: number
  height: number
  data: Buffer
}

export interface DecodedPng extends RgbaImageBuffer {
  info: PngInfo
}

export function decodePng(data: Uint8Array, options?: PngDecodeOptions): Promise<DecodedPng>
export function decodePngSync(data: Uint8Array, options?: PngDecodeOptions): DecodedPng
```

`DecodedPng` matches `RgbaImage`, so the result goes directly to
`encodePng` or `compareImages`. The file metadata is in `info`, not on the
top level, so it does not mix with the pixel data.

The decoder accepts every valid PNG: all color types, bit depths 1 to 16,
`tRNS` transparency, and Adam7 interlacing. It converts the pixels to RGBA8
with the same rules as `PNG.sync.read` of pngjs:

- Gray, gray-alpha, RGB, and indexed pixels expand to RGBA. A `tRNS` chunk
  sets the alpha of the matching color to 0.
- A sample with N bits scales to 8 bits with
  `floor(v * 255 / (2^N - 1) + 0.5)`. For 16-bit samples, this rounds; it
  does not take the high byte.
- The decoder does not apply `gAMA`, `cHRM`, `sRGB`, or `iCCP`. The value of
  `gAMA` is in `info.gamma`.

Goal: for every file of PngSuite that pngjs decodes, `decodePngSync(file).data`
is byte-identical to `PNG.sync.read(file).data`.

### Encode

```ts
export type PngEncodeColorType = 'rgba' | 'rgb' | 'gray' | 'gray-alpha' | 'auto'

export interface PngEncodeOptions {
  /**
   * The color type of the file. Default: 'rgba', as in pngjs.
   * 'auto' selects the smallest color type that keeps every pixel unchanged.
   */
  colorType?: PngEncodeColorType
  /**
   * The background color for a color type without alpha. The encoder blends
   * each pixel with this color. Default: [255, 255, 255]. Same as `bgColor`
   * of pngjs.
   */
  background?: [number, number, number]
  /** Default: 'balanced'. */
  compression?: 'none' | 'fastest' | 'fast' | 'balanced' | 'high'
  /** The scanline filter. Default: 'adaptive'. */
  filter?: 'adaptive' | 'none' | 'sub' | 'up' | 'average' | 'paeth'
}

export function encodePng(image: RgbaImage, options?: PngEncodeOptions): Promise<Buffer>
export function encodePngSync(image: RgbaImage, options?: PngEncodeOptions): Buffer
```

Notes:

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

### Options and result

The option names and defaults are the names and defaults of pixelmatch 8.
Code can pass an existing pixelmatch options object without changes.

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
  /** Return a diff image in `diffImage`. Default: false. */
  diffImage?: boolean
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
  /** The diff image, or null when the diffImage option is false. */
  diffImage: RgbaImageBuffer | null
}

export function compareImages(a: RgbaImage, b: RgbaImage, options?: CompareOptions): Promise<CompareResult>
export function compareImagesSync(a: RgbaImage, b: RgbaImage, options?: CompareOptions): CompareResult
```

Differences from pixelmatch:

- The function takes image objects, not raw buffers with a separate width and
  height. The function checks that `data.length` is `width * height * 4`.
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

### Compare PNG files

```ts
export interface ComparePngOptions extends Omit<CompareOptions, 'diffImage'>, PngDecodeOptions {
  /**
   * Return the diff image as a PNG file in `diffPng`. `true` uses the
   * default encode options. Default: false.
   */
  diffPng?: boolean | PngEncodeOptions
}

export interface ComparePngResult extends Omit<CompareResult, 'diffImage'> {
  diffPng: Buffer | null
}

export function comparePng(a: Uint8Array, b: Uint8Array, options?: ComparePngOptions): Promise<ComparePngResult>
export function comparePngSync(a: Uint8Array, b: Uint8Array, options?: ComparePngOptions): ComparePngResult
```

`comparePng` does the full test in one native call:

1. Decode `a` and `b`.
2. Compare the pixels.
3. Encode the diff image when `diffPng` is set.

The function keeps the decoded pixels in Rust memory. No pixel buffer goes to
JavaScript. When the two files are byte-identical and `diffPng` is not set,
the function reads only the header of one file and returns `diffPixels: 0`.
In this case, it does not find errors in the image data.

## Errors

Node.js errors have a `code` property. Python errors are subclasses of
`ValueError`.

| Condition                                                  | Node.js `code`             | Python exception              |
| ---------------------------------------------------------- | -------------------------- | ----------------------------- |
| The data is not a valid PNG file, or a CRC check fails     | `ERR_PNG_DECODE`           | `PngDecodeError`              |
| The image is larger than `maxPixels`                       | `ERR_PNG_LIMIT`            | `PngLimitError`               |
| `data.length` is not `width * height * 4`, or a bad size   | `ERR_INVALID_IMAGE`        | `InvalidImageError`           |
| The two images have different dimensions                   | `ERR_IMAGE_SIZE_MISMATCH`  | `ImageSizeMismatchError`      |
| An option has a bad type or value                          | `ERR_INVALID_ARG_VALUE`    | `ValueError` or `TypeError`   |

`ERR_IMAGE_SIZE_MISMATCH` errors also have the properties `expected` and
`actual`, each with `width` and `height`. A test tool can show the two sizes
without parsing the message.

## Python API

The Python API has the same functions, options, and results. The options are
keyword-only arguments.

```python
from anyformat_image import compare_png

with open("expected.png", "rb") as a, open("actual.png", "rb") as b:
    result = compare_png(a.read(), b.read(), threshold=0.1, diff_png=True)

if result.diff_png is not None:
    Path("diff.png").write_bytes(result.diff_png)
```

The type stub:

```python
def read_png_info(data: Buffer) -> PngInfo: ...
def decode_png(data: Buffer, *, check_crc: bool = True, max_pixels: int = 268435456) -> DecodedPng: ...
def encode_png(
    image: RgbaImage,
    *,
    color_type: Literal["rgba", "rgb", "gray", "gray-alpha", "auto"] = "rgba",
    background: tuple[int, int, int] = (255, 255, 255),
    compression: Literal["none", "fastest", "fast", "balanced", "high"] = "balanced",
    filter: Literal["adaptive", "none", "sub", "up", "average", "paeth"] = "adaptive",
) -> bytes: ...
def compare_images(
    a: RgbaImage,
    b: RgbaImage,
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
    diff_image: bool = False,
) -> CompareResult: ...
def compare_png(
    a: Buffer,
    b: Buffer,
    *,
    diff_png: bool = False,
    # The keyword arguments of compare_images except diff_image, and
    # check_crc and max_pixels of decode_png.
    **options: Any,
) -> ComparePngResult: ...
```

Differences from Node.js, as the binding rules require:

- `null` is `None`. Objects are frozen classes with the same fields in
  snake_case: `DecodedPng`, `PngInfo`, `CompareResult`, `ComparePngResult`,
  `Rect`.
- `DecodedPng` is a subclass of `RgbaImage` (PyO3 `extends`), so
  `compare_images` and `encode_png` accept it directly.
- `diff_png` is a `bool` only. The encode options of the diff PNG are not
  configurable in Python in the first version, because a nested options
  object does not fit keyword arguments. See "Open questions".

## Rust API

The family crate `anyformat_image` gets two public modules. The bindings
only convert types and keep no logic.

```rust
/// An owned 8-bit RGBA image.
pub struct RgbaImage {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

/// A borrowed 8-bit RGBA image.
#[derive(Clone, Copy)]
pub struct RgbaImageRef<'a> {
    width: u32,
    height: u32,
    data: &'a [u8],
}

impl<'a> RgbaImageRef<'a> {
    /// Checks the dimensions and the length of `data`.
    pub fn new(width: u32, height: u32, data: &'a [u8]) -> Result<Self, ImageError>;
}

pub mod png {
    pub fn read_info(data: &[u8]) -> Result<PngInfo, PngError>;
    pub fn decode(data: &[u8], options: &DecodeOptions) -> Result<DecodedPng, PngError>;
    pub fn encode(image: RgbaImageRef<'_>, options: &EncodeOptions) -> Result<Vec<u8>, PngError>;
}

pub mod compare {
    pub fn compare(
        a: RgbaImageRef<'_>,
        b: RgbaImageRef<'_>,
        output: Option<&mut [u8]>,
        options: &CompareOptions<'_>,
    ) -> Result<CompareResult, CompareError>;
}
```

- Each options type implements `Default` with the defaults of this document.
  The options structs are `#[non_exhaustive]`, so a new option is not a
  breaking change.
- `compare` writes into `output` when it is `Some`. The bindings allocate the
  buffer. Rust callers can reuse one buffer for many comparisons.
- The error types are enums that the bindings map to the codes in "Errors".

### Implementation notes

- **PNG codec.** Use the [`png`](https://crates.io/crates/png) crate of the
  image-rs project (0.18 at the time of writing). It supports every color
  type, bit depth, and interlace mode, it is fuzzed, and it sets
  `#![forbid(unsafe_code)]`. Its `Compression` levels are the values of the
  `compression` option. `anyformat_image` converts the output of the `png`
  crate to RGBA8 with the pngjs rules (see "Decode"). Do not use
  `Transformations::STRIP_16`, because that transformation takes the high
  byte and does not round. Compare `zune-png`
  in the benchmarks before the final decision.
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
- **SIMD.** Use `swc_next_simd` for the identical-pixel check, the gray
  background of the diff image, and the YIQ metric. The OKLab metric uses a
  cache and lookup tables, so it stays scalar at first.
- **Threads.** The Node.js asynchronous functions use napi-rs `AsyncTask` on
  the libuv thread pool. The comparison of one large image can also run in
  row bands on more than one thread, because the anti-aliasing detector only
  reads the input. This is an optimization for later; see "Open questions".
- **Input buffers of asynchronous calls.** The asynchronous functions do not
  copy the input buffers. The caller must not change an input buffer before
  the `Promise` settles. `fs.write` of Node.js has the same rule.
- **Python.** The functions run the Rust code inside `Python::detach` (the
  GIL release API of PyO3 0.30).

## Migration from pngjs and pixelmatch

| pngjs and pixelmatch                                    | This API                                                    |
| ------------------------------------------------------- | ----------------------------------------------------------- |
| `PNG.sync.read(buf)`                                    | `decodePngSync(buf)` or `await decodePng(buf)`              |
| `PNG.sync.read(buf, { checkCRC: false })`               | `decodePngSync(buf, { checkCrc: false })`                   |
| `png.gamma`, `png.interlace`, `png.alpha`               | `decoded.info.gamma`, `.interlaced`, `.hasAlpha`            |
| `new PNG({ width, height })`                            | `{ width, height, data: Buffer.alloc(width * height * 4) }` |
| `PNG.sync.write(png)`                                   | `encodePngSync(png)`                                        |
| `PNG.sync.write(png, { colorType: 2 })`                 | `encodePngSync(png, { colorType: 'rgb' })`                  |
| `PNG.sync.write(png, { colorType: 0 })`                 | `encodePngSync(png, { colorType: 'gray' })`                 |
| `PNG.sync.write(png, { colorType: 4 })`                 | `encodePngSync(png, { colorType: 'gray-alpha' })`           |
| `bgColor: { red, green, blue }`                         | `background: [red, green, blue]`                            |
| `deflateLevel: 0`                                       | `compression: 'none'`                                       |
| `deflateLevel: 1` to `3`                                | `compression: 'fastest'` or `'fast'`                        |
| `deflateLevel: 9` (pngjs default)                       | `compression: 'high'`                                       |
| `filterType: 4`                                         | `filter: 'paeth'`                                           |
| `pixelmatch(a.data, b.data, null, w, h, opts)`          | `(await compareImages(a, b, opts)).diffPixels`              |
| `pixelmatch(a.data, b.data, out.data, w, h, opts)`      | `compareImages(a, b, { ...opts, diffImage: true })`         |
| `pixelmatch(..., { windowSize: 16 })`                   | `result.windowDiffPixels`                                   |
| pixelmatch 6 or 7 pinned in `package.json`              | `algorithm: 'pixelmatch6'` or `'pixelmatch7'`               |
| pngjs + pixelmatch + pngjs                              | `comparePng(bufA, bufB, { ...opts, diffPng: true })`        |

## Tests

- **pngjs parity.** A development script decodes PngSuite and the fixtures
  of pngjs with pngjs and writes the RGBA output as fixtures. The Rust tests
  compare `png::decode` with the fixtures. The script is not a runtime
  dependency.
- **pixelmatch parity.** For each `algorithm`, a development script runs the
  pinned pixelmatch version on the fixtures of pixelmatch and on random image
  pairs with semi-transparent pixels, and writes the counts and diff images.
  The Rust tests compare `diffPixels`, `windowDiffPixels`, and the diff
  image bytes. Run the parity tests on all CI platforms to find floating-point
  differences.
- **Round trip.** For random images and every lossless color type,
  `decode(encode(image))` returns the same pixels.
- **Robustness.** Truncated files, bad CRCs, oversized dimensions, and
  decompression bombs give an error, not a panic or a large allocation.
  Add a `cargo fuzz` target for `png::decode`.
- **Bindings.** Each Node.js and Python function has a test, including the
  error codes and the input types `Buffer`, `Uint8Array`,
  `Uint8ClampedArray`, `bytes`, `bytearray`, and `memoryview`.

## Benchmarks

Measure with screenshots at 1280 x 720, 1920 x 1080, and 3840 x 2160, for
identical images, images with a small change, and images with a large change.

- `decodePngSync` against `PNG.sync.read`.
- `encodePngSync` against `PNG.sync.write`, with output size.
- `compareImagesSync` against `pixelmatch`, for each `algorithm`.
- `comparePng` against the full pngjs + pixelmatch + pngjs sequence.
- Event-loop delay during 16 concurrent `comparePng` calls.

## Implementation order

Each step is one pull request. Each step adds the Rust code, both bindings,
and their tests.

1. `RgbaImage`, `readPngInfo`, `decodePng`.
2. `encodePng`.
3. `compareImages` with `'pixelmatch8'`.
4. `'pixelmatch7'` and `'pixelmatch6'`.
5. `comparePng`.
6. Benchmarks and SIMD optimizations.

## Later work

- 16-bit decode output (`Rgba16Image`), for `skipRescale` of pngjs.
- `crop` and `copyRect` (the `bitblt` of pngjs).
- Gamma and color-profile conversion (the `adjustGamma` of pngjs).
- Decode of more formats to `RgbaImage` (JPEG, WebP), so that `compareImages`
  works with them.
- A size-mismatch mode for `comparePng` that pads the smaller image and counts
  the padding as different.

## Open questions

1. Is the default `algorithm` `'pixelmatch8'`? Many tools vendor an old
   pixelmatch. Playwright, for example, has its own copy. A default of
   `'pixelmatch6'` changes fewer test results for these users.
2. Are compatibility shims necessary, for example
   `@swc/anyformat-image/pngjs` with `PNG.sync.read` and `PNG.sync.write`,
   and `@swc/anyformat-image/pixelmatch` with the pixelmatch signature? Only
   the synchronous forms can have the original signatures.
3. Is the default compression `'balanced'` or `'high'`? pngjs uses level 9.
   Smaller diff files are less important than speed in a test run.
4. Does one comparison use more than one thread? This makes one call faster,
   but it competes with the libuv thread pool when many calls run.
5. How does Python set the encode options of the diff PNG in `compare_png`?
   Possible solutions: a `PngEncodeOptions` class, or prefixed keyword
   arguments such as `diff_png_compression`.
6. Is `maxPixels` = 16384 * 16384 a good default? It allows a 1 GiB pixel
   buffer.
