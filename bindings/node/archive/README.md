# @swc/anyfiles-archive

Archive processing for Node.js, written in Rust. `@swc/anyfiles-archive`:

- Lists, reads, and extracts the members of ZIP, tar, and tar.gz archives.
  From a ZIP file, `openArchive` reads only the central directory and the
  members that you ask for. Extraction rejects unsafe member names and
  symbolic links.
- Creates ZIP, tar, and tar.gz archives, as a file, a buffer, or a stream.
- Replaces adm-zip, archiver, and node-tar for these formats.
- Identifies 9 archive and compression formats from the leading bytes of a
  file: ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, and RAR.

A ZIP-based office document, for example a DOCX file, is not a ZIP archive
for this package. Use
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office)
to identify it.

The asynchronous functions do not block the event loop. The functions with
the `Sync` suffix are the synchronous forms.

## Install

```sh
npm install @swc/anyfiles-archive
```

## Read the members of an archive

```js
import { openArchive } from '@swc/anyfiles-archive'

const archive = await openArchive('release.tar.gz')
try {
  for (const entry of await archive.entries()) console.log(entry.name, entry.size)
  const manifest = await archive.read('package.json')
} finally {
  await archive.close()
}
```

## Extract an archive

```js
import { extractArchive } from '@swc/anyfiles-archive'

await extractArchive('release.tar.gz', 'staging', { stripComponents: 1 })
```

## Create an archive

```js
import { createArchiveFile } from '@swc/anyfiles-archive'

await createArchiveFile('release.zip', [
  { name: 'dist', path: './dist' },
  { name: 'version.txt', data: Buffer.from('1.0') },
], { format: 'zip', reproducible: true })
```

## Detect the format of a file

```js
import { detectFile } from '@swc/anyfiles-archive'

await detectFile('release.tar.gz')
// => { format: 'gzip', mimeType: 'application/gzip' }
```

When the format is not recognized, `detectFile` returns `null`.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/node/getting-started)
- [API reference](https://anyfiles.swc.rs/api/archive)
- [Migrate from adm-zip](https://anyfiles.swc.rs/guide/node/migrate-from-adm-zip)
- [Migrate from archiver](https://anyfiles.swc.rs/guide/node/migrate-from-archiver)
- [Migrate from node-tar](https://anyfiles.swc.rs/guide/node/migrate-from-tar)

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
[`@swc/anyfiles-pdf`](https://www.npmjs.com/package/@swc/anyfiles-pdf), and
[`@swc/anyfiles-office`](https://www.npmjs.com/package/@swc/anyfiles-office).

## License

Apache-2.0.
