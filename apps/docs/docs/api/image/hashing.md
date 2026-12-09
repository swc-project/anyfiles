# Image hashing

Compute perceptual hashes and measure the distance between hashes.

## `hashImage`

Computes a perceptual hash of an image with the same result as the Python
package [imagehash](https://github.com/JohannesBuchner/imagehash) 4.3.2. With
`hashes`, one call computes several hashes. It decodes the input and
converts it to grayscale once. The input is a raw image or an encoded file.
See [Migrate from imagehash](/guide/python/migrate-from-imagehash).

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
| `decode`          | `decode`             | `null`   | The [decode options](/api/image/codecs#decode-options) for an input that is an encoded file. Not in `HashSpec`.                                                                                                              |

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
  pixels. See [Conversion to `rgba8`](/api/image/codecs#conversion-to-rgba8).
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
