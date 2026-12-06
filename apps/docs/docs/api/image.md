# Image

The image family identifies image formats from the leading bytes of a file.
For PNG and JPEG, it also reads the metadata, decodes, and encodes. It compares two
images pixel by pixel with the same results as pixelmatch, calculates the
structural similarity (SSIM) of two images, resizes and crops images, and
computes perceptual hashes with the same results as imagehash. Together,
these functions replace pngjs, jpeg-js, and pixelmatch. See
[Migrate from pngjs and pixelmatch](../guide/node/migrate-from-pngjs-and-pixelmatch)
and [Migrate from jpeg-js](../guide/node/migrate-from-jpeg-js).

| Language | Package                | Module                 |
| -------- | ---------------------- | ---------------------- |
| Node.js  | `@swc/anyformat-image` | `@swc/anyformat-image` |
| Python   | `anyformat-image`      | `anyformat_image`      |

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

| Purpose                                | Node.js (asynchronous / synchronous)          | Python                 |
| -------------------------------------- | --------------------------------------------- | ---------------------- |
| Identify the format                    | `detect`                                      | `detect`               |
| Identify the format of a file          | `detectFile` / `detectFileSync`               | `detect_file`          |
| Identify the format of a stream        | `detectStream`                                | `detect_stream`        |
| Tell how many bytes `detect` needs     | `detectPrefixLenSync`                             | `detect_prefix_len`    |
| List the formats                       | `supportedFormats`                            | `supported_formats`    |
| List the operations of the format      | `formatSupport` (constant)                    | `FORMAT_SUPPORT`       |
| Read the header and metadata           | `readImageInfo` / `readImageInfoSync`         | `read_image_info`      |
| Read the header and metadata of a file | `readImageInfoFile` / `readImageInfoFileSync` | `read_image_info_file` |
| Decode a file to pixels                | `decode` / `decodeSync`                       | `decode`               |
| Decode the file at a path to pixels    | `decodeFile` / `decodeFileSync`               | `decode_file`          |
| Encode pixels to a file                | `encode` / `encodeSync`                       | `encode`               |
| Compare two images or files            | `compareImages` / `compareImagesSync`         | `compare_images`       |
| Calculate the SSIM of two images       | `ssim` / `ssimSync`                           | `ssim`                 |
| Resize an image                        | `resize` / `resizeSync`                       | `resize`               |
| Copy a rectangle of an image           | `crop` / `cropSync`                           | `crop`                 |
| Find the bounds of opaque pixels       | `alphaBounds` / `alphaBoundsSync`             | `alpha_bounds`         |
| Compute perceptual hashes              | `hashImage` / `hashImageSync`                 | `hash_image`           |
| Count the bits that differ in hashes   | `hashDistanceSync`                            | `hash_distance`        |

### Asynchronous calls and threads

- In Node.js, `detectFile`, `readImageInfo`, `readImageInfoFile`, `decode`,
  `decodeFile`, `encode`, `compareImages`, `ssim`, `resize`, `crop`,
  `alphaBounds`, and `hashImage` return a
  `Promise` and run on the libuv thread pool, so they do not block the
  event loop. Their `Sync` forms return the value directly. `detect`,
  `detectPrefixLenSync`, `hashDistanceSync`, and `supportedFormats` are fast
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
  `anyformat_image.ImageFormat` is the same `Literal` type.
