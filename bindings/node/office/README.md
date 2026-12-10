# @swc/anyfiles-office

Office document detection for Node.js, written in Rust.
`@swc/anyfiles-office` identifies 8 office document formats from the leading
bytes of a file: DOCX, XLSX, PPTX, ODT, ODS, ODP, Compound File Binary (the
container of legacy DOC, XLS, and PPT files), and RTF.

Today the package only identifies formats. More office document processing
will come later.

## Install

```sh
npm install @swc/anyfiles-office
```

## Detect the format of a file

```js
import { detectFile, supportedFormats } from '@swc/anyfiles-office'

await detectFile('report.docx')
// => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }

supportedFormats()
// => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

`detectFile` reads only the leading bytes of the file, and it can read the
ZIP central directory. When the format is not recognized, it returns `null`.
Use `detect` for bytes in memory and `detectStream` for a stream.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/office)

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
[`@swc/anyfiles-video`](https://www.npmjs.com/package/@swc/anyfiles-video),
[`@swc/anyfiles-font`](https://www.npmjs.com/package/@swc/anyfiles-font),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
and [`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf).

## License

Apache-2.0.
