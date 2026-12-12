# anyfiles-video

Video metadata and format detection for Python, written in Rust. `anyfiles-video`
identifies 9 video formats from the leading bytes of a file: MP4, MOV, 3GP,
WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS.

Read movie and track headers from MP4, MOV, and 3GP files without decoding
frames. The other six formats support detection only.

## Install

```sh
pip install anyfiles-video
```

## Read movie and track headers

```python
from anyfiles_video import read_video_info_file

movie = read_video_info_file("clip.mp4")
print(movie.duration, movie.fast_start)
for track in movie.tracks:
    if track.handler == "vide":
        print(track.codec, track.display_width, track.display_height)
```

Use `read_video_info` for bytes.
Duration is in seconds. Display dimensions account for rotation. Unknown
values are `None`. A header read does not validate the media data.

## Detect the format of a file

```python
import anyfiles_video

anyfiles_video.detect_file("clip.webm")
# => DetectedFormat(format='webm', mime_type='video/webm')

anyfiles_video.supported_formats()
# => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

`detect_file` reads only the leading bytes of the file. When the format is not
recognized, it returns `None`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/video)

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
other families are [`anyfiles-image`](https://pypi.org/project/anyfiles-image/),
[`anyfiles-audio`](https://pypi.org/project/anyfiles-audio/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
