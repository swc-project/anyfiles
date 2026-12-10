# Office

The office document family identifies office document formats from the leading
bytes of a file.

| Language | Package                | Module                 |
| -------- | ---------------------- | ---------------------- |
| Node.js  | `@swc/anyfiles-office` | `@swc/anyfiles-office` |
| Python   | `anyfiles-office`      | `anyfiles_office`      |

## Supported formats

| Identifier | MIME type                                                                   | Format                                                                         |
| ---------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `docx`     | `application/vnd.openxmlformats-officedocument.wordprocessingml.document`   | Office Open XML word processing document                                       |
| `xlsx`     | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`         | Office Open XML spreadsheet                                                    |
| `pptx`     | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | Office Open XML presentation                                                   |
| `odt`      | `application/vnd.oasis.opendocument.text`                                   | OpenDocument text document                                                     |
| `ods`      | `application/vnd.oasis.opendocument.spreadsheet`                            | OpenDocument spreadsheet                                                       |
| `odp`      | `application/vnd.oasis.opendocument.presentation`                           | OpenDocument presentation                                                      |
| `cfb`      | `application/x-cfb`                                                         | Compound File Binary, the container of legacy `.doc`, `.xls`, and `.ppt` files |
| `rtf`      | `application/rtf`                                                           | Rich Text Format                                                               |

## `detect`

Identifies the office document format of `data` from its leading bytes. Returns
`null` in Node.js and `None` in Python when the format is not recognized.

For the ZIP-based formats, `data` must contain the local file headers up to the
first entry that identifies the format. Office applications write that entry
near the start of the file, so the first few kilobytes are usually enough.
If an Office file stores entry sizes in ZIP data descriptors, pass the complete
file so that detection can read the central directory.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles-office'

await detect(await readFile('report.docx'))
// => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }
```

`detect` copies the prefix for the libuv thread pool. When a ZIP data
descriptor stops prefix detection, it checks the central directory before
returning. You can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: bytes) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_office

anyfiles_office.detect(Path("report.docx").read_bytes())
# => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')
```

## `detectFile`

Identifies the office document format of the file at `path`. The function reads
the prefix and may check the ZIP central directory when a data descriptor
stops prefix detection. Returns `null` in Node.js and `None` in Python when the format is not
recognized.

### Node.js

```ts
function detectFile(path: string | URL): Promise<DetectedFormat | null>
function detectFileSync(path: string | URL): DetectedFormat | null
```

```js
import { detectFile } from '@swc/anyfiles-office'

await detectFile('report.docx')
// => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }
```

`detectFile` reads the file and detects the format on the libuv thread pool.
`detectFileSync` blocks the event loop. A `URL` must use the `file:` scheme.

When the file cannot be read, `detectFile` rejects, and `detectFileSync`
throws, an `Error` with these properties:

- `code`: the Node.js errno name, for example `ENOENT`, `EACCES`, or `EISDIR`,
  or `ERR_IO` for an error that has no errno name.
- `path`: the path of the file.

### Python

```python
def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None
```

```python
import anyfiles_office

anyfiles_office.detect_file("report.docx")
# => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the office document format of a stream, for example an upload or an
HTTP response. The function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-office'

const { result, stream } = await detectStream(createReadStream('report.docx'))
// result => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }
// stream gives all of the bytes of report.docx.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`. When the returned
stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyfiles_office

with open("report.docx", "rb") as f:
    anyfiles_office.detect_stream(f)
    # => DetectedFormat(format='docx', mime_type='application/vnd.openxmlformats-officedocument.wordprocessingml.document')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and checks the ZIP
central directory when a data descriptor stops the local header scan.
It then seeks back to the recorded position. When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles_office.detect_prefix_len(data):
    chunk = f.read(anyfiles_office.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_office.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value can grow when more bytes are
available. For a ZIP archive, it is the end of the local file headers and the
entries up to the first entry that identifies the format, so it grows as the
bytes show each next header. The value is at least 64 bytes, and the maximum
value is 16 MiB.

Use this function to read a prefix. When a ZIP data descriptor stops the
header scan, a prefix can end before the central directory that file
detection uses to identify the document.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: bytes) -> int
```

## `DetectedFormat`

A format identified by `detect`.

| Node.js    | Python      | Type     | Description                                                          |
| ---------- | ----------- | -------- | -------------------------------------------------------------------- |
| `format`   | `format`    | `string` | The stable lowercase identifier of the format, for example `"docx"`. |
| `mimeType` | `mime_type` | `string` | The most common MIME type of the format.                             |

In Python, `DetectedFormat` is a final class with read-only properties, and the
type of each property is `str`.

## `supportedFormats`

Returns the identifier of each format that `detect` can return.

### Node.js

```ts
function supportedFormats(): string[]
```

```js
import { supportedFormats } from '@swc/anyfiles-office'

supportedFormats()
// => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyfiles_office

anyfiles_office.supported_formats()
# => ['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'cfb', 'rtf']
```
