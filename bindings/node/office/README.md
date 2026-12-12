# @swc/anyfiles-office

Office document processing for Node.js, written in Rust.
`@swc/anyfiles-office` identifies 8 office document formats from the leading
bytes of a file: DOCX, XLSX, PPTX, ODT, ODS, ODP, Compound File Binary (the
container of legacy DOC, XLS, and PPT files), and RTF.

For XLSX, inspect workbook metadata, scan rows or records in batches, or
edit a workbook and save a copy. The other formats support detection only.

## Install

```sh
npm install @swc/anyfiles-office
```

## Scan and edit an XLSX file

Use a scan to read rows without building an editable workbook. Sheet indexes
start at zero. Cell addresses start at one.

```js
import { scanXlsxRows, readXlsx, writeXlsxFile } from '@swc/anyfiles-office'

const rows = await scanXlsxRows('book.xlsx', { sheet: 0, formulas: 'cached' })
for await (const row of rows) console.log(row.index, row.values)

const book = await readXlsx('book.xlsx')
book.sheet(0).set('A1', 'Region')
await writeXlsxFile('copy.xlsx', book)
```

`book.hasContentEdits` flags edits that can make stored formula results
stale. The writer preserves formulas by default. It does not recalculate them.

For a large file, pass its path. Stream inputs must finish before scanning
starts. The default spool switches to disk above 4 MiB. Output streams buffer
the complete ZIP. See [XLSX processing](https://anyfiles.swc.rs/api/office#xlsx-processing).

## Detect the format of a file

```js
import { detectFile, supportedFormats } from '@swc/anyfiles-office'

await detectFile('report.docx')
// => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }

supportedFormats()
// => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

`detectFile` reads the prefix and can check the ZIP central directory.
When the format is not recognized, it returns `null`.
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
