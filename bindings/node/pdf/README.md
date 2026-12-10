# @swc/anyfiles-pdf

PDF page operations for Node.js, written in Rust. `@swc/anyfiles-pdf`
merges, splits, selects, removes, reorders, duplicates, and rotates the pages
of PDF files, and reads the page count, the page boxes, and the page
rotations. It also checks if a file is a PDF file and reads the PDF version
from the file header.

- It replaces the page operations of pdf-lib and pdf-merger-js. Each function
  takes a PDF file and returns a new PDF file. There is no document object to
  load, change, and save.
- It keeps the content of each page unchanged, and it keeps the document
  data that belongs to the copied pages: outlines, links, named
  destinations, page labels, form fields, optional content, and article
  threads.
- It opens encrypted files with the user or the owner password, and it
  writes unencrypted files.
- The asynchronous functions run on the libuv thread pool, so they do not
  block the event loop. The functions with the `Sync` suffix are the
  synchronous forms.

## Install

```sh
npm install @swc/anyfiles-pdf
```

## Merge files

```js
import { writeFile } from 'node:fs/promises'
import { mergePdfs } from '@swc/anyfiles-pdf'

await writeFile('merged.pdf', await mergePdfs(['a.pdf', 'b.pdf']))
```

The inputs can be paths or bytes. To copy only some pages of an input, or
to add a bookmark for it, pass an object:

```js
const out = await mergePdfs([
  { data: 'a.pdf', pages: { end: 3 }, outline: 'Chapter 1' },
  { data: 'b.pdf', outline: 'Chapter 2' },
])
```

## Select, remove, split, and rotate pages

Page indices are 0-based, and a negative index counts from the end.

```js
import {
  parsePageRanges, readPdfInfo, removePages, rotatePages, selectPages, splitPdf,
} from '@swc/anyfiles-pdf'

// Pages 1 to 3 and the last page, with all document data.
let out = await selectPages('in.pdf', [{ start: 0, end: 3 }, -1])

// The same pages, from text that a person typed.
const { pageCount } = await readPdfInfo('in.pdf')
out = await selectPages('in.pdf', parsePageRanges('1-3, z', { pageCount }))

// Remove the last page.
out = await removePages('in.pdf', -1)

// One file for each page.
const files = await splitPdf('in.pdf')

// Rotate all pages by 90 degrees clockwise.
out = await rotatePages('in.pdf', 90)
```

## Read the pages

```js
import { readPdfInfo } from '@swc/anyfiles-pdf'

const info = await readPdfInfo('paper.pdf')
info.pageCount // => 12
info.pages[0].width // => 612
info.pages[0].rotation // => 0
```

## Check a file

```js
import { detectVersionFile, isPdfFile } from '@swc/anyfiles-pdf'

await isPdfFile('paper.pdf')
// => true

await detectVersionFile('paper.pdf')
// => '1.7'
```

These functions read only the leading bytes of the file. When the file is
not a PDF file, `detectVersionFile` returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/pdf)
- [Migrate from pdf-lib](https://anyfiles.swc.rs/guide/node/migrate-from-pdf-lib)
- [Migrate from pdf-merger-js](https://anyfiles.swc.rs/guide/node/migrate-from-pdf-merger-js)

The migration guides also give the performance measurements.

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
and [`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
