# Audio metadata

Read audio properties and tags from bytes or a file path.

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

For ADTS AAC and single-channel AMR, fast mode estimates duration from the
first 64 frames if the file has more frames. Exact mode scans all frame
headers. AAC properties describe the core stream, not SBR or other decoder
extensions. A channel configuration of zero leaves the channel count unknown.

For Standard MIDI Files, the reader follows tempo changes in the first track
and uses the longest track for formats 0 and 1. Format 2 contains independent
sequences and has no single duration. MIDI does not specify a waveform codec,
sample rate, or number of audio channels. Those fields are absent.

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
  pictureIndex?: number | null
  pictures?: 'none' | 'info' | 'data' | null
  duration?: 'fast' | 'exact' | null
  maxTagBytes?: number | null
}
```

```js
import { readFile } from 'node:fs/promises'
import { readAudioInfo } from '@swc/anyfiles-audio'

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
    picture_index: int | None = None,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo
```

```python
from pathlib import Path

import anyfiles_audio

info = anyfiles_audio.read_audio_info(Path("song.mp3").read_bytes())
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
| `tags`        | `tags`          | `true`       | Read the tags. When false, skip tags and tag blocks. Only `pictureIndex` requests pictures in this case.                                                                                                                        |
| `pictureIndex` | `picture_index` | not set | Override `pictures`. Return all descriptors but include data only at this zero-based index, even if `tags` is false. |
| `pictures`    | `pictures`      | `'info'`     | `'none'` skips pictures. `'info'` reads the type, the MIME type, the description, and the size of each picture, but not its data. `'data'` also reads the data.                                                                              |
| `duration`    | `duration`      | `'fast'`     | How to find a duration that the file does not store. `'fast'` estimates it from the bitrate. `'exact'` counts the frames of the whole file. This affects ADTS, AMR, and MP3 without a Xing or VBRI header. |
| `maxTagBytes` | `max_tag_bytes` | `67108864`   | The maximum size in bytes of a tag block or a picture that the function reads into memory (64 MiB). The same limit applies separately to decoded text, normalized genre storage, and picture data, each for all the ID3v2 tags of a file together, and to the text values of an APE tag. The constant `DEFAULT_MAX_TAG_BYTES` has the default value.                                  |

`null` in Node.js and `None` in Python select the default value of an option.

### Errors

| Node.js `code`           | Python exception         | Cause                                                                                    |
| ------------------------ | ------------------------ | ---------------------------------------------------------------------------------------- |
| `ERR_UNSUPPORTED_FORMAT` | `UnsupportedFormatError` | The format is unknown, `readAudioInfo` cannot read it, or it is not in `formats`.        |
| `ERR_AUDIO_DECODE`       | `AudioDecodeError`       | The stream header is not valid, for example a FLAC file without a `STREAMINFO` block.   |
| `ERR_AUDIO_LIMIT`        | `AudioLimitError`        | A tag block, picture, or the normalized ID3v2 genres exceed `maxTagBytes`.                                   |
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
each fragment. MIDI timing requires an event scan. In exact mode, ADTS
and AMR require a full frame scan. The reader also scans an MP3 file
without a Xing or VBRI header when `duration` is `'exact'`, a chained
Ogg file: a file with streams one after the other, and an Ogg file with
more than one stream at the start, for example a video stream. A Skeleton
stream does not count. The duration of a chained file is the sum of the
durations of its streams, and each stream has a tag block. The normalized
tags come from the first stream. In a file with more than one stream at the
start, the function reads the first audio stream, and the bitrate counts
only its pages.

To fetch one cover, find its index in the `pictures` list. Read the same file
again with `readAudioInfoFile(path, { pictureIndex: index, tags: false })` or
`read_audio_info_file(path, picture_index=index, tags=False)`. Read the bytes
from `pictures[index].data`. The index is stable only for unchanged input.
An index outside the list leaves all data fields empty. Use integers from 0
through 4294967295. The reader can skip other payloads in FLAC picture blocks,
MP4 cover boxes and large plain ID3v2 frames. It can still read entire tag
blocks for encoded, compressed or interleaved pictures. Tag limits still apply.

Without an index, when `pictures` is not `'data'`, the function does not read the picture data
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
import { readAudioInfoFile } from '@swc/anyfiles-audio'

const info = await readAudioInfoFile('song.flac', { pictures: 'none' })
// => { format: 'flac', codec: 'flac', duration: 215.04, sampleRate: 44100, ... }
```

A format error is the same error as the error of `readAudioInfo`. An I/O error
is an `Error` whose `code` is the Node.js errno name, as for
[`detectFile`](/api/audio#detectfile).

### Python

```python
def read_audio_info_file(
    path: str | os.PathLike[str],
    *,
    formats: Sequence[AudioFormat] | None = None,
    tags: bool | None = True,
    picture_index: int | None = None,
    pictures: Literal["none", "info", "data"] | None = "info",
    duration: Literal["fast", "exact"] | None = "fast",
    max_tag_bytes: int | None = 67108864,
) -> AudioInfo
```

```python
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import anyfiles_audio

paths = list(Path("music").rglob("*.flac"))
with ThreadPoolExecutor() as pool:
    infos = list(pool.map(anyfiles_audio.read_audio_info_file, paths))
```

A format error raises the same exception as `read_audio_info`. An I/O error
raises the `OSError` subclass of the error, as for
[`detect_file`](/api/audio#detectfile).

## `AudioInfo`

The properties of the audio stream and the tags of an audio file.

| Node.js         | Python            | Type                  | Description                                                                                         |
| --------------- | ----------------- | --------------------- | --------------------------------------------------------------------------------------------------- |
| `format`        | `format`          | `AudioFormat`         | The format of the file.                                                                             |
| `mimeType`      | `mime_type`       | `string`              | The MIME type of the format.                                                                        |
| `codec`         | `codec`           | `AudioCodec \| null`  | The codec of the stream: `'mp2'`, `'mp3'`, `'aac'`, `'alac'`, `'flac'`, `'vorbis'`, `'opus'`, `'speex'`, `'pcm'`, `'pcm-float'`, `'alaw'`, `'ulaw'`, `'amr-nb'`, or `'amr-wb'`. |
| `duration`      | `duration`        | `number \| null`      | The duration in seconds.                                                                            |
| `durationExact` | `duration_exact`  | `boolean`             | True for a known duration, including a complete frame count. False for an estimate or an unknown duration. |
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
| `mimeType`    | `mime_type`    | `string`                | The MIME type. When the tag does not give it, the MIME type that `anyfiles` detects, or `''`.        |
| `description` | `description`  | `string`                | The description of the picture. Often empty.                                                          |
| `size`        | `size`         | `number`                | The size of the picture data in bytes.                                                                |
| `data`        | `data`         | `Buffer \| null` / `bytes \| None` | The picture data for the selected index or when `pictures` is `'data'` without an index.                                    |

### `TagBlock`

| Node.js   | Python    | Type             | Description                                                                                                                  |
| --------- | --------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `kind`    | `kind`    | `string`         | `'id3v2'`, `'id3v1'`, `'ape'`, `'vorbis-comment'`, `'mp4-ilst'`, `'riff-info'`, or `'aiff-text'`.                             |
| `version` | `version` | `string \| null` | The version of the tag format, for example `'2.4'` for ID3v2.4.                                                              |
| `entries` | `entries` | `TagEntry[]`     | The text entries: `{ key, values }` with the native key. Binary entries, for example pictures, are not in this list.        |
