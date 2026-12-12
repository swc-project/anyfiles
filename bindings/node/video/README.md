# @swc/anyfiles-video

Video metadata and format detection for Node.js, written in Rust. `@swc/anyfiles-video`
identifies 9 video formats from the leading bytes of a file: MP4, MOV, 3GP,
WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS.

Read movie and track headers from MP4, MOV, and 3GP files without decoding
frames. The other six formats support detection only.

## Install

```sh
npm install @swc/anyfiles-video
```

## Read movie and track headers

```js
import { readVideoInfoFile } from '@swc/anyfiles-video'

const movie = await readVideoInfoFile('clip.mp4')
console.log(movie.duration, movie.fastStart)
for (const track of movie.tracks) {
  if (track.handler === 'vide') console.log(track.codec, track.displayWidth, track.displayHeight)
}
```

Use `readVideoInfo` for bytes. Both functions have a `Sync` form.
Duration is in seconds. Display dimensions account for rotation. Unknown
values are `null`. A header read does not validate the media data.

## Detect the format of a file

```js
import { detectFile, supportedFormats } from '@swc/anyfiles-video'

await detectFile('clip.webm')
// => { format: 'webm', mimeType: 'video/webm' }

supportedFormats()
// => ['mp4', 'mov', '3gp', 'webm', 'mkv', 'avi', 'flv', 'ts', 'mpg']
```

`detectFile` reads only the leading bytes of the file. When the format is not
recognized, it returns `null`. Use `detect` for bytes in memory and
`detectStream` for a stream.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/video)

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
[`@swc/anyfiles-audio`](https://www.npmjs.com/package/@swc/anyfiles-audio),
[`@swc/anyfiles-font`](https://www.npmjs.com/package/@swc/anyfiles-font),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
[`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf), and
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
