# @swc/anyfiles-audio

Fast audio metadata for Node.js, written in Rust. `@swc/anyfiles-audio` reads
the codec, the duration, the sample rate, the channels, the bitrate, the tags,
and the pictures (cover art) of MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, Opus,
and Ogg FLAC files. It also reads properties of ADTS AAC, single-channel AMR,
and Standard MIDI Files. It does not decode audio samples.

- It replaces music-metadata for reading.
- `readAudioInfoFile` reads only the byte ranges that it needs, for example
  the headers and the tags. MIDI timing requires an event scan.
- The asynchronous functions run on the libuv thread pool, so they do not
  block the event loop. The functions with the `Sync` suffix are the
  synchronous forms.
- It identifies 10 audio formats from the leading bytes of a file: MP3, AAC
  (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, and AMR.

## Install

```sh
npm install @swc/anyfiles-audio
```

## Read the info of an audio file

```js
import { readAudioInfoFile } from '@swc/anyfiles-audio'

const info = await readAudioInfoFile('song.mp3')
info.duration // => 215.04
info.common.title // => 'Song'
info.tags.artist // => ['Artist A', 'Artist B']
```

To skip the cover art, give `{ pictures: 'none' }`. To read the info from
bytes in memory, use `readAudioInfo`.

## Load one picture

The default read returns picture descriptions. To load just the first
picture, use its zero-based index on the same, unchanged file:

```js
import { readAudioInfoFile } from '@swc/anyfiles-audio'

const info = await readAudioInfoFile('song.flac', { pictureIndex: 0, tags: false })
const cover = info.pictures[0]?.data
```

An out-of-range index returns no picture data. For ADTS and AMR, the default
duration can be an estimate. Set `duration: 'exact'` to scan all frames.

## Read many files at the same time

```js
import { readdir } from 'node:fs/promises'
import { join } from 'node:path'
import { readAudioInfoFile } from '@swc/anyfiles-audio'

const names = (await readdir('music')).filter((name) => name.endsWith('.flac'))
const infos = await Promise.all(
  names.map((name) => readAudioInfoFile(join('music', name), { pictures: 'none' })),
)
```

## Detect the format of a file

```js
import { detectFile } from '@swc/anyfiles-audio'

await detectFile('song.flac')
// => { format: 'flac', mimeType: 'audio/flac' }
```

`detectFile` reads only the leading bytes of the file. When the format is not
recognized, it returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/audio)
- [Migrate from music-metadata](https://anyfiles.swc.rs/guide/node/migrate-from-music-metadata)

The migration guide also gives the performance measurements.

## Requirements

Node.js 18 or later. npm has native addons for Linux (x64 and arm64, glibc
and musl, and armv7), macOS (x64 and arm64), Windows (x64, arm64, and x86),
Android (arm64 and armv7), and FreeBSD (x64). In other environments, use the
[WebAssembly build](https://anyfiles.swc.rs/guide/node/webassembly).

## Other anyfiles packages

anyfiles processes the file formats of the web. To identify a file of any
family, use [`@swc/anyfiles`](https://www.npmjs.com/package/@swc/anyfiles).
The other families are
[`@swc/anyfiles-image`](https://www.npmjs.com/package/@swc/anyfiles-image),
[`@swc/anyfiles-video`](https://www.npmjs.com/package/@swc/anyfiles-video),
[`@swc/anyfiles-font`](https://www.npmjs.com/package/@swc/anyfiles-font),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
[`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf), and
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
