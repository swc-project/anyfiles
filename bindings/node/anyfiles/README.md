# @swc/anyfiles

File type detection for Node.js, written in Rust. `@swc/anyfiles` identifies a
file from its leading bytes and returns its family, its format, its MIME type,
and its usual file extensions. Use it, for example, to check an upload before
you process it. For the formats that anyfiles supports, it replaces
`file-type`.

It identifies these formats:

| Family  | Formats                                                        |
| ------- | -------------------------------------------------------------- |
| Image   | PNG, JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, QOI |
| Audio   | MP3, AAC (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, AMR    |
| Video   | MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, MPEG-PS      |
| Font    | TTF, OTF, TTC, WOFF, WOFF2, EOT                                |
| Archive | ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, RAR             |
| PDF     | PDF                                                            |
| Office  | DOCX, XLSX, PPTX, ODT, ODS, ODP, CFB (DOC/XLS/PPT), RTF        |

The package does not include the family processors. To decode,
encode, or compare files, install the package of the family, for example
[`@swc/anyfiles-image`](https://www.npmjs.com/package/@swc/anyfiles-image).

## Install

```sh
npm install @swc/anyfiles
```

## Detect the format of a file

```js
import { detectFile } from '@swc/anyfiles'

await detectFile('upload.bin')
// => { family: 'image', format: 'jpeg', mimeType: 'image/jpeg', extensions: ['jpg', 'jpeg'] }
```

`detectFile` reads the prefix and can check the ZIP central directory.
When the format is not recognized, it returns `null`.

## Accept only some families

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles'

await detect(await readFile('photo.jpg'), { families: ['audio', 'video'] })
// => null
```

## Detect the format of a stream

```js
import { detectStream } from '@swc/anyfiles'

const response = await fetch('https://example.com/file')
const { result, stream, complete } = await detectStream(response.body)
// result => { family: 'pdf', format: 'pdf', mimeType: 'application/pdf', extensions: ['pdf'] }
// stream gives all of the bytes of the response.
```

Use the returned `stream` instead of `response.body`. By default, detection
uses a prefix. `complete` is true only if the detector saw the end of the
input. To check the ZIP directory of an Office upload, pass
`{ mode: 'complete', maxInputBytes: 16 * 1024 * 1024 }` as the second argument.
This buffers the upload and rejects it if it exceeds 16 MiB.

`await detect(blob)` accepts a `Blob` or `File` and reads it in full. Use
`detectStream(blob.stream())` for prefix detection. `detectSync` takes bytes.

## Check what a family can do

With `@swc/anyfiles-image` installed:

```js
import { formatCapabilitiesSync } from '@swc/anyfiles'
import * as image from '@swc/anyfiles-image'

const webp = formatCapabilitiesSync(image, 'webp')
// webp.readInfo is true; webp.decode is false.
```

An unknown format or a format from another family returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/anyfiles)

## Requirements

Node.js 18 or later. npm has native addons for Linux (x64 and arm64, glibc
and musl, and armv7), macOS (x64 and arm64), Windows (x64, arm64, and x86),
Android (arm64 and armv7), and FreeBSD (x64). In other environments, use the
[WebAssembly build](https://anyfiles.swc.rs/guide/node/webassembly).

## Other anyfiles packages

Each format family also has its own package. A family package processes the
files of its family, for example:

- [`@swc/anyfiles-image`](https://www.npmjs.com/package/@swc/anyfiles-image)
  decodes, encodes, compares, resizes, and hashes PNG and JPEG images.
- [`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf)
  merges, splits, and rotates the pages of PDF files.

The other families are
[`@swc/anyfiles-audio`](https://www.npmjs.com/package/@swc/anyfiles-audio),
[`@swc/anyfiles-video`](https://www.npmjs.com/package/@swc/anyfiles-video),
[`@swc/anyfiles-font`](https://www.npmjs.com/package/@swc/anyfiles-font),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
and [`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
