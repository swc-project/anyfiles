# Video

The video family identifies video formats from the leading bytes of a file.
It also reads the container metadata and the stream metadata of MP4, MOV,
3GP, WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS files, without decoding
the media data. See [`readVideoInfo`](#readvideoinfo).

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
[Containers](#containers).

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

## `readVideoInfo`

Reads the container metadata and the stream metadata of the video file in
`data`: the format, the duration, the bitrate, the tags, the chapters, and
each stream with its codec, profile, level, codec string, frame rates,
dimensions, rotation, color, HDR metadata, sample rate, channels, and
language. The function does not decode the media data. It reads the headers
and, by default, the first packets of each stream. See
[Behavior](#behavior).

The four read functions give the same result for the same file, except for
the fragments of a fragmented MP4 file. See [Fragmented MP4](#fragmented-mp4).

### Node.js

```ts
function readVideoInfo(
  data: Uint8Array,
  options?: ReadVideoInfoOptions | null,
): Promise<VideoInfo>
function readVideoInfoSync(
  data: Uint8Array,
  options?: Omit<ReadVideoInfoOptions, 'signal'> | null,
): VideoInfo

interface ReadVideoInfoOptions {
  formats?: readonly VideoFormat[] | null
  tags?: boolean | null
  chapters?: boolean | null
  attachmentData?: boolean | null
  firstPackets?: boolean | null
  probeSize?: number | null
  scan?: boolean | null
  maxHeaderBytes?: number | null
  signal?: AbortSignal | null
}
```

```js
import { readFile } from 'node:fs/promises'
import { readVideoInfo } from '@swc/anyfiles-video'

const info = await readVideoInfo(await readFile('clip.mp4'))
info.duration // => 1
info.codecs // => 'avc1.64000b,mp4a.40.2'
info.video.codec // => 'h264'
info.video.frameRate // => 25
info.audio.channelLayout // => 'stereo'
```

`readVideoInfo` reads the file on the libuv thread pool. It copies `data`,
so you can change `data` after the call. `readVideoInfoSync` blocks the event
loop.

The result is a plain object. `JSON.stringify` writes it. `info.video` and
`info.audio` are the same objects as items of `info.streams`, so the JSON
has each of these streams twice. With `attachmentData: true`, each
`attachment.data` `Buffer` becomes `{"type":"Buffer","data":[...]}`.

### Python

```python
def read_video_info(
    data: Buffer,
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo
```

```python
from pathlib import Path

import anyfiles_video

info = anyfiles_video.read_video_info(Path("clip.mp4").read_bytes())
info.duration  # => 1.0
info.codecs  # => 'avc1.64000b,mp4a.40.2'
info.video.codec  # => 'h264'
info.video.frame_rate_rational  # => Fraction(25, 1)
info.audio.channel_layout  # => 'stereo'
```

`data` can be any object that supports the buffer protocol. The function
copies `data` when it is not `bytes`. It releases the GIL while it reads the
file, so threads can read files in parallel.

The result classes are frozen: each attribute is read-only. They support
`==`, `repr()`, `copy`, and `pickle`. `to_dict()` gives the same shape as the
Node.js JSON, with snake_case keys: a `Fraction` becomes
`{"numerator": n, "denominator": d}`, a `datetime` becomes the same ISO 8601
string as in Node.js, and each stream has `kind`. With
`attachment_data=True`, the `data` values stay `bytes`, so `json.dumps` needs
a `default=` function.

### Options

| Node.js          | Python             | Default     | Description |
| ---------------- | ------------------ | ----------- | ----------- |
| `formats`        | `formats`          | All formats | Accept only these formats. A file of another format fails with an unsupported-format error. |
| `tags`           | `tags`             | `true`      | Read the tags of the container, the streams, and the chapters. When false, every `tags` map is empty. |
| `chapters`       | `chapters`         | `true`      | Read the chapters. |
| `attachmentData` | `attachment_data`  | `false`     | Read the data of attachments and attached pictures into `attachment.data`. When false, `attachment` has the name, the MIME type, and the size, but `data` is `null`. |
| `firstPackets`   | `first_packets`    | `true`      | Read the first packets of each stream for the values that only the bitstream has. See [First packets](#first-packets). |
| `probeSize`      | `probe_size`       | `5000000`   | The most input bytes that the first-packet step reads, in total for all streams, as ffprobe `-probesize`. The constant `DEFAULT_PROBE_SIZE` has the default value. |
| `scan`           | `scan`             | `false`     | Read the packet headers of the whole file, to measure the values that the container does not store: the duration, the frame counts, the stream sizes and bitrates, and a missing average frame rate. For a fragmented MP4 file, read every fragment. |
| `maxHeaderBytes` | `max_header_bytes` | `268435456` | The maximum size in bytes of a header that the function reads into memory (256 MiB), for example the `moov` box. A larger header is a limit error. The constant `DEFAULT_MAX_HEADER_BYTES` has the default value. |
| `signal`         | —                  | —           | Node.js asynchronous functions only. An `AbortSignal` that stops the read. See [Cancellation and timeouts](#cancellation-and-timeouts). |
| —                | `timeout`          | `None`      | Python only. The maximum time of the call in seconds. See [Cancellation and timeouts](#cancellation-and-timeouts). |

`null` in Node.js and `None` in Python select the default value of an option.

`scan` reads the whole file, so its time grows with the size of the file.
For a non-fragmented MP4 file, `scan` reads only the `moov` box: the sample
tables give the values.

### Errors

| Node.js `code`           | Python exception         | Cause |
| ------------------------ | ------------------------ | ----- |
| `ERR_UNSUPPORTED_FORMAT` | `UnsupportedFormatError` | The format is unknown, the function cannot read it, or it is not in `formats`. |
| `ERR_VIDEO_DECODE`       | `VideoDecodeError`       | A container header is not valid. An MP4 file without a `moov` box fails with the message `moov box not found`, also when the upload is cut before a `moov` box at the end. |
| `ERR_VIDEO_LIMIT`        | `VideoLimitError`        | A header is larger than `maxHeaderBytes`, or a file has more than 1024 streams, chapters, or tags in one block. |
| `ERR_INVALID_ARG_VALUE`  | `ValueError`             | An option has a value that is not valid, or the path is a network URL. |
| `ERR_INVALID_ARG_TYPE`   | `TypeError`              | An argument or an option has a wrong type. |

In Node.js, the error also has a `format` property when the format is known.
In Python, `UnsupportedFormatError`, `VideoDecodeError`, and
`VideoLimitError` are subclasses of `VideoError`, which is a subclass of
`ValueError`. They have a `format` attribute that is the format or `None`.

A file that ends inside the media data, for example a cut upload, is not an
error. The result has `truncated: true`.

For `ERR_UNSUPPORTED_FORMAT`, the `detected` property (Python:
`UnsupportedFormatError.detected`) tells what the file is when
[`detect` of `anyfiles`](./anyfiles) knows it, for example an MP3 file or a
PNG image. It is `null` (`None`) when the file is unknown. Use it to send the
file to the package of its family:

```js
import { readVideoInfoFile } from '@swc/anyfiles-video'

try {
  await readVideoInfoFile('song.mp3')
} catch (error) {
  if (error.code !== 'ERR_UNSUPPORTED_FORMAT') throw error
  error.detected // => { family: 'audio', format: 'mp3', mimeType: 'audio/mpeg' }
}
```

```python
import anyfiles_video

try:
    anyfiles_video.read_video_info_file("song.mp3")
except anyfiles_video.UnsupportedFormatError as error:
    error.detected  # => DetectedFile(family='audio', format='mp3', mime_type='audio/mpeg')
```

An error that `source.read`, the stream, or the Python file object or
callable raises passes through unchanged.

## `readVideoInfoFile`

Reads the info of the video file at `path`. The result is the same as the
result of [`readVideoInfo`](#readvideoinfo) on the bytes of the file, but the
function reads only the byte ranges that it needs: the headers, the first
packets, and for some formats the end of the file. The size of the media
data does not change the time of the call, unless `scan` is true.

### Node.js

```ts
function readVideoInfoFile(
  path: string | URL,
  options?: ReadVideoInfoOptions | null,
): Promise<VideoInfo>
function readVideoInfoFileSync(
  path: string | URL,
  options?: Omit<ReadVideoInfoOptions, 'signal'> | null,
): VideoInfo
```

```js
import { readVideoInfoFile } from '@swc/anyfiles-video'

const info = await readVideoInfoFile('clip.mov')
info.video.rotation // => 90
info.video.displayWidth // => 120
info.video.displayHeight // => 160
```

`readVideoInfoFile` reads the file on the libuv thread pool.
`readVideoInfoFileSync` blocks the event loop. `path` is a string or a
`file:` `URL`. Another `URL`, and a string that starts with `http://` or
`https://`, fail with `ERR_INVALID_ARG_VALUE`. To read a file over HTTP,
use [`readVideoInfoSource`](#readvideoinfosource).

A format error is the same error as the error of `readVideoInfo`. When the
file cannot be read, the function rejects (`readVideoInfoFileSync` throws)
with an `Error` whose `code` is the Node.js errno name, for example `ENOENT`,
`EACCES`, or `EISDIR`, or `ERR_IO` for an error that has no errno name. The
`path` property of the error is the path.

### Python

```python
def read_video_info_file(
    path: str | bytes | os.PathLike[str] | os.PathLike[bytes],
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo
```

```python
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anyfiles_video

paths = list(Path("videos").rglob("*.mp4"))
with ThreadPoolExecutor() as pool:
    infos = list(pool.map(anyfiles_video.read_video_info_file, paths))
```

The function releases the GIL while it reads the file. A format error raises
the same exception as `read_video_info`. When the file cannot be read, the
function raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `readVideoInfoStream`

Reads the info from a stream, for example an upload or an HTTP response
body. The function reads forward and does not keep the media data in memory.

### Node.js

```ts
function readVideoInfoStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: ReadVideoInfoOptions | null,
): Promise<VideoInfo>
```

```js
import { createReadStream } from 'node:fs'
import { readVideoInfoStream } from '@swc/anyfiles-video'

const info = await readVideoInfoStream(createReadStream('clip.webm'))
info.format // => 'webm'
```

The input can be a web `ReadableStream`, for example `(await fetch(url)).body`,
or an async iterable, for example a Node.js `Readable`. Each chunk must be a
`Uint8Array`, for example a `Buffer`.

When the function has the info, it cancels a `ReadableStream`, or it calls
`return()` on the iterator, so the rest of the stream is not read.
`return()` destroys a Node.js `Readable`. To also keep the bytes, pass one
branch of `Readable.toWeb(req).tee()` (or of `stream.tee()` for a web
stream), or pipe the `Readable` into two `PassThrough` streams.

### Python

```python
def read_video_info_stream(
    f: ReadableBinary,
    *,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo
```

```python
import anyfiles_video

with open("clip.webm", "rb") as f:
    info = anyfiles_video.read_video_info_stream(f)
    info.format  # => 'webm'
    # f.tell() is the same as before the call.
```

`f` is a binary file object. The function reads from the current position
of `f`.

- When `f` has `seek` and `tell`, and `f.seekable()` is not false, the
  function seeks to the byte ranges that it needs, as
  `read_video_info_file` does. At the end, also after an error, it seeks
  back to the start position.
- Otherwise, it reads forward, as the Node.js function does. It does not
  close `f`.

A text file, for example a file opened with `"r"`, raises `TypeError`. The
function releases the GIL while it parses, and takes the GIL for each call
of `f.read`.

### Reads that need the end of the file

Some values are at the end of the file: the duration of an MPEG-TS or
MPEG-PS file, the `moov` box of an MP4 file that is not fast-start, and the
last Cluster of a Matroska file without a duration. For these files, a
forward-only stream is read to its end. The memory use stays small, because
the function skips the media data. An MP4 file whose `moov` box comes after
the `mdat` box cannot use the first-packet step from a forward-only stream,
because the sample offsets are not known while `mdat` passes, so the fields
of that step can stay `null`.

## `readVideoInfoSource`

Reads the info from a random-access source, for example an object in S3 or
a file on an HTTP server that accepts range requests. In Node.js, the source
can also be a `Blob`, for example a `File` from `request.formData()` or
`fs.openAsBlob`.

### Node.js

```ts
function readVideoInfoSource(
  source: VideoSource | Blob,
  options?: ReadVideoInfoOptions | null,
): Promise<VideoInfo>

interface VideoSource {
  size?: number | null
  blockSize?: number | null
  read(offset: number, length: number): Promise<Uint8Array> | Uint8Array
}
```

| Property    | Default  | Description |
| ----------- | -------- | ----------- |
| `size`      | `null`   | The size of the source in bytes, when it is known. Without it, the reads that need the end of the file read forward to the end. |
| `blockSize` | `262144` | The smallest read in bytes (256 KiB). A larger value gives fewer, larger reads. |
| `read`      | —        | Returns `length` bytes at `offset`, or a promise of them. It can return more bytes. It returns fewer bytes only at the end of the source. |

```js
import { openAsBlob } from 'node:fs'
import { readVideoInfoSource } from '@swc/anyfiles-video'

const blobInfo = await readVideoInfoSource(await openAsBlob('clip.mp4'))

// An object in S3 or on an HTTP server. Get the size first, so that the
// function can read the end of the file. Use a GET request with a Range
// header, not HEAD: a presigned URL is signed for one method.
const first = await fetch(url, { headers: { Range: 'bytes=0-0' }, signal })
await first.body?.cancel() // A server that ignores Range would otherwise keep sending.
if (first.status !== 206) throw new Error(`range request failed: ${first.status}`)
const total = Number(first.headers.get('content-range')?.split('/')[1]) // '*' gives NaN.
const size = Number.isSafeInteger(total) ? total : null
const info = await readVideoInfoSource(
  {
    size,
    blockSize: 1 << 20,
    read: async (offset, length) => {
      const end = size === null ? offset + length - 1 : Math.min(offset + length, size) - 1
      const res = await fetch(url, { headers: { Range: `bytes=${offset}-${end}` }, signal })
      // Past the end of a file of unknown size.
      if (size === null && res.status === 416) return new Uint8Array(0)
      if (res.status !== 206) throw new Error(`range request failed: ${res.status}`)
      return new Uint8Array(await res.arrayBuffer())
    },
  },
  { signal },
)
```

### Python

```python
def read_video_info_source(
    read: Callable[[int, int], Buffer],
    *,
    size: int | None = None,
    block_size: int | None = 262144,
    formats: Sequence[VideoFormat] | None = None,
    tags: bool | None = True,
    chapters: bool | None = True,
    attachment_data: bool | None = False,
    first_packets: bool | None = True,
    probe_size: int | None = 5000000,
    scan: bool | None = False,
    max_header_bytes: int | None = 268435456,
    timeout: float | None = None,
) -> VideoInfo
```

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

`read(offset, length)` returns the bytes at `offset` as any object that
supports the buffer protocol, for example `bytes`, `bytearray`, or
`memoryview`. It can return more than `length` bytes. It returns fewer bytes
only at the end of the source. `size` and `block_size` have the meaning of
the Node.js properties. The function calls `read` from the calling thread,
with the GIL held, and releases the GIL while it parses. For a local file
object, use [`read_video_info_stream`](#readvideoinfostream).

### Reads of a source

The function asks for aligned blocks of at least `blockSize` bytes and keeps
the 16 most recent blocks, so the small reads of box and element headers do
not become one request each. With the default options, these are typical
numbers of `read` calls:

| File                                 | Calls of `read` |
| ------------------------------------ | --------------- |
| MP4, fast start                      | 2 to 4          |
| MP4, `moov` box at the end           | 3 to 6          |
| Fragmented MP4 (the first fragment)  | 3 to 5          |
| MPEG-TS                              | 2 or 3, plus the analysis window of the first packets (about 20 frames) |
| Matroska with `Cues`                 | 4 to 8, plus about 129 video frames for the variable-frame-rate test |

A larger `blockSize` gives fewer requests. `firstPackets: false` skips the
reads of the first packets, but some fields are then `null`. See
[First packets](#first-packets).

A source reads only the first fragment of a fragmented MP4 file. See
[Fragmented MP4](#fragmented-mp4). A `Blob` is local, so it reads every
fragment, as a file does.

## Cancellation and timeouts

In Node.js, the `signal` option of the asynchronous functions stops a read.
When the signal aborts, the function rejects with `signal.reason`, for
example a `TimeoutError` `DOMException` for `AbortSignal.timeout(ms)`:

```js
import { readVideoInfoFile } from '@swc/anyfiles-video'

const info = await readVideoInfoFile('clip.mkv', {
  scan: true,
  signal: AbortSignal.timeout(10_000),
})
```

In Python, the `timeout` keyword argument of the four read functions is the
maximum time of the call in seconds. When the time is over, the function
raises `TimeoutError`. `TimeoutError` is a subclass of `OSError`, so put
`except TimeoutError` before `except OSError`:

```python
import anyfiles_video

try:
    info = anyfiles_video.read_video_info_file("clip.mkv", scan=True, timeout=10)
except TimeoutError:
    info = None
```

The native code checks the signal and the deadline between reads and after
each 64 KiB of parsed input, so they also stop a long `scan` of bytes in
memory. A system read that blocks, for example on a network file system that
does not respond, is not interrupted. In Python, to return at the deadline
in that case, run the call in a worker thread and use
`future.result(timeout)`.

### Threads

- Node.js: `readVideoInfo` and `readVideoInfoFile` parse on the libuv thread
  pool. `readVideoInfoStream` and `readVideoInfoSource` parse on a new
  thread for each call, not on the thread pool, because their reads run in
  JavaScript, and a read can itself need the thread pool, for example a
  `Blob` read. The reads run on the main thread.
- Python: the functions release the GIL while they parse.
  `read_video_info_stream` and `read_video_info_source` take the GIL for each
  call of the file object or the callable.

## `VideoInfo`

The info of a video file.

| Node.js            | Python              | Type                         | Description |
| ------------------ | ------------------- | ---------------------------- | ----------- |
| `format`           | `format`            | `VideoFormat`                | The format of the file. An M4A file and other audio-only ISO BMFF files are `'mp4'`. |
| `formatLongName`   | `format_long_name`  | `string`                     | The FFmpeg long name of the format, for example `'QuickTime / MOV'`. |
| `mimeType`         | `mime_type`         | `string`                     | The MIME type. For the MP4 family, `'audio/mp4'` when there is no video stream other than attached pictures. |
| `codecs`           | `codecs`            | `string \| null`             | The `codecs` parameter of the MIME type: the `codecString` of each stream that has one, in order, joined with `,`. |
| `size`             | `size`              | `number \| null`             | The size of the input in bytes. `null` for a stream or a source without a size, until the function reads to the end. |
| `truncated`        | `truncated`         | `boolean`                    | The input ends before the end that the container declares, for example a cut upload. |
| `duration`         | `duration`          | `number \| null`             | The duration in seconds (ffprobe `format.duration`). See [Duration](#duration). |
| `durationExact`    | `duration_exact`    | `boolean`                    | The container stores the duration, or `scan` measured it. False for an estimate. |
| `startTime`        | `start_time`        | `number \| null`             | The start time in seconds (ffprobe `format.start_time`). |
| `bitrate`          | `bitrate`           | `number \| null`             | The overall bitrate in bits per second: the size × 8 / the duration. |
| `streams`          | `streams`           | `Stream[]`                   | Every stream, in FFmpeg stream order. See [Streams](#streams). |
| `video`            | `video`             | `VideoStream \| null`        | The default video stream, or the first video stream that is not an attached picture. |
| `audio`            | `audio`             | `AudioStream \| null`        | The default audio stream, or the first audio stream. |
| `tags`             | `tags`              | `Record<string, string>`     | The metadata of the container, with the keys of ffprobe. See [Tags](#tags). |
| `creationTime`     | `creation_time`     | `string \| null` / `datetime \| None` | The creation time. Node.js: an ISO 8601 string in UTC with milliseconds. Python: a timezone-aware `datetime` in UTC. `null` when the file has none, or when it is 0. |
| `modificationTime` | `modification_time` | `string \| null` / `datetime \| None` | The modification time, in the same form. |
| `location`         | `location`          | `Location \| null`           | The location of the recording. See [`Chapter` and `Location`](#chapter-and-location). |
| `timecode`         | `timecode`          | `string \| null`             | The start timecode, `'HH:MM:SS:FF'`, or `'HH:MM:SS;FF'` for drop frame. See [Timecode](#timecode). |
| `chapters`         | `chapters`          | `Chapter[]`                  | The chapters. |

In Python, `VideoInfo` is the class of AVI, FLV, MPEG-TS, and MPEG-PS files,
and the base class of `Mp4Info` and `MatroskaInfo`. In Node.js, `VideoInfo`
is a union of `Mp4Info`, `MatroskaInfo`, and `OtherVideoInfo`; check
`format` to narrow it. In Python, `tags` returns a new `dict` at each
access.

### MP4 fields

An MP4, M4A, MOV, or 3GP file also has these fields. In Node.js, the object
has `format: 'mp4'`, `'mov'`, or `'3gp'`. In Python, the object is an
`Mp4Info`.

| Node.js            | Python               | Type             | Description |
| ------------------ | -------------------- | ---------------- | ----------- |
| `majorBrand`       | `major_brand`        | `string \| null` | The major brand of the `ftyp` box with its padding, for example `'qt  '`. `null` for a QuickTime file without `ftyp`. |
| `minorVersion`     | `minor_version`      | `number \| null` | The minor version of the `ftyp` box. |
| `compatibleBrands` | `compatible_brands`  | `string[]`       | The compatible brands. In Python, a tuple. |
| `fastStart`        | `fast_start`         | `boolean`        | The `moov` box comes before the first `mdat` box. |
| `fragmented`       | `fragmented`         | `boolean`        | The `moov` box has an `mvex` box: the file is fragmented, or it is an init segment. |
| `allFragmentsRead` | `all_fragments_read` | `boolean`        | For a fragmented MP4 file: the values that come from the fragments cover every fragment. False when they come from the first fragment only. True for a file that is not fragmented. See [Fragmented MP4](#fragmented-mp4). |
| `timescale`        | `timescale`          | `number`         | The time scale of the `mvhd` box. `Math.round(info.duration * info.timescale)` gives the `mvhd` duration. |

### Matroska fields

A Matroska or WebM file also has these fields. In Node.js, the object has
`format: 'mkv'` or `'webm'`. In Python, the object is a `MatroskaInfo`.

| Node.js          | Python             | Type             | Description |
| ---------------- | ------------------ | ---------------- | ----------- |
| `docType`        | `doc_type`         | `string`         | The EBML document type: `'matroska'` or `'webm'`. |
| `docTypeVersion` | `doc_type_version` | `number`         | The EBML document type version. |
| `muxingApp`      | `muxing_app`       | `string \| null` | The `MuxingApp` element. |
| `writingApp`     | `writing_app`      | `string \| null` | The `WritingApp` element. |

## Streams

Each stream has the [common fields](#common-fields) and the fields of its
kind. In Node.js, `Stream` is a union, discriminated by `kind`. In Python,
each kind is a subclass of `Stream` with a `Literal` `kind`: `VideoStream`,
`AudioStream`, `SubtitleStream`, `DataStream`, and `AttachmentStream`.

```js
const audio = info.streams.filter((stream) => stream.kind === 'audio')
audio.map((stream) => stream.languageTag) // => ['de']
```

```python
import anyfiles_video

audio = [s for s in info.streams if isinstance(s, anyfiles_video.AudioStream)]
[s.language_tag for s in audio]  # => ['de']
```

### Common fields

| Node.js         | Python            | Type                     | Description |
| --------------- | ----------------- | ------------------------ | ----------- |
| `index`         | `index`           | `number`                 | The index of the stream. Equal to the FFmpeg stream index, as in `-map 0:<index>`. |
| `id`            | `id`              | `number \| null`         | The MP4 track ID, the Matroska track number, the MPEG-TS PID, or the MPEG-PS stream ID. |
| `kind`          | `kind`            | `string`                 | `'video'`, `'audio'`, `'subtitle'`, `'data'`, or `'attachment'`. |
| `codec`         | `codec`           | `string \| null`         | The FFmpeg codec name, for example `'h264'`, `'aac'`, `'pcm_s16le'`, or `'mov_text'`. See [Codec names and codec strings](#codec-names-and-codec-strings). |
| `codecLongName` | `codec_long_name` | `string \| null`         | The FFmpeg long name of the codec, for example `'H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10'`. |
| `codecTag`      | `codec_tag`       | `string \| null`         | The sample-entry type, the FourCC, or the Matroska `CodecID`, for example `'avc1'`, `'encv'`, or `'V_VP9'`. |
| `codecString`   | `codec_string`    | `string \| null`         | The RFC 6381 codec string, for example `'avc1.64001f'` or `'mp4a.40.2'`. |
| `profile`       | `profile`         | `string \| null`         | The profile with the FFmpeg name, for example `'High'`, `'Main 10'`, `'LC'`, `'HE-AAC'`, or `'DTS-HD MA + DTS:X'`. |
| `level`         | `level`           | `string \| null`         | The level as text: `'4.1'` (H.264), `'5.1'` (HEVC, VVC), `'5.0'` (AV1), `'4.1'` (VP9), `'Main'` or `'High'` (MPEG-2), `'1b'` (H.264 level 1b). |
| `levelIdc`      | `level_idc`       | `number \| null`         | The level as the integer of ffprobe `level`: 41 for H.264 4.1, 153 for HEVC 5.1, 12 for AV1 `seq_level_idx` 12. |
| `timeBase`      | `time_base`       | `Rational \| null` / `Fraction \| None` | The time base of the timestamps, for example 1/90000. For MP4, 1/the `mdhd` time scale. |
| `startTime`     | `start_time`      | `number \| null`         | The time of the first sample in seconds, after the edit list. |
| `startPts`      | `start_pts`       | `number \| null`         | `startTime` in `timeBase` units (ffprobe `start_pts`). |
| `duration`      | `duration`        | `number \| null`         | The duration in seconds. |
| `durationTs`    | `duration_ts`     | `number \| null`         | `duration` in `timeBase` units (ffprobe `duration_ts`). |
| `bitrate`       | `bitrate`         | `number \| null`         | The average bitrate in bits per second. See [Frame counts, sizes, and bitrates](#frame-counts-sizes-and-bitrates). |
| `frameCount`    | `frame_count`     | `number \| null`         | The number of frames of a video stream, or the number of packets of another stream. Never an estimate. |
| `size`          | `size`            | `number \| null`         | The size of the stream data in bytes. |
| `language`      | `language`        | `string \| null`         | The ISO 639-2 language code, for example `'eng'` or `'und'`. See [Language](#language). |
| `languageTag`   | `language_tag`    | `string \| null`         | The language as a BCP 47 tag with the shortest subtags, for example `'en'` or `'pt-BR'`. `null` for `'und'`. |
| `title`         | `title`           | `string \| null`         | The Matroska track name or the MP4 user-data name. |
| `disposition`   | `disposition`     | `Disposition`            | The flags of the stream. See [`Disposition`](#disposition). |
| `encrypted`     | `encrypted`       | `boolean`                | The stream is encrypted: an MP4 `encv` or `enca` sample entry, or a Matroska `ContentEncryption`. |
| `attachment`    | `attachment`      | `Attachment \| null`     | The file of an attached picture or an attachment stream. |
| `tags`          | `tags`            | `Record<string, string>` | The metadata of the stream, with the keys of ffprobe. See [Tags](#tags). |

`Attachment` has `fileName`, `mimeType`, `description`, `size`, and `data`
(Python: `file_name`, `mime_type`, `description`, `size`, and `data`).
`data` is a `Buffer` (`bytes`) when `attachmentData` is true, and `null`
otherwise.

`Rational` is `{ numerator, denominator }` in Node.js. Python uses
`fractions.Fraction`.

### Video streams

A video stream (`kind: 'video'`) also has these fields. The rules of each
value are in [Behavior](#behavior).

| Node.js              | Python                 | Type                        | Description |
| -------------------- | ---------------------- | --------------------------- | ----------- |
| `width`, `height`    | `width`, `height`      | `number \| null`            | The coded size after the cropping that the codec signals. |
| `displayWidth`, `displayHeight` | `display_width`, `display_height` | `number \| null` | The size that a player shows. See [Rotation and display size](#rotation-and-display-size). |
| `sampleAspectRatio`  | `sample_aspect_ratio`  | `Rational \| null`          | The sample (pixel) aspect ratio. |
| `displayAspectRatio` | `display_aspect_ratio` | `Rational \| null`          | The display aspect ratio, before the rotation. |
| `rotation`           | `rotation`             | `0 \| 90 \| 180 \| 270`     | The degrees to turn the coded picture clockwise so that it is upright. |
| `mirrored`           | `mirrored`             | `boolean`                   | The display matrix also mirrors the picture horizontally. |
| `frameRate`          | `frame_rate`           | `number \| null`            | The average frame rate (ffprobe `avg_frame_rate`) as a number. See [Frame rates](#frame-rates). |
| `frameRateRational`  | `frame_rate_rational`  | `Rational \| null`          | The average frame rate as a rational. |
| `baseFrameRate`      | `base_frame_rate`      | `Rational \| null`          | The base frame rate (ffprobe `r_frame_rate`, PyAV `base_rate`). |
| `guessedFrameRate`   | `guessed_frame_rate`   | `Rational \| null`          | The frame rate of `av_guess_frame_rate` (PyAV `guessed_rate`). |
| `variableFrameRate`  | `variable_frame_rate`  | `boolean \| null`           | True for a variable frame rate, with the rules of MediaInfo `FrameRate_Mode`. `null` when it is not known. See [Variable frame rate](#variable-frame-rate). |
| `bitDepth`           | `bit_depth`            | `number \| null`            | The bit depth of a sample. |
| `chromaSubsampling`  | `chroma_subsampling`   | `string \| null`            | `'4:2:0'`, `'4:2:2'`, `'4:4:4'`, or `'4:0:0'`. |
| `pixelFormat`        | `pixel_format`         | `string \| null`            | The FFmpeg pixel format, for example `'yuv420p'` or `'yuv420p10le'`. Never a `yuvj` format: the full range is in `colorRange`. |
| `colorPrimaries`     | `color_primaries`      | `string \| null`            | The FFmpeg name of the color primaries, for example `'bt709'` or `'bt2020'`. |
| `colorTransfer`      | `color_transfer`       | `string \| null`            | The FFmpeg name of the transfer characteristics, for example `'bt709'`, `'smpte2084'` (PQ), or `'arib-std-b67'` (HLG). |
| `colorSpace`         | `color_space`          | `string \| null`            | The FFmpeg name of the matrix coefficients, for example `'bt709'` or `'bt2020nc'`. |
| `colorRange`         | `color_range`          | `'tv' \| 'pc' \| null`      | `'tv'` for the limited range, `'pc'` for the full range. |
| `hdrFormats`         | `hdr_formats`          | `HdrFormat[]`               | Every HDR format of the stream: `'dolby-vision'`, `'hdr10'`, `'hdr10+'`, and `'hlg'`, in this order. Empty for SDR. See [HDR](#hdr). In Python, a tuple. |
| `masteringDisplay`   | `mastering_display`    | `MasteringDisplay \| null`  | The mastering display color volume (SMPTE ST 2086). See [HDR metadata](#hdr-metadata). |
| `contentLightLevel`  | `content_light_level`  | `ContentLightLevel \| null` | The content light level (CTA-861.3). |
| `dolbyVision`        | `dolby_vision`         | `DolbyVisionConfig \| null` | The Dolby Vision configuration record. |
| `tier`               | `tier`                 | `'main' \| 'high' \| null`  | The tier of HEVC, VVC, and AV1. |
| `hasBFrames`         | `has_b_frames`         | `boolean \| null`           | The stream has B-frames. |
| `interlaced`         | `interlaced`           | `boolean \| null`           | The stream is interlaced. |
| `fieldOrder`         | `field_order`          | `string \| null`            | The FFmpeg field order: `'progressive'`, `'tt'`, `'bb'`, `'tb'`, or `'bt'`. |
| `hasAlpha`           | `has_alpha`            | `boolean \| null`           | The video has an alpha channel: an alpha pixel format, or the Matroska `AlphaMode` element. |
| `closedCaptions`     | `closed_captions`      | `boolean \| null`           | The first packets have closed captions that FFmpeg exports as A/53 side data. `null` when `firstPackets` is false. See [First packets](#first-packets). |
| `stereo3d`           | `stereo3d`             | `Stereo3d \| null`          | The stereo 3D mode. See [`Stereo3d` and `Spherical`](#stereo3d-and-spherical). |
| `spherical`          | `spherical`            | `Spherical \| null`         | The spherical (360°) projection. |

### Audio streams

An audio stream (`kind: 'audio'`) also has these fields.

| Node.js         | Python            | Type             | Description |
| --------------- | ----------------- | ---------------- | ----------- |
| `sampleRate`    | `sample_rate`     | `number \| null` | The sample rate in Hz. For HE-AAC, the output rate, as FFmpeg reports it. |
| `channels`      | `channels`        | `number \| null` | The number of channels. |
| `channelLayout` | `channel_layout`  | `string \| null` | The FFmpeg channel layout name, for example `'mono'`, `'stereo'`, `'5.1(side)'`, or `'7.1'`. |
| `bitsPerSample` | `bits_per_sample` | `number \| null` | The bits of each stored sample, for PCM and lossless codecs. `null` for lossy codecs. |

### Other streams

Subtitle (`kind: 'subtitle'`), data (`kind: 'data'`), and attachment
(`kind: 'attachment'`) streams have only the common fields.

- A data stream has the codec of FFmpeg, for example `'bin_data'` for a GoPro
  `gpmd` track. `codec` is `null` when FFmpeg has no codec for the tag, for
  example a `tmcd` timecode track. `codecTag` then has the tag.
- The codec of an attachment stream is `'ttf'`, `'otf'`, or `null`.
- An MP4 `covr` image and a Matroska image attachment are video streams with
  `disposition.attachedPicture`, as in FFmpeg. The other Matroska
  attachments are attachment streams.

### `Disposition`

The flags of a stream, with the meaning of the FFmpeg disposition flags:
`default`, `dub`, `original`, `comment`, `lyrics`, `karaoke`, `forced`,
`hearingImpaired`, `visualImpaired`, `cleanEffects`, `attachedPicture`,
`timedThumbnails`, `captions`, `descriptions`, `metadata`, `dependent`,
`stillImage`, `nonDiegetic`, and `multilayer`. The Python names are in snake
case, for example `hearing_impaired`. Each flag is a `boolean`.
`attachedPicture` marks a cover image. `multilayer` marks a stream with
several layers, for example MV-HEVC spatial video. The MP4 `udta/kind` box
sets the flags, as in FFmpeg.

### HDR metadata

| Type                | Node.js fields                                         | Python fields                                                | Description |
| ------------------- | ------------------------------------------------------ | ------------------------------------------------------------ | ----------- |
| `MasteringDisplay`  | `red`, `green`, `blue`, `whitePoint`, `minLuminance`, `maxLuminance` | `red`, `green`, `blue`, `white_point`, `min_luminance`, `max_luminance` | The CIE 1931 xy chromaticity of the primaries and the white point, as `[x, y]` pairs (Python: tuples), and the luminance in cd/m². |
| `ContentLightLevel` | `maxCll`, `maxFall`                                    | `max_cll`, `max_fall`                                        | MaxCLL and MaxFALL in cd/m². |
| `DolbyVisionConfig` | `profile`, `level`, `rpuPresent`, `elPresent`, `blPresent`, `blSignalCompatibilityId` | `profile`, `level`, `rpu_present`, `el_present`, `bl_present`, `bl_signal_compatibility_id` | The fields of the `dvcC`, `dvvC`, or `dvwC` box, or of the Matroska `BlockAdditionMapping`. |

```python
info = anyfiles_video.read_video_info_file("hdr10.mp4")
v = info.video
v.hdr_formats  # => ('hdr10',)
v.content_light_level  # => ContentLightLevel(max_cll=1000, max_fall=400)
v.mastering_display.max_luminance  # => 1000.0
```

### `Stereo3d` and `Spherical`

`Stereo3d` describes a stereo 3D video, with the names that ffprobe prints.

| Node.js                         | Python                            | Type               | Description |
| ------------------------------- | --------------------------------- | ------------------ | ----------- |
| `type`                          | `type`                            | `string`           | `'2D'`, `'side by side'`, `'top and bottom'`, `'frame alternate'`, `'checkerboard'`, `'side by side (quincunx subsampling)'`, `'interleaved lines'`, `'interleaved columns'`, or `'unspecified'`. |
| `inverted`                      | `inverted`                        | `boolean`          | The right view comes first. |
| `view`                          | `view`                            | `string`           | `'packed'`, `'left'`, `'right'`, or `'unspecified'`. |
| `primaryEye`                    | `primary_eye`                     | `string`           | `'none'`, `'left'`, or `'right'`. |
| `baseline`                      | `baseline`                        | `number \| null`   | Apple spatial video (`vexu`): the camera baseline in micrometers. |
| `horizontalDisparityAdjustment` | `horizontal_disparity_adjustment` | `Rational \| null` | Apple spatial video: the horizontal disparity adjustment, in the units of FFmpeg. |
| `horizontalFieldOfView`         | `horizontal_field_of_view`        | `Rational \| null` | Apple spatial video: the horizontal field of view, in the units of FFmpeg. |

`Spherical` describes a spherical (360°) video, with the names that ffprobe
prints.

| Node.js      | Python       | Type             | Description |
| ------------ | ------------ | ---------------- | ----------- |
| `projection` | `projection` | `string`         | For example `'equirectangular'`, `'cubemap'`, `'tiled equirectangular'`, `'half equirectangular'`, `'rectilinear'`, `'fisheye'`, or `'parametric immersive'`. |
| `yaw`, `pitch`, `roll` | `yaw`, `pitch`, `roll` | `number` | The orientation in degrees. |
| `bounds`     | `bounds`     | `[number, number, number, number] \| null` | The bounds of a tiled equirectangular projection: left, top, right, and bottom. |
| `padding`    | `padding`    | `number \| null` | The padding of a cubemap in pixels. |

### `Chapter` and `Location`

| Node.js | Python  | Type                     | Description |
| ------- | ------- | ------------------------ | ----------- |
| `id`    | `id`    | `number`                 | The chapter ID: the Matroska `ChapterUID`, or the position for MP4. |
| `start` | `start` | `number`                 | The start in seconds. |
| `end`   | `end`   | `number`                 | The end in seconds. |
| `title` | `title` | `string \| null`         | The title. |
| `tags`  | `tags`  | `Record<string, string>` | The tags of the chapter. |

`Location` has `latitude` and `longitude` in degrees, and `altitude` in
meters or `null`. It comes from the ISO 6709 location of the file, for
example the `©xyz` box or the `com.apple.quicktime.location.ISO6709` key.
The other values of the location, for example the horizontal accuracy, are
in `tags`.

## Behavior

The values follow FFmpeg 7.0.2 (ffprobe) where FFmpeg has them. This
section tells the rules that differ between the packages that the guides
compare, and the rules that change with the options.

### Containers

The read functions accept every ISO BMFF file with a `moov` box at the top
level, with any `ftyp` brand, for example `M4A `, `XAVC`, or `cmfc`, or
without `ftyp`, for example a QuickTime file that starts with `moov`,
`mdat`, `wide`, `free`, or `skip`. The format is `mov` for the brand
`qt  ` and for a file without `ftyp`, `3gp` for the brands `3gp*` and
`3g2*`, and `mp4` for the other brands. `detect` of the video family
identifies these files too, except M4A files, which `detect` leaves to the
audio family. HEIF and AVIF images (`meta` without `moov`) are not accepted.

Hint, `mett`, `urim`, `tmcd`, and `gpmd` tracks are data streams. `wvtt` and
`tx3g` tracks are subtitle streams.

Containers that are not in the table, for example Ogg, ASF (WMV), MXF, DV,
and raw elementary streams, are not supported. Audio files that are not ISO
BMFF files, for example MP3, WAV, and FLAC files, are read by
[`@swc/anyfiles-audio`](./audio).

### Codec names and codec strings

`codec` is the FFmpeg codec descriptor name for every codec ID of the
container: ffprobe `codec_name`, and PyAV `codec.canonical_name`. It is not
the decoder name, for example PyAV `codec.name`, which can be `'libdav1d'`
for AV1. An unknown codec ID, or a tag that FFmpeg maps to no codec, gives
`codec: null` and keeps `codecTag`. For an encrypted MP4 stream, `codecTag`
is `'encv'` or `'enca'`, and `codec` comes from the original format in the
`sinf/frma` box.

The audio codec names are different from the names of
[`@swc/anyfiles-audio`](./audio#audioinfo):

| `@swc/anyfiles-audio` `codec` | `@swc/anyfiles-video` `codec`                                         |
| ----------------------------- | --------------------------------------------------------------------- |
| `'pcm'`                       | `'pcm_s16le'`, `'pcm_s16be'`, `'pcm_s24le'`, `'pcm_u8'`, and the other FFmpeg PCM names |
| `'pcm-float'`                 | `'pcm_f32le'`, `'pcm_f32be'`, `'pcm_f64le'`, `'pcm_f64be'`           |
| `'alaw'`, `'ulaw'`            | `'pcm_alaw'`, `'pcm_mulaw'`                                           |
| `'mp2'`, `'mp3'`, `'aac'`, `'alac'`, `'flac'`, `'vorbis'`, `'opus'` | The same names |

`codecString` has the form of the
[W3C WebCodecs codec registry](https://www.w3.org/TR/webcodecs-codec-registry/)
when the registry has one, for example `'avc1.64001f'`, `'hvc1.2.4.L30.90'`,
`'av01.0.00M.08'`, `'vp8'`, `'vp09.00.10.08'`, `'mp4a.40.2'`, `'mp4a.6B'`,
`'opus'`, `'flac'`, `'vorbis'`, or `'ac-3'`. For an ISO BMFF
stream with no registry form, it is the RFC 6381 form: `'mp4v.20.<pl>'` for
MPEG-4 Part 2, and the sample-entry type for the other codecs, for example
`'alac'`, `'sowt'`, `'s263'`, or `'apch'`. It is `null` for data, subtitle,
and attachment streams, and for the streams of other containers that have no
registry form.

### Reads

The default reads the headers and the first packets of each stream. A file
function reads only the byte ranges that it needs. A stream or a source
reads aligned blocks. See [Reads of a source](#reads-of-a-source).

### Fragmented MP4

The fragments (`moof` boxes) of a fragmented MP4 file that the function
reads depend on the input, as in FFmpeg:

- A file path, bytes, a `Blob`, and a seekable Python file object: every
  fragment, unless a `sidx` box covers the file. Then the first fragment
  only, as FFmpeg does. The function reads only the box headers and the
  `traf` boxes, and seeks over the media data.
- A `VideoSource`, the Python `read` callable, and a forward-only stream:
  the first fragment only, as FFmpeg does for a pipe. Each fragment would
  cost one request over HTTP.
- With `scan`: every fragment for every input, also when a `sidx` box covers
  the file.

These values come from the fragments that the function reads: the average
frame rate, the stream bitrates and sizes, `frameCount`, and the fragment
part of `variableFrameRate`. `frameCount` is `null` unless every fragment is
read. `allFragmentsRead` tells which case applies. When it is false and you
need the values of the whole file, call the function again with
`scan: true`:

```js
import { readVideoInfoSource } from '@swc/anyfiles-video'

let info = await readVideoInfoSource(source)
if (info.fragmented && !info.allFragmentsRead) {
  info = await readVideoInfoSource(source, { scan: true })
}
```

With the default options, the values are the same as the values of ffprobe
and PyAV for a local file, also with a `sidx` box that covers the file. With
`scan`, the values cover the whole file, so they can differ from ffprobe and
PyAV. MediaInfo and mp4box read every fragment; see their guides.

An init segment without fragments has `duration: null` and a `frameCount`
of 0.

### First packets

With `firstPackets` (default true), the function reads, for each video and
audio stream, the packets from the start of the stream until it has the
parameter sets and the first access unit. It reads at most `probeSize` input
bytes in total, counted from the position where the step starts, as
ffprobe. For MP4 and Matroska files, it reads only the first sample of each
track. It also reads the first sample of a `tmcd` track.

From these packets, the function takes:

- For MPEG-TS, MPEG-PS, AVI, and FLV, which store no codec configuration:
  the values of the H.264, HEVC, and VVC parameter sets (the size, the
  profile, the level, the tier, the bit depth, the chroma subsampling, the
  color, the field order, the frame rate of the VUI, and the sample aspect
  ratio), the MPEG-2 sequence header, the AV1 sequence header, and the
  AAC, AC-3, E-AC-3, DTS, and MP3 frame headers. With `firstPackets: false`,
  these fields are `null` for these containers.
- For every container:
  - HDR10+ metadata, and the mastering display and the content light level
    from the bitstream when the container does not store them. The value of
    the container wins, as in FFmpeg.
  - The presence of a Dolby Vision RPU.
  - The VP8 and VP9 profile, bit depth, chroma subsampling, and color when
    the container has no `vpcC` box or `CodecPrivate`.
  - The H.264 and HEVC field order when the container has no `fiel` box or
    `FieldOrder` element.
  - The DTS, TrueHD, AC-3, and E-AC-3 variant in `profile`, for example
    `'DTS-HD MA'`, `'Dolby TrueHD + Dolby Atmos'`, or
    `'Dolby Digital Plus + Dolby Atmos'`.
  - AAC with implicit SBR and PS: `profile` `'HE-AAC'` or `'HE-AACv2'`, and
    the output `sampleRate`.
  - `closedCaptions`: the captions that FFmpeg exports as A/53 side data
    (`GA94` in H.264 and HEVC SEI, AV1 ITU-T T.35 metadata, and the MPEG-2
    user-data formats).
  - The start timecode. See [Timecode](#timecode).
- Packet timing, for the frame rates and the variable-frame-rate test. The
  step reads the packet headers of an analysis window, as FFmpeg does: until
  each video stream has 20 timestamp intervals (40 for a time base coarser
  than 0.5 ms), up to 5 seconds of the stream (7 s for MPEG-TS and MPEG-PS,
  90 s for FLV), or up to `probeSize`. For Matroska and FLV, it also reads
  the timestamps of up to 129 Matroska blocks or 31 FLV video tags, as
  MediaInfo does. This walk reads only block and tag headers, and
  `probeSize` does not limit it.

A stream with no packets in the range keeps the fields of this step `null`.
A recording that starts in the middle of a group of pictures at a high
bitrate can need a larger `probeSize`, as with ffprobe.

With `firstPackets: false`, the values that need the packet timing are
`null`: the measured `frameRateRational` and the `baseFrameRate` estimate
for MPEG-TS, MPEG-PS, Matroska without `DefaultDuration`, and FLV without a
frame rate, and `variableFrameRate` for Matroska and FLV. The values of the
container headers stay: MP4 `stts`, Matroska `DefaultDuration`, FLV
`onMetaData`, and AVI `strh`.

### Duration

| Format              | Source of `duration`                                    | `durationExact` |
| ------------------- | ------------------------------------------------------- | --------------- |
| MP4                 | The `mvhd` duration, else the longest track.            | true            |
| Fragmented MP4      | The `mehd` box, else the `sidx` boxes, else the end of the last fragment in `mfra`/`tfra`. | true |
|                     | Else the last `moof` box in the last 4 MiB of the file. | false           |
| Matroska            | The `Duration` element, else the `DURATION` tags.       | true            |
|                     | Else the last Cluster timestamp plus its block durations, from `Cues` or from a backward search of up to 64 MiB at the end of the file. This also works for a file of unknown size, as MediaRecorder writes. When no valid Cluster is found, `duration` is `null`. | false |
| FLV                 | `onMetaData.duration`.                                  | true            |
|                     | Else the timestamp of the last tag.                     | false           |
| AVI                 | The end of the longest stream, as FFmpeg computes it from the stream headers and the index. | true |
| MPEG-TS, MPEG-PS    | The last PTS in the last 2 MiB minus the first PTS in the first 2 MiB, with wraparound. When this is negative or more than 24 hours, for example in a cut file, the size × 8 / the bitrate of the first packets, or `null`. | false |

With `scan`, the function measures the duration from all the timestamps for
every format, and `durationExact` is true.

The duration of a stream:

- MP4: from the `mdhd` box and the edit list, as FFmpeg: the smaller of the
  `mdhd` duration and the edit-list duration. `startTime` is the time of the
  empty edits.
- Matroska: from the `DURATION` tag of the stream, else `null`. FFmpeg gives
  no stream duration for Matroska.
- Other formats: from the stream timestamps when they are known.

### Frame counts, sizes, and bitrates

Without `scan`, `frameCount` and `size` come from the boxes and tags that
are cheap to read:

- MP4: the number and the sum of the sample sizes of the `stsz` box. For a
  fragmented MP4 file, the samples in `moov` plus the samples of every
  fragment, when every fragment is read, else `null`.
- Matroska: the `NUMBER_OF_FRAMES` and `NUMBER_OF_BYTES` tags.
- AVI: the index.
- Other formats: `null`.

`frameCount` is never an estimate. To get an estimate, compute
`Math.round(duration * frameRate)`. With `scan`, the function counts the
packets, as `ffprobe -count_packets`, and adds their sizes. A file that ends
inside the media data gives the count of the packets that are present.

The bitrate of a stream:

- MP4: the sum of the sample sizes × 8 × the time scale / the sum of the
  `stts` sample durations, before the edit list, as FFmpeg and mp4box
  compute it. For a fragmented MP4 file, the sizes and durations of the
  fragments that the function reads. A stored `btrt` or `esds` value only
  when the sample sizes are not known.
- Matroska: the `BPS` tag, else `NUMBER_OF_BYTES` × 8 / the duration, else
  `null` without `scan`.
- Other formats: the value of the stream header (`strh`, `onMetaData`), else
  `null` without `scan`.

### Frame rates

`frameRateRational` is the average frame rate, ffprobe `avg_frame_rate`. It
follows FFmpeg:

- When the container stores it: the MP4 `stts` box (plus the sample
  durations of the fragments that the function reads), the Matroska
  `DefaultDuration` element, FLV `onMetaData.framerate`, and the AVI `strh`
  rate.
- Else the rule of `avformat_find_stream_info`, from the packet durations of
  the analysis window (see [First packets](#first-packets)), rounded to a
  standard rate within 1%. For example, 25p H.264 in MPEG-TS gives 25, and
  29.97 H.264 in FLV without `framerate` gives 1000/33 (the time base of FLV
  is 1 ms). A Matroska file without `DefaultDuration` gives the values of
  ffprobe, for example 1000/33 for 30000/1001 video. Soft-telecine MPEG-2
  gives the value of ffprobe, not the film rate.
- When the packets have no durations: `baseFrameRate` when the timestamp
  intervals agree with it, else `null`, as ffprobe gives `0/0`. For example,
  a MediaRecorder WebM file gives 30/1 when its timestamps are regular, and
  `null` when they jitter.

`scan` does not change a value from these sources, as
`ffprobe -count_packets` does not, except for the fragments of a fragmented
MP4 file. When the sources give no value, `scan` gives the average of the
whole file: (the number of distinct timestamps − 1) / (the largest
timestamp − the smallest timestamp), as `slowFps` of @remotion/media-parser.

`baseFrameRate` is ffprobe `r_frame_rate`: the `stts` duration when all the
entries except the last have the same duration, the Matroska
`DefaultDuration`, else a standard rate that FFmpeg estimates from the
timestamp intervals of the analysis window, else the frame rate of the
codec. `guessedFrameRate` follows `av_guess_frame_rate`: the codec frame
rate when the average and base rates disagree for MPEG-1, MPEG-2, H.264, or
VC-1, else `baseFrameRate` or `frameRateRational`.

### Variable frame rate

`variableFrameRate` follows the `FrameRate_Mode` rule of MediaInfoLib 26.10,
with the jitter test of its development version (commit `2d8698be`). The
container rule comes first. The codec rule applies only when the container
rule gives no value.

- MP4 and MOV: the minimum and maximum sample durations of the `stts` box,
  without one odd first and one odd last entry when the box has 2 or 3
  entries. A spread of at most 2 ticks that is at most 10% of the shortest
  duration is jitter. When the decode durations vary, the function uses the
  presentation durations of the `ctts` box. The result is true when the
  difference of the two rates is 0.001 fps or more. A fragmented file adds
  the sample durations of the fragments that the function reads.
- Matroska: the `BlockDuration` values, then the intervals of up to 129 block
  timestamps, then the statistics tags, as MediaInfo does.
- FLV: false when `onMetaData` has a frame rate. Else the intervals of up to
  31 tag timestamps.
- AVI: true for a stream header rate of 120 fps, the convention for VFR in
  AVI. Else no value.
- MPEG-TS and MPEG-PS: no value.
- When the container rule gives no value: true for an H.264 stream whose SPS
  has `timing_info_present_flag` 1 and `fixed_frame_rate_flag` 0, else
  `null`.

`scan` does not change the value, except for a fragmented MP4 file whose
`allFragmentsRead` is false without `scan`. MediaInfo reads every fragment,
so in that case the default can differ from MediaInfo when the rate changes
after the first fragment.

### HDR

`hdrFormats` lists the HDR formats of a video stream, in this order:

| Value            | Rule |
| ---------------- | ---- |
| `'dolby-vision'` | A `dvcC`, `dvvC`, or `dvwC` box, a Matroska Dolby Vision `BlockAdditionMapping`, or a Dolby Vision RPU in the first packet. |
| `'hdr10'`        | `colorTransfer` `'smpte2084'`, `colorPrimaries` `'bt2020'`, a bit depth of 10 or more, and a mastering display from the container or the bitstream, as MediaInfo. Also a Dolby Vision stream with `blSignalCompatibilityId` 1 or 6. |
| `'hdr10+'`       | An SMPTE ST 2094-40 payload in the first packet, or a Matroska HDR10+ `BlockAddition`. No static metadata is necessary. |
| `'hlg'`          | `colorTransfer` `'arib-std-b67'`, or a Dolby Vision stream with `blSignalCompatibilityId` 4. |

A PQ stream without a mastering display ("PQ10") gets no `'hdr10'`. To find
every PQ stream, check `colorTransfer === 'smpte2084'`. A Dolby Vision
profile 5 stream gets only `'dolby-vision'`. With `firstPackets: false`,
the values that only the bitstream has, for example HDR10+, are not found.

### Rotation and display size

`rotation` comes from the product of the `mvhd` and `tkhd` matrices, as in
FFmpeg, from the Matroska `ProjectionPoseRoll` element, or from a display
matrix in the bitstream. It is the clockwise angle to turn the coded picture
so that it is upright. For a portrait video from a phone, it is 90, the same
value as MediaInfo and @remotion/media-parser. ffprobe shows −90 in
`side_data_list`, and the display matrix of PyAV gives −90.

`displayWidth` is `width` × the sample aspect ratio, rounded to the nearest
integer. `displayHeight` is `height`. When `rotation` is 90 or 270, the two
values are swapped.

### Timecode

`timecode` is the first of these values:

1. The first sample of a `tmcd` track (MOV and MP4).
2. The Matroska `TIMECODE` tag.
3. The GOP header of the first MPEG-2 GOP.
4. The H.264 `pic_timing` SEI or the HEVC time code SEI of the first access
   unit, for example in AVCHD files.

`tags.timecode` is set where FFmpeg sets it: on the `tmcd` stream, on the
video stream that refers to it, and in the container tags of a MOV file;
and on the video stream of an MPEG-2 file. The Sony `NonRealTimeMeta` XML is
not read.

### Tags

`tags` has the keys and the values that ffprobe prints, for example
`major_brand`, `compatible_brands`, `creation_time`, `encoder`,
`handler_name`, `vendor_id`, `language`, `timecode`, `title`, `artist`,
`date`, `location`, the `com.apple.quicktime.*` keys, and the Matroska tags
with their case, for example `DURATION`, `BPS`, and `ENCODER`. The
`creation_time` tag has the form of ffprobe, with 6 digits for the fraction
of a second. The creation time of a track is in the `creation_time` tag of
the stream. The `INFO` tags of an AVI file use the names of FFmpeg, for
example `software` for `ISFT`.

When a key occurs more than once, the first value is kept. A value that is
not valid UTF-8 is decoded as Latin-1. With `tags: false`, every `tags` map
is empty.

### Language

`language` is the ISO 639-2 code of the stream:

- MP4: the language of the `mdhd` box, with `'und'` kept. A terminology
  code (639-2/T) becomes the bibliographic code (639-2/B), for example
  `'deu'` becomes `'ger'` and `'fra'` becomes `'fre'`. The `language` tag
  keeps the code of the file, as ffprobe prints it.
- Matroska: the `Language` element, `'eng'` when the element is missing, as
  the Matroska specification says. `'und'` gives `null`, because FFmpeg sets
  no `language` tag for it.
- MPEG-TS: the ISO 639 language descriptor.

`languageTag` is a BCP 47 tag: the Matroska `LanguageBCP47` element or the
MP4 `elng` box when the file has one, else the 639-2 code mapped to the
shortest tag, for example `'de'` for `'ger'`. It is `null` for `'und'`. Use
`languageTag` to compare languages.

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
