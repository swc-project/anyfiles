# anyformat-image

Fast image processing for Python, written in Rust. `anyformat-image`:

- Decodes and encodes PNG and JPEG.
- Compares two images with the same results as pixelmatch, and writes a diff
  image. It replaces pixelmatch-py.
- Calculates the structural similarity (SSIM) of two images.
- Computes perceptual hashes with the same results as imagehash 4.3.2.
- Resizes and crops images.
- Identifies 11 image formats from the leading bytes of a file: PNG, JPEG,
  GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, and QOI.

The package has no Python dependencies, and it does not need Pillow or NumPy.

## Install

```sh
pip install anyformat-image
```

## Compare two screenshots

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

## Calculate the SSIM

```python
from pathlib import Path

import anyformat_image

result = anyformat_image.ssim(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
)
assert result.ssim >= 0.98, result.ssim
```

## Find similar images

```python
from pathlib import Path

import anyformat_image

a = anyformat_image.hash_image(Path("a.png").read_bytes(), algorithm="phash")
b = anyformat_image.hash_image(Path("b.png").read_bytes(), algorithm="phash")
if a - b <= 8:
    print("similar images")
```

## Performance

These values are medians from one x86_64 Linux computer (Intel Core i7-13700F,
24 threads) with Python 3.12 and 1920 × 1080 images. The migration guides
give the full results and the conditions.

| Task                                           | Other package                          | anyformat-image |
| ---------------------------------------------- | -------------------------------------- | --------------- |
| Compare two decoded images, with a diff image  | pixelmatch-py: 1610 ms                 | 1.0 to 2.3 ms   |
| Decode two PNG files, compare, encode the diff | pixelmatch-py and Pillow: 1690 ms      | 25 to 35 ms     |
| SSIM of two decoded RGBA images                | scikit-image (on the luma): 132 ms     | 7.7 ms          |
| Decode a PNG file to RGBA                      | Pillow: 18 ms                          | 6 ms            |
| phash of a PNG file, with the decode           | imagehash and Pillow: 47.3 ms          | 31.2 ms         |

`compare_images` and `ssim` use all CPU cores. With one thread, the first
comparison takes 3.2 ms and the SSIM takes 67 ms. With a JPEG file, `phash` is
slower than imagehash with Pillow: 17.6 ms against 9.5 ms.

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/image)
- [Migrate from pixelmatch-py](https://anyformat.swc.rs/guide/python/migrate-from-pixelmatch-py)
- [Migrate from scikit-image (SSIM)](https://anyformat.swc.rs/guide/python/migrate-from-scikit-image)
- [Migrate from imagehash](https://anyformat.swc.rs/guide/python/migrate-from-imagehash)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyformat packages

anyformat processes the file formats of the web. To identify a file of any
family, use [`anyformat-core`](https://pypi.org/project/anyformat-core/). The
other families are [`anyformat-audio`](https://pypi.org/project/anyformat-audio/),
[`anyformat-video`](https://pypi.org/project/anyformat-video/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/),
[`anyformat-pdf`](https://pypi.org/project/anyformat-pdf/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0. The perceptual hashes port code of imagehash. See
`THIRD_PARTY_NOTICES.md` in the package.
