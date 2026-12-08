# Image

The image family identifies image formats from the leading bytes of a file.
For PNG and JPEG, it also reads the metadata, decodes, and encodes. It compares two
images pixel by pixel with the same results as pixelmatch, calculates the
structural similarity (SSIM) of two images, resizes and crops images, and
computes perceptual hashes with the same results as imagehash. It extracts
color palettes and swatches and reduces the colors of images, with the same
results as colorthief, node-vibrant, image-q, gifenc, Pillow, colorgram.py,
and extcolors. Together, these functions replace pngjs, jpeg-js, and
pixelmatch. See
[Migrate from pngjs and pixelmatch](../guide/node/migrate-from-pngjs-and-pixelmatch),
[Migrate from jpeg-js](../guide/node/migrate-from-jpeg-js), and
[Palettes and quantization](#palettes-and-quantization).

| Language | Package               | Module                |
| -------- | --------------------- | --------------------- |
| Node.js  | `@swc/anyfiles-image` | `@swc/anyfiles-image` |
| Python   | `anyfiles-image`      | `anyfiles_image`      |

## Supported formats

| Identifier | MIME type                  | Format                                                    | Read info, decode, encode |
| ---------- | -------------------------- | --------------------------------------------------------- | ------------------------- |
| `png`      | `image/png`                | Portable Network Graphics                                 | Yes                       |
| `jpeg`     | `image/jpeg`               | JPEG (JFIF or Exif)                                       | Yes                       |
| `gif`      | `image/gif`                | Graphics Interchange Format                               | No                        |
| `webp`     | `image/webp`               | WebP                                                      | No                        |
| `avif`     | `image/avif`               | AV1 Image File Format                                     | No                        |
| `heic`     | `image/heic`               | High Efficiency Image File Format with HEVC coding        | No                        |
| `jxl`      | `image/jxl`                | JPEG XL, as a bare codestream or in an ISO BMFF container | No                        |
| `tiff`     | `image/tiff`               | Tagged Image File Format, including BigTIFF               | No                        |
| `bmp`      | `image/bmp`                | Windows bitmap                                            | No                        |
| `ico`      | `image/vnd.microsoft.icon` | Windows icon                                              | No                        |
| `qoi`      | `image/qoi`                | Quite OK Image Format                                     | No                        |

`detect` identifies every format in the table. Use
[`formatSupport`](#formatsupport) to find the other operations at run time.

## Functions

| Purpose                                 | Node.js (asynchronous / synchronous)          | Python                 |
| --------------------------------------- | --------------------------------------------- | ---------------------- |
| Identify the format                     | `detect`                                      | `detect`               |
| Identify the format of a file           | `detectFile` / `detectFileSync`               | `detect_file`          |
| Identify the format of a stream         | `detectStream`                                | `detect_stream`        |
| Tell how many bytes `detect` needs      | `detectPrefixLenSync`                         | `detect_prefix_len`    |
| List the formats                        | `supportedFormats`                            | `supported_formats`    |
| List the operations of the format       | `formatSupport` (constant)                    | `FORMAT_SUPPORT`       |
| Read the header and metadata            | `readImageInfo` / `readImageInfoSync`         | `read_image_info`      |
| Read the header and metadata of a file  | `readImageInfoFile` / `readImageInfoFileSync` | `read_image_info_file` |
| Decode a file to pixels                 | `decode` / `decodeSync`                       | `decode`               |
| Decode the file at a path to pixels     | `decodeFile` / `decodeFileSync`               | `decode_file`          |
| Encode pixels to a file                 | `encode` / `encodeSync`                       | `encode`               |
| Compare two images or files             | `compareImages` / `compareImagesSync`         | `compare_images`       |
| Calculate the SSIM of two images        | `ssim` / `ssimSync`                           | `ssim`                 |
| Resize an image                         | `resize` / `resizeSync`                       | `resize`               |
| Copy a rectangle of an image            | `crop` / `cropSync`                           | `crop`                 |
| Find the bounds of opaque pixels        | `alphaBounds` / `alphaBoundsSync`             | `alpha_bounds`         |
| Compute perceptual hashes               | `hashImage` / `hashImageSync`                 | `hash_image`           |
| Count the bits that differ in hashes    | `hashDistanceSync`                            | `hash_distance`        |
| Build a color palette                   | `extractPalette` / `extractPaletteSync`       | `extract_palette`      |
| Build a palette and select swatches     | `extractSwatches` / `extractSwatchesSync`     | `extract_swatches`     |
| Select swatches from a palette          | `selectSwatchesSync`                          | `select_swatches`      |
| Map the pixels of an image to colors    | `applyPalette` / `applyPaletteSync`           | `apply_palette`        |
| Reduce the colors of an image           | `quantize` / `quantizeSync`                   | `quantize`             |
| Find the nearest color of a palette     | `nearestColorSync`                            | `nearest_color`        |
| Reorder the palette of an indexed image | `remapPaletteSync`                            | `remap_palette`        |

### Asynchronous calls and threads

- In Node.js, `detectFile`, `readImageInfo`, `readImageInfoFile`, `decode`,
  `decodeFile`, `encode`, `compareImages`, `ssim`, `resize`, `crop`,
  `alphaBounds`, `hashImage`, `extractPalette`, `extractSwatches`,
  `applyPalette`, and `quantize` return a
  `Promise` and run on the libuv thread pool, so they do not block the
  event loop. Their `Sync` forms return the value directly. `detect`,
  `detectPrefixLenSync`, `hashDistanceSync`, `selectSwatchesSync`,
  `nearestColorSync`, `remapPaletteSync`, and `supportedFormats` are fast
  and synchronous.
  `detectStream` returns a `Promise` and reads the stream on the main
  thread.
- The libuv thread pool has 4 threads by default, and `fs`, `zlib`, and
  `crypto` use the same pool. To run more calls at the same time, set the
  `UV_THREADPOOL_SIZE` environment variable before the process starts.
  In a worker thread, use the `Sync` forms: the worker is already off the
  main thread.
- In Python, the functions release the GIL while they work.
  `asyncio.to_thread` and thread pools can run several calls in parallel.
- One call of `compareImages` (Python: `compare_images`) uses all CPU cores.
  It decodes the two inputs at the same time, and it compares bands of rows
  in parallel. It compares an image of about 65536 pixels or fewer on one
  thread, because the start of parallel work costs more than it saves.
  `ssim` also decodes the two inputs at the same time, and it filters rows in
  parallel in the same way.
- The parallel work runs on one global [rayon](https://docs.rs/rayon) thread
  pool, which has one thread for each CPU core by default. To change the
  number of threads, set the `RAYON_NUM_THREADS` environment variable before
  the first comparison. Concurrent comparisons share this pool, so more
  concurrent comparisons do not make the comparisons faster in total.
- The other functions use one thread for each call.

### Buffers

- The asynchronous Node.js functions copy their input buffers before they
  start. You can change or reuse a buffer after the call returns.
- The Node.js functions return normal `Buffer` objects that JavaScript owns.
  You can transfer them to a worker with `postMessage`.

### Options

- In Node.js, an option that is `null` or `undefined` has its default value.
  The functions read the options by name, so an options object can be a
  class instance or have a prototype. The functions ignore unknown option
  names, so check the spelling of each option.
- In Python, the options are keyword-only arguments. An option that is
  `None` has its default value.
- In TypeScript, an options object in a variable can lose its literal types,
  for example `format: string` instead of `format: 'png'`. Write
  `satisfies EncodeOptions` (or `as const`) after the object.

### Types

- The TypeScript declarations use the `Buffer` type, so a TypeScript project
  needs `@types/node`.
- The type `ImageFormat` is the union of the format identifiers. In Python,
  `anyfiles_image.ImageFormat` is the same `Literal` type.
- In TypeScript, `ImageError` describes the errors and `ImageErrorCode` lists
  their codes. See [Errors](#errors).
- The type `HashAlgorithm` is the union of the names of the hash
  algorithms, and `HashWavelet` is the union of the wavelets of `whash`. In
  Python, `anyfiles_image.HashAlgorithm` and `anyfiles_image.HashWavelet`
  are the same `Literal` types.
- The palette functions use the types `Preset`, `PaletteAlgorithm`,
  `ColorDistance`, `DitherKernel`, `SwatchRole`, and `ColorInput`. In
  Python, `anyfiles_image` has the same names, and also
  `PaletteAlgorithmName`, the `Literal` type of the algorithm names. See
  [Palettes and quantization](#palettes-and-quantization).

## `detect`

Identifies the image format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

The first 64 bytes of a file are enough for most files. An AVIF or HEIC file
with a long list of brands in its `ftyp` box needs the whole box. See
[`detectPrefixLenSync`](#detectprefixlensync). `detect` does not
validate the rest of the file. Use [`readImageInfo`](#readimageinfo) to
parse and validate the header.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles-image'

await detect(await readFile('photo.avif'))
// => { format: 'avif', mimeType: 'image/avif' }
```

`detect` detects the format on the libuv thread pool. It copies only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, so
you can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: Buffer) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_image

anyfiles_image.detect(Path("photo.avif").read_bytes())
# => DetectedFormat(format='avif', mime_type='image/avif')
```

## `detectFile`

Identifies the image format of the file at `path`. The function reads only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, not the whole
file. The result is the same as the result of `detect` on the bytes of the
file. Returns `null` in Node.js and `None` in Python when the format is not
recognized.

### Node.js

```ts
function detectFile(path: string | URL): Promise<DetectedFormat | null>
function detectFileSync(path: string | URL): DetectedFormat | null
```

```js
import { detectFile } from '@swc/anyfiles-image'

await detectFile('photo.avif')
// => { format: 'avif', mimeType: 'image/avif' }
```

`detectFile` reads the file and detects the format on the libuv thread pool.
`detectFileSync` blocks the event loop. A `URL` must use the `file:` scheme.

When the file cannot be read, `detectFile` rejects, and `detectFileSync`
throws, an `Error` with these properties:

- `code`: the Node.js errno name, for example `ENOENT`, `EACCES`, or `EISDIR`,
  or `ERR_IO` for an error that has no errno name.
- `path`: the path of the file.

### Python

```python
def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None
```

```python
import anyfiles_image

anyfiles_image.detect_file("photo.avif")
# => DetectedFormat(format='avif', mime_type='image/avif')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the image format of a stream, for example an upload or an HTTP
response. The function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-image'

const { result, stream } = await detectStream(createReadStream('photo.avif'))
// result => { format: 'avif', mimeType: 'image/avif' }
// stream gives all of the bytes of photo.avif.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`. When the returned
stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyfiles_image

with open("photo.avif", "rb") as f:
    anyfiles_image.detect_stream(f)
    # => DetectedFormat(format='avif', mime_type='image/avif')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and seeks back to the
recorded position. When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles_image.detect_prefix_len(data):
    chunk = f.read(anyfiles_image.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_image.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value can grow when more bytes are
available: it is 64 bytes, or the size of the `ftyp` box when `data` starts with
a longer `ftyp` box (AVIF and HEIC). The maximum value is 16 MiB.

`detectFile` and `detectStream` read the bytes that this function asks for.
Use it to read a prefix yourself.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: Buffer) -> int
```

## `DetectedFormat`

A format identified by `detect`.

| Node.js    | Python      | Type          | Description                                                         |
| ---------- | ----------- | ------------- | ------------------------------------------------------------------- |
| `format`   | `format`    | `ImageFormat` | The stable lowercase identifier of the format, for example `"png"`. |
| `mimeType` | `mime_type` | `string`      | The most common MIME type of the format.                            |

In Python, `DetectedFormat` is a final class with read-only properties. The
type of `format` is `ImageFormat`, and the type of `mime_type` is `str`.

## `supportedFormats`

Returns the identifier of each format that `detect` can return.

### Node.js

```ts
function supportedFormats(): ImageFormat[]
```

```js
import { supportedFormats } from '@swc/anyfiles-image'

supportedFormats()
// => ['png', 'jpeg', 'gif', 'webp', 'avif', 'heic', 'jxl', 'tiff', 'bmp', 'ico', 'qoi']
```

### Python

```python
def supported_formats() -> list[ImageFormat]
```

```python
import anyfiles_image

anyfiles_image.supported_formats()
# => ['png', 'jpeg', 'gif', 'webp', 'avif', 'heic', 'jxl', 'tiff', 'bmp', 'ico', 'qoi']
```

## `formatSupport`

Tells which operations are available for each format that `detect`
identifies. Node.js has the constant `formatSupport`, and Python has the
constant `FORMAT_SUPPORT`.

| Node.js    | Python      | Type          | Description                                   |
| ---------- | ----------- | ------------- | --------------------------------------------- |
| `format`   | `format`    | `ImageFormat` | The format identifier.                        |
| `mimeType` | `mime_type` | `string`      | The MIME type of the format.                  |
| `readInfo` | `read_info` | `boolean`     | `readImageInfo` can read files of the format. |
| `decode`   | `decode`    | `boolean`     | `decode` can decode files of the format.      |
| `encode`   | `encode`    | `boolean`     | `encode` can encode files of the format.      |

```js
import { formatSupport } from '@swc/anyfiles-image'

formatSupport.filter((entry) => entry.decode).map((entry) => entry.format)
// => ['png', 'jpeg']
```

```python
import anyfiles_image

[entry.format for entry in anyfiles_image.FORMAT_SUPPORT if entry.decode]
# => ['png', 'jpeg']
```

## Raw images

A raw image is a decoded image: pixels in memory, not an encoded file. The
only pixel format is `'rgba8'`: 8-bit RGBA, non-premultiplied, row-major,
with no padding between rows. The data has `width * height * 4` bytes. The
package does not convert color spaces: the values are the values that the
file stores, and the encoder writes them unchanged.

### Node.js

A raw image is a plain object with this shape. A pngjs `PNG` object and an
`ImageData` object match it, and a `Buffer` is valid `data`.

```ts
interface RawImage {
  /** An integer from 1 to 2^31 - 1. */
  width: number
  /** An integer from 1 to 2^31 - 1. */
  height: number
  /** Default: 'rgba8'. */
  pixelFormat?: 'rgba8'
  /** width * height * 4 bytes. */
  data: Uint8Array | Uint8ClampedArray
}
```

The functions of this package return raw images with `pixelFormat` set and
`data` as a `Buffer`.

### Python

`RawImage` is a class with read-only properties. The constructor checks that
`data` has `width * height * 4` bytes.

```python
class RawImage:
    def __init__(
        self,
        width: int,
        height: int,
        data: Buffer,
        pixel_format: Literal["rgba8"] | None = "rgba8",
    ) -> None: ...
    width: int
    height: int
    pixel_format: Literal["rgba8"]
    data: bytes
```

`Buffer` is any object that supports the buffer protocol: `bytes`,
`bytearray`, `memoryview`, or an array, for example a NumPy `uint8` array.
The functions use `bytes` without a copy and copy other objects once. The
constructor reads the bytes of the buffer and does not check the element
type or the shape of an array. To make a raw image from an array with a
check of its shape, use `RawImage.from_array`. See
[NumPy arrays](#numpy-arrays).

To convert a Pillow image, use
`RawImage(img.width, img.height, img.convert("RGBA").tobytes())`. Pillow
converts some PNG files in other ways than `decode` (see
[Conversion to `rgba8`](#conversion-to-rgba8)):

- Pillow does not apply the EXIF orientation. Call
  `ImageOps.exif_transpose(img)` first, or decode with
  `orientation="ignore"`.
- Pillow clips 16-bit gray samples to 255 and keeps the high byte of 16-bit
  color samples.
- Pillow does not make the transparent color of a gray file with a `tRNS`
  chunk `0, 0, 0, 0`.

To compare PNG or JPEG files, give the files to `compare_images` or decode
them with `decode`.

### NumPy arrays

In Python, the image functions accept NumPy arrays and the results convert
to NumPy arrays. The package does not depend on NumPy. It reads arrays
through the buffer protocol, so other array types with the buffer protocol
also work. The Node.js package has no equivalent.

`RawImage.from_array(array)` makes a raw image from an array of `uint8`
pixels:

| Shape                                     | Pixels         |
| ----------------------------------------- | -------------- |
| `(height, width)` or `(height, width, 1)` | Gray           |
| `(height, width, 2)`                      | Gray and alpha |
| `(height, width, 3)`                      | RGB            |
| `(height, width, 4)`                      | RGBA           |

R, G, and B get the gray value, and a missing alpha is 255. The array can be
non-contiguous, for example a slice. The function copies the pixels. An
array of another type, for example `float64`, raises `TypeError`. Another
shape raises `InvalidImageError`.

Each function that takes a `RawImage` also takes such an array directly:
`encode`, `compare_images`, `ssim`, `resize`, `crop`, `alpha_bounds`,
`hash_image`, and the [palette functions](#palettes-and-quantization). An
array with 2 or 3 dimensions is an array of pixels. A buffer with 1
dimension, for example `bytes` or `np.fromfile(path, np.uint8)`, is an
encoded file.

`numpy.asarray` converts the results:

| Object                          | `numpy.asarray(obj)`                                                   |
| ------------------------------- | ---------------------------------------------------------------------- |
| `RawImage`, `DecodedImage`      | `uint8`, shape `(height, width, 4)`                                    |
| [`IndexedImage`](#indexedimage) | `uint8`, shape `(height, width)`: the palette index of each pixel      |
| [`ImageHash`](#hashimage)       | `bool`, shape `(rows, columns)`: the same array as `hash` in imagehash |

The array of a `RawImage` or an `IndexedImage` is read-only and shares the
memory of `data`. `numpy.array(obj)` returns a copy that you can change.

```python
import numpy as np

import anyfiles_image

rgb = np.zeros((480, 640, 3), dtype=np.uint8)
png = anyfiles_image.encode(rgb, anyfiles_image.PngEncodeOptions())

image = anyfiles_image.decode(png)
pixels = np.asarray(image)  # shape (480, 640, 4)
small = anyfiles_image.resize(pixels[:, :, :3], width=320)
```

For an OpenCV image, reverse the channels from BGR to RGB with
`bgr[..., ::-1]`. For a Pillow image, use
`np.asarray(img.convert("RGBA"))`.

## `readImageInfo`

Parses the header and the metadata of an encoded image. It does not
decompress the pixel data. Use it to check the format and the dimensions
before a full decode. PNG and JPEG files are supported now.

### Node.js

```ts
function readImageInfo(
  data: Uint8Array,
  options?: ReadImageInfoOptions | null,
): Promise<ImageInfo>
function readImageInfoSync(
  data: Uint8Array,
  options?: ReadImageInfoOptions | null,
): ImageInfo

interface ReadImageInfoOptions {
  /** Accept only these formats. Default: every format that readImageInfo can read. */
  formats?: readonly ImageFormat[] | null
}
```

```js
import { readFile } from 'node:fs/promises'
import { readImageInfo } from '@swc/anyfiles-image'

const info = await readImageInfo(await readFile('screenshot.png'))
// => { format: 'png', width: 1920, height: 1080, colorType: 'rgba', ... }
```

### Python

```python
def read_image_info(data: Buffer, *, formats: Sequence[ImageFormat] | None = None) -> ImageInfo
```

```python
from pathlib import Path

import anyfiles_image

info = anyfiles_image.read_image_info(Path("screenshot.png").read_bytes())
info.width, info.height
# => (1920, 1080)
```

## `readImageInfoFile`

Reads the header and the metadata of the image in the file at `path`. The
result is the same as the result of [`readImageInfo`](#readimageinfo) on the
bytes of the file, but the function reads only the byte ranges that it needs.
For a PNG file, it stops at the first `IDAT` chunk, and for a JPEG file, it
stops at the end of the first `SOS` header. So the size of the pixel data does
not change the time or the memory of the call. The function reads at most
16 MiB of a file. When the data before that point is longer, the function
gives a decode error, but `readImageInfo` can read the file.

### Node.js

```ts
function readImageInfoFile(
  path: string | URL,
  options?: ReadImageInfoOptions | null,
): Promise<ImageInfo>
function readImageInfoFileSync(
  path: string | URL,
  options?: ReadImageInfoOptions | null,
): ImageInfo
```

```js
import { readImageInfoFile } from '@swc/anyfiles-image'

const info = await readImageInfoFile('screenshot.png')
// => { format: 'png', width: 1920, height: 1080, colorType: 'rgba', ... }
```

A format error is the same error as the error of `readImageInfo`. An I/O error
is an `Error` whose `code` is the Node.js errno name, as for
[`detectFile`](#detectfile).

### Python

```python
def read_image_info_file(
    path: str | os.PathLike[str], *, formats: Sequence[ImageFormat] | None = None
) -> ImageInfo
```

```python
import anyfiles_image

info = anyfiles_image.read_image_info_file("screenshot.png")
info.width, info.height
# => (1920, 1080)
```

A format error raises the same exception as `read_image_info`. An I/O error
raises the `OSError` subclass of the error, as for
[`detect_file`](#detectfile).

## `ImageInfo`

The header and the metadata of an encoded image.

| Node.js         | Python            | Type          | Description                                                                                                                                   |
| --------------- | ----------------- | ------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `format`        | `format`          | `ImageFormat` | The format of the file.                                                                                                                       |
| `mimeType`      | `mime_type`       | `string`      | The MIME type of the format.                                                                                                                  |
| `width`         | `width`           | `number`      | The width that the file stores, before the orientation is applied.                                                                            |
| `height`        | `height`          | `number`      | The height that the file stores, before the orientation is applied.                                                                           |
| `hasAlpha`      | `has_alpha`       | `boolean`     | The image has an alpha channel or a `tRNS` chunk. A `tRNS` chunk does not always make a pixel transparent.                                    |
| `frameCount`    | `frame_count`     | `number`      | The number of frames, pages, or sub-images. 1 for a still image. For APNG, the value of the `acTL` chunk, which the function does not verify. |
| `orientation`   | `orientation`     | `number`      | The EXIF orientation from 1 to 8. 1 when the file has none.                                                                                   |
| `hasIccProfile` | `has_icc_profile` | `boolean`     | The file contains an ICC profile.                                                                                                             |

A PNG file also has these fields. In Node.js, the object has
`format: 'png'`. In Python, the object is a `PngInfo`, a subclass of
`ImageInfo`. Check the format before you read these fields: in TypeScript,
`if (info.format === 'png')`, and in Python,
`if isinstance(info, anyfiles_image.PngInfo)`.

| Node.js      | Python       | Type             | Description                                                                    |
| ------------ | ------------ | ---------------- | ------------------------------------------------------------------------------ |
| `bitDepth`   | `bit_depth`  | `number`         | The bit depth of each sample: 1, 2, 4, 8, or 16.                               |
| `colorType`  | `color_type` | `string`         | `'gray'`, `'gray-alpha'`, `'rgb'`, `'rgba'`, or `'indexed'`.                   |
| `interlaced` | `interlaced` | `boolean`        | The file uses Adam7 interlacing.                                               |
| `gamma`      | `gamma`      | `number \| null` | The value of the `gAMA` chunk, or `null` when there is none or its value is 0. |

A JPEG file also has these fields. In Node.js, the object has
`format: 'jpeg'`. In Python, the object is a `JpegInfo`, a subclass of
`ImageInfo`. A JPEG file has no alpha channel, so `hasAlpha` is always
`false`.

| Node.js       | Python        | Type      | Description                                                                          |
| ------------- | ------------- | --------- | ------------------------------------------------------------------------------------ |
| `progressive` | `progressive` | `boolean` | The file uses progressive coding.                                                    |
| `colorSpace`  | `color_space` | `string`  | The color space of the samples: `'gray'`, `'ycbcr'`, `'rgb'`, `'cmyk'`, or `'ycck'`. |

In Node.js, the object has only the fields of its own format. For example, a
PNG info object has no `progressive` field.

## `decode`

Decodes an encoded image to a raw image. `detect` selects the decoder. PNG
and JPEG files are supported now.

### Node.js

```ts
function decode(
  data: Uint8Array,
  options?: DecodeOptions | null,
): Promise<DecodedImage>
function decodeSync(
  data: Uint8Array,
  options?: DecodeOptions | null,
): DecodedImage

interface DecodedImage {
  width: number
  height: number
  pixelFormat: 'rgba8'
  data: Buffer
  /** The metadata of the file. */
  info: ImageInfo
}
```

```js
import { readFile } from 'node:fs/promises'
import { decode } from '@swc/anyfiles-image'

const image = await decode(await readFile('screenshot.png'))
image.data.length === image.width * image.height * 4
// => true
```

### Python

```python
def decode(
    data: Buffer,
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = 268435456,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage
```

`DecodedImage` is a subclass of `RawImage` with the property `info`.

```python
from pathlib import Path

import anyfiles_image

image = anyfiles_image.decode(Path("screenshot.png").read_bytes())
len(image.data) == image.width * image.height * 4
# => True
```

### JPEG decoding

The JPEG decoder is [zune-jpeg](https://crates.io/crates/zune-jpeg). It
decodes baseline and progressive files with Huffman coding. It does not
decode arithmetic coding, lossless JPEG, or 12-bit samples. It converts
grayscale, YCbCr, RGB, CMYK, and YCCK files to `rgba8`, with an alpha of 255.
It reads the EXIF orientation from the `APP1` segment and does not apply the
ICC profile. A file without an EOI marker after the scan data, for example
a partly downloaded file, fails with `ERR_IMAGE_DECODE`. Data after the EOI
marker is allowed.

The info of a JPEG file has a `frameCount` of 1. The decoder decodes only
the primary image, and the info does not count the other pictures of an
MPF (MPO) file, for example a gain map or the second picture of a stereo
pair.

The decoder does not give byte-identical pixels to libjpeg or a browser.
Decoders use different IDCT and chroma upsampling, so a sample can differ
by a few values.

The decoder has a known bug: it gives wrong pixels for a baseline file with
4:2:0 subsampling and a separate scan for each component. Most encoders
write one scan for all the components of a baseline file. The JPEG encoder
of this package does not write such a file.

### Decode options

| Node.js        | Python                                | Default                         | Description                                                                                                                                                                                                                             |
| -------------- | ------------------------------------- | ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `formats`      | `formats`                             | Every format that has a decoder | Accept only these formats. A file of another format fails with `ERR_UNSUPPORTED_FORMAT`.                                                                                                                                                |
| `maxPixels`    | `max_pixels`                          | `268435456` (16384 × 16384)     | The maximum value of `width * height`. A larger image fails with `ERR_IMAGE_LIMIT`.                                                                                                                                                     |
| `orientation`  | `orientation`                         | `'apply'`                       | `'apply'` rotates and flips the pixels as the EXIF orientation tells, as browsers do. `'ignore'` returns the pixels as the file stores them. A [preset](#presets) of the palette functions sets `'ignore'` when this option is not set. |
| `pixelFormat`  | `pixel_format`                        | `'rgba8'`                       | The pixel format of the result. Only `'rgba8'` is available.                                                                                                                                                                            |
| `png.checkCrc` | `png=PngDecodeOptions(check_crc=...)` | `true`                          | `true`: reject a bad CRC in `IHDR`, `PLTE`, or `IDAT`, and ignore an ancillary chunk with a bad CRC. `false`: use every chunk without a CRC check.                                                                                      |

In Python, `decode` takes these options as keyword arguments. The `decode`
argument of `compare_images` takes a `DecodeOptions` object with the same
keyword arguments:

```python
anyfiles_image.DecodeOptions(max_pixels=4096 * 4096, orientation="ignore")
```

The default of `orientation` in `DecodeOptions` is `None`, and its property
has the type `Literal["apply", "ignore"] | None`. `None` means `"apply"`, or
`"ignore"` when a preset of the palette functions sets it. So
`decode=DecodeOptions(max_pixels=...)` keeps the orientation of a preset.

Use `formats` and `maxPixels` for untrusted input. `formats` limits the code
that parses the input, and `maxPixels` stops a large image before the decoder
allocates the pixel buffer. In Python, `anyfiles_image.DEFAULT_MAX_PIXELS`
is the default value.

### Memory

The memory that a call needs grows with the number of pixels. These are
typical peak values for an 8-bit RGBA file:

| Call                                                            | Bytes for each pixel |
| --------------------------------------------------------------- | -------------------- |
| `decode`                                                        | 8                    |
| `compareImages` with two encoded inputs, no diff                | 8                    |
| `compareImages` with two encoded inputs, `'raw'`                | 16                   |
| `compareImages` with two encoded inputs, PNG diff               | 16                   |
| `compareImages` with two encoded inputs, `'raw'`, and `decoded` | 16                   |

The result of `decode` keeps 4 bytes for each pixel. The peak is higher,
because the binding copies the pixels into a `Buffer` or `bytes` object. A
decode of a 16-bit file or of a file without alpha needs up to 12 bytes for
each pixel. The asynchronous Node.js functions also copy raw inputs. At
the default `maxPixels`, a small file can make a decode use about 3 GB. For
a server, set `maxPixels` to the largest image that you expect.

### Orientation and chunk order

When the orientation is from 5 to 8 and `orientation` is `'apply'`, the
`width` and `height` of the result are the `height` and `width` of `info`.
The decoder reads the `eXIf`, `gAMA`, and `tRNS` chunks before the image
data, as the PNG specification requires. It ignores these chunks after the
image data. pngjs applies a `tRNS` chunk after the image data, so the pixels
that it makes transparent differ: they stay opaque in `decode`, and
`hasAlpha` is `false`.

### Conversion to `rgba8`

The decoder converts every PNG file to `rgba8` with the same rules as
`PNG.sync.read` of pngjs:

- Gray, gray-alpha, RGB, and indexed pixels expand to RGBA. The `tRNS` chunk
  sets the alpha. In a gray or RGB image, a pixel that `tRNS` makes
  transparent becomes `0, 0, 0, 0`.
- A sample with N bits scales to 8 bits with
  `floor(v * 255 / (2^N - 1) + 0.5)`. For 16-bit samples, this rounds; it
  does not take the high byte.
- The decoder does not apply gamma or ICC profiles. The `gAMA` value is in
  `info.gamma`, and `info.hasIccProfile` tells if a profile exists.

For each of the 162 valid files of PngSuite, the decoded pixels are
byte-identical to the pixels from pngjs 7.0.0.

Some files that are not valid decode without an error, and pngjs rejects
them:

- A chunk with a bad CRC, other than `IHDR`, `PLTE`, and `IDAT`, for example
  `gAMA`, `tRNS`, `eXIf`, or `IEND`. With the default `checkCrc`, the decoder
  ignores an ancillary chunk with a bad CRC.
- A palette index past the end of the `PLTE` chunk. The pixel becomes
  `0, 0, 0, 255`.
- Data after the `IEND` chunk.

Neither the decoder nor pngjs verifies the zlib checksum (Adler-32) at the
end of the image data.

## `decodeFile`

Decodes the image in the file at `path`. The result is the same as the
result of [`decode`](#decode) on the bytes of the file, and the function
takes the same [decode options](#decode-options).

The function reads the leading bytes of the file first. When the format is
not recognized, has no decoder, or is not in `formats`, the function fails
with `ERR_UNSUPPORTED_FORMAT` and does not read the rest of the file. Then it
reads the headers. When the image has more pixels than `maxPixels`, the
function fails with `ERR_IMAGE_LIMIT` and does not read the rest of the file.
Otherwise, it reads the whole file into native memory and decodes it. In
Node.js, the file does not go through a `Buffer`, and the asynchronous form
reads and decodes the file on the libuv thread pool.

### Node.js

```ts
function decodeFile(
  path: string | URL,
  options?: DecodeOptions | null,
): Promise<DecodedImage>
function decodeFileSync(
  path: string | URL,
  options?: DecodeOptions | null,
): DecodedImage
```

```js
import { decodeFile } from '@swc/anyfiles-image'

const image = await decodeFile('screenshot.png')
image.data.length === image.width * image.height * 4
// => true
```

A format error is the same error as the error of `decode`. An I/O error is
an `Error` whose `code` is the Node.js errno name, as for
[`detectFile`](#detectfile).

### Python

```python
def decode_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[ImageFormat] | None = None,
    max_pixels: int | None = 268435456,
    orientation: Literal["apply", "ignore"] | None = "apply",
    pixel_format: Literal["rgba8"] | None = "rgba8",
    png: PngDecodeOptions | None = None,
) -> DecodedImage
```

```python
import anyfiles_image

image = anyfiles_image.decode_file("screenshot.png")
len(image.data) == image.width * image.height * 4
# => True
```

A format error raises the same exception as `decode`. An I/O error raises
the `OSError` subclass of the error, as for [`detect_file`](#detectfile).

## `encode`

Encodes a raw image or an [indexed image](#indexedimage). The `format` of
the options selects the output format. PNG and JPEG are supported now.

### Node.js

```ts
function encode(image: RawImage | IndexedImage<ColorInput>, options: EncodeOptions): Promise<Buffer>
function encodeSync(image: RawImage | IndexedImage<ColorInput>, options: EncodeOptions): Buffer
```

An object with a `palette` is an indexed image. An object with a boolean
`palette`, or with `width * height * 4` bytes of `data`, is a raw image. So
the result of pngjs `PNG.sync.read` is a raw image: its `palette` is `false`,
or the colors of an indexed file, and its `data` holds RGBA pixels.

```js
import { readFile, writeFile } from 'node:fs/promises'
import { decode, encode } from '@swc/anyfiles-image'

const image = await decode(await readFile('screenshot.png'))
await writeFile(
  'copy.png',
  await encode(image, { format: 'png', compression: 'fast' }),
)
```

### Python

```python
def encode(image: RawImage | IndexedImage | Buffer, options: EncodeOptions) -> bytes
```

In Python, the class of the options selects the format. An array of pixels
is a raw image; see [NumPy arrays](#numpy-arrays). `PngEncodeOptions`
encodes PNG, and `JpegEncodeOptions` encodes JPEG.

```python
from pathlib import Path

import anyfiles_image

image = anyfiles_image.decode(Path("screenshot.png").read_bytes())
options = anyfiles_image.PngEncodeOptions(compression="fast")
Path("copy.png").write_bytes(anyfiles_image.encode(image, options))
```

### PNG options

| Node.js       | Python        | Default                     | Description                                                                       |
| ------------- | ------------- | --------------------------- | --------------------------------------------------------------------------------- |
| `format`      | (the class)   | Required                    | `'png'`.                                                                          |
| `colorType`   | `color_type`  | See below                   | `'rgba'`, `'rgb'`, `'gray'`, `'gray-alpha'`, `'auto'`, or `'indexed'`.            |
| `compression` | `compression` | `'balanced'`                | `'none'`, `'fastest'`, `'fast'`, `'balanced'`, or `'high'`.                       |
| `filter`      | `filter`      | Selected from `compression` | `'adaptive'`, `'none'`, `'sub'`, `'up'`, `'average'`, or `'paeth'`.               |
| `background`  | `background`  | `null` (white)              | The color that the encoder blends each pixel with for a color type without alpha. |

The encoder writes only the `IHDR`, `PLTE`, `tRNS`, `IDAT`, and `IEND`
chunks. It does not write gamma, a color profile, EXIF data, or text. When
you decode a file and encode it again, this metadata is lost. With
`orientation: 'ignore'`, the new file also loses its orientation.

When `colorType` is not set (Python: `color_type=None`, the default), it is
`'indexed'` for an indexed image and for the output of `applyPalette` and
`quantize`, and `'rgba'` otherwise.

Color types:

- `'indexed'` writes a `PLTE` chunk, and a `tRNS` chunk when a color has
  alpha below 255, with 1, 2, 4, or 8 bits for each index, by the size of
  the palette. The `tRNS` chunk ends at the last palette color with alpha
  below 255. For an indexed image, the file keeps the palette order. For a
  raw image, the colors are in the order of first appearance, and an image
  with more than 256 colors fails with `ERR_IMAGE_ENCODE`.
- `'rgb'`, `'gray'`, and `'gray-alpha'` can lose data. They use the same
  formulas as pngjs: alpha removal is
  `round((1 - a) * background + a * color)`, and gray is
  `trunc((r + g + b) / 3)`. A file that pngjs and this encoder make from the
  same pixels decodes to the same pixels.
- `'auto'` never loses data. It selects the first color type that keeps
  every pixel, in this order:
  1. `'gray'` when every pixel has `r == g == b` and alpha 255.
  2. `'indexed'` when the image has 256 colors or fewer.
  3. `'gray-alpha'` when every pixel has `r == g == b`.
  4. `'rgb'` when every alpha is 255.
  5. `'rgba'`.

  Gray and color samples are 8-bit. An indexed file uses 1, 2, 4, or 8 bits
  for each index, by the number of colors. `'auto'` reduces the color type,
  but the file is not always smaller than with `'rgba'`: a palette adds up to
  1 KiB, and indexed data can compress worse.

Compression levels. Each value is a zlib level with the default strategy.
When `filter` is not set, the encoder selects the filter in the table, but
it uses `'none'` for indexed data and for samples of fewer than 8 bits, as
libpng does. `'adaptive'` tries every filter on each row and selects the
filter with the smallest sum of absolute values, as libpng does.

| `compression` | zlib level | Default filter |
| ------------- | ---------- | -------------- |
| `'none'`      | 0          | `'none'`       |
| `'fastest'`   | 1          | `'up'`         |
| `'fast'`      | 3          | `'adaptive'`   |
| `'balanced'`  | 6          | `'adaptive'`   |
| `'high'`      | 9          | `'adaptive'`   |

The encoded bytes are not identical to the bytes of pngjs. The decoded pixels
are identical. The default of pngjs does not correspond to a zlib level. See
[PNG compression](../guide/node/migrate-from-pngjs-and-pixelmatch#png-compression).

### JPEG options

| Node.js             | Python               | Default        | Description                                                                         |
| ------------------- | -------------------- | -------------- | ----------------------------------------------------------------------------------- |
| `format`            | (the class)          | Required       | `'jpeg'`.                                                                           |
| `quality`           | `quality`            | `80`           | An integer from 1 to 100. A higher value keeps more detail and makes a larger file. |
| `progressive`       | `progressive`        | `false`        | Use progressive coding.                                                             |
| `chromaSubsampling` | `chroma_subsampling` | `'4:2:0'`      | `'4:4:4'`, `'4:2:2'`, or `'4:2:0'`. The encoder ignores it for `'gray'`.            |
| `colorType`         | `color_type`         | `'rgb'`        | `'rgb'` (the file stores YCbCr samples) or `'gray'`.                                |
| `background`        | `background`         | `null` (white) | The color that the encoder blends each pixel with. JPEG has no alpha channel.       |

```js
await encode(image, { format: 'jpeg', quality: 90, progressive: true })
```

```python
anyfiles_image.encode(image, anyfiles_image.JpegEncodeOptions(quality=90, progressive=True))
```

The encoder is [jpeg-encoder](https://crates.io/crates/jpeg-encoder). It
removes the alpha channel with the same formula as the PNG encoder:
`round((1 - a) * background + a * color)`. `'gray'` then uses
`trunc((r + g + b) / 3)`. For a subsampled file, the encoder averages the
chroma of each block, as libjpeg does.

The encoder uses the standard Huffman tables of the JPEG specification. It
does not calculate optimized tables, so the file is a few percent larger than
the file of an encoder that does, for example mozjpeg. It writes the `APP0`
(JFIF) segment and the image data. It does not write EXIF data or an ICC
profile.

At the same quality, the encoder uses the same quantization tables as
jpeg-js. See [Encoding](../guide/node/migrate-from-jpeg-js#encoding) in the
jpeg-js migration guide.

In Node.js, an option of the other format is an error. For example,
`{ format: 'png', quality: 80 }` fails with `ERR_INVALID_ARG_VALUE`.

## `compareImages`

Compares two images pixel by pixel with the algorithm of pixelmatch. Each
input is a raw image or an encoded file. The function can decode the inputs,
compare them, and encode the diff image in one call.

### Node.js

```ts
function compareImages(
  a: ImageInput,
  b: ImageInput,
  options?: CompareOptions | null,
): Promise<CompareResult>
function compareImagesSync(
  a: ImageInput,
  b: ImageInput,
  options?: CompareOptions | null,
): CompareResult

type ImageInput = RawImage | Uint8Array
```

In TypeScript, the result type depends on `diff`. With `diff: 'raw'`, the
result is a `CompareResultWithImage`, where `diffImage` is not `null`. With
encode options in `diff`, the result is a `CompareResultWithEncoded`, where
`diffEncoded` is not `null`.

```js
import { readFile, writeFile } from 'node:fs/promises'
import { compareImages } from '@swc/anyfiles-image'

const result = await compareImages(
  await readFile('expected.png'),
  await readFile('actual.png'),
  { threshold: 0.1, diff: { format: 'png' } },
)
if (result.diffPixels > 0) await writeFile('diff.png', result.diffEncoded)
```

A `Uint8Array`, for example a `Buffer`, is an encoded file. An object with
`width`, `height`, and `data` is a raw image. Other values, including other
typed arrays and `ArrayBuffer`, fail with `ERR_INVALID_ARG_TYPE`.

### Python

```python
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
) -> CompareResult
```

```python
from pathlib import Path

import anyfiles_image

result = anyfiles_image.compare_images(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
    threshold=0.1,
    diff=anyfiles_image.PngEncodeOptions(),
)
if result.diff_pixels > 0 and result.diff_encoded is not None:
    Path("diff.png").write_bytes(result.diff_encoded)
```

A `RawImage` is a raw image. An array with 2 or 3 dimensions, for example a
NumPy image, is also a raw image; see [NumPy arrays](#numpy-arrays). Another
object must support the buffer protocol and is an encoded file.

In Python, `diff_image`, `diff_encoded`, `decoded_a`, and `decoded_b` have
the type `... | None`. Check for `None` before you use them.

### Algorithms

pixelmatch changed its color metric in version 8, so a threshold that a
project tuned for one version does not give the same results with another
version. `algorithm` selects the behavior of one pixelmatch version, so a
project can change packages without new baselines.

| `algorithm`     | Same results as            | Color metric | Background of semi-transparent pixels |
| --------------- | -------------------------- | ------------ | ------------------------------------- |
| `'pixelmatch8'` | pixelmatch 8.0.0           | OKLab HyAB   | Checkerboard (hash), or white         |
| `'pixelmatch7'` | pixelmatch 7.2.0           | YIQ          | Checkerboard (pattern), or white      |
| `'pixelmatch6'` | pixelmatch 6.0.0 and 5.3.0 | YIQ          | White                                 |

`windowSize` and `ignoreMask` are options of pixelmatch 8. This function
applies them with every algorithm.

### Compare options

The option names and defaults are the names and defaults of pixelmatch 8, so
Node.js code can pass an existing pixelmatch options object. This function
checks the values more strictly than pixelmatch:

- `threshold` and `alpha` must be numbers from 0 to 1.
- A color must be an array of three integers from 0 to 255. In Python, a
  color is a sequence of three integers, for example a tuple or a list.
- `includeAA`, `diffMask`, and `checkerboard` must be booleans.
- In Node.js, `windowSize` works as in pixelmatch 8: a value that is not
  finite means no window, and another value is rounded down to an integer of
  1 or more. In Python, `window_size` must be an integer from 1 to 4294967295.
- An option that is `null` has its default value. pixelmatch uses `null` as
  the value, so for example `threshold: null` means 0 in pixelmatch and 0.1
  here.

| Node.js        | Python           | Default         | Description                                                                                                                                |
| -------------- | ---------------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `algorithm`    | `algorithm`      | `'pixelmatch8'` | The pixelmatch version whose results to reproduce.                                                                                         |
| `threshold`    | `threshold`      | `0.1`           | The color difference that makes a pixel different, from 0 to 1.                                                                            |
| `includeAA`    | `include_aa`     | `false`         | Count anti-aliased pixels as differences.                                                                                                  |
| `alpha`        | `alpha`          | `0.1`           | The opacity of unchanged pixels in the diff image, from 0 to 1.                                                                            |
| `aaColor`      | `aa_color`       | `[255, 255, 0]` | The color of anti-aliased pixels in the diff image.                                                                                        |
| `diffColor`    | `diff_color`     | `[255, 0, 0]`   | The color of different pixels in the diff image.                                                                                           |
| `diffColorAlt` | `diff_color_alt` | `diffColor`     | The color of pixels that are darker in the second image.                                                                                   |
| `diffMask`     | `diff_mask`      | `false`         | Draw the diff on a transparent background.                                                                                                 |
| `checkerboard` | `checkerboard`   | `true`          | Blend semi-transparent pixels with a checkerboard. `'pixelmatch6'` ignores it.                                                             |
| `windowSize`   | `window_size`    | `null`          | Also calculate the largest number of different pixels in any N × N window.                                                                 |
| `ignoreMask`   | `ignore_mask`    | `null`          | One byte for each pixel, row by row (`y * width + x`). The comparison skips pixels with a non-zero value. See [Ignore mask](#ignore-mask). |
| `decode`       | `decode`         | `null`          | The [decode options](#decode-options) for inputs that are encoded files. In Python, a `DecodeOptions`.                                     |
| `diff`         | `diff`           | `null`          | `'raw'` returns the diff image in `diffImage`. Encode options return an encoded file in `diffEncoded`. `null` makes no diff image.         |
| `decoded`      | `decoded`        | `false`         | Return the decoded pixels of the inputs that are encoded files in `decodedA` and `decodedB`. See [Decoded inputs](#decoded-inputs).        |

### Ignore mask

The mask has one byte for each pixel of the compared images, row by row: the
byte of the pixel at `x`, `y` has the index `y * width + x`. `width` and
`height` are the size after the orientation is applied, which is also the
size in the result.

For an encoded input with EXIF orientation 5 to 8, `readImageInfo` gives the
stored size, so swap the width and the height, or decode the file first. A
mask in the wrong orientation can have the right length, so the function
cannot detect the mistake.

### Result

| Node.js             | Python               | Type                           | Description                                                                                                                                  |
| ------------------- | -------------------- | ------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `width`             | `width`              | `number`                       | The width of the images.                                                                                                                     |
| `height`            | `height`             | `number`                       | The height of the images.                                                                                                                    |
| `diffPixels`        | `diff_pixels`        | `number`                       | The number of different pixels. The return value of pixelmatch without `windowSize`.                                                         |
| `antialiasedPixels` | `antialiased_pixels` | `number`                       | The number of different pixels that the comparison ignored as anti-aliasing.                                                                 |
| `windowDiffPixels`  | `window_diff_pixels` | `number \| null`               | The largest number of different pixels in any window. The return value of pixelmatch with `windowSize`. `null` when `windowSize` is not set. |
| `diffBounds`        | `diff_bounds`        | `Rect \| null`                 | The smallest rectangle (`x`, `y`, `width`, `height`) that contains all different pixels. `null` when there is none.                          |
| `diffImage`         | `diff_image`         | Raw image or `null`            | The diff image when `diff` is `'raw'`.                                                                                                       |
| `diffEncoded`       | `diff_encoded`       | `Buffer` or `bytes`, or `null` | The encoded diff image when `diff` is encode options.                                                                                        |
| `decodedA`          | `decoded_a`          | Raw image or `null`            | The decoded pixels of input a when `decoded` is `true` and input a is an encoded file.                                                       |
| `decodedB`          | `decoded_b`          | Raw image or `null`            | The decoded pixels of input b when `decoded` is `true` and input b is an encoded file.                                                       |

### Decoded inputs

With `decoded: true`, the result also has the pixels of each encoded input,
as `decode` returns them with the `decode` options. Use these pixels when
you need more than the diff image, for example to draw a composite of the
two images and the diff. Then you do not decode the files again. A raw
input is not copied: its `decodedA` or `decodedB` is `null`.

```js
const result = compareImagesSync(expectedPng, actualPng, { diff: 'raw', decoded: true })
const { decodedA: expected, decodedB: actual, diffImage } = result
```

```python
result = anyfiles_image.compare_images(expected_png, actual_png, diff="raw", decoded=True)
expected, actual, diff_image = result.decoded_a, result.decoded_b, result.diff_image
```

The decoded pixels add 4 bytes for each pixel of each input to the result.
When the inputs have different sizes, the function fails with
`ERR_IMAGE_SIZE_MISMATCH` and returns no pixels. To handle a size mismatch
without a second decode, read the sizes with `readImageInfo` (Python:
`read_image_info`) first. See [Ignore mask](#ignore-mask) for the size of a
file with EXIF orientation 5 to 8.

### Differences from pixelmatch

- The function takes images or encoded files, not pixel buffers with a
  separate width and height. It checks that the data has
  `width * height * 4` bytes, and that the two images have the same size.
- The function returns an object, not a number. `diffPixels` is always the
  total count, and `windowDiffPixels` is the windowed count, so one call
  gives both values.
- The function makes the diff image. It does not write into a buffer of the
  caller.
- `antialiasedPixels` and `diffBounds` are new.
- `diffPixels`, `windowDiffPixels`, and the bytes of the diff image are
  identical to the selected pixelmatch version when pixelmatch writes into a
  `Uint8Array` or a `Buffer`. pixelmatch can write different values into a
  `Uint8ClampedArray`, because JavaScript rounds and clamps for that type.
  The diff image of this function follows the `Uint8Array` behavior.

When both inputs are byte-identical encoded files, `diff` is `null`, and
`decoded` is `false`, the function reads only the header of one file and
returns `diffPixels: 0`. It
still makes the checks of the `decode` options that need only the header,
for example `formats` and `maxPixels`. In this case, it does not find errors
in the image data.

## `ssim`

Calculates the structural similarity (SSIM) of two images. Each input is a
raw image or an encoded file. The result is one score from -1 to 1. Images
with identical luma give 1, and images with a very small difference in luma
can also round to 1. Use it to test image codecs and rendering, with a pass
threshold that is less sensitive to noise than a count of different pixels.
To migrate from ssim.js or scikit-image, read
[Migrate from ssim.js](../guide/node/migrate-from-ssim-js) or
[Migrate SSIM from scikit-image](../guide/python/migrate-from-scikit-image).

### Node.js

```ts
function ssim(a: ImageInput, b: ImageInput, options?: SsimOptions | null): Promise<SsimResult>
function ssimSync(a: ImageInput, b: ImageInput, options?: SsimOptions | null): SsimResult

interface SsimOptions {
  /** Return the SSIM map, a raw 'rgba8' image with gray pixels. Default: false. */
  map?: boolean | null
  decode?: DecodeOptions | null
}
```

In TypeScript, with `map: true`, the result is an `SsimResultWithMap`, where
`map` is not `null`.

```js
import { readFile } from 'node:fs/promises'
import { ssim } from '@swc/anyfiles-image'

const result = await ssim(await readFile('expected.png'), await readFile('actual.png'))
if (result.ssim < 0.98) throw new Error(`SSIM is ${result.ssim}`)
```

### Python

```python
def ssim(
    a: RawImage | Buffer,
    b: RawImage | Buffer,
    *,
    map: bool | None = False,
    decode: DecodeOptions | None = None,
) -> SsimResult
```

```python
from pathlib import Path

import anyfiles_image

result = anyfiles_image.ssim(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
)
assert result.ssim >= 0.98, result.ssim
```

The inputs are the same as the inputs of [`compareImages`](#compareimages).

### SSIM options

| Node.js  | Python   | Default | Description                                                                                            |
| -------- | -------- | ------- | ------------------------------------------------------------------------------------------------------ |
| `map`    | `map`    | `false` | Return the SSIM map in `map`.                                                                          |
| `decode` | `decode` | `null`  | The [decode options](#decode-options) for inputs that are encoded files. In Python, a `DecodeOptions`. |

### SSIM result

| Node.js | Python | Type                | Description                                                                                                                                                  |
| ------- | ------ | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `ssim`  | `ssim` | `number`            | The mean SSIM, from -1 to 1. Images with identical luma give 1.                                                                                              |
| `map`   | `map`  | Raw image or `null` | An `rgba8` image of the same size as the inputs. Each pixel is `round(clamp(ssim, 0, 1) * 255)` in R, G, and B, and 255 in A. `null` unless `map` is `true`. |

The map shows the SSIM of the window around each pixel: white where the
images are similar, and dark where they are different. It includes the
pixels near the edges, which the mean does not include.

### Algorithm

The function follows Wang et al., 2004, with these settings:

- It composites each pixel over white with straight alpha. Then it
  calculates the luma with the ITU-R BT.601 weights, `0.299 R + 0.587 G +
  0.114 B`, as a floating-point value from 0 to 255. A transparent pixel and
  an opaque white pixel give the same luma.
- The window is a Gaussian window with sigma 1.5 and truncation 3.5, which
  is 11 × 11 pixels. At the edges, the filter reflects the image.
- `K1` is 0.01, `K2` is 0.03, the data range is 255, and the covariance is
  the population covariance.
- The mean is over the pixels that are 5 or more pixels from each edge.

These are the settings of
`skimage.metrics.structural_similarity(a, b, gaussian_weights=True, sigma=1.5, use_sample_covariance=False, data_range=255)`
in scikit-image, on the luma of the two images. The result is within 1e-6 of
the result of scikit-image.

The images must have the same size, or the function fails with
`ERR_IMAGE_SIZE_MISMATCH`, as `compareImages` does. Each side must be 11
pixels or more, or the function fails with `ERR_INVALID_ARG_VALUE` (Python:
`ValueError`).

### SSIM and `compareImages`

- `compareImages` counts the pixels whose color difference is more than a
  threshold. Each pixel is the same or different. A small change in many
  pixels, for example noise or a different compression, can make many
  different pixels.
- `ssim` gives one score for the perceived similarity. It compares the
  mean, the contrast, and the structure of the luma in a window around each
  pixel, so small noise lowers the score a little. It does not compare
  colors: two images with the same luma give 1.
- Use `compareImages` when the pixels must be the same, for example in
  screenshot tests. Use `ssim` when the images can differ a little, for
  example after lossy encoding or on a different renderer.

## `resize`

Resizes an image. The input is a raw image or an encoded file. The result is
a raw image, or an encoded file when `output` is encode options. With an
encoded input and an encoded output, one call decodes, resizes, and encodes,
and no pixel buffer goes through JavaScript or Python.

### Node.js

```ts
function resize(image: ImageInput, options: ResizeOptions): Promise<RawImage | Buffer>
function resizeSync(image: ImageInput, options: ResizeOptions): RawImage | Buffer
```

In TypeScript, the result is a `Buffer` when `output` is encode options, and
a raw image otherwise.

```js
import { readFile, writeFile } from 'node:fs/promises'
import { decode, resize } from '@swc/anyfiles-image'

// A capture at device scale 2 to CSS pixels.
const capture = await decode(await readFile('capture.png'))
const css = await resize(capture, { width: capture.width / 2, height: capture.height / 2 })

// The long side to 768 px or less, from a PNG file to a PNG file.
await writeFile(
  'small.png',
  await resize(await readFile('screenshot.png'), {
    width: 768,
    height: 768,
    fit: 'inside',
    output: { format: 'png' },
  }),
)
```

### Python

```python
def resize(
    image: RawImage | Buffer,
    *,
    width: int | None = None,
    height: int | None = None,
    fit: Literal["fill", "inside", "outside"] | None = "fill",
    filter: Literal["box", "nearest", "jimp"] | None = "box",
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | EncodeOptions | None = "raw",
) -> RawImage | bytes
```

```python
from pathlib import Path

import anyfiles_image

small = anyfiles_image.resize(
    Path("screenshot.png").read_bytes(),
    width=768,
    height=768,
    fit="inside",
    output=anyfiles_image.PngEncodeOptions(),
)
Path("small.png").write_bytes(small)
```

### Resize options

| Node.js  | Python   | Default  | Description                                                                                               |
| -------- | -------- | -------- | --------------------------------------------------------------------------------------------------------- |
| `width`  | `width`  | `null`   | The target width, an integer from 1 to 2^31 - 1.                                                          |
| `height` | `height` | `null`   | The target height, an integer from 1 to 2^31 - 1.                                                         |
| `fit`    | `fit`    | `'fill'` | How to use `width` and `height` when both are set. See [Target size](#target-size).                       |
| `filter` | `filter` | `'box'`  | `'box'`, `'nearest'`, or `'jimp'`. See [Filters](#filters).                                               |
| `decode` | `decode` | `null`   | The [decode options](#decode-options) for an input that is an encoded file. In Python, a `DecodeOptions`. |
| `output` | `output` | `'raw'`  | `'raw'` returns a raw image. Encode options return an encoded file.                                       |

### Target size

Set `width`, `height`, or both. When neither is set, the function fails with
`ERR_INVALID_ARG_VALUE` (Python: `ValueError`).

- Only `width` or only `height`: the other side keeps the aspect ratio of the
  source.
- Both, with `fit: 'fill'`: the result has this size. The aspect ratio can
  change.
- Both, with `fit: 'inside'`: the result keeps the aspect ratio, and is as
  large as possible but not wider than `width` or higher than `height`. Use
  it to limit the long side.
- Both, with `fit: 'outside'`: the result keeps the aspect ratio, and is as
  small as possible but not narrower than `width` or lower than `height`.

A side that keeps the aspect ratio is `round(side * scale)`, rounded half up,
and at least 1. For example, 2880 × 1800 with `width: 768` gives 768 × 480.
An image that already has the target size gives a copy of its pixels.

### Filters

`'box'` is an area average. Each channel of a target pixel, alpha too, is the
mean of the source pixels that the target pixel covers, rounded half up. The
channels are not premultiplied. The result is the same, byte for byte, as
this JavaScript reference for every input and output size:

```js
const xRatio = sourceWidth / targetWidth
const yRatio = sourceHeight / targetHeight
// For each target pixel (tx, ty):
const y0 = Math.floor(ty * yRatio)
const y1 = Math.min(sourceHeight, Math.max(y0 + 1, Math.floor((ty + 1) * yRatio)))
const x0 = Math.floor(tx * xRatio)
const x1 = Math.min(sourceWidth, Math.max(x0 + 1, Math.floor((tx + 1) * xRatio)))
// Each channel: Math.round(sum of the source pixels in x0..x1, y0..y1 / count)
```

When the target is larger than the source, each target pixel takes one source
pixel, so `'box'` enlarges as nearest neighbor does.

`'nearest'` takes the source pixel at `floor((t + 0.5) * source / target)`
for each target pixel. It does not mix colors, so it suits pixel art and
masks.

`'jimp'` is the default resizer of jimp 0.22, an area average, which
node-vibrant uses. The sample options `downscale` and `maxDimension` of the
palette functions use it. See [Custom pixel filters](#custom-pixel-filters).

## `crop`

Copies the pixels in a rectangle to a new image. The input is a raw image or
an encoded file. The result is a raw image, or an encoded file when `output`
is encode options.

The rectangle must be inside the image, and its width and height must be 1
or more. Otherwise, the function fails with `ERR_INVALID_ARG_VALUE` (Python:
`ValueError`). The result of [`alphaBounds`](#alphabounds) is a valid
rectangle.

### Node.js

```ts
function crop(image: ImageInput, rect: Rect, options?: CropOptions | null): Promise<RawImage | Buffer>
function cropSync(image: ImageInput, rect: Rect, options?: CropOptions | null): RawImage | Buffer

interface CropOptions {
  decode?: DecodeOptions | null
  /** Default: 'raw'. */
  output?: 'raw' | EncodeOptions | null
}
```

`rect` is an object with the integer properties `x`, `y`, `width`, and
`height`.

### Python

```python
def crop(
    image: RawImage | Buffer,
    rect: Rect,
    *,
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | EncodeOptions | None = "raw",
) -> RawImage | bytes
```

Make a rectangle with `Rect(x, y, width, height)`.

## `alphaBounds`

Returns the smallest rectangle that contains every pixel whose alpha is
`minAlpha` or more. Returns `null` in Node.js and `None` in Python when there
is no such pixel. The input is a raw image or an encoded file.

- With the default `minAlpha: 255`, the rectangle contains the opaque pixels.
  For example, a window capture on macOS has a semi-transparent shadow
  around the opaque window.
- With `minAlpha: 1`, the rectangle contains every pixel that is not fully
  transparent. Use it to trim transparent edges.
- With `minAlpha: 0`, the rectangle is the full image.

### Node.js

```ts
function alphaBounds(image: ImageInput, options?: AlphaBoundsOptions | null): Promise<Rect | null>
function alphaBoundsSync(image: ImageInput, options?: AlphaBoundsOptions | null): Rect | null

interface AlphaBoundsOptions {
  /** An integer from 0 to 255. Default: 255. */
  minAlpha?: number | null
  decode?: DecodeOptions | null
}
```

Decode the file once, then find the bounds and crop to them:

```js
import { readFile, writeFile } from 'node:fs/promises'
import { alphaBounds, crop, decode } from '@swc/anyfiles-image'

const capture = await decode(await readFile('window.png'))
const bounds = await alphaBounds(capture)
if (bounds) await writeFile('window-only.png', await crop(capture, bounds, { output: { format: 'png' } }))
```

### Python

```python
def alpha_bounds(
    image: RawImage | Buffer,
    *,
    min_alpha: int | None = 255,
    decode: DecodeOptions | None = None,
) -> Rect | None
```

```python
from pathlib import Path

import anyfiles_image

capture = anyfiles_image.decode(Path("window.png").read_bytes())
bounds = anyfiles_image.alpha_bounds(capture)
if bounds is not None:
    window = anyfiles_image.crop(capture, bounds, output=anyfiles_image.PngEncodeOptions())
    Path("window-only.png").write_bytes(window)
```

## `hashImage`

Computes a perceptual hash of an image with the same result as the Python
package [imagehash](https://github.com/JohannesBuchner/imagehash) 4.3.2. With
`hashes`, one call computes several hashes. It decodes the input and
converts it to grayscale once. The input is a raw image or an encoded file.
See [Migrate from imagehash](../guide/python/migrate-from-imagehash).

### Node.js

```ts
function hashImage(image: ImageInput, options: HashImageOptions): Promise<ImageHash>
function hashImage(image: ImageInput, options: HashImageManyOptions): Promise<ImageHash[]>
function hashImageSync(image: ImageInput, options: HashImageOptions): ImageHash
function hashImageSync(image: ImageInput, options: HashImageManyOptions): ImageHash[]

// `algorithm` and the options of the algorithm. See Hash algorithms.
type HashAlgorithmOptions = { algorithm: HashAlgorithm /* , options */ }
type HashImageOptions = HashAlgorithmOptions & { decode?: DecodeOptions | null }

// One hash of `hashes`. The decode options are not in each hash.
type HashSpec = HashAlgorithmOptions & { decode?: null; hashes?: null }
interface HashImageManyOptions {
  hashes: readonly HashSpec[]
  decode?: DecodeOptions | null
}

interface ImageHash {
  algorithm: HashAlgorithm
  rows: number
  columns: number
  hex: string
}
```

`HashImageOptions` and `HashSpec` are exported types. Each has `algorithm`
and the options of the algorithm. See [Hash algorithms](#hash-algorithms).
`HashAlgorithmOptions` above only shows the shape; it is not exported.

```js
import { readFile } from 'node:fs/promises'
import { hashDistanceSync, hashImage } from '@swc/anyfiles-image'

const a = await hashImage(await readFile('a.png'), { algorithm: 'phash' })
const b = await hashImage(await readFile('b.png'), { algorithm: 'phash' })
if (hashDistanceSync(a, b) <= 8) console.log('similar images')

// Several hashes from one decode, in the order of `hashes`.
const [phash, dhash] = await hashImage(await readFile('a.png'), {
  hashes: [{ algorithm: 'phash' }, { algorithm: 'dhash', hashSize: 16 }],
})
```

### Python

```python
def hash_image(
    image: RawImage | Buffer,
    *,
    algorithm: HashAlgorithm | None = None,
    hash_size: int | None = None,
    high_freq_factor: int | None = None,
    image_scale: int | None = None,
    wavelet: Literal["haar", "db4"] | None = None,
    remove_max_haar_ll: bool | None = None,
    bin_bits: int | None = None,
    hashes: Sequence[HashSpec] | None = None,
    decode: DecodeOptions | None = None,
) -> ImageHash | list[ImageHash]

class HashSpec:
    def __init__(
        self,
        algorithm: HashAlgorithm,
        *,
        hash_size: int | None = None,
        high_freq_factor: int | None = None,
        image_scale: int | None = None,
        wavelet: Literal["haar", "db4"] | None = None,
        remove_max_haar_ll: bool | None = None,
        bin_bits: int | None = None,
    ) -> None: ...
```

With `algorithm`, the result is an `ImageHash`. With `hashes`, the result is
a `list[ImageHash]` in the same order.

```python
from pathlib import Path

import anyfiles_image
from anyfiles_image import HashSpec

a = anyfiles_image.hash_image(Path("a.png").read_bytes(), algorithm="phash")
b = anyfiles_image.hash_image(Path("b.png").read_bytes(), algorithm="phash")
if a - b <= 8:
    print("similar images")

# Several hashes from one decode, in the order of `hashes`.
phash, dhash = anyfiles_image.hash_image(
    Path("a.png").read_bytes(),
    hashes=[HashSpec("phash"), HashSpec("dhash", hash_size=16)],
)
```

Give `algorithm` with its options, or `hashes`. Otherwise the function fails
with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).

### Hash algorithms

`algorithm` is the name of the imagehash function. The defaults are the
defaults of imagehash.

| `algorithm`        | Options                                                | Bits                                                                                                                       |
| ------------------ | ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `'average_hash'`   | `hashSize`                                             | `hashSize` × `hashSize`. A pixel is brighter than the mean.                                                                |
| `'phash'`          | `hashSize`, `highFreqFactor`                           | `hashSize` × `hashSize`. A low frequency of the DCT is greater than the median.                                            |
| `'phash_simple'`   | `hashSize`, `highFreqFactor`                           | `hashSize` × `hashSize`. A frequency of the DCT of a row is greater than the mean.                                         |
| `'dhash'`          | `hashSize`                                             | `hashSize` × `hashSize`. A pixel is brighter than its left neighbor.                                                       |
| `'dhash_vertical'` | `hashSize`                                             | `hashSize` × `hashSize`. A pixel is brighter than its upper neighbor.                                                      |
| `'whash'`          | `hashSize`, `imageScale`, `wavelet`, `removeMaxHaarLL` | `hashSize` × `hashSize` with `'haar'`. With `'db4'`, more when the image scale is larger than `hashSize`, as in imagehash. |
| `'colorhash'`      | `binBits`                                              | 14 × `binBits`. The fractions of black, gray, and colored pixels in hue bins.                                              |

| Node.js           | Python               | Default  | Description                                                                                                                                                                                                 |
| ----------------- | -------------------- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `hashSize`        | `hash_size`          | `8`      | The number of rows and columns of the hash, an integer from 2 to 256. A power of 2 for `'whash'`.                                                                                                           |
| `highFreqFactor`  | `high_freq_factor`   | `4`      | `'phash'` and `'phash_simple'` resize the image to `hashSize * highFreqFactor` pixels on each side. 2 or more for `'phash_simple'`. See [Size limits](#size-limits).                                        |
| `imageScale`      | `image_scale`        | `null`   | The size that `'whash'` resizes the image to, a power of 2 from `hashSize` to 4096. `null` is the largest power of 2 that is not more than the shorter side, or `hashSize` when that power of 2 is smaller. |
| `wavelet`         | `wavelet`            | `'haar'` | The wavelet of `'whash'`: `'haar'` or `'db4'`. The `mode` argument of imagehash.                                                                                                                            |
| `removeMaxHaarLL` | `remove_max_haar_ll` | `true`   | `'whash'` removes the lowest Haar frequency first.                                                                                                                                                          |
| `binBits`         | `bin_bits`           | `3`      | The bits of each of the 14 bins of `'colorhash'`, from 1 to 16. The `binbits` argument of imagehash.                                                                                                        |
| `decode`          | `decode`             | `null`   | The [decode options](#decode-options) for an input that is an encoded file. Not in `HashSpec`.                                                                                                              |

An option that the algorithm does not use fails with `ERR_INVALID_ARG_VALUE`
(Python: `ValueError`), for example `highFreqFactor` with `'dhash'`.

### Size limits

imagehash has no limits. This function limits the sizes, so that a large
option value cannot use too much memory:

- `hashSize` is from 2 to 256. imagehash accepts 1 for `phash_simple`,
  `dhash_vertical`, and `whash`.
- For `'phash'` and `'phash_simple'`, `hashSize * highFreqFactor` is 1000 or
  less, or 1024, and has no prime factor over 131. With the default factor
  4, every `hashSize` up to 250 and 256 is valid, except the prime numbers
  from 137 to 241.
- For `'whash'`, the image scale is 4096 or less. At 4096, one call uses
  about 700 MB of memory. When that memory is not available, the call fails
  with `ERR_INVALID_IMAGE` (Python: `InvalidImageError`). Without
  `imageScale`, an image with a shorter side of 8192 pixels or more fails.
  Set `imageScale` for such an image.

### Result

| Node.js     | Python      | Type                                    | Description                                                                                          |
| ----------- | ----------- | --------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `algorithm` | `algorithm` | `HashAlgorithm` (Python: `... \| None`) | The algorithm. In Python, `None` for an `ImageHash` that was made from a string without `algorithm`. |
| `rows`      | `rows`      | `number`                                | The number of rows of the bit matrix.                                                                |
| `columns`   | `columns`   | `number`                                | The number of columns of the bit matrix.                                                             |
| `hex`       | `hex`       | `string`                                | The hexadecimal form: the same string as `str(hash)` in imagehash.                                   |

`hex` has the bits in row order. The first bit is the most significant
bit, and zero bits pad the start to a multiple of 4 bits. A 64-bit hash fits
in a `BigInt`: `BigInt('0x' + hash.hex)` in Node.js and `int(hash.hex, 16)`
in Python.

In Python, the result is an `ImageHash` object. `str(hash)` is `hash.hex`,
and `a - b` is the Hamming distance, as in imagehash. Two hashes are equal
when they have the same shape and bits. To make a hash from a stored string,
use `ImageHash(hex, *, rows=None, columns=None, algorithm=None)`. Without `rows`
and `columns`, the shape is square, as `hex_to_hash` of imagehash gives. With
`algorithm="colorhash"`, the shape has 14 rows, the shape of a colorhash.
`hash(h)` uses all the bits. In imagehash, `hash(h)` adds a weight for each
set bit, and the weights repeat every 8 bits, so many different hashes have
the same `hash(h)`. `ImageHash` and `HashSpec` can be pickled, for example to return
hashes from a process pool.

`numpy.asarray(h)` returns the bits as a `bool` array with the shape
`(rows, columns)`, the same array as `h.hash` in imagehash.
`ImageHash.from_array(bits, *, algorithm=None)` makes a hash from such an
array, for example from `h.hash` of imagehash. The array has the type
`bool`, or `uint8` with the values 0 and 1.

### Compatibility with imagehash

For a raw image, the result is the same as imagehash for the Pillow image
`Image.frombytes("RGBA", (width, height), data)`. The tests compare more
than 400 hashes of sample images with imagehash 4.3.2, Pillow 13.0,
SciPy 1.18, PyWavelets 1.10, and NumPy 2.5 on x86-64 Linux with glibc 2.39,
on a CPU with FMA.

- The function follows the integer and floating-point arithmetic of these
  libraries, also for images with flat areas, where many coefficients are
  exactly equal to the median. Other versions of Pillow and SciPy can give
  other bits for some images, because their arithmetic can change between
  versions. SciPy on other platforms can also round differently. glibc has
  another `sin` and `cos` for CPUs without FMA, so SciPy on such a CPU can
  give other bits for flat images.
- The function gives the same bits on every platform, also in the
  WebAssembly build. It does not use the `sin` and `cos` of the platform,
  which round differently on different platforms.
- The alpha channel has no effect, as in `convert("L")` of Pillow. The RGB
  values of transparent pixels count.
- An encoded file goes through `decode`, which applies the EXIF orientation.
  Pillow does not. To get the hash of imagehash for a file with an EXIF
  orientation, decode with `orientation: 'ignore'` (Python:
  `orientation="ignore"`). Pillow also converts some PNG files to other
  pixels. See [Conversion to `rgba8`](#conversion-to-rgba8).
- A JPEG file can give other bits than imagehash. `decode` uses another
  JPEG decoder than Pillow, and some pixel values differ by a few levels.
  In a test with 33 JPEG files, 10 of 165 hashes had 1 to 4 different bits.
  For the same bits, give the pixels that Pillow decodes as a raw image.
- imagehash takes a `mean` function for `average_hash`. This function always
  uses the mean.
- `crop_resistant_hash` is not available.

## `hashDistanceSync`

Returns the number of bits that differ between two hashes: the Hamming
distance, as `a - b` in imagehash. Each hash is an `ImageHash` or its
hexadecimal form. In Python, the function is `hash_distance`, and
`a - b` and `a.distance(b)` give the same value.

```ts
function hashDistanceSync(a: ImageHashInput | string, b: ImageHashInput | string): number

interface ImageHashInput {
  hex: string
  rows: number
  columns: number
  algorithm?: HashAlgorithm | null
}
```

```python
def hash_distance(a: ImageHash | str, b: ImageHash | str) -> int
```

The function fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`) in
these cases:

- The hexadecimal forms have different lengths.
- Two hash objects have different `rows` or `columns`.
- Two hash objects have different algorithms. A hash without `algorithm`
  matches any algorithm.
- A string does not have the length or the zero padding bits of the hash
  object that it is compared with.
- A string is not a hexadecimal number. Upper case and lower case digits are
  equal.

## Palettes and quantization

These functions reduce the colors of an image and extract its color palette.
The input is a raw image or an encoded file. `extractPalette` and
`extractSwatches` also take several images, which then share one palette.
The outputs are:

- A palette: a list of colors. Each color has the number of sampled pixels
  that it represents.
- Named swatches (Vibrant, Muted, DarkVibrant, DarkMuted, LightVibrant, and
  LightMuted) that are selected from a palette.
- An image that is mapped to a palette: an indexed image (one palette index
  for each pixel), a raw RGBA image, or an encoded file. An indexed PNG file
  keeps the order of the palette.

| Purpose                                     | Node.js (asynchronous / synchronous)      | Python             |
| ------------------------------------------- | ----------------------------------------- | ------------------ |
| Build a palette from images                 | `extractPalette` / `extractPaletteSync`   | `extract_palette`  |
| Build a palette and select named swatches   | `extractSwatches` / `extractSwatchesSync` | `extract_swatches` |
| Select named swatches from a palette        | `selectSwatchesSync`                      | `select_swatches`  |
| Map the pixels of an image to a palette     | `applyPalette` / `applyPaletteSync`       | `apply_palette`    |
| Build a palette and map the pixels to it    | `quantize` / `quantizeSync`               | `quantize`         |
| Find the palette color nearest to a color   | `nearestColorSync`                        | `nearest_color`    |
| Reorder the palette of an indexed image     | `remapPaletteSync`                        | `remap_palette`    |
| The 226 colors of the Pillow WEB palette    | `webPalette` (constant)                   | `WEB_PALETTE`      |
| The swatch roles in the order of `Swatches` | `swatchRoles` (constant)                  | `SWATCH_ROLES`     |

A [preset](#presets) sets the defaults of the options so that the result is
the same as the result of another package: colorthief, node-vibrant,
image-q, gifenc, Pillow, colorgram.py, or extcolors. An option that you set
replaces the value of the preset. These guides map the API of each package:

- Node.js: [Migrate from image-q](../guide/node/migrate-from-image-q),
  [Migrate from colorthief](../guide/node/migrate-from-colorthief),
  [Migrate from node-vibrant](../guide/node/migrate-from-node-vibrant), and
  [Migrate from gifenc](../guide/node/migrate-from-gifenc).
- Python:
  [Migrate from Pillow quantize](../guide/python/migrate-from-pillow-quantize),
  [Migrate from colorthief](../guide/python/migrate-from-colorthief),
  [Migrate from colorgram.py and extcolors](../guide/python/migrate-from-colorgram-and-extcolors),
  and [Migrate from imagequant](../guide/python/migrate-from-imagequant).

These tasks are out of scope:

- Reading the palette or the indices of an indexed input file. The decoder
  converts every file to `rgba8`.
- GIF encoding. `applyPalette` gives the indices and the palette for a GIF
  encoder, for example gifenc.
- Inputs other than a raw `rgba8` image or an encoded file: browser objects
  (`HTMLImageElement`, canvas, video, `ImageBitmap`), URLs, file paths,
  streams, and Pillow `Image` objects. Read a file with `readFile` or
  `Path.read_bytes()`, or decode it with `decodeFile`.
- Progress callbacks, cancellation, and a command-line interface.
- General color tools: color-space conversion other than hex and HSL, color
  names, WCAG contrast, and the distance between two colors outside of a
  palette lookup.
- Custom callbacks: pixel filters, distance formulas, quantizers, and swatch
  generators.

### Examples

```js
import { readFile, writeFile } from 'node:fs/promises'
import { extractPalette, extractSwatches, quantize } from '@swc/anyfiles-image'

const png = await readFile('photo.png')

// Five main colors, largest first.
const colors = await extractPalette(png, { colors: 5 })
console.log(colors.map((c) => c.hex))

// The swatches of node-vibrant.
const swatches = await extractSwatches(png)
console.log(swatches.Vibrant?.hex, swatches.Vibrant?.titleTextColor)

// The fewest colors for quality 80, at least 65, as an indexed PNG file.
await writeFile(
  'small.png',
  await quantize(png, {
    quality: { min: 65, target: 80 },
    dither: 'floyd-steinberg',
    output: { format: 'png' },
  }),
)
```

```python
from pathlib import Path

import anyfiles_image as ai

png = Path("photo.png").read_bytes()

print([c.hex for c in ai.extract_palette(png, colors=5)])

swatches = ai.extract_swatches(png)
if swatches.vibrant is not None:
    print(swatches.vibrant.hex, swatches.vibrant.title_text_color)

small = ai.quantize(
    png,
    quality_min=65,
    quality_target=80,
    dither="floyd-steinberg",
    output=ai.PngEncodeOptions(),
)
Path("small.png").write_bytes(small)
```

### Threads and buffers

The asynchronous functions run on the libuv thread pool and copy their input
buffers first, as the other functions do. For many large frames, the `Sync`
forms in a worker thread do not copy. Each call uses one thread, and the
results do not depend on the number of threads. Python releases the GIL.
`selectSwatchesSync`, `nearestColorSync`, and `remapPaletteSync` do not
decode images and have no asynchronous form.

Returned buffers are new, the caller owns them, and their `byteOffset` is 0.
In Node.js, the results (`PaletteColor`, `Swatch`, `Swatches`, and the
palette of an `IndexedImageBuffer`) are plain objects with own enumerable
data properties, so `JSON.stringify`, `structuredClone`, and `postMessage`
keep every field. In Python, `PaletteColor`, `Swatch`, and `IndexedImage`
can be pickled and copied, so a process pool can return them. A pickle that
an earlier version made loads with a later version.

## `extractPalette`

Builds a palette from one image or from several images. Each input is a raw
image or an encoded file, and the inputs can have different sizes. The
samples of all images go into one histogram. The function returns an empty
array when no pixel passes the filters, unless `fallback` is
`'colorthief'`.

### Node.js

```ts
function extractPalette(
  images: ImageInput | readonly ImageInput[],
  options?: PaletteOptions | null,
): Promise<PaletteColor[]>
function extractPaletteSync(
  images: ImageInput | readonly ImageInput[],
  options?: PaletteOptions | null,
): PaletteColor[]
```

```js
import { readFile } from 'node:fs/promises'
import { extractPalette } from '@swc/anyfiles-image'

const png = await readFile('photo.png')

// The palette of colorthief 3 getPalette, and its getColor.
const palette = await extractPalette(png, { preset: 'colorthief3' })
const [dominant] = await extractPalette(png, { preset: 'colorthief3', colors: 5 })
console.log(dominant.rgb, dominant.hex, dominant.population)
```

### Python

```python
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
) -> list[PaletteColor]
```

```python
from pathlib import Path

import anyfiles_image as ai

png = Path("photo.png").read_bytes()

# The palette of colorthief (PyPI) get_palette, and its get_color.
palette = [c.rgb for c in ai.extract_palette(png, preset="colorthief-py")]
r, g, b = ai.extract_palette(png, preset="colorthief-py", colors=5)[0]
```

Every option that a preset can set has the default `None` in the
signature. The [Palette options](#palette-options) table gives the value
without a preset, and the [Presets](#presets) table gives the values of the
presets. So a value that you give, also a value equal to the default without
a preset, always replaces the value of the preset.

### Inputs

- A `Uint8Array` (Python: an object with the buffer protocol) is one encoded
  file. An object with `width`, `height`, and `data` (Python: a `RawImage`)
  is a raw image. An array or a sequence of these is several images. An
  empty array fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).
- When an input of an array cannot be decoded, the error has the property
  `index` (Python: the attribute `index`), the position of the input.
- In Python, a `str` or a `PathLike` raises `TypeError` with a hint to use
  `Path(p).read_bytes()`. A file object raises `TypeError` with a hint to
  use `f.read()` or `buf.getbuffer()`. A buffer with `ndim >= 2`, for
  example a NumPy image, is one raw image; see [NumPy arrays](#numpy-arrays).

### Palette options

| Node.js       | Python         | Default without a preset | Description                                                                                                                                                                                                                         |
| ------------- | -------------- | ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `preset`      | `preset`       | `null`                   | Sets the defaults of the other options. See [Presets](#presets).                                                                                                                                                                    |
| `colors`      | `colors`       | `10`                     | The number of colors to build, an integer of 1 or more. See [Number of colors](#number-of-colors).                                                                                                                                  |
| `algorithm`   | `algorithm`    | `'wu'`                   | The algorithm that builds the palette: a name, or an object with the name and the options of the algorithm. See [Palette algorithms](#palette-algorithms).                                                                          |
| `alpha`       | `alpha`        | `false`                  | Quantize the alpha channel too. `'wu'`, `'neuquant'`, `'neuquant-float'`, `'rgbquant'`, `'pnn'`, `'octree'`, and `'exact'` support it.                                                                                              |
| `distance`    | `distance`     | `'euclidean'`            | The color distance formula of `'wu'`, `'neuquant'`, `'neuquant-float'`, and `'rgbquant'`. See [Color distance](#color-distance).                                                                                                    |
| `fixedColors` | `fixed_colors` | None                     | Colors that the palette must contain. They come first, in this order, and no sort moves them. A sample equal to a fixed color counts for it. The algorithm builds `colors - fixedColors.length` more colors from the other samples. |
| `kmeans`      | `kmeans`       | `0`                      | Refine the palette with k-means, as Pillow does. 0 does not refine. N repeats until N - 1 or fewer samples change their color. Fixed colors do not move. `'octree'` ignores it, as in Pillow.                                       |
| `sort`        | `sort`         | `'population'`           | `'population'` sorts by population, largest first, and keeps the order of the algorithm for equal populations. `'none'` keeps the order of the algorithm.                                                                           |
| `fallback`    | `fallback`     | `'none'`                 | What to do when no pixel passes the filters. `'none'` returns no color. `'colorthief'` does what colorthief 2.7 and 3 do. See [Fallback](#fallback).                                                                                |
| `decode`      | `decode`       | `null`                   | The [decode options](#decode-options) for an input that is an encoded file. In Python, a `DecodeOptions`. A preset sets `orientation: 'ignore'` when this object does not set `orientation`.                                        |

The [sample options](#sample-options) select the pixels that go into the
palette.

#### Number of colors

`colors` is an integer of 1 or more. A value above 2^31 - 1 acts as
2^31 - 1, also a Python `int` that does not fit in 64 bits. Each algorithm
has its own limit:

- `'mmcq'` accepts 2 to 256. `'median-cut'`, `'max-coverage'`, and
  `'octree'` accept at most 256.
- `'neuquant'`, `'neuquant-float'`, and `'rgbquant'` accept at most 65536.
- A larger value fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).
  The other algorithms accept any value.

The number of returned colors also depends on the algorithm:

- `'neuquant'` and `'neuquant-float'` return exactly `colors` entries.
- `'rgbquant'` with `'top-pop'` can return duplicates when `colors` is
  larger than the number of colors in the image, as image-q does.
- `'wu'` and `'pnn'` build at most one color for each non-empty cell of
  their histogram.
- `'exact'`, `'colorgram'`, and `'extcolors'` return at most the colors that
  exist.

The memory does not grow with `colors` beyond these limits. See
[Palette algorithms](#palette-algorithms) for the length of each palette.

#### Fallback

With `fallback: 'colorthief'`, when no pixel passes the filters, the
function tries again without the white filter, and then also without the
alpha filter. When still no pixel passes, it returns one color with
population 1: the rounded average of r, g, and b of every `step`-th pixel
of the region before the filters.

With `fallback: 'none'`, `extractPalette` returns `[]`. colorthief on npm
returns `null` in this case, and colorthief on PyPI raises `Exception`.

#### Algorithm options

An algorithm with options is an object in Node.js and an instance of an
options class in Python. An option that does not apply to the other options,
for example `oneBitAlpha: 128` without `alpha: true`, fails with
`ERR_INVALID_ARG_VALUE` (Python: `ValueError`). `null`, `undefined`,
`false`, and a value equal to the default never fail, so options that are
chosen at run time can stay in the object.

| Node.js                                 | Python                                | Options                                                                                                                        |
| --------------------------------------- | ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `{ name: 'wu', bits }`                  | `WuOptions(bits=...)`                 | `bits`: the significant bits of each channel, from 1 to 8. Default: 5. jimp uses 4.                                            |
| `{ name: 'mmcq', variant, colorSpace }` | `MmcqOptions(variant=, color_space=)` | `variant`: see below. Default: `'colorthief'`. `colorSpace`: `'rgb'` or `'oklch'`, only with `'colorthief'`. Default: `'rgb'`. |
| `{ name: 'rgbquant', histogram }`       | `RgbQuantOptions(histogram=...)`      | `histogram`: `'min-pop'` or `'top-pop'`. Default: `'min-pop'`.                                                                 |
| `{ name: 'pnn', ... }`                  | `PnnOptions(...)`                     | `bins`, `sqrt`, `oneBitAlpha`, `clearAlphaThreshold`, `clearAlphaColor`. See below.                                            |
| `{ name: 'extcolors', tolerance }`      | `ExtcolorsOptions(tolerance=...)`     | `tolerance`: the CIE76 tolerance in Lab, from 0 to 100. 0 gives every distinct color. Default: 32.                             |

The Wu tables need about `6 * 8 * (2^bits + 1)^4` bytes with alpha and
`6 * 8 * (2^bits + 1)^3` bytes without alpha. More than 4 GiB fails with
`ERR_IMAGE_LIMIT` (Python: `ImageLimitError`): with alpha, 7 and 8 bits fail.

The variants of `'mmcq'`:

- `'colorthief'`: quantize 1.4.0, as in colorthief 2.6 and later, and in
  colorthief 2.2.1 to 2.4.0 installed with quantize 1.4.0. When the image
  has `colors` or fewer distinct r, g, b values, it returns them in the
  order of first appearance. With `'oklch'`, this test is on r, g, b before
  the conversion, and MMCQ on the OKLCH values has no short cut, as in
  colorthief 3.5. `'oklch'` is the default of colorthief 3.
- `'colorthief-legacy'`: quantize 1.2.0 (git) and 1.3.0, as in colorthief
  2.2.1 to 2.4.0 with a lockfile from before 2024-10-04. These are the
  rules of `'colorthief'` without the short cut for distinct colors, and a
  one-cell box gives `(r1 << 3) + 4` (the center of the cell), not
  `r1 << 3`.
- `'colorthief-py'`: colorthief 0.2.1 on PyPI (color-thief-py) and
  quantize 1.0.2. It can return one color more or fewer than `colors`.
- `'node-vibrant'`: the quantizer of node-vibrant 3.2 and 4. It usually
  returns `ceil(0.75 * colors)` colors.

The options of `'pnn'` (Python: `PnnOptions` with snake_case names):

| Node.js               | Python                  | Default    | Description                                                                                                                                                                                                                 |
| --------------------- | ----------------------- | ---------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `bins`                | `bins`                  | `'rgb565'` | The bins of the histogram without alpha: `'rgb565'` or `'rgb444'`. With `alpha: true`, the bins are always the `'rgba4444'` of gifenc: `'rgb444'` fails, and `'rgb565'` is ignored.                                         |
| `sqrt`                | `sqrt`                  | `true`     | Weight the bins by the square root of their counts, as gifenc `useSqrt`. As in gifenc, the weight is off when `colors^2` divided by the number of non-empty bins of all images is less than 0.022.                          |
| `oneBitAlpha`         | `one_bit_alpha`         | `false`    | Only with `alpha: true`. `true` or a threshold from 0 to 255: an alpha at or below the threshold becomes 0, and a larger alpha becomes 255. `true` means 127. 0 is a real threshold; gifenc reads 0 as off.                 |
| `clearAlphaThreshold` | `clear_alpha_threshold` | `0`        | Only with `alpha: true`. From 0 to 255. After `oneBitAlpha`, a palette color with alpha at or below this value becomes `clearAlphaColor` with alpha 0, and duplicates are merged. This is the `clearAlpha: true` of gifenc. |
| `clearAlphaColor`     | `clear_alpha_color`     | `0`        | Only with `alpha: true`. The r, g, and b of a cleared color, from 0 to 255.                                                                                                                                                 |

The clear step of `'pnn'` is always on, as in gifenc. It is not the sample
option `clearTransparent`. gifenc users who pass `clearAlpha: false` to keep
transparent pixels transparent want `clearTransparent: true`.

#### Color distance

`distance` names the color distance formula. The names and the formulas are
those of image-q 4:

`'euclidean'`, `'euclidean-bt709'`, `'euclidean-bt709-noalpha'`,
`'manhattan'`, `'manhattan-bt709'`, `'manhattan-nommyde'`,
`'cie94-textiles'`, `'cie94-graphic-arts'`, `'ciede2000'`,
`'color-metric'`, and `'pngquant'`.

`'pngquant'` is the formula of image-q with that name. It does not
reproduce pngquant or libimagequant.

### Sample options

These options select the pixels that `extractPalette`, `extractSwatches`,
and `quantize` sample. The steps run in the order of the table.

| Step | Node.js            | Python              | Default without a preset           | Description                                                                                                                                                                                                                                                     |
| ---- | ------------------ | ------------------- | ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1    | `region`           | `region`            | The whole image                    | Sample only the pixels in this rectangle, in pixels of the image after the orientation of `decode`. See [Region](#region).                                                                                                                                      |
| 1    | `regionFraction`   | `region_fraction`   | `null`                             | The rectangle as fractions of the width and the height, from 0 to 1. Node.js: a `FractionRect` `{ x, y, width, height }`. Python: a tuple `(x, y, width, height)`. Cannot be used with `region`.                                                                |
| 2    | `downscale`        | `downscale`         | `1`                                | Resize the region to `Math.round(w * (1 / downscale)) \|\| 1` by `Math.round(h * (1 / downscale)) \|\| 1` with the [`'jimp'` filter](#filters), in double precision. 1 or less does not resize.                                                                 |
| 2    | `maxDimension`     | `max_dimension`     | `0`                                | When greater than 0 and smaller than the long side, resize with the same filter so that the long side is this number: `ratio = maxDimension / max(w, h)`, then `Math.round(w * ratio) \|\| 1`. When greater than 0, `downscale` is ignored, as in node-vibrant. |
| 3    | `posterize`        | `posterize`         | No change                          | Round the channels to multiples of a step before the palette and the remap. See [Posterize](#posterize).                                                                                                                                                        |
| 4    | `clearTransparent` | `clear_transparent` | `true` when `alpha` is true        | Treat every pixel with alpha 0 as `(0, 0, 0, 0)`, so that the r, g, and b that a transparent pixel hides do not make palette colors. It also applies to the remap and to the quality. The presets `'image-q'`, `'gifenc'`, and `'pillow'` set `false`.          |
| 5    | `step`             | `step`              | `1`                                | Sample every `step`-th pixel of the region in row-major order, from its top-left pixel. An integer of 1 or more. colorthief calls this `quality`. colorthief replaces a value that is not valid with 10; this function fails.                                   |
| 6    | `minAlpha`         | `min_alpha`         | `125`, or `0` when `alpha` is true | Skip a pixel whose alpha is less than this value, from 0 to 256.                                                                                                                                                                                                |
| 6    | `whiteThreshold`   | `white_threshold`   | `255`                              | Skip a pixel whose r, g, and b are all greater than this value, from 0 to 255. 255 keeps every pixel.                                                                                                                                                           |
| 6    | `blackThreshold`   | `black_threshold`   | `0`                                | Skip a pixel whose r, g, and b are all less than this value, from 0 to 255. 0 keeps every pixel.                                                                                                                                                                |
| 6    | `minSaturation`    | `min_saturation`    | `0`                                | Skip a pixel whose HSV saturation is less than this value, from 0 to 1.                                                                                                                                                                                         |

With `clearTransparent`, a pixel with alpha 0 maps to the palette color
nearest `(0, 0, 0, 0)`, and it neither gets nor passes on dither error.

#### Region

`region` is a rectangle with the integers `x`, `y`, `width`, and `height`
(Python: `Rect(x, y, width, height)`). It is not a Pillow box
`(left, top, right, bottom)`: for a Pillow box, use
`Rect(l, t, r - l, b - t)`. It is not fractions either: a value that is not
an integer fails with `ERR_INVALID_ARG_VALUE` and a hint to use
`regionFraction`. In Python, `Rect` raises `TypeError` for a value that is
not an integer. The part of the rectangle outside the image is cut off. A
rectangle with no pixel inside the image fails.

`regionFraction` converts the fractions to pixels with the rounding and the
clamping of colorthief 3 (`regionToPixelRect`). It fails as colorthief
`validateRegion` does: for a value that is not finite or is outside 0 to 1,
a width or height of 0, or `x` or `y` equal to 1.

#### Posterize

`posterize` rounds each channel to a multiple of a step:
`min(255, round(v / step) * step)`. This is gifenc `prequantize`, but gifenc
does not clamp: a value that rounds above 255 spills into the next byte
there. For alpha there is no next byte, so gifenc drops the overflow: with
its default step 10, alpha 255 becomes 4.

| Node.js       | Python          | Default | Description                                                                                                                                                                                              |
| ------------- | --------------- | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rgb`         | `rgb`           | `1`     | The step of r, g, and b. 1 does not change the values. The default of gifenc is 5.                                                                                                                       |
| `alpha`       | `alpha`         | `1`     | The step of the alpha. The default of gifenc is 10. It is applied before `oneBitAlpha`, as in gifenc.                                                                                                    |
| `oneBitAlpha` | `one_bit_alpha` | `false` | `true` or a threshold, as the `oneBitAlpha` of `'pnn'`. It does not need `alpha: true`, and it also works in `applyPalette`. With `clearTransparent`, a pixel that it makes transparent is also cleared. |

In Node.js, `posterize` is an object. In Python, it is a `Posterize`:

```python
ai.Posterize(rgb=5, alpha=10, one_bit_alpha=True)
```

### Presets

A preset replaces the default of each option in its row. Every preset also
sets `decode.orientation` to `'ignore'` when the `decode` option does not
set `orientation`, because none of these packages applies the EXIF
orientation. A raw image, for example from `decodeFile`, is used as it is:
decode it with `orientation: 'ignore'`, or pass the bytes of the file.

| `preset`          | `algorithm`                            | `colors` | Sampling                                               | `alpha`             | `sort`         | Other                                                               |
| ----------------- | -------------------------------------- | -------- | ------------------------------------------------------ | ------------------- | -------------- | ------------------------------------------------------------------- |
| `'colorthief3'`   | mmcq, `'colorthief'`, `'oklch'`        | 10       | `step: 10`, `minAlpha: 125`, `whiteThreshold: 250`     | false               | `'none'`       | `fallback: 'colorthief'`                                            |
| `'colorthief2'`   | mmcq, `'colorthief'`, `'rgb'`          | 10       | As `'colorthief3'`                                     | false               | `'none'`       | `fallback: 'colorthief'`. See the notes below.                      |
| `'colorthief-py'` | mmcq, `'colorthief-py'`                | 10       | `step: 10`, `minAlpha: 125`, `whiteThreshold: 250`     | false               | `'none'`       |                                                                     |
| `'node-vibrant'`  | mmcq, `'node-vibrant'`                 | 64       | `downscale: 5`, `minAlpha: 125`, `whiteThreshold: 250` | false               | `'none'`       |                                                                     |
| `'image-q'`       | `'wu'`                                 | 256      | `minAlpha: 0`, `clearTransparent: false`               | true                | `'none'`       | `distance: 'euclidean-bt709'`, `dither: 'floyd-steinberg'`          |
| `'gifenc'`        | `'pnn'`                                | 256      | `minAlpha: 0`, `clearTransparent: false`               | false               | `'none'`       | `distance: 'euclidean'`                                             |
| `'pillow'`        | `'median-cut'` (`'octree'` with alpha) | 256      | `minAlpha: 0`, `clearTransparent: false`               | See the notes below | `'none'`       | `mapping: 'algorithm'`. `applyPalette`: `dither: 'floyd-steinberg'` |
| `'colorgram'`     | `'colorgram'`                          | 12       | `minAlpha: 0`                                          | false               | `'population'` |                                                                     |
| `'extcolors'`     | `'extcolors'`                          | 2^31 - 1 | `minAlpha: 1`                                          | false               | `'population'` |                                                                     |

`applyPalette` uses only the `dither`, `distance`, `clearTransparent`, and
`decode.orientation` of a preset.

Notes on `'colorthief2'`:

- colorthief 2.2.1 to 2.6 had no fallback. For their result, pass
  `fallback: 'none'`.
- For colorthief 2.2.1 to 2.4.0, when the quantize that colorthief resolves
  is older than 1.4.0, pass
  `algorithm: { name: 'mmcq', variant: 'colorthief-legacy' }`. Check the
  version with `npm ls quantize @lokesh.dhakar/quantize`, or with
  `require.resolve('<name>/package.json', { paths: [require.resolve('colorthief')] })`
  for `quantize` (2.2.1 to 2.3.2) and `@lokesh.dhakar/quantize` (2.4.0). A
  `quantize` 1.0.x of another dependency does not count.

colorthief clamps `colorCount` to 2 to 20, and the presets do not. Pass the
clamped value for the same result. colorthief `getColor` is `colors: 5` and
the first color. `colors: 1` does not give the same color.

Notes on `alpha` of `'pillow'`: Pillow uses octree for an RGBA image, so
`alpha` is true, and the algorithm is `'octree'`, in these cases:

- The input is an encoded file or a `DecodedImage` whose `info.colorType`
  is `'rgba'` (Pillow mode RGBA). For several inputs, every input must be
  `'rgba'`.
- The algorithm supports alpha. When you set `'median-cut'` or
  `'max-coverage'`, `alpha` is false.

`alpha` is false for `'gray-alpha'`, for `'indexed'` with `tRNS`, and for
gray or RGB with `tRNS` (Pillow modes LA, P, L, and RGB). It is also false
for a `RawImage`, for example after `resize` or `crop`. For a raw image,
pass `alpha: info.format === 'png' && info.colorType === 'rgba'` (Python:
`alpha=isinstance(info, PngInfo) and info.color_type == "rgba"`). Pillow
code that calls `convert("RGB")` first maps to `alpha: false`.

### Palette algorithms

Each algorithm gives the same colors, in the same order, as its reference
for the same sampled pixels. The exception is where the reference
overflows: colorgram.py raises `OverflowError` on Windows for large images,
and colorgram.js wraps its sums.

| Algorithm                                    | Reference and rules                                                                                                                                                                                                                                                                                                                                                                 | Alpha              | Number of colors                                                                                                                                                                                                                    |
| -------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `'wu'` (bits 5)                              | image-q 4.0.0 `WuQuant`, with its final `Palette.sort()` (hue group, then luminosity, then saturation).                                                                                                                                                                                                                                                                             | Yes                | Up to `colors`.                                                                                                                                                                                                                     |
| mmcq, `'colorthief'`, `'rgb'`                | quantize 1.4.0 and the colorthief 3.5 pipeline. With `colors` or fewer distinct colors, those colors in the order of first appearance. A one-cell box gives `r1 << 3`.                                                                                                                                                                                                              | No                 | Up to `colors`. Can contain duplicates and population 0.                                                                                                                                                                            |
| mmcq, `'colorthief-legacy'`                  | quantize 1.2.0 (git `f572abd`) and 1.3.0: as `'colorthief'` with `'rgb'`, without the short cut. A one-cell box gives `(r1 << 3) + 4`, the center of the cell.                                                                                                                                                                                                                      | No                 | As above.                                                                                                                                                                                                                           |
| mmcq, `'colorthief'`, `'oklch'`              | colorthief 3.5 with `colorSpace: 'oklch'`. The constants of its `color-space.ts`, and one `cbrt` and `pow` implementation on every platform.                                                                                                                                                                                                                                        | No                 | As above.                                                                                                                                                                                                                           |
| mmcq, `'colorthief-py'`                      | colorthief 0.2.1 (PyPI) and quantize 1.0.2: `int` of the weighted mean of the bin centers, clamped to 255.                                                                                                                                                                                                                                                                          | No                 | 3 for 2, 4 for 3, N for 4 to 7, N - 1 for 8 to 256. Can contain duplicates and population 0.                                                                                                                                        |
| mmcq, `'node-vibrant'`                       | node-vibrant 3.2 and 4: split by count until `0.75 × colors` boxes, then by `count × volume` with the target `colors − boxes`. The priority queue sorts ascending (stable) and pops from the end, so equal keys come out in reverse order.                                                                                                                                          | No                 | Usually `ceil(0.75 × colors)`, in descending `count × volume`.                                                                                                                                                                      |
| `'neuquant'`, `'neuquant-float'`             | image-q 4.0.0, with its final `Palette.sort()`.                                                                                                                                                                                                                                                                                                                                     | Yes                | Exactly `colors` (up to 65536). Can contain duplicates and colors with population 0. A sample counts for the lowest index among equal colors.                                                                                       |
| `'rgbquant'`                                 | image-q 4.0.0, with its final `Palette.sort()`.                                                                                                                                                                                                                                                                                                                                     | Yes                | `colors` up to 65536. `'min-pop'`: up to `colors` and up to the colors that exist. `'top-pop'`: can contain duplicates when `colors` is larger than the colors that exist. A sample counts for the lowest index among equal colors. |
| `'pnn'`                                      | gifenc 1.0.3 `quantize`: the keys of `rgb-packing.js`, `find_nn` without alpha, and square-root weights unless `colors²` divided by the number of non-empty bins is less than 0.022. Then `oneBitAlpha`, the clear step, and the removal of duplicates. Ascending bin order. `population` is the true pixel count, and a removed duplicate adds its pixels to the color that stays. | Yes (`'rgba4444'`) | Up to `colors`.                                                                                                                                                                                                                     |
| `'median-cut'`, `'max-coverage'`, `'octree'` | Pillow 13 `Image.quantize`. With alpha, octree first gives every pixel with alpha 0 the r, g, and b of the first pixel with alpha 0.                                                                                                                                                                                                                                                | Only `'octree'`    | Median cut: up to `colors`. Max coverage: `colors`, with duplicates. Octree: `colors`, padded with `(0, 0, 0, 255)`, or `(0, 0, 0, 0)` with alpha.                                                                                  |
| `'exact'`                                    | Pillow `getcolors`, sorted by count (ties in the order of first appearance). For the counts of `getcolors`, use the preset `'pillow'`, or pass `minAlpha: 0` and, with `alpha: true`, `clearTransparent: false`.                                                                                                                                                                    | Yes                | Up to `colors`.                                                                                                                                                                                                                     |
| `'colorgram'`                                | colorgram.py 1.2.0 and colorgram.js 0.2.0: 64 buckets of luma `int(0.2126r + 0.7152g + 0.0722b)`, hue, and lightness (the top two bits of each, with the integer HSL of colorgram). The floor of the mean of each bucket. Count descending, ties in ascending bucket key.                                                                                                           | No                 | Up to 64.                                                                                                                                                                                                                           |
| `'extcolors'`                                | extcolors 1.0.0: exact colors in descending count (ties in the order of first appearance). Each color absorbs every later color that is not merged yet and whose CIE76 distance to its own Lab value is strictly less than `tolerance`. Then a stable sort by merged count. Lab as convcolors 2.2.0, in f64. Tolerance 0 skips the merge.                                           | No                 | Up to `colors`.                                                                                                                                                                                                                     |

The merge of extcolors takes time quadratic in the number of distinct
colors: hours for 340,000 colors. This function selects the candidates with
a Lab grid whose cells have the size `tolerance`, and the f64 test with
strict `<` decides. So the result is the same, and the time is about linear.
`maxDimension` changes the counts, so use it only when you do not need the
exact result of the full image.

libimagequant (pngquant, Pillow `LIBIMAGEQUANT`, and the Python package
`imagequant`) is GPL-3.0, so this package does not reproduce it.
fast-colorthief and modern-colorthief give other colors than the
`'colorthief-py'` variant: fast-colorthief wraps 256 to 0 and sorts in an
unstable order, and modern-colorthief removes duplicates, truncates, and
samples differently.

### Decoders of other packages

Each of the reference packages uses its own decoder. The palettes are equal
only for the same pixels. `decode` does not apply ICC profiles, rounds
16-bit samples, and gives `(0, 0, 0, 0)` for a pixel that `tRNS` makes
transparent in a gray or RGB PNG file. See
[Conversion to `rgba8`](#conversion-to-rgba8).

- **colorthief 3** uses `sharp(x).ensureAlpha().raw()`. sharp converts a
  PNG file with an ICC profile to sRGB, keeps the high byte of a 16-bit
  sample, and keeps the hidden r, g, b of a pixel that `tRNS` makes
  transparent in a gray or RGB PNG file. For these files, decode with sharp
  and pass the raw image. In Node.js, the files are those where
  `info.hasIccProfile || (info.format === 'png' && (info.bitDepth === 16 || ((info.colorType === 'gray' || info.colorType === 'rgb') && info.hasAlpha)))`.
  The `tRNS` case matters only when no opaque pixel passes the filters.
- **colorthief 2.6 and 2.7** first encode the file again with
  `sharp(x).toBuffer()`, then decode it:
  `sharp(await sharp(x).toBuffer()).ensureAlpha().raw()`, with the sharp
  version of the lockfile (0.33 for 2.7). This is lossy for every format
  except PNG (JPEG, WebP, AVIF, and TIFF; GIF is quantized again). For PNG,
  the rules of colorthief 3 apply.
- **colorthief 2.2.1 to 2.4.0** decode PNG with pngjs, which `decode`
  matches, and JPEG with jpeg-js 0.4 (`jpeg.decode(buf)` gives a raw RGBA
  image). Lockfiles from before 2021-07-15 have jpeg-js 0.3, which differs
  from 0.4 only for CMYK JPEG files. For GIF, colorthief reads the first
  `numFrames × width` pixels of a buffer that holds every frame, each
  blitted alone with omggif `decodeAndBlitFrameRGBA`. When
  `numFrames ≤ height`, these are the first `numFrames` rows of frame 0.
  For its result, blit the frames in the same way and pass
  `{ data: buf.subarray(0, numFrames * width * 4), width, height: numFrames }`.
  colorthief 2.0.2 to 2.2.0 have no Node.js build.
- **node-vibrant** (jimp) also uses pngjs.
- **colorthief 0.2.1 (PyPI), extcolors, and the preset `'pillow'`** use
  Pillow: `convert("RGBA")` for the first two, and the image as Pillow
  opens it for Pillow. **colorgram.py** reads RGB and RGBA images as they
  are and uses `convert("RGB")` for other modes. `decode` differs from
  Pillow for 16-bit PNG files and for gray or RGB PNG files with `tRNS`. For
  these files, pass `RawImage(w, h, im.convert("RGBA").tobytes())`. With the
  preset `'pillow'`, also pass `alpha=im.mode == "RGBA"`, because a
  `RawImage` gives false. This also gives the result of colorgram.py,
  because its preset ignores alpha. Pillow clips 16-bit gray values to 255
  in `convert("RGB")` and `convert("RGBA")`, so such a file is almost white
  in colorgram.py, extcolors, and colorthief 0.2.1.

## `PaletteColor`

A color of a palette that a function of this package returns.

| Node.js      | Python       | Type                                        | Description                                                                                                                         |
| ------------ | ------------ | ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `r`          | `r`          | `number`                                    | The red channel, an integer from 0 to 255.                                                                                          |
| `g`          | `g`          | `number`                                    | The green channel.                                                                                                                  |
| `b`          | `b`          | `number`                                    | The blue channel.                                                                                                                   |
| `a`          | `a`          | `number`                                    | The alpha. 255 is opaque. 255 unless the palette has alpha.                                                                         |
| `rgb`        | `rgb`        | `[r, g, b]` (Python: `Rgb`, a `NamedTuple`) | The form of colorthief `array()`, node-vibrant `rgb`, and a gifenc palette entry.                                                   |
| `rgba`       | `rgba`       | `[r, g, b, a]` (Python: a tuple)            | The color with alpha.                                                                                                               |
| `hex`        | `hex`        | `string`                                    | `'#rrggbb'` in lowercase. Leaves out the alpha.                                                                                     |
| `hsl`        | `hsl`        | `[h, s, l]` (Python: `Hsl`, a `NamedTuple`) | Not rounded. The hue in degrees from 0 up to 360 (0 for a gray), and the saturation and the lightness from 0 to 1. See [HSL](#hsl). |
| `population` | `population` | `number`                                    | The number of pixels that the color represents. See below.                                                                          |
| `proportion` | `proportion` | `number`                                    | `population` divided by the sum of the populations of the returned colors, from 0 to 1. 0 when the sum is 0.                        |

`population` is the number of sampled pixels for `extractPalette`, and the
number of pixels of the result that use the color for `applyPalette` and
`quantize`. It is 0 for a color that no pixel uses, for example an empty
MMCQ box or padding.

### Colors that you give

A function that takes colors, for example `applyPalette`, accepts a
`ColorInput`:

- Node.js: an object with `r`, `g`, `b`, and an optional `a`, or an array of
  3 or 4 integers. A `PaletteColor` is also valid.
- Python: a `PaletteColor` or a sequence of 3 or 4 integers, for example a
  tuple.

A color with 3 channels has alpha 255. A channel that is not an integer from
0 to 255 fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).

### Python

`PaletteColor` is a sequence `(r, g, b)`, registered as
`collections.abc.Sequence`. Unpacking, indexing, negative indexes, slices,
`len`, `index`, and `count` work as on a tuple, and a slice gives a tuple.
`np.array(palette)` has the shape `(n, 3)`. Iteration leaves out the alpha.

```python
class PaletteColor(Sequence[int]):
    def __init__(self, r: int, g: int, b: int, a: int = 255, *, population: int = 0) -> None: ...

class Rgb(NamedTuple):
    r: int
    g: int
    b: int

class Hsl(NamedTuple):
    h: float
    s: float
    l: float
```

- A `PaletteColor` is not a tuple. Use `.rgb` for Pillow colors (`fill=` and
  `Image.new`), `%` formatting, JSON, and comparison with a tuple. Use
  `tuple(c)` for text: `str(c.rgb)` is `Rgb(r=..., g=..., b=...)`.
- Two `PaletteColor` objects are equal when they have the same channels and
  population. The hash agrees with `==`.
- `repr` shows the channels, the population, and the proportion.
- A `PaletteColor` can be pickled and copied with `copy`, `deepcopy`,
  `multiprocessing`, and `ProcessPoolExecutor`.

### HSL

`hsl` is computed as in node-vibrant and colorthief. The channels are
divided by 255 first. With `max` and `min` of the divided channels and
`d = max − min`:

- l is `(max + min) / 2`.
- s is `d / (2 − max − min)` when l is greater than 0.5, otherwise
  `d / (max + min)`. s is 0 for a gray.
- The hue is computed as in node-vibrant and colorthief `rgbToHsl` (the
  sector divided by 6), then multiplied by 360.

For example, `(36, 36, 234)` gives s = 0.8249999999999997. The other
packages use other scales:

| Package      | Scale                                      | Conversion from `hsl`                                                                            |
| ------------ | ------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| node-vibrant | The hue from 0 to 1                        | `h / 360`. `Math.round(h)` equals the rounded hue of node-vibrant.                               |
| colorthief   | s and l from 0 to 100                      | `Math.round(s * 100)` and `Math.round(l * 100)` equal its s and l.                               |
| colorgram.py | Each channel from 0 to 255                 | `int(h * 255 / 360 + 1e-9)`, `int(s * 255 + 1e-9)`, and `int(l * 255 + 1e-9)`.                   |
| colorsys     | `rgb_to_hls` returns `(h, l, s)`, h 0 to 1 | `c.hsl.h / 360`, `c.hsl.l`, and `c.hsl.s`. Use the names, not unpacking: the order is different. |

s and l are equal to colorsys on Python 3.11.5 and later. Python 3.10 and
3.11.0 to 3.11.4 compute s as `d / (2 - (max + min))`, which can differ by
up to 7e-15. `h / 360` can differ from the colorsys hue by up to 4e-16, so
compare with a tolerance, not `==`.

## `nearestColorSync`

Finds the palette color nearest to `color`. `palette` has 1 or more colors.
A tie goes to the lowest index. A color with 3 channels has alpha 255, and
the distance always includes alpha, except with
`'euclidean-bt709-noalpha'`.

### Node.js

```ts
function nearestColorSync(
  palette: readonly ColorInput[],
  color: ColorInput,
  options?: { distance?: ColorDistance | null } | null,
): NearestColorResult

interface NearestColorResult {
  index: number
  distance: number
}
```

```js
import { nearestColorSync } from '@swc/anyfiles-image'

nearestColorSync([[0, 0, 0], [255, 255, 255]], [200, 190, 180])
// => { index: 1, distance: 113.468... }
```

### Python

```python
def nearest_color(
    palette: Sequence[ColorInput],
    color: ColorInput,
    *,
    distance: ColorDistance | None = None,
) -> NearestColorResult
```

`NearestColorResult` is a final class with the properties `index` and
`distance`.

### Result

| Node.js    | Python     | Type     | Description                                                                                                                                                                                   |
| ---------- | ---------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `index`    | `index`    | `number` | The index of the nearest palette color.                                                                                                                                                       |
| `distance` | `distance` | `number` | The raw value of the distance formula, as image-q `calculateRaw`. For `'euclidean'`, the square root of the sum of the squared differences of r, g, b, and a. gifenc gives the squared value. |

`distance` defaults to `'euclidean'`. gifenc ignores alpha for an
`[r, g, b]` color. For the result of gifenc with a palette that has alpha,
pass `palette.map((c) => c.rgb)`.

To map many pixels, call [`applyPalette`](#applypalette) once. It caches
the result for each distinct color.

## `extractSwatches`

Builds a palette and selects the swatches: `extractPalette` and then
`selectSwatchesSync`. With the defaults, it gives the same swatches as
node-vibrant 4 `Vibrant.from(png).getPalette()`.

### Node.js

```ts
function extractSwatches(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Promise<Swatches>
function extractSwatchesSync(
  images: ImageInput | readonly ImageInput[],
  options?: SwatchOptions | null,
): Swatches

interface SwatchOptions extends PaletteOptions {
  /** Default: 'node-vibrant'. */
  generator?: 'node-vibrant' | 'colorthief3' | null
  /** Only with 'node-vibrant'. */
  targets?: SwatchTargets | null
}

type SwatchRole = 'Vibrant' | 'DarkVibrant' | 'LightVibrant' | 'Muted' | 'DarkMuted' | 'LightMuted'
type Swatches = { [R in SwatchRole]: Swatch | null }
```

```js
import { readFile } from 'node:fs/promises'
import { extractSwatches } from '@swc/anyfiles-image'

const swatches = await extractSwatches(await readFile('photo.png'))
if (swatches.Vibrant) console.log(swatches.Vibrant.hex, swatches.Vibrant.titleTextColor)
```

### Python

```python
def extract_swatches(
    images: RawImage | Buffer | Sequence[RawImage | Buffer],
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
    # ...every keyword argument of extract_palette.
) -> Swatches
```

```python
swatches = ai.extract_swatches(Path("photo.png").read_bytes())
if swatches.vibrant is not None:
    print(swatches["Vibrant"].hex, swatches.vibrant.title_text_color)
```

The [palette options](#palette-options) default to the preset of the
generator: `'node-vibrant'`, or `'colorthief3'` with 16 colors.

### Swatches

The result has one key for each role, in the order of `swatchRoles`
(Python: `SWATCH_ROLES`): `Vibrant`, `DarkVibrant`, `LightVibrant`, `Muted`,
`DarkMuted`, `LightMuted`. This is the order of node-vibrant 3.2 and 4. A
role is `null` (Python: `None`) when no color fits it and none can be
derived. In Python, `Swatches` is a `Mapping` from the role names, and it
also has the properties `vibrant`, `dark_vibrant`, `light_vibrant`, `muted`,
`dark_muted`, and `light_muted`.

The role names are the keys of node-vibrant and colorthief, so they are not
camelCase. node-vibrant 3.1 iterates in the selection order:
`['Vibrant', 'LightVibrant', 'DarkVibrant', 'Muted', 'LightMuted', 'DarkMuted']`.
colorthief adds the keys in descending score order. Iterate over a list of
roles for another order.

A `Swatch` is a [`PaletteColor`](#palettecolor) with these properties:

| Node.js          | Python             | Type      | Description                                                                                                                                                     |
| ---------------- | ------------------ | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `titleTextColor` | `title_text_color` | `string`  | The color for title text on this color. `'node-vibrant'`: `'#fff'` or `'#000'`. `'colorthief3'`: `'#ffffff'` or `'#000000'`.                                    |
| `bodyTextColor`  | `body_text_color`  | `string`  | The color for body text on this color, in the same form.                                                                                                        |
| `derived`        | `derived`          | `boolean` | True when the generator `'node-vibrant'` derived the swatch from another role because no palette color fit. A derived swatch has population 0 and proportion 0. |
| `proportion`     | `proportion`       | `number`  | `population` divided by the sum of the populations of the palette that the roles were selected from.                                                            |

In Python, a `Swatch` can be pickled and copied, and it keeps the text
colors and `derived`.

### Swatch generators

The generator `'node-vibrant'` follows node-vibrant 4.0.4:

- It uses the targets and the weights of `targets`. `weightedMean` skips a
  term whose value or weight is 0 or NaN, for example
  `population / maxPopulation` when every population is 0. The first
  eligible color in palette order is chosen, and a later color replaces it
  only when its score is strictly greater. So a NaN score never replaces a
  color, and a NaN first color stays. node-vibrant 3.1 and 3.2 do not skip
  terms. They differ only for palette colors with population 0 or targets
  that make a term 0.
- It selects the roles in the order Vibrant, LightVibrant, DarkVibrant,
  Muted, LightMuted, DarkMuted, which is not the key order. A palette color
  can fill one role. "Already selected" is by palette index, so two equal
  colors can fill two roles.
- It derives the empty roles as `_generateEmptySwatches` of node-vibrant.
  Each derivation uses the unrounded channels and HSL of its source swatch,
  so a chain (for example Vibrant from a derived DarkVibrant) is the same as
  in node-vibrant. The returned channels are `trunc(r)`, `trunc(g)`, and
  `trunc(2^24 + b) − 2^24`, as `rgbToHex` of node-vibrant treats them, so
  `hex` is the `hex` of node-vibrant. The fractional `rgb` of node-vibrant
  rounded with `Math.round` can be 1 more. `hsl` and the text colors use the
  unrounded values.
- The quirks of node-vibrant stay. When Vibrant, DarkVibrant, and
  LightVibrant are all empty, a LightMuted source makes DarkVibrant with
  `targetDarkLuma`, and replaces the DarkVibrant that was derived from
  DarkMuted. Derived Muted, DarkMuted, and LightMuted get the lightness
  `targetMutesSaturation`, so they are the same color when they come from
  one hue.
- The text colors use YIQ `(299r + 587g + 114b) / 1000`: the title color is
  `'#fff'` below 200, the body color is `'#fff'` below 150, and otherwise
  they are `'#000'`.

node-vibrant 3.1 also applied every filter, custom filters too, to the
palette colors with alpha 255 before the selection. For its result, filter
the result of `extractPalette(png, { preset: 'node-vibrant' })` in the same
way and call `selectSwatchesSync`.

The generator `'colorthief3'` is `classifySwatches` of colorthief 3.5 on a
16-color OKLCH palette. The weights are L 6, C 3, and population 1. Each
palette entry is used once, by position. Ties follow the role order of
colorthief (Vibrant, Muted, DarkVibrant, DarkMuted, LightVibrant,
LightMuted) and then a stable sort by score. The text colors are
`'#ffffff'` when the WCAG relative luminance (0.2126, 0.7152, and 0.0722 on
linear sRGB) is 0.179 or less, otherwise `'#000000'`, for title and body.

### Targets

`targets` sets the targets and the weights of the generator
`'node-vibrant'`. In Python, it is a `SwatchTargets` with snake_case
keyword arguments, for example `SwatchTargets(target_dark_luma=0.2)`. The
defaults are those of node-vibrant 4. `targetMutesSaturation` is also the
lightness of derived muted swatches, as in node-vibrant.

| Node.js                   | Python                      | Default |
| ------------------------- | --------------------------- | ------- |
| `targetDarkLuma`          | `target_dark_luma`          | `0.26`  |
| `maxDarkLuma`             | `max_dark_luma`             | `0.45`  |
| `minLightLuma`            | `min_light_luma`            | `0.55`  |
| `targetLightLuma`         | `target_light_luma`         | `0.74`  |
| `minNormalLuma`           | `min_normal_luma`           | `0.3`   |
| `targetNormalLuma`        | `target_normal_luma`        | `0.5`   |
| `maxNormalLuma`           | `max_normal_luma`           | `0.7`   |
| `targetMutesSaturation`   | `target_mutes_saturation`   | `0.3`   |
| `maxMutesSaturation`      | `max_mutes_saturation`      | `0.4`   |
| `targetVibrantSaturation` | `target_vibrant_saturation` | `1.0`   |
| `minVibrantSaturation`    | `min_vibrant_saturation`    | `0.35`  |
| `weightSaturation`        | `weight_saturation`         | `3`     |
| `weightLuma`              | `weight_luma`               | `6.5`   |
| `weightPopulation`        | `weight_population`         | `0.5`   |

### Custom pixel filters

Custom callbacks are out of scope. For the result of node-vibrant with a
custom pixel filter, resize as node-vibrant does, make the pixels that the
filter rejects transparent, and extract the swatches without another
resize:

```js
import { decode, extractSwatches, resize } from '@swc/anyfiles-image'

const img = await decode(png, { orientation: 'ignore' })
const quality = 5, maxDimension = 0 // The options of node-vibrant.
const long = Math.max(img.width, img.height)
const ratio = maxDimension > 0 ? (long > maxDimension ? maxDimension / long : 1) : 1 / quality
const small = ratio < 1 // node-vibrant resizes only when ratio < 1.
  ? await resize(img, { width: Math.round(img.width * ratio) || 1, height: Math.round(img.height * ratio) || 1, filter: 'jimp' })
  : img
for (let i = 0; i < small.data.length; i += 4) if (!keep(small.data, i)) small.data[i + 3] = 0
const swatches = await extractSwatches(small, { downscale: 1 })
```

## `selectSwatchesSync`

Selects the swatches from a palette that you have, with the rules of
[Swatch generators](#swatch-generators). In Python, the function is
`select_swatches`.

```ts
function selectSwatchesSync(
  palette: readonly SwatchSource[],
  options?: { generator?: 'node-vibrant' | 'colorthief3' | null; targets?: SwatchTargets | null } | null,
): Swatches

interface SwatchSource {
  r: number
  g: number
  b: number
  population: number
}
```

```python
def select_swatches(
    palette: Sequence[PaletteColor],
    *,
    generator: Literal["node-vibrant", "colorthief3"] | None = None,
    targets: SwatchTargets | None = None,
) -> Swatches
```

- A `PaletteColor` is a valid source. The channels of a source are finite
  numbers from 0 to 255 and can have fractions, as the colors of a custom
  node-vibrant quantizer. A selected source with fractional channels gives
  the channels of the `hex` of node-vibrant, and `hsl` and the text colors
  from the source values.
- `population` is any finite number of 0 or more, and the result returns it
  as given.
- An empty palette gives `null` (Python: `None`) for every role, as in
  node-vibrant.

```js
const colors = await extractPalette(png, { preset: 'node-vibrant' })
const darker = selectSwatchesSync(colors, { targets: { targetDarkLuma: 0.2 } })
```

## `applyPalette`

Maps each pixel of an image to a color of `palette`, and keeps the order of
`palette`. The input is a raw image or an encoded file. `palette` has 1 or
more colors, and 256 or fewer for `'indexed'` output and indexed PNG files.

### Node.js

```ts
function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: 'raw' },
): Promise<RawImageBuffer>
function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options: ApplyPaletteOptions & { output: EncodeOptions },
): Promise<Buffer>
function applyPalette(
  image: ImageInput,
  palette: readonly ColorInput[],
  options?: (ApplyPaletteOptions & { output?: 'indexed' | null }) | null,
): Promise<IndexedImageBuffer>
// applyPaletteSync has the same overloads, without Promise.
```

In TypeScript, the result type depends on `output`. An options object whose
`output` type is not known gives the union of the three types.

```js
import { readFile, writeFile } from 'node:fs/promises'
import { applyPalette } from '@swc/anyfiles-image'

const png = await readFile('photo.png')
const palette = [[0, 0, 0], [255, 255, 255], [255, 0, 0]]
const { data, palette: colors } = await applyPalette(png, palette, { dither: 'floyd-steinberg' })
await writeFile('three.png', await applyPalette(png, palette, { output: { format: 'png' } }))
```

### Python

```python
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
    output: Literal["indexed", "raw"] | EncodeOptions | None = None,
) -> IndexedImage | RawImage | bytes
```

The type stub has an overload for each kind of `output`.

```python
three = ai.apply_palette(png, [(0, 0, 0), (255, 255, 255), (255, 0, 0)], output=ai.PngEncodeOptions())
```

### Apply options

| Node.js            | Python              | Default without a preset                        | Description                                                                                                                                                                                        |
| ------------------ | ------------------- | ----------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `preset`           | `preset`            | `null`                                          | Sets the defaults of `dither`, `distance`, `clearTransparent`, and `decode.orientation`. See [Presets](#presets).                                                                                  |
| `dither`           | `dither`            | `'none'`                                        | A kernel name, or the kernel with options. See [Dithering](#dithering).                                                                                                                            |
| `distance`         | `distance`          | `'euclidean'`                                   | The formula that finds the nearest palette color. See [Color distance](#color-distance).                                                                                                           |
| `clearTransparent` | `clear_transparent` | `true` when a palette color has alpha below 255 | As the [sample option](#sample-options). See below.                                                                                                                                                |
| `posterize`        | `posterize`         | No change                                       | The [posterize](#posterize) step, before the remap.                                                                                                                                                |
| `decode`           | `decode`            | `null`                                          | The [decode options](#decode-options) for an input that is an encoded file.                                                                                                                        |
| `output`           | `output`            | `'indexed'`                                     | `'indexed'` returns an [`IndexedImage`](#indexedimage). `'raw'` returns a raw RGBA image. Encode options return an encoded file. A PNG file is indexed in palette order unless `colorType` is set. |

image-q does not clear transparent pixels: pass `clearTransparent: false` or
its preset for its pixels. gifenc does not clear them either, but its remap
differs anyway (see [Remapping](#remapping)). For GIF transparency, keep the
default without a preset, or pass `true`: the preset `'gifenc'` sets
`false`. For a GIF transparent index, give that palette entry alpha 0
(`[0, 0, 0, 0]`, not `[0, 0, 0]`). An opaque entry gets no transparent
pixels, and the default is then `false`.

### Dithering

`dither` is a kernel name or a kernel with options. The kernels and the
defaults are those of image-q 4:

`'none'`, `'floyd-steinberg'`, `'false-floyd-steinberg'`, `'stucki'`,
`'atkinson'`, `'jarvis'`, `'burkes'`, `'sierra'`, `'two-sierra'`,
`'sierra-lite'`, and `'riemersma'`.

In Node.js, a kernel with options is an object, for example
`{ kernel: 'floyd-steinberg', strength: 0.8 }`. In Python, it is a
`DitherOptions`, for example `DitherOptions("floyd-steinberg", strength=0.8)`.

| Node.js       | Python         | Default  | Applies to                                     | Description                                                                                                                                                                                                                                              |
| ------------- | -------------- | -------- | ---------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kernel`      | `kernel`       | Required | Every kernel                                   | The kernel name. In Python, the first positional argument.                                                                                                                                                                                               |
| `strength`    | `strength`     | `1`      | Every kernel except `'none'`                   | Multiply the diffused error by this value, from 0 to 1.                                                                                                                                                                                                  |
| `serpentine`  | `serpentine`   | `true`   | Every kernel except `'none'` and `'riemersma'` | Alternate the scan direction of the rows.                                                                                                                                                                                                                |
| `minDistance` | `min_distance` | `0`      | Every kernel except `'none'` and `'riemersma'` | Do not diffuse the error of a pixel whose distance to its palette color is less than this value. The distance is divided by the distance from `(0, 0, 0, 0)` to `(255, 255, 255, 255)`, so it is from 0 to 1, as image-q `minimumColorDistanceToDither`. |
| `gimpError`   | `gimp_error`   | `false`  | Every kernel except `'none'` and `'riemersma'` | Compute the error as GIMP does (image-q `calculateErrorLikeGIMP`).                                                                                                                                                                                       |
| `queueSize`   | `queue_size`   | `16`     | `'riemersma'`                                  | An integer of 2 or more.                                                                                                                                                                                                                                 |
| `propagation` | `propagation`  | `1`      | `'riemersma'`                                  | 0 or more.                                                                                                                                                                                                                                               |

An option that does not apply to the kernel fails with
`ERR_INVALID_ARG_VALUE` (Python: `ValueError`).

`strength` is not the `dithering_level` of imagequant. For about the result
of a level, pass `(1 - (1 - level) ** 2) * 15 / 16`.

### Remapping

`applyPalette` finds the nearest palette color with `distance`, over r, g,
b, and a (except with `'euclidean-bt709-noalpha'`). A tie goes to the lowest
index. The function caches the result by the exact RGBA value, so it
searches once for each distinct color.

- With `dither: 'none'`, the result is the same as image-q 4
  `NearestColor`.
- With a kernel, the result is the same as image-q
  `ErrorDiffusionArray(distance, kernel, serpentine, minDistance, gimpError)`
  or `ErrorDiffusionRiemersma(distance, queueSize, propagation)`, with
  `strength` 1 and `clearTransparent` false.
- gifenc `applyPalette` caches one result for each 15-bit bin, so it gives
  other indices for some pixels.
- Pillow maps with a 64³ cache and its own Floyd–Steinberg, so its pixels
  also differ. Use `quantize` with `mapping: 'algorithm'` for the result of
  `Image.quantize(colors)`.

## `quantize`

Reduces the colors of an image: builds a palette and maps the pixels to it,
with one decode. The input is a raw image or an encoded file.

- The [sample options](#sample-options) apply only to the palette, except
  `clearTransparent` and `posterize`. Every pixel is mapped. `distance`
  applies to both steps.
- The palette order follows `sort`: the order of the algorithm with a
  preset or `sort: 'none'`, otherwise `'transparent-first'`.
- Without a preset and with `quality.target` 100 (the default), an image
  that already has few enough colors keeps its colors exactly, for every
  algorithm. See [Few colors](#few-colors).
- With no sampled pixel, the palette has one color: `(0, 0, 0, 0)` with
  alpha and `(0, 0, 0)` without. So a fully transparent image gives a valid
  result.

### Node.js

```ts
function quantize(image: ImageInput, options: QuantizeOptions & { output: 'raw' }): Promise<RawImageBuffer>
function quantize(image: ImageInput, options: QuantizeOptions & { output: EncodeOptions }): Promise<Buffer>
function quantize(
  image: ImageInput,
  options?: (QuantizeOptions & { output?: 'indexed' | null }) | null,
): Promise<IndexedImageBuffer>
// quantizeSync has the same overloads, without Promise.
```

```js
import { readFile, writeFile } from 'node:fs/promises'
import { quantize } from '@swc/anyfiles-image'

const png = await readFile('photo.png')

// The defaults of image-q, as an indexed PNG file in palette order.
await writeFile('small.png', await quantize(png, { preset: 'image-q', colors: 64, output: { format: 'png' } }))

// The indices and the palette.
const { width, height, data, palette } = await quantize(png, { colors: 16 })
```

### Python

```python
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
    output: Literal["indexed", "raw"] | EncodeOptions | None = None,
) -> IndexedImage | RawImage | bytes
```

```python
from pathlib import Path

import anyfiles_image as ai

png = Path("photo.png").read_bytes()

# Pillow im.quantize(16).
q = ai.quantize(png, preset="pillow", colors=16)
```

### Quantize options

`quantize` takes the [palette options](#palette-options) except `sort` and
`fallback`, the [sample options](#sample-options), and the
[apply options](#apply-options). These options are different or new:

| Node.js    | Python                          | Default without a preset                 | Description                                                                                                                                                                                                                                                                                                                                                          |
| ---------- | ------------------------------- | ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `colors`   | `colors`                        | `256`                                    | The number of colors, including fixed colors: from 1 to 256 for `'indexed'` output and indexed PNG files, otherwise up to 2^31 - 1. The limit of the algorithm also applies. See [Number of colors](#number-of-colors).                                                                                                                                              |
| `alpha`    | `alpha`                         | `true` when the algorithm supports alpha | Quantize the alpha channel too.                                                                                                                                                                                                                                                                                                                                      |
| `minAlpha` | `min_alpha`                     | `0` with alpha                           | As the sample option. `125` without alpha, except with `mapping: 'algorithm'`.                                                                                                                                                                                                                                                                                       |
| `sort`     | `sort`                          | `'transparent-first'`                    | The order of the palette, after the fixed colors. `'none'` keeps the order of the algorithm. `'population'` sorts by population, largest first. `'transparent-first'` puts the colors with alpha below 255 first and sorts each group by population, as libimagequant does. This makes the `tRNS` chunk of a PNG file short. With a preset, the default is `'none'`. |
| `mapping`  | `mapping`                       | `'nearest'`                              | `'nearest'` maps each pixel to the nearest color. `'algorithm'` uses the mapping of the algorithm. See [Mapping](#mapping).                                                                                                                                                                                                                                          |
| `quality`  | `quality_min`, `quality_target` | `{ min: 0, target: 100 }`                | Quality limits, from 0 to 100. `min` must not be greater than `target`. See [Quality](#quality).                                                                                                                                                                                                                                                                     |

### Mapping

`mapping: 'algorithm'` uses the mapping of `'median-cut'`, `'max-coverage'`,
and `'octree'`, as Pillow `Image.quantize` does. For the other algorithms,
it is `'nearest'`. The preset `'pillow'` sets it.

`'algorithm'` needs every pixel in the histogram and no dither. These
options conflict with it: a dither other than `'none'`, `region`,
`regionFraction`, `downscale > 1`, `maxDimension > 0`, `step > 1`,
`minAlpha > 0`, `whiteThreshold < 255`, `blackThreshold > 0`,
`minSaturation > 0`, and `fixedColors`.

- When a preset sets `'algorithm'`, a conflicting option changes the
  mapping to `'nearest'`.
- When you set `'algorithm'`, a conflicting option fails with
  `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).
- `dither: 'none'` never conflicts. With `'algorithm'`, `minAlpha` defaults
  to 0.

### Few colors

Without a preset, when `quality.target` is 100, `quantize` counts the
distinct colors of the image after `posterize` and `clearTransparent`. It
counts r, g, b, and a with `alpha: true`, and r, g, and b otherwise. It
leaves out the colors that are equal to a fixed color, as libimagequant
does. When that count plus the number of fixed colors is `colors` or less,
the palette is the fixed colors plus those colors, and the result is exact.

Before `sort`, these colors are in this order: the fixed colors, then the
image colors in the order of first appearance, row by row. `sort: 'none'`
keeps this order. A second run gives the same result, also for an output
that has a fixed color. The count stops at `colors + 1`, so the check is
cheap. A preset turns this off, so `'neuquant'` returns fewer entries than
`colors` only without a preset.

### Quality

The quality is a number from 0 to 100. It uses the MSE unit of
libimagequant: for each pixel, the sum of the squared differences of r, g,
b, and a, premultiplied by alpha, in units of 0 to 255, divided by 6. Then
the mean over the pixels. The remap for the quality is `'nearest'` with no
dither, so the dither does not change the quality or the number of colors.
With `clearTransparent`, a pixel with alpha 0 is `(0, 0, 0, 0)` on both
sides.

The curve is the own curve of anyfiles:

- `q = 100 − (4.3 × MSE)^(1/1.1)` for an MSE up to
  `MSE20 = 80^1.1 / 4.3` (about 28.8, q = 20).
- `q = 20 × (MSE20 / MSE)²` above it, so q is 0 only for an infinite MSE.

For opaque photos, the quality is within about 1 point of the quality that
imagequant reports for 45 and above, about 2 points lower at 40, and up to 6
points lower from 20 to 35. So `quality.min` means what `min_quality` means
in imagequant. For soft alpha edges, the MSE of libimagequant can be up to 2
times larger, so the minimum is more lenient there.

With `quality.target`, `quantize` first builds the palette of `colors`
colors. When its MSE is more than 2/3 of the MSE of the target, it uses this
palette. Otherwise it searches, in at most 8 binary steps from 2 (or the
number of fixed colors plus 1) to `colors`, for the fewest colors whose MSE
is at most 2/3 of the MSE of the target. So `quality.target: 100` costs one
build on a photo. The 2/3 goal gives about the color counts and file sizes
of imagequant for the same target. For targets from 50 to 80 on photos, the
result has 0.82 to 1.25 times the colors and 0.82 to 1.07 times the PNG
size of imagequant.

The result reports its true quality in `quality`. When the quality is less
than `quality.min`, the call fails with `ERR_IMAGE_QUALITY` (Python:
`ImageQualityError`). The error has the properties `quality` and
`qualityMin` (Python: `quality` and `quality_min`). imagequant raised
`RuntimeError("Quality too low")`: catch `ImageQualityError` and match the
type, not the message.

With a target below 100, `quantize` reduces an image that it made again, as
imagequant does, so each run loses quality. Skip the inputs that are
already indexed:

- Node.js: `info.format === 'png' && info.colorType === 'indexed'` for
  `readImageInfo(data)`.
- Python: `isinstance(info, PngInfo) and info.color_type == "indexed"`.
- Pillow: `mode == 'P'`.

## `IndexedImage`

An image whose pixels are palette indices. `applyPalette`, `quantize`, and
`remapPaletteSync` return it, and `encode` accepts it.

### Node.js

```ts
interface IndexedImage<P = PaletteColor> {
  width: number
  height: number
  /** 1 to 256 colors. */
  palette: P[]
  /** width * height bytes, row-major: the palette index of each pixel. */
  data: Uint8Array
}

/** An indexed image that a function of this package returns. */
interface IndexedImageBuffer extends IndexedImage<PaletteColor> {
  data: Buffer
  /** The palette as bytes: r, g, b, a for each color. */
  paletteData: Buffer
  /** The quality from 0 to 100 when quantize has a quality option. Otherwise null. */
  quality: number | null
}
```

An `IndexedImage` that you make is a plain object, and its `palette` can be
any `ColorInput` array.

### Python

```python
class IndexedImage:
    def __init__(self, width: int, height: int, data: Buffer, palette: Sequence[ColorInput]) -> None: ...
    width: int
    height: int
    palette: list[PaletteColor]
    palette_data: bytes
    data: bytes
    quality: float | None
```

`palette_data` has r, g, b, a for each color. `quality` is the quality when
`quantize` had `quality_min` or `quality_target`, otherwise `None`. An
`IndexedImage` can be pickled and copied. The pickle keeps the pixels, the
palette with its populations, and `quality`. `numpy.asarray(image)` returns
the palette indices as a `uint8` array with the shape `(height, width)`.

### Rules

- The palette has 1 to 256 colors. The `population` of a returned palette
  counts the pixels of this image. For an image that you make, the
  populations are counted from its pixels.
- An index that is not less than the palette length fails with
  `ERR_INVALID_IMAGE` (Python: `InvalidImageError`).
- `encode` writes an indexed image as an indexed PNG file in palette order.
  See [PNG options](#png-options).

To make a Pillow `P` image from the result:

```python
from PIL import Image

q = ai.quantize(png, preset="pillow", colors=16)
p = Image.frombytes("P", (q.width, q.height), q.data)
if any(c.a < 255 for c in q.palette):
    p.putpalette(q.palette_data, rawmode="RGBA")
else:
    p.putpalette(bytes(v for c in q.palette for v in c.rgb))
```

`putpalette` with `rawmode="RGBA"` adds `tRNS` data, so use the RGB data
when every alpha is 255.

## `remapPaletteSync`

Reorders the palette of an indexed image, as Pillow `remap_palette`:
`order[newIndex] = oldIndex`. In Python, the function is `remap_palette`.

```ts
function remapPaletteSync<P>(image: IndexedImage<P>, order: readonly number[]): IndexedImageBuffer
```

```python
def remap_palette(image: IndexedImage, order: Sequence[int]) -> IndexedImage
```

- `order` has at most 256 entries.
- An entry that is not less than the palette length is allowed only after
  the last valid entry, and is ignored. So `list(range(256))` is the
  identity. In another position, such an entry fails with
  `ERR_INVALID_ARG_VALUE` (Python: `ValueError`), because Pillow then gives
  indices that do not match the palette.
- A duplicate entry repeats the color, with the pixels at the last
  position, as in Pillow.
- The colors that `order` leaves out are dropped. A pixel that uses a
  dropped color fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`).
  Pillow maps it to index 0.
- An `IndexedImage` that you make gets populations counted from its
  pixels.

## `webPalette`

The 226 colors of the Pillow WEB palette, in the order of Pillow: 10 black
entries, then the 6 × 6 × 6 cube of the values 0, 51, 102, 153, 204, and 255,
with red changing fastest. In Python, the constant is `WEB_PALETTE`, a tuple
of `(r, g, b)` tuples.

```js
import { applyPalette, webPalette } from '@swc/anyfiles-image'

const web = await applyPalette(png, webPalette, { preset: 'pillow', output: { format: 'png' } })
```

```python
web = ai.apply_palette(png, ai.WEB_PALETTE, preset="pillow", output=ai.PngEncodeOptions())
```

This is the result of Pillow `convert("P")` for an RGB image: the WEB
palette with Floyd–Steinberg dithering. The
[Pillow guide](../guide/python/migrate-from-pillow-quantize) gives the
recipe for images of other modes.

## Errors

Node.js errors have a `code` property. In Python, an argument of a type
that is not valid raises `TypeError`, and the other errors are subclasses of
`ValueError`. Decode, encode, limit, and unsupported-format errors also have
a `format` property in Node.js and a `format` attribute in Python when the
format is known. In Python, `format` is `None` when the format is unknown.

When one input of `compareImages` or `ssim` causes the error, the error also has an
`input` property (Python: attribute) with the value `'a'` or `'b'`, and the
message starts with `input a:` or `input b:`. Examples are an encoded file
that is not valid and, in Node.js, a raw image with data of a wrong length.
When an input of an array of images (`extractPalette` and
`extractSwatches`) causes the error, the error has an `index` property
(Python: attribute), the position of the input in the array. In Python,
every exception class of this package has the `format`, `input`, and
`index` attributes, which are `None` when they do not apply.

In TypeScript, the `ImageError` interface describes these properties. The
functions do not throw a special class, so narrow a caught value yourself,
for example `if (error instanceof Error && 'code' in error)`.

| Condition                                                                | Node.js `code`                         | Python exception         |
| ------------------------------------------------------------------------ | -------------------------------------- | ------------------------ |
| The format is unknown, has no decoder or encoder, or is not in `formats` | `ERR_UNSUPPORTED_FORMAT`               | `UnsupportedFormatError` |
| The data is not a valid file of its format, or a check fails             | `ERR_IMAGE_DECODE`                     | `ImageDecodeError`       |
| The encoder cannot encode the image with the options                     | `ERR_IMAGE_ENCODE`                     | `ImageEncodeError`       |
| The image has more pixels than `maxPixels`                               | `ERR_IMAGE_LIMIT`                      | `ImageLimitError`        |
| The data length does not match the size, or the size is not valid        | `ERR_INVALID_IMAGE`                    | `InvalidImageError`      |
| The two images have different dimensions                                 | `ERR_IMAGE_SIZE_MISMATCH`              | `ImageSizeMismatchError` |
| The result of `quantize` is below `quality.min`                          | `ERR_IMAGE_QUALITY`                    | `ImageQualityError`      |
| An option has a value that is not valid                                  | `ERR_INVALID_ARG_VALUE`                | `ValueError`             |
| An argument has a type that is not valid                                 | `ERR_INVALID_ARG_TYPE` (a `TypeError`) | `TypeError`              |
| A file function cannot read the file                                     | The errno name, for example `ENOENT`   | A subclass of `OSError`  |

An `ERR_IMAGE_SIZE_MISMATCH` error also has the properties `expected`, the
size of the first image `a`, and `actual`, the size of the second image `b`.
Each has `width` and `height`. In Python, `expected` and `actual` are
`(width, height)` tuples.

An `ERR_IMAGE_QUALITY` error also has the properties `quality`, the quality
that the result reached, and `qualityMin`, the `quality.min` option. In
Python, `ImageQualityError` is a subclass of `ValueError` with the
attributes `quality` and `quality_min`.

The decoder rejects a PNG file with a row of more than 64 MiB, for example
an 8-bit RGBA image wider than 16777216 pixels. It fails with
`ERR_IMAGE_DECODE`, also in `readImageInfo`. `encode` can write such a file.

The asynchronous Node.js functions report every error as a rejected promise,
also an argument error.

### Errors of the palette functions

| Condition                                                                                                                                                                     | Node.js `code`                                                                         | Python                                                                                         |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `colors` is less than 1, more than 256 for `'indexed'` output or an indexed PNG file, or outside 2 to 256 for `'mmcq'`                                                        | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| More than 256 colors for `'mmcq'`, `'median-cut'`, `'max-coverage'`, or `'octree'`, or more than 65536 for `'neuquant'`, `'neuquant-float'`, or `'rgbquant'`                  | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `alpha: true` with an algorithm that does not support alpha, or an option of an algorithm or a kernel that does not apply                                                     | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| The palette of `applyPalette`, `quantize`, `nearestColorSync`, or `IndexedImage` is empty, is too large for the output, or has a channel that is not an integer from 0 to 255 | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `images` is an empty array                                                                                                                                                    | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `fixedColors` has more colors than `colors`                                                                                                                                   | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `region` and `regionFraction` are both set, or the region has no pixel                                                                                                        | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `step`, `colors`, or `kmeans` has a type that is not an integer, for example a string                                                                                         | `ERR_INVALID_ARG_TYPE`, or `ERR_INVALID_ARG_VALUE` for a number that is not an integer | `TypeError`                                                                                    |
| `step` is less than 1, `kmeans` is less than 0, a quality option is outside 0 to 100, or `quality.min` is greater than `quality.target`                                       | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| `region` has a value that is not an integer, or `regionFraction` is not valid for colorthief `validateRegion`                                                                 | `ERR_INVALID_ARG_VALUE`                                                                | `TypeError` from `Rect` for a value that is not an integer; `ValueError` for `region_fraction` |
| `mapping: 'algorithm'` with an option that conflicts with it, which you set                                                                                                   | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| The Wu tables need more than 4 GiB                                                                                                                                            | `ERR_IMAGE_LIMIT`                                                                      | `ImageLimitError`                                                                              |
| An index of an `IndexedImage` is not less than the palette length                                                                                                             | `ERR_INVALID_IMAGE`                                                                    | `InvalidImageError`                                                                            |
| `remapPaletteSync` drops a color that a pixel uses, `order` has more than 256 entries, or an entry that is out of range comes before a valid entry                            | `ERR_INVALID_ARG_VALUE`                                                                | `ValueError`                                                                                   |
| The result of `quantize` is below `quality.min`                                                                                                                               | `ERR_IMAGE_QUALITY`                                                                    | `ImageQualityError`                                                                            |
| An input cannot be decoded                                                                                                                                                    | As `decode`, with `index` for an array                                                 | As `decode`, with `index`                                                                      |

`selectSwatchesSync` accepts an empty palette and fractional channels. With
no sampled pixel, `extractPalette` returns `[]`, and `extractSwatches`
returns `null` for every role. They do not fail.

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js:
  [Migrate from pngjs and pixelmatch](../guide/node/migrate-from-pngjs-and-pixelmatch),
  [Migrate from jpeg-js](../guide/node/migrate-from-jpeg-js),
  [Migrate from ssim.js](../guide/node/migrate-from-ssim-js),
  [Migrate from image-q](../guide/node/migrate-from-image-q),
  [Migrate from colorthief](../guide/node/migrate-from-colorthief),
  [Migrate from node-vibrant](../guide/node/migrate-from-node-vibrant), and
  [Migrate from gifenc](../guide/node/migrate-from-gifenc).
- Python: [Migrate from pixelmatch-py](../guide/python/migrate-from-pixelmatch-py),
  [Migrate SSIM from scikit-image](../guide/python/migrate-from-scikit-image),
  [Migrate from imagehash](../guide/python/migrate-from-imagehash),
  [Migrate from Pillow quantize](../guide/python/migrate-from-pillow-quantize),
  [Migrate from colorthief](../guide/python/migrate-from-colorthief),
  [Migrate from colorgram.py and extcolors](../guide/python/migrate-from-colorgram-and-extcolors),
  and [Migrate from imagequant](../guide/python/migrate-from-imagequant).
