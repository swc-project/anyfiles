# Image comparison

Compare pixels or measure structural similarity (SSIM).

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
NumPy image, is also a raw image; see [NumPy arrays](/api/image/pixels#numpy-arrays). Another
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
| `decode`       | `decode`         | `null`          | The [decode options](/api/image/codecs#decode-options) for inputs that are encoded files. In Python, a `DecodeOptions`.                                     |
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
[Migrate from ssim.js](/guide/node/migrate-from-ssim-js) or
[Migrate SSIM from scikit-image](/guide/python/migrate-from-scikit-image).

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
| `decode` | `decode` | `null`  | The [decode options](/api/image/codecs#decode-options) for inputs that are encoded files. In Python, a `DecodeOptions`. |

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
