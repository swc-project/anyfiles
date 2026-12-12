# Image

The image family identifies image formats from the leading bytes of a file.
It reads metadata for PNG, JPEG, GIF, WebP, and QOI. It decodes and encodes
PNG and JPEG. It compares two
images pixel by pixel with the same results as pixelmatch, calculates the
structural similarity (SSIM) of two images, resizes and crops images, and
computes perceptual hashes with the same results as imagehash. It extracts
color palettes and swatches and reduces the colors of images, with the same
results as colorthief, node-vibrant, image-q, gifenc, Pillow, colorgram.py,
and extcolors. Together, these functions replace pngjs, jpeg-js, and
pixelmatch. See
[Migrate from pngjs and pixelmatch](../guide/node/migrate-from-pngjs-and-pixelmatch),
[Migrate from jpeg-js](../guide/node/migrate-from-jpeg-js), and
[Palettes and quantization](/api/image/palettes#palettes-and-quantization).

| Language | Package               | Module                |
| -------- | --------------------- | --------------------- |
| Node.js  | `@swc/anyfiles-image` | `@swc/anyfiles-image` |
| Python   | `anyfiles-image`      | `anyfiles_image`      |

## Reference pages

- [Raw images and NumPy arrays](/api/image/pixels)
- [Image metadata and codecs](/api/image/codecs)
- [Image comparison](/api/image/comparison)
- [Image transforms](/api/image/transforms)
- [Image hashing](/api/image/hashing)
- [Image palettes](/api/image/palettes)
- [Image swatches](/api/image/swatches)
- [Image quantization](/api/image/quantization)

## Supported formats

| Identifier | MIME type                  | Format                                                    | Read info, decode, encode |
| ---------- | -------------------------- | --------------------------------------------------------- | ------------------------- |
| `png`      | `image/png`                | Portable Network Graphics                                 | Yes                       |
| `jpeg`     | `image/jpeg`               | JPEG (JFIF or Exif)                                       | Yes                       |
| `gif`      | `image/gif`                | Graphics Interchange Format                               | Read info only            |
| `webp`     | `image/webp`               | WebP                                                      | Read info only            |
| `avif`     | `image/avif`               | AV1 Image File Format                                     | No                        |
| `heic`     | `image/heic`               | High Efficiency Image File Format with HEVC coding        | No                        |
| `jxl`      | `image/jxl`                | JPEG XL, as a bare codestream or in an ISO BMFF container | No                        |
| `tiff`     | `image/tiff`               | Tagged Image File Format, including BigTIFF               | No                        |
| `bmp`      | `image/bmp`                | Windows bitmap                                            | No                        |
| `ico`      | `image/vnd.microsoft.icon` | Windows icon                                              | No                        |
| `qoi`      | `image/qoi`                | Quite OK Image Format                                     | Read info only            |

`detect` identifies every format in the table. Use
[`formatSupport`](#formatsupport) to find the other operations at run time.

## Functions

| Purpose                                 | Node.js (asynchronous / synchronous)          | Python                 |
| --------------------------------------- | --------------------------------------------- | ---------------------- |
| Identify the format                     | `detect` / `detectSync`                       | `detect`               |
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
| Plan the resized dimensions             | `resizeDimensions` / `resizeDimensionsSync`   | `resize_dimensions`    |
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

- In Node.js, `detect`, `detectFile`, `readImageInfo`, `readImageInfoFile`, `decode`,
  `decodeFile`, `encode`, `compareImages`, `ssim`, `resize`, `crop`,
  `alphaBounds`, `hashImage`, `extractPalette`, `extractSwatches`,
  `applyPalette`, and `quantize` return a
  `Promise` and run on the libuv thread pool, so they do not block the
  event loop. Their `Sync` forms return the value directly.
  `detectPrefixLenSync`, `hashDistanceSync`, `selectSwatchesSync`,
  `nearestColorSync`, `remapPaletteSync`, and `supportedFormats` are fast
  and synchronous.
- `resizeDimensions` returns a promise but calculates the dimensions on
  the calling thread, like `resizeDimensionsSync`. `detectStream` also
  returns a promise and reads chunks on the main thread.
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
  [Palettes and quantization](/api/image/palettes#palettes-and-quantization).

## `detect`

Identifies the image format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

The first 64 bytes of a file are enough for most files. An AVIF or HEIC file
with a long list of brands in its `ftyp` box needs the whole box. See
[`detectPrefixLenSync`](#detectprefixlensync). `detect` does not
validate the rest of the file. Use [`readImageInfo`](/api/image/codecs#readimageinfo) to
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
response. By default, the detector checks the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-image'

const { result, stream } = await detectStream(createReadStream('photo.avif'))
// result => { format: 'avif', mimeType: 'image/avif' }
// stream gives all of the bytes of photo.avif.
```

In prefix mode, detection stops when the requested prefix is available or
the input ends. A larger last chunk does not change the detection result.
Use the returned `stream` to replay all input bytes. Consume or cancel it
to release the lock on an input Web stream.

`complete` is true only if detection reached the end of the input. For
[complete mode](/api/#streams), pass `{ mode: 'complete', maxInputBytes }`
to buffer the entire input up to the specified byte limit.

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
constant `FORMAT_SUPPORT`. In Node.js, the array and its entries are frozen.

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
