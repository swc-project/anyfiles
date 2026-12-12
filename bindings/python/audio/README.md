# anyfiles-audio

Fast audio metadata for Python, written in Rust. `anyfiles-audio` reads the
codec, the duration, the sample rate, the channels, the bitrate, the tags, and
the pictures (cover art) of MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, Opus, and
Ogg FLAC files. It also reads properties of ADTS AAC, single-channel AMR,
and Standard MIDI Files. It does not decode audio samples.

- It replaces pure-Python tag readers such as tinytag and mutagen for reading.
- It releases the GIL, so Python threads read files in parallel.
- It identifies 10 audio formats from the leading bytes of a file: MP3, AAC
  (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, and AMR.

The package has no Python dependencies.

## Install

```sh
pip install anyfiles-audio
```

## Read the info of an audio file

```python
import anyfiles_audio

info = anyfiles_audio.read_audio_info_file("song.mp3")
info.duration  # => 215.04
info.common.title  # => 'Song'
info.tags["artist"]  # => ['Artist A', 'Artist B']
```

## Load one picture

The default read returns picture descriptions. To load just the first
picture, use its zero-based index on the same, unchanged file:

```python
from anyfiles_audio import read_audio_info_file

info = read_audio_info_file("song.flac", picture_index=0, tags=False)
cover = info.pictures[0].data if info.pictures else None
```

An out-of-range index returns no picture data. For ADTS and AMR, the default
duration can be an estimate. Set `duration="exact"` to scan all frames.

## Read many files in parallel

```python
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anyfiles_audio

paths = list(Path("music").rglob("*.flac"))
with ThreadPoolExecutor() as pool:
    infos = list(pool.map(anyfiles_audio.read_audio_info_file, paths))
```

## Performance

Mean time to read the info of one audio file. The values come from one x86_64
Linux computer (Intel Core i7-13700F, 24 threads) with Python 3.12, tinytag
2.3.2, and mutagen 1.48.1. These measurements used 22 music-metadata test
samples from 1 KB to 600 KB. Current benchmark runs use generated tones and
cover art. The [migration guide from tinytag](https://anyfiles.swc.rs/guide/python/migrate-from-tinytag#performance)
gives the full conditions.

| Task                              | tinytag  | mutagen  | anyfiles-audio |
| --------------------------------- | -------- | -------- | -------------- |
| One thread, without pictures      | 74.9 µs  |          | 12.2 µs        |
| One thread, with the picture data | 93.6 µs  | 290.3 µs | 31.7 µs        |
| 4 threads, without pictures       | 105.3 µs |          | 9.7 µs         |
| 4 threads, with the picture data  | 134.9 µs | 403.3 µs | 19.0 µs        |

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/audio)
- [Migrate from tinytag](https://anyfiles.swc.rs/guide/python/migrate-from-tinytag)
- [Migrate from mutagen](https://anyfiles.swc.rs/guide/python/migrate-from-mutagen)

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
[`anyfiles-video`](https://pypi.org/project/anyfiles-video/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/),
[`anyfiles-pdf`](https://pypi.org/project/anyfiles-pdf/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
