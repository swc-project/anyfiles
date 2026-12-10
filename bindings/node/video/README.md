# @swc/anyfiles-video

Video format detection for Node.js, written in Rust. `@swc/anyfiles-video`
identifies 9 video formats from the leading bytes of a file: MP4, MOV, 3GP,
WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS.

Today the package only identifies formats.

## Install

```sh
npm install @swc/anyfiles-video
```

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
