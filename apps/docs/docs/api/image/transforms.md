# Image transforms

Resize and crop images and find the bounds of visible pixels.

## Plan the output size

`await resizeDimensions(4, 3, { width: 2 })` returns `{ width: 2, height: 2 }`.
In Python, `resize_dimensions(4, 3, width=2)` returns `(2, 2)`. These functions
apply the same `fit` and rounding rules as `resize` without decoding an image.
Use the source dimensions after orientation. The calculation does not enforce
the decode limit, `DEFAULT_MAX_PIXELS` (268435456 in both packages).

## `resize`

Resizes an image. The input is a raw image or an encoded file. The result is
a raw image, or an encoded file when `output` is encode options. With an
encoded input and an encoded output, one call decodes, resizes, and encodes,
and no pixel buffer goes through JavaScript or Python.

### Node.js

```ts
type OwnedBuffer = ReturnType<typeof Buffer.alloc>

function resize(image: ImageInput, options: ResizeOptions): Promise<RawImageBuffer | OwnedBuffer>
function resizeSync(image: ImageInput, options: ResizeOptions): RawImageBuffer | OwnedBuffer
```

Set `width`, `height`, or both. In TypeScript, `resize` and `crop` return
encoded bytes (`OwnedBuffer`) when you specify encode options. They return
`RawImageBuffer` for `output: 'raw'` or an omitted output. When the options
allow either output, check `Buffer.isBuffer(result)` before accessing pixels.
An indexed image stores palette indexes, not RGBA pixels. Do not pass it as
a raw image.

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
| `decode` | `decode` | `null`   | The [decode options](/api/image/codecs#decode-options) for an input that is an encoded file. In Python, a `DecodeOptions`. |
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
palette functions use it. See [Custom pixel filters](/api/image/swatches#custom-pixel-filters).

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
function crop(image: ImageInput, rect: Rect, options?: CropOptions | null): Promise<RawImageBuffer | OwnedBuffer>
function cropSync(image: ImageInput, rect: Rect, options?: CropOptions | null): RawImageBuffer | OwnedBuffer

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
