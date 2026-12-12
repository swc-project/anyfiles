# Image metadata and codecs

Read image metadata, decode PNG and JPEG files to pixels, and encode pixels to a file.

## `readImageInfo`

Parses the header and the metadata of an encoded image. It does not
decompress the pixel data. Use it to check the format and the dimensions
before a full decode. It supports PNG, JPEG, GIF, WebP, and QOI. Only PNG and JPEG
also support pixel decoding and encoding.

For GIF and WebP, the dimensions describe the canvas. The reader counts GIF
image descriptors and WebP animation frames. It does not decode or validate
frame contents. For GIF, `hasAlpha` indicates a transparent color index. For
WebP and QOI, it reports the alpha information in the headers. A WebP EXIF
chunk can be at most 16 MiB.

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
stops at the end of the first `SOS` header. For QOI it needs only the header.
For WebP it skips large compressed chunks. For GIF it scans the block lengths
through the trailer, so it can read most of the file. The function reads at
most 16 MiB in total. If it needs more, it gives a decode error instead of a
partial frame count. The byte API does not apply this total read limit.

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
[`detectFile`](/api/image#detectfile).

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
[`detect_file`](/api/image#detectfile).

## `ImageInfo`

The header and the metadata of an encoded image.

| Node.js         | Python            | Type          | Description                                                                                                                                   |
| --------------- | ----------------- | ------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `format`        | `format`          | `ImageFormat` | The format of the file.                                                                                                                       |
| `mimeType`      | `mime_type`       | `string`      | The MIME type of the format.                                                                                                                  |
| `width`         | `width`           | `number`      | The width that the file stores, before the orientation is applied.                                                                            |
| `height`        | `height`          | `number`      | The height that the file stores, before the orientation is applied.                                                                           |
| `hasAlpha`      | `has_alpha`       | `boolean`     | The file signals alpha or transparency. This does not mean that a pixel is transparent.                                    |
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
| `orientation`  | `orientation`                         | `'apply'`                       | `'apply'` rotates and flips the pixels as the EXIF orientation tells, as browsers do. `'ignore'` returns the pixels as the file stores them. A [preset](/api/image/palettes#presets) of the palette functions sets `'ignore'` when this option is not set. |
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
[`detectFile`](/api/image#detectfile).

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
the `OSError` subclass of the error, as for [`detect_file`](/api/image#detectfile).

## `encode`

Encodes a raw image or an [indexed image](/api/image/quantization#indexedimage). The `format` of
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
is a raw image; see [NumPy arrays](/api/image/pixels#numpy-arrays). `PngEncodeOptions`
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
[PNG compression](/guide/node/migrate-from-pngjs-and-pixelmatch#png-compression).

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
jpeg-js. See [Encoding](/guide/node/migrate-from-jpeg-js#encoding) in the
jpeg-js migration guide.

In Node.js, an option of the other format is an error. For example,
`{ format: 'png', quality: 80 }` fails with `ERR_INVALID_ARG_VALUE`.
