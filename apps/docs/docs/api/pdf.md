# PDF

[Check a header](./pdf/metadata#check-a-header) to identify a PDF and its
version. Use [the document summary](./pdf/metadata#readpdfsummary) to read
properties and count pages without loading page geometry.

The PDF family merges, splits, selects, removes, reorders, duplicates, and
rotates pages. It can also read page boxes and rotations. It leaves the
content of each page unchanged and keeps the document data that belongs to
the copied pages: outlines, links, named destinations, page labels, form
fields, optional content, and article threads. It also opens encrypted files. For these tasks, it replaces the page
operations of pdf-lib in Node.js and of pypdf in Python. See
[Page functions](/api/pdf/page-operations#page-functions).

| Language | Package             | Module              |
| -------- | ------------------- | ------------------- |
| Node.js  | `@swc/anyfiles-pdf` | `@swc/anyfiles-pdf` |
| Python   | `anyfiles-pdf`      | `anyfiles_pdf`      |

The PDF specification lets the `%PDF-M.m` header start anywhere in the first
1024 bytes of a file. The detection functions (`isPdf`, `detectVersion`, and
their variants) search that range, so they read the first 1031 bytes: a
header that starts at byte 1023 ends at byte 1030.

## Reference pages

- [PDF metadata](/api/pdf/metadata)
- [PDF page operations](/api/pdf/page-operations)
- [PDF output, encryption, and errors](/api/pdf/file-handling)

## `isPdf`

Returns `true` when `data` starts with a PDF file header.

### Node.js

```ts
function isPdf(data: Uint8Array): Promise<boolean>
function isPdfSync(data: Uint8Array): boolean
```

```js
import { readFile } from 'node:fs/promises'
import { isPdf } from '@swc/anyfiles-pdf'

await isPdf(await readFile('paper.pdf'))
// => true
```

`isPdf` reads the header on the libuv thread pool. It copies only the first
1031 bytes, so you can change `data` after the call. `isPdfSync` blocks the
event loop.

### Python

```python
def is_pdf(data: Buffer) -> bool
```

```python
from pathlib import Path

import anyfiles_pdf

anyfiles_pdf.is_pdf(Path("paper.pdf").read_bytes())
# => True
```

## `detectVersion`

Reads the version, for example `"1.7"`, from the PDF header of `data`. Returns
`null` in Node.js and `None` in Python when the first 1024 bytes of `data` do
not contain a PDF header.

### Node.js

```ts
function detectVersion(data: Uint8Array): Promise<string | null>
function detectVersionSync(data: Uint8Array): string | null
```

```js
import { readFile } from 'node:fs/promises'
import { detectVersion } from '@swc/anyfiles-pdf'

await detectVersion(await readFile('paper.pdf'))
// => '1.7'
```

`detectVersion` reads the header on the libuv thread pool. It copies only the
first 1031 bytes, so you can change `data` after the call.
`detectVersionSync` blocks the event loop.

### Python

```python
def detect_version(data: Buffer) -> str | None
```

```python
from pathlib import Path

import anyfiles_pdf

anyfiles_pdf.detect_version(Path("paper.pdf").read_bytes())
# => '1.7'
```

## `isPdfFile` and `detectVersionFile`

`isPdf` and `detectVersion` for the file at `path`. The functions read only the
first 1031 bytes of the file, not the whole file. The results are the same as
the results of `isPdf` and `detectVersion` on the bytes of the file.

### Node.js

```ts
function isPdfFile(path: string | URL): Promise<boolean>
function isPdfFileSync(path: string | URL): boolean
function detectVersionFile(path: string | URL): Promise<string | null>
function detectVersionFileSync(path: string | URL): string | null
```

```js
import { detectVersionFile } from '@swc/anyfiles-pdf'

await detectVersionFile('paper.pdf')
// => '1.7'
```

The asynchronous functions read the file on the libuv thread pool. The `Sync`
functions block the event loop. A `URL` must use the `file:` scheme.

When the file cannot be read, the asynchronous functions reject, and the `Sync`
functions throw, an `Error` with these properties:

- `code`: the Node.js errno name, for example `ENOENT`, `EACCES`, or `EISDIR`,
  or `ERR_IO` for an error that has no errno name.
- `path`: the path of the file.

### Python

```python
def is_pdf_file(path: str | os.PathLike[str]) -> bool
def detect_version_file(path: str | os.PathLike[str]) -> str | None
```

```python
import anyfiles_pdf

anyfiles_pdf.detect_version_file("paper.pdf")
# => '1.7'
```

The functions release the GIL while they read the file. When the file cannot
be read, they raise the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `isPdfStream`

Tells if a stream starts with a PDF file header. By default, the detector
checks up to 1031 bytes. Use `detectStream` for a format and MIME type or
`detectVersionStream` for the header version. All three accept the same
Node.js stream options. In Python, use `is_pdf_stream`, `detect_stream`, or
`detect_version_stream` with a seekable binary file.

### Node.js

```ts
function isPdfStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: boolean; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { isPdfStream } from '@swc/anyfiles-pdf'

const { result, stream } = await isPdfStream(createReadStream('paper.pdf'))
// result => true
// stream gives all of the bytes of paper.pdf.
```

In prefix mode the detector stops after 1031 bytes or at EOF. Read the
returned `stream` instead of the input to replay the prefix. Consume or
cancel it to release the lock on an input Web stream.

`complete` is true only if detection reached the end of the input. For
[complete mode](/api/#streams), pass `{ mode: 'complete', maxInputBytes }`
to buffer the entire input up to the specified byte limit.

### Python

```python
def is_pdf_stream(f: BinaryIO) -> bool
```

```python
import anyfiles_pdf

with open("paper.pdf", "rb") as f:
    anyfiles_pdf.is_pdf_stream(f)
    # => True
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads up to 1031 bytes, and seeks back to the recorded position. When
`f.seekable()` is false, the function raises `io.UnsupportedOperation`. For
such an object, read the first 1031 bytes and call `is_pdf`.

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from pdf-lib](../guide/node/migrate-from-pdf-lib) and
  [Migrate from pdf-merger-js](../guide/node/migrate-from-pdf-merger-js).
- Python: [Migrate from pypdf](../guide/python/migrate-from-pypdf) and
  [Migrate from PyMuPDF](../guide/python/migrate-from-pymupdf).
