# anyformat-core

File type detection for Python, written in Rust. `anyformat-core` identifies a
file from its leading bytes and returns its family, its format, its MIME type,
and its usual file extensions. Use it, for example, to check an upload before
you process it.

It identifies these formats:

| Family | Formats                                                        |
| ------ | -------------------------------------------------------------- |
| Image  | PNG, JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, QOI |
| Audio  | MP3, AAC (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, AMR    |
| Video  | MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, MPEG-PS      |
| Font   | TTF, OTF, TTC, WOFF, WOFF2, EOT                                |
| PDF    | PDF                                                            |
| Office | DOCX, XLSX, PPTX, ODT, ODS, ODP, CFB (DOC/XLS/PPT), RTF        |

The package has no Python dependencies, and it does not need libmagic.

## Install

```sh
pip install anyformat-core
```

The import name is `anyformat_core`.

## Detect the format of a file

```python
import anyformat_core

anyformat_core.detect_file("upload.bin")
# => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Accept only some families

```python
from pathlib import Path

import anyformat_core

anyformat_core.detect(Path("photo.jpg").read_bytes(), families=["audio", "video"])
# => None
```

## Detect the format of a stream

```python
import anyformat_core

with open("upload.bin", "rb") as f:
    anyformat_core.detect_stream(f)
    # => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
    # f.tell() is the same as before the call.
```

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/anyformat)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyformat packages

Each format family also has its own package. A family package processes the
files of its family, for example:

- [`anyformat-image`](https://pypi.org/project/anyformat-image/) decodes,
  encodes, compares, resizes, and hashes PNG and JPEG images.
- [`anyformat-audio`](https://pypi.org/project/anyformat-audio/) reads the
  duration, the tags, and the cover art of audio files.

The other families are [`anyformat-video`](https://pypi.org/project/anyformat-video/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/),
[`anyformat-pdf`](https://pypi.org/project/anyformat-pdf/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0.
