# Image palettes

Extract palettes, configure sampling, and find the nearest palette color.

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

- Node.js: [Migrate from image-q](/guide/node/migrate-from-image-q),
  [Migrate from colorthief](/guide/node/migrate-from-colorthief),
  [Migrate from node-vibrant](/guide/node/migrate-from-node-vibrant), and
  [Migrate from gifenc](/guide/node/migrate-from-gifenc).
- Python:
  [Migrate from Pillow quantize](/guide/python/migrate-from-pillow-quantize),
  [Migrate from colorthief](/guide/python/migrate-from-colorthief),
  [Migrate from colorgram.py and extcolors](/guide/python/migrate-from-colorgram-and-extcolors),
  and [Migrate from imagequant](/guide/python/migrate-from-imagequant).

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
  example a NumPy image, is one raw image; see [NumPy arrays](/api/image/pixels#numpy-arrays).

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
| `decode`      | `decode`       | `null`                   | The [decode options](/api/image/codecs#decode-options) for an input that is an encoded file. In Python, a `DecodeOptions`. A preset sets `orientation: 'ignore'` when this object does not set `orientation`.                                        |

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
| 2    | `downscale`        | `downscale`         | `1`                                | Resize the region to `Math.round(w * (1 / downscale)) \|\| 1` by `Math.round(h * (1 / downscale)) \|\| 1` with the [`'jimp'` filter](/api/image/transforms#filters), in double precision. 1 or less does not resize.                                                                 |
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
[Conversion to `rgba8`](/api/image/codecs#conversion-to-rgba8).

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

To map many pixels, call [`applyPalette`](/api/image/quantization#applypalette) once. It caches
the result for each distinct color.
