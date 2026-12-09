# Raw images and NumPy arrays

Pixel layouts and buffer types for raw image inputs and outputs.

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
[Conversion to `rgba8`](/api/image/codecs#conversion-to-rgba8)):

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
`hash_image`, and the [palette functions](/api/image/palettes#palettes-and-quantization). An
array with 2 or 3 dimensions is an array of pixels. A buffer with 1
dimension, for example `bytes` or `np.fromfile(path, np.uint8)`, is an
encoded file.

`numpy.asarray` converts the results:

| Object                          | `numpy.asarray(obj)`                                                   |
| ------------------------------- | ---------------------------------------------------------------------- |
| `RawImage`, `DecodedImage`      | `uint8`, shape `(height, width, 4)`                                    |
| [`IndexedImage`](/api/image/quantization#indexedimage) | `uint8`, shape `(height, width)`: the palette index of each pixel      |
| [`ImageHash`](/api/image/hashing#hashimage)       | `bool`, shape `(rows, columns)`: the same array as `hash` in imagehash |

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
