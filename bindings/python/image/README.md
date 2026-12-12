# anyfiles-image

Fast image processing for Python, written in Rust. `anyfiles-image`:

- Reads metadata for PNG, JPEG, GIF, WebP, and QOI.
- Decodes and encodes PNG and JPEG.
- Compares two images with the same results as pixelmatch, and writes a diff
  image. It replaces pixelmatch-py.
- Calculates the structural similarity (SSIM) of two images.
- Computes perceptual hashes with the same results as imagehash 4.3.2.
- Extracts color palettes and named swatches, and reduces the colors of
  images, with the same results as colorthief, colorgram.py, extcolors, and
  Pillow `Image.quantize`. It replaces these packages for PNG and JPEG
  files.
- Resizes and crops images.
- Identifies 11 image formats from the leading bytes of a file: PNG, JPEG,
  GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, and QOI.

The package has no Python dependencies, and it does not need Pillow or NumPy.
When you use NumPy, the functions accept NumPy arrays of pixels, and
`numpy.asarray` converts the images and hashes to arrays.

## Install

```sh
pip install anyfiles-image
```

## Plan a resize without decoding pixels

```python
from anyfiles_image import read_image_info_file, resize_dimensions

info = read_image_info_file("animation.gif")
size = resize_dimensions(info.width, info.height, width=320)
print(info.frame_count, size)
```

This calculates the new canvas size. It does not resize GIF frames. Only
PNG and JPEG support pixel decoding. For rotated images, use the dimensions
after orientation.

## Compare two screenshots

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

## Calculate the SSIM

```python
from pathlib import Path

import anyfiles_image

result = anyfiles_image.ssim(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
)
assert result.ssim >= 0.98, result.ssim
```

## Find similar images

```python
from pathlib import Path

import anyfiles_image

a = anyfiles_image.hash_image(Path("a.png").read_bytes(), algorithm="phash")
b = anyfiles_image.hash_image(Path("b.png").read_bytes(), algorithm="phash")
if a - b <= 8:
    print("similar images")
```

## Use NumPy arrays

```python
import numpy as np

import anyfiles_image

# A uint8 array with the shape (height, width), (height, width, 3), or
# (height, width, 4) is an image.
rgb = np.zeros((480, 640, 3), dtype=np.uint8)
png = anyfiles_image.encode(rgb, anyfiles_image.PngEncodeOptions())

pixels = np.asarray(anyfiles_image.decode(png))  # shape (480, 640, 4)
bits = np.asarray(anyfiles_image.hash_image(pixels, algorithm="phash"))  # shape (8, 8)
```

See [NumPy arrays](https://anyfiles.swc.rs/api/image/pixels#numpy-arrays) in the
API reference.

## Performance

These values are medians from one x86_64 Linux computer (Intel Core i7-13700F,
24 threads) with Python 3.12 and 1920 × 1080 images. The migration guides
give the full results and the conditions.

| Task                                           | Other package                      | anyfiles-image |
| ---------------------------------------------- | ---------------------------------- | -------------- |
| Compare two decoded images, with a diff image  | pixelmatch-py: 1630 ms             | 0.74 ms        |
| Decode two PNG files, compare, encode the diff | pixelmatch-py and Pillow: 1638 ms  | 12.4 ms        |
| SSIM of two decoded RGBA images                | scikit-image (on the luma): 163 ms | 2.9 ms         |
| Decode a PNG file to RGBA                      | Pillow: 10.2 ms                    | 2.6 ms         |
| phash of a PNG file, with the decode           | imagehash and Pillow: 47.0 ms      | 15.2 ms        |

`compare_images` and `ssim` use all CPU cores. With one thread, the first
comparison takes 2.6 ms and the SSIM takes 16.6 ms. With a JPEG file, `phash`
takes 7.9 ms, and imagehash with Pillow takes 11.9 ms.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/image)
- [Migrate from pixelmatch-py](https://anyfiles.swc.rs/guide/python/migrate-from-pixelmatch-py)
- [Migrate from scikit-image (SSIM)](https://anyfiles.swc.rs/guide/python/migrate-from-scikit-image)
- [Migrate from imagehash](https://anyfiles.swc.rs/guide/python/migrate-from-imagehash)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyfiles packages

anyfiles processes the file formats of the web. To identify a file of any
family, use [`anyfiles`](https://pypi.org/project/anyfiles/). The
other families are [`anyfiles-audio`](https://pypi.org/project/anyfiles-audio/),
[`anyfiles-video`](https://pypi.org/project/anyfiles-video/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0. The perceptual hashes port code of imagehash. See
`THIRD_PARTY_NOTICES.md` in the package.