- In TypeScript, `ImageError` describes the errors and `ImageErrorCode` lists
  their codes. See [Errors](#errors).
- The type `HashAlgorithm` is the union of the names of the hash
  algorithms, and `HashWavelet` is the union of the wavelets of `whash`. In
  Python, `anyformat_image.HashAlgorithm` and `anyformat_image.HashWavelet`
  are the same `Literal` types.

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
import { detect } from '@swc/anyformat-image'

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

import anyformat_image

anyformat_image.detect(Path("photo.avif").read_bytes())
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
import { detectFile } from '@swc/anyformat-image'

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
import anyformat_image

anyformat_image.detect_file("photo.avif")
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
import { detectStream } from '@swc/anyformat-image'

const { result, stream } = await detectStream(createReadStream('photo.avif'))
// result => { format: 'avif', mimeType: 'image/avif' }
// stream gives all of the bytes of photo.avif.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyformat_image

with open("photo.avif", "rb") as f:
    anyformat_image.detect_stream(f)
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
while len(data) < anyformat_image.detect_prefix_len(data):
    chunk = f.read(anyformat_image.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyformat_image.detect(data)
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
import { supportedFormats } from '@swc/anyformat-image'

supportedFormats()
// => ['png', 'jpeg', 'gif', 'webp', 'avif', 'heic', 'jxl', 'tiff', 'bmp', 'ico', 'qoi']
```

### Python

```python
def supported_formats() -> list[ImageFormat]
```

```python
import anyformat_image

anyformat_image.supported_formats()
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
import { formatSupport } from '@swc/anyformat-image'

formatSupport.filter((entry) => entry.decode).map((entry) => entry.format)
// => ['png', 'jpeg']
```

```python
import anyformat_image

[entry.format for entry in anyformat_image.FORMAT_SUPPORT if entry.decode]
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
The functions use `bytes` without a copy and copy other objects once. They
read the bytes of the buffer and do not check the element type or the shape
of an array. A NumPy array must be `uint8` with the shape
`(height, width, 4)`.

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
import { readImageInfo } from '@swc/anyformat-image'

const info = await readImageInfo(await readFile('screenshot.png'))
// => { format: 'png', width: 1920, height: 1080, colorType: 'rgba', ... }
```

### Python

```python
def read_image_info(data: Buffer, *, formats: Sequence[ImageFormat] | None = None) -> ImageInfo
```

```python
from pathlib import Path

import anyformat_image

info = anyformat_image.read_image_info(Path("screenshot.png").read_bytes())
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
import { readImageInfoFile } from '@swc/anyformat-image'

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
import anyformat_image

info = anyformat_image.read_image_info_file("screenshot.png")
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
`if isinstance(info, anyformat_image.PngInfo)`.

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

| Node.js       | Python        | Type      | Description                                                                           |
| ------------- | ------------- | --------- | ------------------------------------------------------------------------------------- |
| `progressive` | `progressive` | `boolean` | The file uses progressive coding.                                                     |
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
import { decode } from '@swc/anyformat-image'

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

import anyformat_image

image = anyformat_image.decode(Path("screenshot.png").read_bytes())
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

| Node.js        | Python                                | Default                         | Description                                                                                                                                        |
| -------------- | ------------------------------------- | ------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| `formats`      | `formats`                             | Every format that has a decoder | Accept only these formats. A file of another format fails with `ERR_UNSUPPORTED_FORMAT`.                                                           |
| `maxPixels`    | `max_pixels`                          | `268435456` (16384 × 16384)     | The maximum value of `width * height`. A larger image fails with `ERR_IMAGE_LIMIT`.                                                                |
| `orientation`  | `orientation`                         | `'apply'`                       | `'apply'` rotates and flips the pixels as the EXIF orientation tells, as browsers do. `'ignore'` returns the pixels as the file stores them.       |
| `pixelFormat`  | `pixel_format`                        | `'rgba8'`                       | The pixel format of the result. Only `'rgba8'` is available.                                                                                       |
| `png.checkCrc` | `png=PngDecodeOptions(check_crc=...)` | `true`                          | `true`: reject a bad CRC in `IHDR`, `PLTE`, or `IDAT`, and ignore an ancillary chunk with a bad CRC. `false`: use every chunk without a CRC check. |

In Python, `decode` takes these options as keyword arguments. The `decode`
argument of `compare_images` takes a `DecodeOptions` object with the same
keyword arguments:

```python
anyformat_image.DecodeOptions(max_pixels=4096 * 4096, orientation="ignore")
```

Use `formats` and `maxPixels` for untrusted input. `formats` limits the code
that parses the input, and `maxPixels` stops a large image before the decoder
allocates the pixel buffer. In Python, `anyformat_image.DEFAULT_MAX_PIXELS`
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
with `ERR_UNSUPPORTED_FORMAT` and does not read the rest of the file.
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
import { decodeFile } from '@swc/anyformat-image'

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
import anyformat_image

image = anyformat_image.decode_file("screenshot.png")
len(image.data) == image.width * image.height * 4
# => True
```

A format error raises the same exception as `decode`. An I/O error raises
the `OSError` subclass of the error, as for [`detect_file`](#detectfile).

## `encode`

Encodes a raw image. The `format` of the options selects the output format.
PNG and JPEG are supported now.

### Node.js

```ts
function encode(image: RawImage, options: EncodeOptions): Promise<Buffer>
function encodeSync(image: RawImage, options: EncodeOptions): Buffer
```

```js
import { readFile, writeFile } from 'node:fs/promises'
import { decode, encode } from '@swc/anyformat-image'

const image = await decode(await readFile('screenshot.png'))
await writeFile(
  'copy.png',
  await encode(image, { format: 'png', compression: 'fast' }),
)
```

### Python

```python
def encode(image: RawImage, options: EncodeOptions) -> bytes
```

In Python, the class of the options selects the format. `PngEncodeOptions`
encodes PNG, and `JpegEncodeOptions` encodes JPEG.

```python
from pathlib import Path

import anyformat_image

image = anyformat_image.decode(Path("screenshot.png").read_bytes())
options = anyformat_image.PngEncodeOptions(compression="fast")
Path("copy.png").write_bytes(anyformat_image.encode(image, options))
```

### PNG options

| Node.js       | Python        | Default                     | Description                                                                       |
| ------------- | ------------- | --------------------------- | --------------------------------------------------------------------------------- |
| `format`      | (the class)   | Required                    | `'png'`.                                                                          |
| `colorType`   | `color_type`  | `'rgba'`                    | `'rgba'`, `'rgb'`, `'gray'`, `'gray-alpha'`, or `'auto'`.                         |
| `compression` | `compression` | `'balanced'`                | `'none'`, `'fastest'`, `'fast'`, `'balanced'`, or `'high'`.                       |
| `filter`      | `filter`      | Selected from `compression` | `'adaptive'`, `'none'`, `'sub'`, `'up'`, `'average'`, or `'paeth'`.               |
| `background`  | `background`  | `null` (white)              | The color that the encoder blends each pixel with for a color type without alpha. |

The encoder writes only the `IHDR`, `PLTE`, `tRNS`, `IDAT`, and `IEND`
chunks. It does not write gamma, a color profile, EXIF data, or text. When
you decode a file and encode it again, this metadata is lost. With
`orientation: 'ignore'`, the new file also loses its orientation.

Color types:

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
anyformat_image.encode(image, anyformat_image.JpegEncodeOptions(quality=90, progressive=True))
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
import { compareImages } from '@swc/anyformat-image'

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

import anyformat_image

result = anyformat_image.compare_images(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
    threshold=0.1,
    diff=anyformat_image.PngEncodeOptions(),
)
if result.diff_pixels > 0 and result.diff_encoded is not None:
    Path("diff.png").write_bytes(result.diff_encoded)
```

A `RawImage` is a raw image. Another object must support the buffer protocol
and is an encoded file. Wrap a NumPy array of pixels in a `RawImage`.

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
| `decoded`      | `decoded`        | `false`         | Return the decoded pixels of the inputs that are encoded files in `decodedA` and `decodedB`. See [Decoded inputs](#decoded-inputs).       |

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
result = anyformat_image.compare_images(expected_png, actual_png, diff="raw", decoded=True)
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
import { ssim } from '@swc/anyformat-image'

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

import anyformat_image

result = anyformat_image.ssim(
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

| Node.js | Python | Type                | Description                                                                                                                                                   |
| ------- | ------ | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ssim`  | `ssim` | `number`            | The mean SSIM, from -1 to 1. Images with identical luma give 1.                                                                                               |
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
import { decode, resize } from '@swc/anyformat-image'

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
    filter: Literal["box", "nearest"] | None = "box",
    decode: DecodeOptions | None = None,
    output: Literal["raw"] | EncodeOptions | None = "raw",
) -> RawImage | bytes
```

```python
from pathlib import Path

import anyformat_image

small = anyformat_image.resize(
    Path("screenshot.png").read_bytes(),
    width=768,
    height=768,
    fit="inside",
    output=anyformat_image.PngEncodeOptions(),
)
Path("small.png").write_bytes(small)
```

### Resize options

| Node.js  | Python   | Default  | Description                                                                                               |
| -------- | -------- | -------- | --------------------------------------------------------------------------------------------------------- |
| `width`  | `width`  | `null`   | The target width, an integer from 1 to 2^31 - 1.                                                          |
| `height` | `height` | `null`   | The target height, an integer from 1 to 2^31 - 1.                                                         |
| `fit`    | `fit`    | `'fill'` | How to use `width` and `height` when both are set. See [Target size](#target-size).                       |
| `filter` | `filter` | `'box'`  | `'box'` or `'nearest'`. See [Filters](#filters).                                                          |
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
import { alphaBounds, crop, decode } from '@swc/anyformat-image'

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

import anyformat_image

capture = anyformat_image.decode(Path("window.png").read_bytes())
bounds = anyformat_image.alpha_bounds(capture)
if bounds is not None:
    window = anyformat_image.crop(capture, bounds, output=anyformat_image.PngEncodeOptions())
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
import { hashDistanceSync, hashImage } from '@swc/anyformat-image'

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

import anyformat_image
from anyformat_image import HashSpec

a = anyformat_image.hash_image(Path("a.png").read_bytes(), algorithm="phash")
b = anyformat_image.hash_image(Path("b.png").read_bytes(), algorithm="phash")
if a - b <= 8:
    print("similar images")

# Several hashes from one decode, in the order of `hashes`.
phash, dhash = anyformat_image.hash_image(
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
In Python, every exception class of this package has the `format` and
`input` attributes, which are `None` when they do not apply.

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
| An option has a value that is not valid                                  | `ERR_INVALID_ARG_VALUE`                | `ValueError`             |
| An argument has a type that is not valid                                 | `ERR_INVALID_ARG_TYPE` (a `TypeError`) | `TypeError`              |
| A file function cannot read the file                                     | The errno name, for example `ENOENT`   | A subclass of `OSError`  |

An `ERR_IMAGE_SIZE_MISMATCH` error also has the properties `expected`, the
size of the first image `a`, and `actual`, the size of the second image `b`.
Each has `width` and `height`. In Python, `expected` and `actual` are
`(width, height)` tuples.

The decoder rejects a PNG file with a row of more than 64 MiB, for example
an 8-bit RGBA image wider than 16777216 pixels. It fails with
`ERR_IMAGE_DECODE`, also in `readImageInfo`. `encode` can write such a file.

The asynchronous Node.js functions report every error as a rejected promise,
also an argument error.
