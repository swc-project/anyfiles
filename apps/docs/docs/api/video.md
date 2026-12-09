# Video

The video family identifies video formats from the leading bytes of a file.
It also reads the container metadata and the stream metadata of MP4, MOV,
3GP, WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS files, without decoding
the media data. See [`readVideoInfo`](/api/video/reading#readvideoinfo).

- The values follow ffprobe of FFmpeg 7.0.2: the codec names, the profiles,
  the frame rates, the color names, the tags, and the stream order are the
  values that ffprobe prints. The variable-frame-rate flag follows
  MediaInfo.
- The functions read a file path, bytes, a forward-only stream, or a
  random-access source, for example an object in S3. They need no FFmpeg or
  MediaInfo installation.
- For this task, they replace fluent-ffmpeg (`ffprobe`), mp4box,
  @remotion/media-parser, and mediainfo.js in Node.js, and ffmpeg-python
  (`ffmpeg.probe`), PyAV, and pymediainfo in Python. See the
  [migration guides](#migration-guides).

| Language | Package               | Module                |
| -------- | --------------------- | --------------------- |
| Node.js  | `@swc/anyfiles-video` | `@swc/anyfiles-video` |
| Python   | `anyfiles-video`      | `anyfiles_video`      |

## Reference pages

- [Read video metadata](/api/video/reading)
- [Video metadata and streams](/api/video/metadata)
- [Video reader behavior](/api/video/behavior)

## Supported formats

| Identifier | MIME type          | Format                          | FFmpeg long name                    | Read info |
| ---------- | ------------------ | ------------------------------- | ----------------------------------- | --------- |
| `mp4`      | `video/mp4`        | MPEG-4 Part 14                  | `QuickTime / MOV`                   | Yes       |
| `mov`      | `video/quicktime`  | QuickTime File Format           | `QuickTime / MOV`                   | Yes       |
| `3gp`      | `video/3gpp`       | 3GPP and 3GPP2 multimedia files | `QuickTime / MOV`                   | Yes       |
| `webm`     | `video/webm`       | WebM                            | `Matroska / WebM`                   | Yes       |
| `mkv`      | `video/x-matroska` | Matroska                        | `Matroska / WebM`                   | Yes       |
| `avi`      | `video/x-msvideo`  | Audio Video Interleave          | `AVI (Audio Video Interleaved)`     | Yes       |
| `flv`      | `video/x-flv`      | Flash Video                     | `FLV (Flash Video)`                 | Yes       |
| `ts`       | `video/mp2t`       | MPEG transport stream           | `MPEG-TS (MPEG-2 Transport Stream)` | Yes       |
| `mpg`      | `video/mpeg`       | MPEG program stream             | `MPEG-PS (MPEG-2 Program Stream)`   | Yes       |

The read functions accept more MP4 files than `detect`. See
[Containers](/api/video/behavior#containers).

## `detect`

Identifies the video format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

The first 581 bytes of a file are enough for every video format. An MPEG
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
def detect(data: bytes) -> DetectedFormat | None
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
response. The function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-video'

const { result, stream } = await detectStream(createReadStream('clip.webm'))
// result => { format: 'webm', mimeType: 'video/webm' }
// stream gives all of the bytes of clip.webm.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`. When the returned
stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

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
result for `data`, the bytes read so far. The value is always 581 bytes. The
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
def detect_prefix_len(data: bytes) -> int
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

## `formatSupport`

Tells which operations are available for each format that `detect`
identifies. Node.js has the constant `formatSupport`, and Python has the
constant `FORMAT_SUPPORT`.

| Node.js    | Python      | Type          | Description                                              |
| ---------- | ----------- | ------------- | -------------------------------------------------------- |
| `format`   | `format`    | `VideoFormat` | The format identifier.                                   |
| `mimeType` | `mime_type` | `string`      | The MIME type of the format.                             |
| `longName` | `long_name` | `string`      | The FFmpeg long name, for example `'QuickTime / MOV'`.   |
| `readInfo` | `read_info` | `boolean`     | `readVideoInfo` can read files of the format.            |

```js
import { formatSupport } from '@swc/anyfiles-video'

formatSupport.filter((entry) => entry.readInfo).map((entry) => entry.format)
// => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

```python
import anyfiles_video

[entry.format for entry in anyfiles_video.FORMAT_SUPPORT if entry.read_info]
# => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js:
  [Migrate from fluent-ffmpeg](../guide/node/migrate-from-fluent-ffmpeg),
  [Migrate from @remotion/media-parser](../guide/node/migrate-from-remotion-media-parser),
  [Migrate from mp4box](../guide/node/migrate-from-mp4box), and
  [Migrate from mediainfo.js](../guide/node/migrate-from-mediainfo-js).
- Python:
  [Migrate from ffmpeg-python](../guide/python/migrate-from-ffmpeg-python),
  [Migrate from PyAV](../guide/python/migrate-from-pyav), and
  [Migrate from pymediainfo](../guide/python/migrate-from-pymediainfo).
