# anyformat-audio

Fast audio metadata for Python, written in Rust. `anyformat-audio` reads the
codec, the duration, the sample rate, the channels, the bitrate, the tags, and
the pictures (cover art) of MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, Opus, and
Ogg FLAC files. It does not decode the audio.

- It replaces pure-Python tag readers such as tinytag and mutagen for reading.
- It releases the GIL, so Python threads read files in parallel.
- It identifies 10 audio formats from the leading bytes of a file: MP3, AAC
  (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, and AMR.

The package has no Python dependencies.

## Install

```sh
pip install anyformat-audio
```

## Read the info of an audio file

```python
import anyformat_audio

info = anyformat_audio.read_audio_info_file("song.mp3")
info.duration  # => 215.04
info.common.title  # => 'Song'
info.tags["artist"]  # => ['Artist A', 'Artist B']
```

## Read many files in parallel

```python
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anyformat_audio

paths = list(Path("music").rglob("*.flac"))
with ThreadPoolExecutor() as pool:
    infos = list(pool.map(anyformat_audio.read_audio_info_file, paths))
```

## Performance

Mean time to read the info of one audio file. The values come from one x86_64
Linux computer (Intel Core i7-13700F, 24 threads) with Python 3.12, tinytag
2.3.2, and mutagen 1.48.1. The inputs were 22 sample files from 1 KB to
600 KB. The [migration guide from tinytag](https://anyformat.swc.rs/guide/python/migrate-from-tinytag#performance)
gives the full conditions.

| Task                                   | tinytag  | mutagen  | anyformat-audio |
| -------------------------------------- | -------- | -------- | --------------- |
| One thread, without pictures           | 79.5 µs  |          | 18.3 µs         |
| One thread, with the picture data      | 101.6 µs | 307.6 µs | 39.0 µs         |
| 4 threads, without pictures            | 125.8 µs |          | 16.0 µs         |
| 4 threads, with the picture data       | 150.7 µs | 418.6 µs | 24.1 µs         |

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/audio)
- [Migrate from tinytag](https://anyformat.swc.rs/guide/python/migrate-from-tinytag)
- [Migrate from mutagen](https://anyformat.swc.rs/guide/python/migrate-from-mutagen)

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
[`anyformat-video`](https://pypi.org/project/anyformat-video/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/),
[`anyformat-pdf`](https://pypi.org/project/anyformat-pdf/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0.
