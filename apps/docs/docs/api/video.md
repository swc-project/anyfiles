# Video

Identify nine video formats or read movie and track headers from MP4, MOV,
and 3GP files.

| Language | Package               | Module                |
| -------- | --------------------- | --------------------- |
| Node.js  | `@swc/anyfiles-video` | `@swc/anyfiles-video` |
| Python   | `anyfiles-video`      | `anyfiles_video`      |

## Supported formats

| Identifier | MIME type          | Format                          |
| ---------- | ------------------ | ------------------------------- |
| `mp4`      | `video/mp4`        | MPEG-4 Part 14                  |
| `mov`      | `video/quicktime`  | QuickTime File Format           |
| `3gp`      | `video/3gpp`       | 3GPP and 3GPP2 multimedia files |
| `webm`     | `video/webm`       | WebM                            |
| `mkv`      | `video/x-matroska` | Matroska                        |
| `avi`      | `video/x-msvideo`  | Audio Video Interleave          |
| `flv`      | `video/x-flv`      | Flash Video                     |
| `ts`       | `video/mp2t`       | MPEG transport stream           |
| `mpg`      | `video/mpeg`       | MPEG program stream             |

## `readVideoInfo`

Read movie headers from **MP4, MOV, or 3GP**. The other formats above support
only detection. These functions do not decode frames or validate media data.

```js
import { readVideoInfoFile } from '@swc/anyfiles-video'

const movie = await readVideoInfoFile('clip.mp4')
const video = movie.tracks.find(track => track.handler === 'vide')
console.log(movie.duration, video?.displayWidth, video?.displayHeight)
```

```python
from anyfiles_video import read_video_info_file

movie = read_video_info_file("clip.mp4")
for track in movie.tracks:
    print(track.id, track.handler, track.codec, track.language)
```

Use `readVideoInfo` or `read_video_info` for bytes. Node.js also has
`readVideoInfoSync` and `readVideoInfoFileSync`. The async byte function
copies the input. The file functions read the detection prefix and then seek
to headers, even when the movie follows the media data. Unsupported inputs and
malformed headers raise `Error` in Node.js or `ValueError` in Python.

- `format` identifies the container. `duration` is in seconds. `bitrate` is
  the average for the entire file in bits per second. `fastStart` is true if
  the movie header comes before the first media data atom.
- `tracks` includes all handlers in file order. `codec` is the first sample
  entry code. Track duration is the media duration before timeline edits.
  `width` and `height` come from the video sample entry. `displayWidth` and
  `displayHeight` account for `rotation` (clockwise quarter turns in degrees).
- `frameRate` is a numerator and denominator. `variableFrameRate` compares
  sample durations in the time-to-sample table, not presentation timestamps.
  The reader does not combine fragments. It inspects up to 65,536 timing runs
  and rejects files that need more than 65,536 atom headers or 1,024 tracks.

Python uses snake case, for example `fast_start` and `frame_rate`. Unknown
values are `null` or `None`, including rotation for nonstandard matrices.

## `detect`

Identifies the video format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

The detector requests 581 bytes initially and can request more for a long `ftyp` box or
a long EBML header (WebM and Matroska). An MPEG
transport stream needs at least two packets: 377 bytes for 188-byte packets,
and 389 bytes for the 192-byte packets of M2TS, which start with a 4-byte
timestamp. `detect` checks the sync byte of up to four packets.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles-video'

await detect(await readFile('clip.webm'))
// => { format: 'webm', mimeType: 'video/webm' }
```

`detect` detects the format on the libuv thread pool. It copies only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, so
you can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_video

anyfiles_video.detect(Path("clip.webm").read_bytes())
# => DetectedFormat(format='webm', mime_type='video/webm')
```

## `detectFile`

Identifies the video format of the file at `path`. The function reads only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, not the whole
file. The result is the same as the result of `detect` on the bytes of the
file. Returns `null` in Node.js and `None` in Python when the format is not
recognized.

### Node.js

