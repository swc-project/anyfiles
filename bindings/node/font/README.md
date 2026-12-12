# @swc/anyfiles-font

Font processing for Node.js, written in Rust. `@swc/anyfiles-font`:

- Makes subsets of fonts and writes them as TrueType or OpenType (SFNT),
  WOFF, or WOFF2. It replaces subset-font.
- Reads the metadata, the Unicode coverage, and the glyphs of fonts.
- Extracts the faces of font collections (TTC).
- Identifies 6 font formats from the leading bytes of a file: TrueType and
  OpenType (TTF and OTF), font collections (TTC), WOFF, WOFF2, and Embedded
  OpenType (EOT).

The asynchronous functions run on the libuv thread pool, so they do not block
the event loop. The functions with the `Sync` suffix are the synchronous
forms.

## Install

```sh
npm install @swc/anyfiles-font
```

## Make a web font subset

Before you use this example, check that the license of `source.ttf` permits
subsetting and web distribution. See
[Check embedding permissions](https://anyfiles.swc.rs/api/font/processing#check-embedding-permissions).

```js
import { writeFile } from 'node:fs/promises'
import { openFont, planFontCoverage, subsetFont } from '@swc/anyfiles-font'

const font = await openFont('source.ttf')
const plan = await planFontCoverage(font, { text: '한글' })
if (plan.unicodeRange) {
  const data = await subsetFont(font, { ranges: plan.ranges, format: 'woff2', woff2Quality: 8 })
  await writeFile('korean.woff2', data)
}
```

Use `plan.unicodeRange` for CSS and pass `plan.fallbackText` to the next
font. Coverage checks character mappings, not shaping. WOFF2 quality ranges
from 0 to 11 and defaults to 8. Higher levels favor smaller files.

## Read a face of a font collection

```js
import { listFontFaces, openFont, readFontInfo } from '@swc/anyfiles-font'

const font = await openFont('NotoSansCJK.ttc')
const faces = await listFontFaces(font, { language: 'ko' })
const face = faces.find((f) => f.postscriptName === 'NotoSansCJKkr-Regular')?.index
if (face === undefined) throw new Error('Korean face missing')
const info = await readFontInfo(font, { face, language: 'ko' })
```

## Detect the format of a file

```js
import { detectFile } from '@swc/anyfiles-font'

await detectFile('Inter.woff2')
// => { format: 'woff2', mimeType: 'font/woff2' }
```

`detectFile` reads only the leading bytes of the file. When the format is not
recognized, it returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/font)
- [Migrate from subset-font](https://anyfiles.swc.rs/guide/node/migrate-from-subset-font)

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
[`@swc/anyfiles-audio`](https://www.npmjs.com/package/@swc/anyfiles-audio),
[`@swc/anyfiles-video`](https://www.npmjs.com/package/@swc/anyfiles-video),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
[`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf), and
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
