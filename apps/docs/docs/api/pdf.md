# PDF

The PDF family reads the header of a PDF file. It finds the header and its
version. The MIME type of PDF files is `application/pdf`.

| Language | Package              | Module               |
| -------- | -------------------- | -------------------- |
| Node.js  | `@swc/anyformat-pdf` | `@swc/anyformat-pdf` |
| Python   | `anyformat-pdf`      | `anyformat_pdf`      |

The PDF specification lets the `%PDF-M.m` header start anywhere in the first
1024 bytes of a file. The functions search that range, so they read the first
1031 bytes: a header that starts at byte 1023 ends at byte 1030.

## `isPdf`

Returns `true` when `data` starts with a PDF file header.

### Node.js

```ts
function isPdf(data: Uint8Array): Promise<boolean>
function isPdfSync(data: Uint8Array): boolean
```

```js
import { readFile } from 'node:fs/promises'
import { isPdf } from '@swc/anyformat-pdf'

await isPdf(await readFile('paper.pdf'))
// => true
```

`isPdf` reads the header on the libuv thread pool. It copies only the first
1031 bytes, so you can change `data` after the call. `isPdfSync` blocks the
event loop.

### Python

```python
def is_pdf(data: bytes) -> bool
```

```python
from pathlib import Path

import anyformat_pdf

anyformat_pdf.is_pdf(Path("paper.pdf").read_bytes())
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
import { detectVersion } from '@swc/anyformat-pdf'

await detectVersion(await readFile('paper.pdf'))
// => '1.7'
```

`detectVersion` reads the header on the libuv thread pool. It copies only the
first 1031 bytes, so you can change `data` after the call.
`detectVersionSync` blocks the event loop.

### Python

```python
def detect_version(data: bytes) -> str | None
```

```python
from pathlib import Path

import anyformat_pdf

anyformat_pdf.detect_version(Path("paper.pdf").read_bytes())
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
import { detectVersionFile } from '@swc/anyformat-pdf'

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
import anyformat_pdf

anyformat_pdf.detect_version_file("paper.pdf")
# => '1.7'
```

The functions release the GIL while they read the file. When the file cannot
be read, they raise the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `isPdfStream`

Tells if a stream starts with a PDF file header. The function reads only the
first 1031 bytes of the stream.

### Node.js

```ts
function isPdfStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: boolean; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { isPdfStream } from '@swc/anyformat-pdf'

const { result, stream } = await isPdfStream(createReadStream('paper.pdf'))
// result => true
// stream gives all of the bytes of paper.pdf.
```

The function reads chunks until it has 1031 bytes, or until the input ends.
Then it calls `isPdf`. The returned `stream` gives all of the bytes of the
input, including the bytes that the function read, so use the returned stream
and not the input stream. The input can be a web `ReadableStream` or an async
iterable, for example a Node.js `Readable`. Each chunk must be a `Uint8Array`,
for example a `Buffer`.

### Python

```python
def is_pdf_stream(f: BinaryIO) -> bool
```

```python
import anyformat_pdf

with open("paper.pdf", "rb") as f:
    anyformat_pdf.is_pdf_stream(f)
    # => True
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads up to 1031 bytes, and seeks back to the recorded position. When
`f.seekable()` is false, the function raises `io.UnsupportedOperation`. For
such an object, read the first 1031 bytes and call `is_pdf`.
