# Audio

The audio family identifies audio formats from the leading bytes of a file.
It also reads the properties of the audio stream and the tags of MP3, M4A,
FLAC, WAV, AIFF, Ogg Vorbis, Opus, and Ogg FLAC files, without decoding the
audio. For this task, it replaces pure-Python libraries such as tinytag. See
[`readAudioInfo`](#readaudioinfo).

| Language | Package                | Module                 |
| -------- | ---------------------- | ---------------------- |
| Node.js  | `@swc/anyformat-audio` | `@swc/anyformat-audio` |
| Python   | `anyformat-audio`      | `anyformat_audio`      |

## Supported formats

| Identifier | MIME type    | Format                                           | Read info |
| ---------- | ------------ | ------------------------------------------------ | --------- |
| `mp3`      | `audio/mpeg` | MPEG-1/2 Audio Layer III                         | Yes       |
| `aac`      | `audio/aac`  | Advanced Audio Coding in an ADTS stream          | No        |
| `m4a`      | `audio/mp4`  | MPEG-4 audio (`.m4a`, `.m4b`)                    | Yes       |
| `flac`     | `audio/flac` | Free Lossless Audio Codec                        | Yes       |
| `wav`      | `audio/wav`  | Waveform Audio File Format                       | Yes       |
| `aiff`     | `audio/aiff` | Audio Interchange File Format, including AIFF-C  | Yes       |
| `opus`     | `audio/opus` | Opus in an Ogg container                         | Yes       |
| `ogg`      | `audio/ogg`  | Ogg with a codec other than Opus, usually Vorbis | Yes       |
| `midi`     | `audio/midi` | Standard MIDI File                               | No        |
| `amr`      | `audio/amr`  | Adaptive Multi-Rate audio                        | No        |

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

## `formatSupport`

Tells which operations are available for each format that `detect`
identifies. Node.js has the constant `formatSupport`, and Python has the
constant `FORMAT_SUPPORT`.

| Node.js     | Python       | Type          | Description                                                                          |
| ----------- | ------------ | ------------- | ------------------------------------------------------------------------------------ |
| `format`    | `format`     | `AudioFormat` | The format identifier.                                                               |
| `mimeType`  | `mime_type`  | `string`      | The MIME type of the format.                                                         |
| `readInfo`  | `read_info`  | `boolean`     | `readAudioInfo` can read files of the format.                                        |
| `writeTags` | `write_tags` | `boolean`     | The tags of files of the format can be written. False for every format in this version. |

```js
import { formatSupport } from '@swc/anyformat-audio'

formatSupport.filter((entry) => entry.readInfo).map((entry) => entry.format)
// => ['mp3', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg']
```

```python
import anyformat_audio

[entry.format for entry in anyformat_audio.FORMAT_SUPPORT if entry.read_info]
# => ['mp3', 'm4a', 'flac', 'wav', 'aiff', 'opus', 'ogg']
```

## `readAudioInfo`

Reads the properties of the audio stream and the tags of an audio file:
the codec, the duration, the sample rate, the channels, the bit depth, the
bitrate, the tags, and the pictures. The function detects the format with
`detect` and does not decode the audio. When `detect` finds no format, the
function also reads an MP3 file with other data between the ID3v2 tag and the
first frame, and an MPEG-4 file with another brand, for example `isom`, that
has a sound track and no video track.

A tag that is not valid does not make the function fail: the result keeps
the entries before the problem. A stream header that is not valid is a decode
error.

### Node.js

```ts
function readAudioInfo(
  data: Uint8Array,
  options?: ReadAudioInfoOptions | null,
): Promise<AudioInfo>
function readAudioInfoSync(
  data: Uint8Array,
  options?: ReadAudioInfoOptions | null,
): AudioInfo

interface ReadAudioInfoOptions {
  formats?: readonly AudioFormat[] | null
  tags?: boolean | null
  pictures?: 'none' | 'info' | 'data' | null
  duration?: 'fast' | 'exact' | null
  maxTagBytes?: number | null
}
```

```js
import { readFile } from 'node:fs/promises'
import { readAudioInfo } from '@swc/anyformat-audio'

const info = await readAudioInfo(await readFile('song.mp3'))
info.duration // => 215.04
info.common.title // => 'Song'
info.tags.artist // => ['Artist A', 'Artist B']
```

`readAudioInfo` reads the file on the libuv thread pool. It copies `data`, so
you can change `data` after the call. `readAudioInfoSync` blocks the event
loop.

### Python

```python
def read_audio_info(
    data: Buffer,
    *,
    formats: Sequence[AudioFormat] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo
```

```python
from pathlib import Path

import anyformat_audio

info = anyformat_audio.read_audio_info(Path("song.mp3").read_bytes())
info.duration  # => 215.04
info.common.title  # => 'Song'
info.tags["artist"]  # => ['Artist A', 'Artist B']
```

`data` can be any object that supports the buffer protocol. The function
releases the GIL while it reads the file, so threads can read files in
parallel.

### Options

| Node.js       | Python          | Default      | Description                                                                                                                                                                                                                                 |
| ------------- | --------------- | ------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `formats`     | `formats`       | All formats  | Accept only these formats. A file of another format fails with an unsupported-format error.                                                                                                                                                 |
| `tags`        | `tags`          | `true`       | Read the tags. When false, the result has no tags, pictures, or tag blocks, and the function does not read the tags.                                                                                                                        |
| `pictures`    | `pictures`      | `'info'`     | `'none'` skips pictures. `'info'` reads the type, the MIME type, the description, and the size of each picture, but not its data. `'data'` also reads the data.                                                                              |
| `duration`    | `duration`      | `'fast'`     | How to find a duration that the file does not store. `'fast'` estimates it from the bitrate. `'exact'` counts the frames of the whole file. Only MP3 files without a Xing or VBRI header need this; other files store the duration. |
| `maxTagBytes` | `max_tag_bytes` | `67108864`   | The maximum size in bytes of a tag block or a picture that the function reads into memory (64 MiB). A larger one is a limit error. The constant `DEFAULT_MAX_TAG_BYTES` has the default value.                                               |

`null` in Node.js and `None` in Python select the default value of an option.

### Errors

| Node.js `code`           | Python exception         | Cause                                                                                    |
| ------------------------ | ------------------------ | ---------------------------------------------------------------------------------------- |
| `ERR_UNSUPPORTED_FORMAT` | `UnsupportedFormatError` | The format is unknown, `readAudioInfo` cannot read it, or it is not in `formats`.        |
| `ERR_AUDIO_DECODE`       | `AudioDecodeError`       | The stream header is not valid, for example a FLAC file without a `STREAMINFO` block.   |
| `ERR_AUDIO_LIMIT`        | `AudioLimitError`        | A tag block or a picture is larger than `maxTagBytes`.                                   |
| `ERR_INVALID_ARG_VALUE`  | `ValueError`             | An option has a value that is not valid.                                                 |
| `ERR_INVALID_ARG_TYPE`   | `TypeError`              | An argument or an option has a wrong type.                                               |

In Node.js, the error also has a `format` property when the format is known.
In Python, the three exception classes are subclasses of `ValueError`, and
they have a `format` attribute that is the format or `None`.

## `readAudioInfoFile`

Reads the info of the audio file at `path`. The result is the same as the
result of [`readAudioInfo`](#readaudioinfo) on the bytes of the file, but the
function reads only the byte ranges that it needs: the headers and the tags,
for an Ogg file, the last page, and for a fragmented M4A file, the header of
each fragment. The size of the audio data does not change the time of the
call. The function reads the whole file only for an MP3 file
without a Xing or VBRI header when `duration` is `'exact'`, for a chained
Ogg file: a file with streams one after the other, and for an Ogg file with
more than one stream at the start, for example a video stream. A Skeleton
stream does not count. The duration of a chained file is the sum of the
durations of its streams, and each stream has a tag block. The normalized
tags come from the first stream. In a file with more than one stream at the
start, the function reads the first audio stream, and the bitrate counts
only its pages.

When `pictures` is not `'data'`, the function does not read the picture data
of FLAC and M4A files, or of an ID3v2 tag that is larger than 64 KiB. An ID3v2
tag with unsynchronisation, or with a compressed picture frame, is read
whole. In Ogg Vorbis and Opus files, a
picture is part of the comment header, so the function reads it with the
other tags.

### Node.js

```ts
function readAudioInfoFile(
  path: string | URL,
  options?: ReadAudioInfoOptions | null,
): Promise<AudioInfo>
function readAudioInfoFileSync(
  path: string | URL,
  options?: ReadAudioInfoOptions | null,
): AudioInfo
```

```js
import { readAudioInfoFile } from '@swc/anyformat-audio'

const info = await readAudioInfoFile('song.flac', { pictures: 'none' })
// => { format: 'flac', codec: 'flac', duration: 215.04, sampleRate: 44100, ... }
```

A format error is the same error as the error of `readAudioInfo`. An I/O error
is an `Error` whose `code` is the Node.js errno name, as for
[`detectFile`](#detectfile).

### Python

```python
def read_audio_info_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[AudioFormat] | None = None,
    tags: bool | None = True,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo
```

```python
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anyformat_audio

paths = list(Path("music").rglob("*.flac"))
with ThreadPoolExecutor() as pool:
    infos = list(pool.map(anyformat_audio.read_audio_info_file, paths))
```

A format error raises the same exception as `read_audio_info`. An I/O error
raises the `OSError` subclass of the error, as for
[`detect_file`](#detectfile).

## `AudioInfo`

The properties of the audio stream and the tags of an audio file.

| Node.js         | Python            | Type                  | Description                                                                                         |
| --------------- | ----------------- | --------------------- | --------------------------------------------------------------------------------------------------- |
| `format`        | `format`          | `AudioFormat`         | The format of the file.                                                                             |
| `mimeType`      | `mime_type`       | `string`              | The MIME type of the format.                                                                        |
| `codec`         | `codec`           | `AudioCodec \| null`  | The codec of the stream: `'mp2'`, `'mp3'`, `'aac'`, `'alac'`, `'flac'`, `'vorbis'`, `'opus'`, `'speex'`, `'pcm'`, `'pcm-float'`, `'alaw'`, or `'ulaw'`. |
| `duration`      | `duration`        | `number \| null`      | The duration in seconds.                                                                            |
| `durationExact` | `duration_exact`  | `boolean`             | True when the file stores the duration or the number of samples. False for an estimate from the bitrate. |
| `sampleFrames`  | `sample_frames`   | `number \| null`      | The number of samples in each channel. `null` when `durationExact` is false, and for a chained Ogg file whose streams have different sample rates. |
| `sampleRate`    | `sample_rate`     | `number \| null`      | The sample rate in Hz. For Opus, always 48000.                                                      |
| `channels`      | `channels`        | `number \| null`      | The number of channels.                                                                             |
| `bitsPerSample` | `bits_per_sample` | `number \| null`      | The number of bits of each sample, for a lossless codec.                                            |
| `bitrate`       | `bitrate`         | `number \| null`      | The average bitrate in bits per second.                                                             |
| `common`        | `common`          | `CommonTags`          | The first value of each common tag. See [Tags](#tags).                                              |
| `tags`          | `tags`            | `AudioTags`           | The normalized tags, with all of their values. See [Tags](#tags).                                   |
| `pictures`      | `pictures`        | `Picture[]`           | The pictures of every tag block, in the order of the file.                                          |
| `tagBlocks`     | `tag_blocks`      | `TagBlock[]`          | The tag blocks, with their native keys, in the order of the file.                                   |

The duration of an Ogg stream comes from the granule position of its last
page, minus the pre-skip of Opus. The reader does not decode the audio
packets, so it does not find the start position of a stream. When the
granule positions of a stream do not start at 0, for example in a stream that
an encoder wrote with a timestamp offset, the duration includes the time
before the first sample.

An MP3 file also has these fields. In Node.js, the object has
`format: 'mp3'`. In Python, the object is an `Mp3Info`, a subclass of
`AudioInfo`.

| Node.js       | Python         | Type             | Description                                                                         |
| ------------- | -------------- | ---------------- | ----------------------------------------------------------------------------------- |
| `mpegVersion` | `mpeg_version` | `string`         | `'1'`, `'2'`, or `'2.5'`.                                                           |
| `layer`       | `layer`        | `number`         | The layer: 1, 2, or 3.                                                              |
| `channelMode` | `channel_mode` | `string`         | `'stereo'`, `'joint-stereo'`, `'dual-channel'`, or `'mono'`.                        |
| `vbrHeader`   | `vbr_header`   | `string \| null` | The header in the first frame that stores the number of frames: `'xing'`, `'info'`, or `'vbri'`. |
| `encoder`     | `encoder`      | `string \| null` | The encoder in the LAME tag, for example `'LAME3.100'`.                             |

A FLAC file also has the field `md5` (Python: `FlacInfo.md5`): the MD5 hash
of the decoded audio in hexadecimal, or `null` when the encoder did not
compute it.

For an MP3 file with a LAME tag and for an M4A file with an edit list,
`sampleFrames` does not include the encoder delay and padding, so the
duration is the duration of the original audio.

In Python, the objects of `common`, `pictures`, and `tag_blocks` are made at
the first access, and `tags` returns a new `dict` at each access.

## Tags

`AudioInfo` has three views of the tags:

- `tags` maps each normalized key to all of its values, in the order of the
  file. The keys are the same for every tag format. A future function that
  writes tags will take a map of this form.
- `common` has the first value of each key, and numbers for the number
  fields. Use it when you need one value of each tag.
- `tagBlocks` has each tag block of the file with its native keys, for
  example `TIT2` for ID3v2 or `©nam` for MP4. It also has the entries that
  have no normalized key, for example `TXXX:REPLAYGAIN_TRACK_GAIN`.

When more than one block has a key, `tags` takes the values of one block, in
this order: ID3v2, Vorbis comment, and MP4; then APE; then RIFF `INFO` and
AIFF text; then ID3v1.

| Key            | `common` field (Node.js / Python) | Type      | ID3v2         | Vorbis comment           | MP4             |
| -------------- | --------------------------------- | --------- | ------------- | ------------------------ | --------------- |
| `title`        | `title`                           | `string`  | `TIT2`        | `TITLE`                  | `©nam`          |
| `artist`       | `artist`                          | `string`  | `TPE1`        | `ARTIST`                 | `©ART`          |
| `album`        | `album`                           | `string`  | `TALB`        | `ALBUM`                  | `©alb`          |
| `album-artist` | `albumArtist` / `album_artist`    | `string`  | `TPE2`        | `ALBUMARTIST`            | `aART`          |
| `track-number` | `trackNumber` / `track_number`    | `number`  | `TRCK`        | `TRACKNUMBER`            | `trkn`          |
| `track-total`  | `trackTotal` / `track_total`      | `number`  | `TRCK`        | `TRACKTOTAL`             | `trkn`          |
| `disc-number`  | `discNumber` / `disc_number`      | `number`  | `TPOS`        | `DISCNUMBER`             | `disk`          |
| `disc-total`   | `discTotal` / `disc_total`        | `number`  | `TPOS`        | `DISCTOTAL`              | `disk`          |
| `date`         | `date`                            | `string`  | `TDRC`, `TYER` | `DATE`                  | `©day`          |
| `genre`        | `genre`                           | `string`  | `TCON`        | `GENRE`                  | `©gen`, `gnre`  |
| `composer`     | `composer`                        | `string`  | `TCOM`        | `COMPOSER`               | `©wrt`          |
| `comment`      | `comment`                         | `string`  | `COMM`        | `COMMENT`, `DESCRIPTION` | `©cmt`          |
| `lyrics`       | `lyrics`                          | `string`  | `USLT`        | `LYRICS`                 | `©lyr`          |
| `compilation`  | `compilation`                     | `boolean` | `TCMP`        | `COMPILATION`            | `cpil`          |
| `bpm`          | `bpm`                             | `number`  | `TBPM`        | `BPM`                    | `tmpo`          |
| `isrc`         | `isrc`                            | `string`  | `TSRC`        | `ISRC`                   | `----:com.apple.iTunes:ISRC` |
| `copyright`    | `copyright`                       | `string`  | `TCOP`        | `COPYRIGHT`              | `cprt`          |
| `publisher`    | `publisher`                       | `string`  | `TPUB`        | `ORGANIZATION`, `LABEL`  | `----:com.apple.iTunes:LABEL` |
| `encoder`      | `encoder`                         | `string`  | `TSSE`, `TENC` | `ENCODER`               | `©too`          |

`common` also has `year`: the first four digits of `date`, as a number. The
values in `tags` are always strings: a track number of `3/12` becomes
`track-number: ['3']` and `track-total: ['12']`, and an ID3 genre reference
such as `(17)` becomes its name, `Rock`.

An MP4 file can also have keyed metadata: a `meta` box with a `keys` box, as
QuickTime writes and FFmpeg writes with `-movflags use_metadata_tags`. Its
entries in `tagBlocks` have the key names, for example
`com.apple.quicktime.title`. The names `title`, `artist`, `album`,
`album_artist`, `track`, `disc`, `date`, `year`, `creationdate`, `genre`,
`composer`, `comment`, `description`, `copyright`, `publisher`, `encoder`,
and `software`, with or without the prefix `com.apple.quicktime.`, map to the
normalized keys.

### `Picture`

| Node.js       | Python         | Type                    | Description                                                                                           |
| ------------- | -------------- | ----------------------- | ----------------------------------------------------------------------------------------------------- |
| `pictureType` | `picture_type` | `string`                | The type of ID3v2 and FLAC, for example `'front-cover'`, `'back-cover'`, `'artist'`, or `'other'`.   |
| `mimeType`    | `mime_type`    | `string`                | The MIME type. When the tag does not give it, the MIME type that `anyformat` detects, or `''`.        |
| `description` | `description`  | `string`                | The description of the picture. Often empty.                                                          |
| `size`        | `size`         | `number`                | The size of the picture data in bytes.                                                                |
| `data`        | `data`         | `Buffer \| null` / `bytes \| None` | The picture data when `pictures` is `'data'`.                                    |

### `TagBlock`

| Node.js   | Python    | Type             | Description                                                                                                                  |
| --------- | --------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `kind`    | `kind`    | `string`         | `'id3v2'`, `'id3v1'`, `'ape'`, `'vorbis-comment'`, `'mp4-ilst'`, `'riff-info'`, or `'aiff-text'`.                             |
| `version` | `version` | `string \| null` | The version of the tag format, for example `'2.4'` for ID3v2.4.                                                              |
| `entries` | `entries` | `TagEntry[]`     | The text entries: `{ key, values }` with the native key. Binary entries, for example pictures, are not in this list.        |

## Migrate from tinytag

`read_audio_info_file` replaces `TinyTag.get`. The table maps the attributes
of tinytag 2 to the fields of `AudioInfo`.

| tinytag                         | anyformat-audio                                         |
| ------------------------------- | ------------------------------------------------------- |
| `TinyTag.get(path)`             | `read_audio_info_file(path)`                            |
| `TinyTag.get(path, tags=False)` | `read_audio_info_file(path, tags=False)`                |
| `TinyTag.get(path, image=True)` | `read_audio_info_file(path, pictures="data")`           |
| `tag.title`, `tag.artist`, ...  | `info.common.title`, `info.common.artist`, ...          |
| `tag.albumartist`               | `info.common.album_artist`                              |
| `tag.track`, `tag.track_total`  | `info.common.track_number`, `info.common.track_total`   |
| `tag.disc`, `tag.disc_total`    | `info.common.disc_number`, `info.common.disc_total`     |
| `tag.year`                      | `info.common.date` (as stored) or `info.common.year`    |
| `tag.other`                     | `info.tags` and `info.tag_blocks`                       |
| `tag.images.front_cover`        | the `Picture` in `info.pictures` with `picture_type == "front-cover"` |
| `tag.duration`                  | `info.duration`                                         |
| `tag.samplerate`                | `info.sample_rate`                                      |
| `tag.channels`                  | `info.channels`                                         |
| `tag.bitdepth`                  | `info.bits_per_sample`                                  |
| `tag.bitrate` (kbit/s)          | `info.bitrate / 1000` (`bitrate` is in bit/s)           |

Some results differ from tinytag:

- For an MP3 file with a LAME tag and for an M4A file with an edit list, the
  duration does not include the encoder delay and padding.
- For Ogg Vorbis, `bitrate` is the average bitrate of the audio pages, not
  the nominal bitrate of the header. The header pages, for example a cover
  picture in the comments, are not counted.
- An unknown format raises `UnsupportedFormatError`, and a file that is not
  valid raises `AudioDecodeError`. Both are subclasses of `ValueError`.
