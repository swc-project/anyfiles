# @swc/anyfiles-image

Fast image processing for Node.js, written in Rust. `@swc/anyfiles-image`:

- Reads metadata for PNG, JPEG, GIF, WebP, and QOI.
- Decodes and encodes PNG and JPEG. It replaces pngjs and jpeg-js.
- Compares two images with the same results as pixelmatch 8.0.0, 7.2.0,
  6.0.0, or 5.3.0, and writes a diff image. It replaces pixelmatch.
- Calculates the structural similarity (SSIM) of two images. It replaces
  ssim.js.
- Computes perceptual hashes with the same results as imagehash 4.3.2.
- Extracts color palettes and named swatches, and reduces the colors of
  images, with the same results as image-q, colorthief, node-vibrant, and
  gifenc.
- Resizes and crops images.
- Identifies 11 image formats from the leading bytes of a file: PNG, JPEG,
  GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, and QOI.

Each function that reads, decodes, encodes, compares, or transforms images
has an asynchronous form that does not block the event loop, and a
synchronous form with the `Sync` suffix.

## Install

```sh
npm install @swc/anyfiles-image
```

## Plan a resize without decoding pixels

```js
import { readImageInfoFile, resizeDimensions } from '@swc/anyfiles-image'

const { width, height, frameCount } = await readImageInfoFile('animation.gif')
const size = await resizeDimensions(width, height, { width: 320 })
console.log(frameCount, size.width, size.height)
```

This calculates the new canvas size. It does not resize GIF frames. Only
PNG and JPEG support pixel decoding. For rotated images, use the dimensions
after orientation.

## Compare two screenshots

```js
import { readFile, writeFile } from 'node:fs/promises'
import { compareImages } from '@swc/anyfiles-image'

const result = await compareImages(
  await readFile('expected.png'),
  await readFile('actual.png'),
  { threshold: 0.1, diff: { format: 'png' } },
)
if (result.diffPixels > 0) await writeFile('diff.png', result.diffEncoded)
```

## Calculate the SSIM

```js
import { readFile } from 'node:fs/promises'
import { ssim } from '@swc/anyfiles-image'

const result = await ssim(await readFile('expected.png'), await readFile('actual.png'))
if (result.ssim < 0.98) throw new Error(`SSIM is ${result.ssim}`)
```

## Decode, resize, and encode

```js
import { readFile, writeFile } from 'node:fs/promises'
import { decode, encode, resize } from '@swc/anyfiles-image'

const image = await decode(await readFile('screenshot.png'))
const small = await resize(image, { width: 768, height: 768, fit: 'inside' })
await writeFile('small.jpg', await encode(small, { format: 'jpeg', quality: 90 }))
```

## Find similar images

```js
import { readFile } from 'node:fs/promises'
import { hashDistanceSync, hashImage } from '@swc/anyfiles-image'

const a = await hashImage(await readFile('a.png'), { algorithm: 'phash' })
const b = await hashImage(await readFile('b.png'), { algorithm: 'phash' })
if (hashDistanceSync(a, b) <= 8) console.log('similar images')
```

## Extract a palette

```js
import { readFile } from 'node:fs/promises'
import { extractPalette, extractSwatches } from '@swc/anyfiles-image'

const png = await readFile('photo.png')

// Five main colors, largest first.
const colors = await extractPalette(png, { colors: 5 })
console.log(colors.map((c) => c.hex))

// The swatches of node-vibrant.
const swatches = await extractSwatches(png)
console.log(swatches.Vibrant?.hex)
```

## Detect the format of a file

```js
import { detectFile } from '@swc/anyfiles-image'

await detectFile('photo.avif')
// => { format: 'avif', mimeType: 'image/avif' }
```

`detectFile` reads only the leading bytes of the file. When the format is not
recognized, it returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/image)
- [Migrate from pngjs and pixelmatch](https://anyfiles.swc.rs/guide/node/migrate-from-pngjs-and-pixelmatch)
- [Migrate from jpeg-js](https://anyfiles.swc.rs/guide/node/migrate-from-jpeg-js)
- [Migrate from ssim.js](https://anyfiles.swc.rs/guide/node/migrate-from-ssim-js)
- [Migrate from image-q](https://anyfiles.swc.rs/guide/node/migrate-from-image-q)
- [Migrate from colorthief](https://anyfiles.swc.rs/guide/node/migrate-from-colorthief)
- [Migrate from node-vibrant](https://anyfiles.swc.rs/guide/node/migrate-from-node-vibrant)
- [Migrate from gifenc](https://anyfiles.swc.rs/guide/node/migrate-from-gifenc)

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
[`@swc/anyfiles-audio`](https://www.npmjs.com/package/@swc/anyfiles-audio),
[`@swc/anyfiles-video`](https://www.npmjs.com/package/@swc/anyfiles-video),
[`@swc/anyfiles-font`](https://www.npmjs.com/package/@swc/anyfiles-font),
[`@swc/anyfiles-archive`](https://www.npmjs.com/package/@swc/anyfiles-archive),
[`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf), and
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0. The package ports code of other open source projects, for
example pixelmatch and imagehash. See `THIRD_PARTY_NOTICES.md` in the
package.
