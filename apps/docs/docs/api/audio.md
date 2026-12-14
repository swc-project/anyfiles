# Audio

Identify audio formats and read stream properties without decoding audio
samples. For MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, Opus, Ogg FLAC, and
Speex in Ogg, you can also read tags and pictures. For ADTS AAC and
single-channel AMR, read stream properties. For Standard MIDI Files, read
timing information. See [`readAudioInfo`](/api/audio/metadata#readaudioinfo).

| Language | Package               | Module                |
| -------- | --------------------- | --------------------- |
| Node.js  | `@swc/anyfiles-audio` | `@swc/anyfiles-audio` |
| Python   | `anyfiles-audio`      | `anyfiles_audio`      |

## Reference pages

- [Audio metadata](/api/audio/metadata)

## Supported formats

| Identifier | MIME type    | Format                                           | Read info |
| ---------- | ------------ | ------------------------------------------------ | --------- |
| `mp3`      | `audio/mpeg` | MPEG-1/2 Audio Layer III                         | Yes       |
| `aac`      | `audio/aac`  | Advanced Audio Coding in an ADTS stream          | Yes       |
| `m4a`      | `audio/mp4`  | MPEG-4 audio (`.m4a`, `.m4b`)                    | Yes       |
| `flac`     | `audio/flac` | Free Lossless Audio Codec                        | Yes       |
| `wav`      | `audio/wav`  | Waveform Audio File Format                       | Yes       |
| `aiff`     | `audio/aiff` | Audio Interchange File Format, including AIFF-C  | Yes       |
| `opus`     | `audio/opus` | Opus in an Ogg container                         | Yes       |
| `ogg`      | `audio/ogg`  | Ogg with a codec other than Opus, usually Vorbis | Yes       |
| `midi`     | `audio/midi` | Standard MIDI File                               | Yes       |
| `amr`      | `audio/amr`  | Adaptive Multi-Rate audio                        | Yes       |

`readAudioInfo` reads these tag formats: ID3v2.2, ID3v2.3, and ID3v2.4 (MP3
files, and `id3 ` chunks of WAV and AIFF files; in an MP3 file, also an
ID3v2.4 tag with a footer at the end), ID3v1 and APE (at the end of MP3
files), Vorbis comments (FLAC, Ogg Vorbis, Opus, Ogg FLAC, and Speex), the
`ilst` box of MP4 files, the `LIST` `INFO` chunk of WAV files, and the text
chunks of AIFF files.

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
import { detect } from '@swc/anyfiles-audio'

await detect(await readFile('song.flac'))
// => { format: 'flac', mimeType: 'audio/flac' }
```

`detect` detects the format on the libuv thread pool. It copies only the
bytes that it needs, so you can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: Buffer) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_audio

anyfiles_audio.detect(Path("song.flac").read_bytes())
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
import { detectFile } from '@swc/anyfiles-audio'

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
import anyfiles_audio

anyfiles_audio.detect_file("song.flac")
# => DetectedFormat(format='flac', mime_type='audio/flac')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the audio format of a stream, for example an upload or an HTTP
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
import { detectStream } from '@swc/anyfiles-audio'

const { result, stream } = await detectStream(createReadStream('song.flac'))
// result => { format: 'flac', mimeType: 'audio/flac' }
// stream gives all of the bytes of song.flac.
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
import anyfiles_audio

with open("song.flac", "rb") as f:
    anyfiles_audio.detect_stream(f)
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
while len(data) < anyfiles_audio.detect_prefix_len(data):
    chunk = f.read(anyfiles_audio.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_audio.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value can grow when more bytes are
available: it is 4096 bytes, plus the size of the ID3v2 tag when `data` starts
with an ID3v2 header. The maximum value is 16 MiB.

`detectFile` and `detectStream` read the bytes that this function asks for.
Use it to read a prefix yourself. When the tag is larger than 16 MiB, a prefix
does not reach the audio stream, so `detect` on the prefix gives no result.
`detectFile`, `detect`, and the Python `detect_stream` read the bytes after
such a tag from their offset, and give the same result as `detect` on the whole
file. The Node.js `detectStream` cannot skip the tag, so it needs the prefix
limit; use `detectFile` for such files.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: Buffer) -> int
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
import { supportedFormats } from '@swc/anyfiles-audio'

supportedFormats()
// => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyfiles_audio

anyfiles_audio.supported_formats()
# => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```

## `formatSupport`

Tells which operations are available for each format that `detect`
identifies. Node.js has the constant `formatSupport`, and Python has the
constant `FORMAT_SUPPORT`. In Node.js, the array and its entries are frozen.

| Node.js     | Python       | Type          | Description                                                                          |
| ----------- | ------------ | ------------- | ------------------------------------------------------------------------------------ |
| `format`    | `format`     | `AudioFormat` | The format identifier.                                                               |
| `mimeType`  | `mime_type`  | `string`      | The MIME type of the format.                                                         |
| `readInfo`  | `read_info`  | `boolean`     | `readAudioInfo` can read files of the format.                                        |
| `writeTags` | `write_tags` | `boolean`     | The tags of files of the format can be written. False for every format in this version. |

```js
import { formatSupport } from '@swc/anyfiles-audio'

formatSupport.filter((entry) => entry.readInfo).map((entry) => entry.format)
// => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```

```python
import anyfiles_audio

[entry.format for entry in anyfiles_audio.FORMAT_SUPPORT if entry.read_info]
# => ['mp3', 'aac', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg', 'midi', 'amr']
```

## Python type aliases

Import `AudioFormat`, `AudioCodec`, `PictureType`, `TagBlockKind`, and `TagKey`
from `anyfiles_audio` to annotate format filters, codec names, pictures, and
tags. These are string literal types, not enums.

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from music-metadata](../guide/node/migrate-from-music-metadata).
- Python: [Migrate from tinytag](../guide/python/migrate-from-tinytag) and
  [Migrate from mutagen](../guide/python/migrate-from-mutagen).