```ts
function detectFile(path: string | URL): Promise<DetectedFormat | null>
function detectFileSync(path: string | URL): DetectedFormat | null
```

```js
import { detectFile } from '@swc/anyfiles-video'

await detectFile('clip.webm')
// => { format: 'webm', mimeType: 'video/webm' }
```

`detectFile` reads the file and detects the format on the libuv thread pool.
`detectFileSync` blocks the event loop. A `URL` must use the `file:` scheme.

When the file cannot be read, `detectFile` rejects, and `detectFileSync`
throws, an `Error` with these properties:

- `code`: the Node.js errno name, for example `ENOENT`, `EACCES`, or `EISDIR`,
  or `ERR_IO` for an error that has no errno name.
- `path`: the path of the file.

### Python

```python
def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None
```

```python
import anyfiles_video

anyfiles_video.detect_file("clip.webm")
# => DetectedFormat(format='webm', mime_type='video/webm')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the video format of a stream, for example an upload or an HTTP
response. By default, the detector checks the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-video'

const { result, stream } = await detectStream(createReadStream('clip.webm'))
// result => { format: 'webm', mimeType: 'video/webm' }
// stream gives all of the bytes of clip.webm.
```

In prefix mode, detection stops when the requested prefix is available or
the input ends. A larger last chunk does not change the detection result.
Use the returned `stream` to replay all input bytes. Consume or cancel it
to release the lock on an input Web stream.

`complete` is true only if detection reached the end of the input. For
[complete mode](/api/#streams), pass `{ mode: 'complete', maxInputBytes }`
to buffer the entire input up to the specified byte limit.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyfiles_video

with open("clip.webm", "rb") as f:
    anyfiles_video.detect_stream(f)
    # => DetectedFormat(format='webm', mime_type='video/webm')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and seeks back to the
recorded position. When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles_video.detect_prefix_len(data):
    chunk = f.read(anyfiles_video.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_video.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The maximum is 16 MiB. The
other families have a function with the same name whose value can grow, so the
stream and file functions of all families work the same way.

`detectFile` and `detectStream` read the bytes that this function asks for.
Use it to read a prefix yourself.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: bytes | bytearray | memoryview) -> int
```

## `DetectedFormat`

A format identified by `detect`.

| Node.js    | Python      | Type     | Description                                                         |
| ---------- | ----------- | -------- | ------------------------------------------------------------------- |
| `format`   | `format`    | `string` | The stable lowercase identifier of the format, for example `"mp4"`. |
| `mimeType` | `mime_type` | `string` | The most common MIME type of the format.                            |

In Python, `DetectedFormat` is a final class with read-only properties, and the
type of each property is `str`.

## `supportedFormats`

Returns the identifier of each format that `detect` can return.

### Node.js

```ts
function supportedFormats(): string[]
```

```js
import { supportedFormats } from '@swc/anyfiles-video'

supportedFormats()
// => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyfiles_video

anyfiles_video.supported_formats()
# => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

## Licensing correction for video 0.3.0

The video metadata reader in the Git tag `video@v0.3.0` included code and
tables from FFmpeg 7.0.2 (LGPL-2.1-or-later). The tagged source listed the
project's Apache-2.0 license and omitted the FFmpeg notice. The reader provided
the `readVideoInfo*` functions in Node.js and the `read_video_info*` functions
in Python. The project removed the reader from `main` in
[PR #279](https://github.com/swc-project/anyfiles/pull/279).

If you have a copy of 0.3.0 and use it only for format detection, pin version
0.2.4 in your project.

- For Node.js, run `npm install --save-exact @swc/anyfiles-video@0.2.4`.
- For Python, specify `anyfiles-video==0.2.4` in your requirements file.

Version 0.2.4 has no metadata reader. On December 9, 2026, npm and PyPI both
listed 0.2.4 as the latest version and returned HTTP 404 for version 0.3.0.
The [0.3.0 Git tag](https://github.com/swc-project/anyfiles/tree/video%40v0.3.0)
remained available on that date.
