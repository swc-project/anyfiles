# anyfiles-video

Fast video metadata for Python, written in Rust. `anyfiles-video` reads the
container metadata and the stream metadata of MP4, MOV, 3GP, WebM, Matroska,
AVI, FLV, MPEG-TS, and MPEG-PS files without decoding media data: the
duration, the bitrate, the codecs with their FFmpeg names, profiles, levels,
and RFC 6381 codec strings, the dimensions, the rotation, the frame rates, the
color and HDR metadata, the audio sample rate and channels, the languages,
the tags, and the chapters. The values follow ffprobe.

- It replaces calls of `ffprobe` (ffmpeg-python, PyAV) and pymediainfo for
  reading metadata. It needs no FFmpeg or MediaInfo installation.
- It reads bytes, a file path, a binary file object (seekable or
  forward-only), or a random-access source such as an object in S3.
- It releases the GIL, so Python threads read files in parallel.
- It identifies 9 video formats from the leading bytes of a file.

The package has no Python dependencies.

## Install

```sh
pip install anyfiles-video
```

## Read the info of a video file

```python
import json

import anyfiles_video

info = anyfiles_video.read_video_info_file("clip.mp4", timeout=30)
info.duration  # => 12.345
v = info.video
(v.codec, v.width, v.height, v.frame_rate_rational)  # => ('h264', 1920, 1080, Fraction(30000, 1001))
info.audio.channel_layout  # => 'stereo'
json.dumps(info.to_dict())
```

The result classes are frozen. They support `==`, `copy`, and `pickle`, and
`to_dict()` gives the same shape as the JSON of the Node.js package, with
snake_case keys. A file that the package cannot read raises
`UnsupportedFormatError`; its `detected` attribute tells what the file is,
for example a PNG or an MP3 file.

## Read a file in S3

```python
import anyfiles_video

info = anyfiles_video.read_video_info_source(
    lambda offset, length: s3.get_object(
        Bucket=bucket, Key=key, Range=f"bytes={offset}-{offset + length - 1}"
    )["Body"].read(),
    size=s3.head_object(Bucket=bucket, Key=key)["ContentLength"],
    block_size=1 << 20,
)
```

The function asks for aligned blocks of at least `block_size` bytes and
keeps recent blocks, so it makes only a few requests.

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
- [Migrate from ffmpeg-python](https://anyfiles.swc.rs/guide/python/migrate-from-ffmpeg-python)
- [Migrate from PyAV](https://anyfiles.swc.rs/guide/python/migrate-from-pyav)
- [Migrate from pymediainfo](https://anyfiles.swc.rs/guide/python/migrate-from-pymediainfo)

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
