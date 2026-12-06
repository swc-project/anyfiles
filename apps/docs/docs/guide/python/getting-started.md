# Getting started with Python

## Requirements

Python 3.10 or later. The packages also support the free-threaded builds of
Python 3.14 and 3.15 (3.14t and 3.15t). They do not enable the GIL, and you can
call their functions from many threads at the same time.

## Install a package

Install the package of each format family that you use. The examples on this
page use the image family.

```sh
pip install anyformat-image
```

## Detect the format of a file

Give the bytes of a file to `detect`. The function needs only the first bytes of
the file. 64 bytes are enough for most image files.

```python
from pathlib import Path

import anyformat_image

anyformat_image.detect(Path("photo.avif").read_bytes())
# => DetectedFormat(format='avif', mime_type='image/avif')
```

When the format is not recognized, `detect` returns `None`.

## List the supported formats

`supported_formats` returns the identifier of each format that `detect` can
return.

```python
import anyformat_image

anyformat_image.supported_formats()
# => ['png', 'jpeg', 'gif', 'webp', 'avif', 'heic', 'jxl', 'tiff', 'bmp', 'ico', 'qoi']
```

## Compare two images

`compare_images` decodes two PNG files, compares them with the algorithm of
pixelmatch, and encodes the diff image.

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

## Next steps

- Read the [API reference](../../api/) of each format family.
- If you use pixelmatch-py, read
  [Migrate from pixelmatch-py](./migrate-from-pixelmatch-py).
- If you calculate SSIM with scikit-image, read
  [Migrate SSIM from scikit-image](./migrate-from-scikit-image).
- If you compute perceptual hashes with imagehash, read
  [Migrate from imagehash](./migrate-from-imagehash).
- If you merge, split, or rotate PDF pages with pypdf or PyMuPDF, read
  [Migrate from pypdf](./migrate-from-pypdf) or
  [Migrate from PyMuPDF](./migrate-from-pymupdf).
- Read [Development](../development) to build anyformat from source.
