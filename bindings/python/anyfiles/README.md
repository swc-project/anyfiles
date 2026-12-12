# anyfiles

File type detection for Python, written in Rust. `anyfiles` identifies a
file from its leading bytes and returns its family, its format, its MIME type,
and its usual file extensions. Use it, for example, to check an upload before
you process it.

It identifies these formats:

| Family  | Formats                                                        |
| ------- | -------------------------------------------------------------- |
| Image   | PNG, JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, QOI |
| Audio   | MP3, AAC (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, AMR    |
| Video   | MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, MPEG-PS      |
| Font    | TTF, OTF, TTC, WOFF, WOFF2, EOT                                |
| Archive | ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, RAR             |
| PDF     | PDF                                                            |
| Office  | DOCX, XLSX, PPTX, ODT, ODS, ODP, CFB (DOC/XLS/PPT), RTF        |

The package has no Python dependencies, and it does not need libmagic.

## Install

```sh
pip install anyfiles
```

## Detect the format of a file

```python
import anyfiles

anyfiles.detect_file("upload.bin")
# => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
```

`detect_file` reads the prefix and can check the ZIP central directory.
When the format is not recognized, it returns `None`.

## Accept only some families

```python
from pathlib import Path

import anyfiles

anyfiles.detect(Path("photo.jpg").read_bytes(), families=["audio", "video"])
# => None
```

## Detect the format of a stream

```python
import anyfiles

with open("upload.bin", "rb") as f:
    anyfiles.detect_stream(f)
    # => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
    # f.tell() is the same as before the call.
```

For a blocking stream that cannot seek, request replay. Read from the
returned stream to include the bytes that detection consumed:

```python
import sys
import anyfiles

sample = anyfiles.detect_stream(sys.stdin.buffer, replay=True)
with sample.stream as stream:
    print(sample.result, sample.complete, stream.read(16))
```

Replay checks a prefix only. `complete` tells you whether detection saw EOF.
Closing the replay stream does not close the original reader. For ZIP-based
Office documents, use a seekable file when you need a directory check.

## Check what a family can do

With `anyfiles-image` installed:

```python
import anyfiles
import anyfiles_image

webp = anyfiles.format_capabilities(anyfiles_image, "webp")
# webp.read_info is True; webp.decode is False.
```

An unknown format or a format from another family returns `None`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/anyfiles)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyfiles packages

Each format family also has its own package. A family package processes the
files of its family, for example:

- [`anyfiles-image`](https://pypi.org/project/anyfiles-image/) decodes,
  encodes, compares, resizes, and hashes PNG and JPEG images.
- [`anyfiles-audio`](https://pypi.org/project/anyfiles-audio/) reads the
  duration, the tags, and the cover art of audio files.

The other families are [`anyfiles-video`](https://pypi.org/project/anyfiles-video/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
