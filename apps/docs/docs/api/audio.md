# Audio

The audio family identifies audio formats from the leading bytes of a file.

| Language | Package                | Module                 |
| -------- | ---------------------- | ---------------------- |
| Node.js  | `@swc/anyformat-audio` | `@swc/anyformat-audio` |
| Python   | `anyformat-audio`      | `anyformat_audio`      |

## Supported formats

| Identifier | MIME type    | Format                                           |
| ---------- | ------------ | ------------------------------------------------ |
| `mp3`      | `audio/mpeg` | MPEG-1/2 Audio Layer III                         |
| `aac`      | `audio/aac`  | Advanced Audio Coding in an ADTS stream          |
| `m4a`      | `audio/mp4`  | MPEG-4 audio (`.m4a`, `.m4b`)                    |
| `flac`     | `audio/flac` | Free Lossless Audio Codec                        |
| `wav`      | `audio/wav`  | Waveform Audio File Format                       |
| `aiff`     | `audio/aiff` | Audio Interchange File Format, including AIFF-C  |
| `opus`     | `audio/opus` | Opus in an Ogg container                         |
| `ogg`      | `audio/ogg`  | Ogg with a codec other than Opus, usually Vorbis |
| `midi`     | `audio/midi` | Standard MIDI File                               |
| `amr`      | `audio/amr`  | Adaptive Multi-Rate audio                        |

## `detect`

Identifies the audio format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

`detect` skips a leading ID3v2 tag. Give it the whole tag and a few bytes of the
audio stream after the tag.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyformat-audio'

await detect(await readFile('song.flac'))
// => { format: 'flac', mimeType: 'audio/flac' }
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

import anyformat_audio

anyformat_audio.detect(Path("song.flac").read_bytes())
# => DetectedFormat(format='flac', mime_type='audio/flac')
```

## `detectFile`

Identifies the audio format of the file at `path`. The function reads only the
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
import { detectFile } from '@swc/anyformat-audio'

await detectFile('song.flac')
// => { format: 'flac', mimeType: 'audio/flac' }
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
import anyformat_audio

anyformat_audio.detect_file("song.flac")
# => DetectedFormat(format='flac', mime_type='audio/flac')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the audio format of a stream, for example an upload or an HTTP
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
import { detectStream } from '@swc/anyformat-audio'

const { result, stream } = await detectStream(createReadStream('song.flac'))
// result => { format: 'flac', mimeType: 'audio/flac' }
// stream gives all of the bytes of song.flac.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyformat_audio

with open("song.flac", "rb") as f:
    anyformat_audio.detect_stream(f)
    # => DetectedFormat(format='flac', mime_type='audio/flac')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and seeks back to the
recorded position. When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyformat_audio.detect_prefix_len(data):
    chunk = f.read(anyformat_audio.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyformat_audio.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value can grow when more bytes are
available: it is 4096 bytes, plus the size of the ID3v2 tag when `data` starts
with an ID3v2 header. The maximum value is 16 MiB. A file with a larger tag is
detected from its first 16 MiB.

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
| `format`   | `format`    | `string` | The stable lowercase identifier of the format, for example `"mp3"`. |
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
import { supportedFormats } from '@swc/anyformat-audio'

supportedFormats()
// => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyformat_audio

anyformat_audio.supported_formats()
# => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```
