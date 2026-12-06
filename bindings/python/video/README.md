# anyformat-video

Video format detection for Python, written in Rust. `anyformat-video`
identifies 9 video formats from the leading bytes of a file: MP4, MOV, 3GP,
WebM, Matroska, AVI, FLV, MPEG transport stream, and MPEG program stream.

Today the package only identifies formats. More video processing will come
later.

## Install

```sh
pip install anyformat-video
```

## Detect the format of a file

```python
import anyformat_video

anyformat_video.detect_file("clip.webm")
# => DetectedFormat(format='webm', mime_type='video/webm')

anyformat_video.supported_formats()
# => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/video)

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
other families are [`anyformat-image`](https://pypi.org/project/anyformat-image/),
[`anyformat-audio`](https://pypi.org/project/anyformat-audio/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/),
[`anyformat-pdf`](https://pypi.org/project/anyformat-pdf/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0.
