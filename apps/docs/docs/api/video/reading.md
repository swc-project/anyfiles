# Read video metadata

Read metadata from bytes, paths, streams, or random-access sources.

## `readVideoInfo`

Reads the container metadata and the stream metadata of the video file in
`data`: the format, the duration, the bitrate, the tags, the chapters, and
each stream with its codec, profile, level, codec string, frame rates,
dimensions, rotation, color, HDR metadata, sample rate, channels, and
language. The function does not decode the media data. It reads the headers
and, by default, the first packets of each stream. See
[Behavior](/api/video/behavior#behavior).

The four read functions give the same result for the same file, except for
the fragments of a fragmented MP4 file. See [Fragmented MP4](/api/video/behavior#fragmented-mp4).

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
| `firstPackets`   | `first_packets`    | `true`      | Read the first packets of each stream for the values that only the bitstream has. See [First packets](/api/video/behavior#first-packets). |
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
[`detect` of `anyfiles`](/api/anyfiles) knows it, for example an MP3 file or a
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
[First packets](/api/video/behavior#first-packets).

A source reads only the first fragment of a fragmented MP4 file. See
[Fragmented MP4](/api/video/behavior#fragmented-mp4). A `Blob` is local, so it reads every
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
