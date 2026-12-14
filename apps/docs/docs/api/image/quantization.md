# Image quantization

Reduce an image to a palette, apply dithering, and work with indexed pixels.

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
| `preset`           | `preset`            | `null`                                          | Sets the defaults of `dither`, `distance`, `clearTransparent`, and `decode.orientation`. See [Presets](/api/image/palettes#presets).                                                                                  |
| `dither`           | `dither`            | `'none'`                                        | A kernel name, or the kernel with options. See [Dithering](#dithering).                                                                                                                            |
| `distance`         | `distance`          | `'euclidean'`                                   | The formula that finds the nearest palette color. See [Color distance](/api/image/palettes#color-distance).                                                                                                           |
| `clearTransparent` | `clear_transparent` | `true` when a palette color has alpha below 255 | As the [sample option](/api/image/palettes#sample-options). See below.                                                                                                                                                |
| `posterize`        | `posterize`         | No change                                       | The [posterize](/api/image/palettes#posterize) step, before the remap.                                                                                                                                                |
| `decode`           | `decode`            | `null`                                          | The [decode options](/api/image/codecs#decode-options) for an input that is an encoded file.                                                                                                                        |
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
| `propagation` | `propagation`  | `1`      | `'riemersma'`                                  | A finite number of 0 or more.                                                                                                                                                                                                                            |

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

- The [sample options](/api/image/palettes#sample-options) apply only to the palette, except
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

`quantize` takes the [palette options](/api/image/palettes#palette-options) except `sort` and
`fallback`, the [sample options](/api/image/palettes#sample-options), and the
[apply options](#apply-options). These options are different or new:

| Node.js    | Python                          | Default without a preset                 | Description                                                                                                                                                                                                                                                                                                                                                          |
| ---------- | ------------------------------- | ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `colors`   | `colors`                        | `256`                                    | The number of colors, including fixed colors: from 1 to 256 for `'indexed'` output and indexed PNG files, otherwise up to 2^31 - 1. The limit of the algorithm also applies. See [Number of colors](/api/image/palettes#number-of-colors).                                                                                                                                              |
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
palette. Otherwise it uses a binary search from 1 (2 for `'mmcq'`, or the
number of fixed colors plus 1) to `colors` to find the smallest palette that
meets the same MSE goal. So `quality.target: 100` costs one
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
  See [PNG options](/api/image/codecs#png-options).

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
[Pillow guide](/guide/python/migrate-from-pillow-quantize) gives the
recipe for images of other modes.
