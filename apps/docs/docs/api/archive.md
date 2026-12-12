# Archive

The archive family identifies archive and compression formats from the leading
bytes of a file.

| Language | Package                 | Module                  |
| -------- | ----------------------- | ----------------------- |
| Node.js  | `@swc/anyfiles-archive` | `@swc/anyfiles-archive` |
| Python   | `anyfiles-archive`      | `anyfiles_archive`      |

## Reference pages

- [Read and extract archive members](/api/archive/reading)
- [Create archives](/api/archive/writing)

## Supported formats

| Identifier | MIME type                     | Format                               |
| ---------- | ----------------------------- | ------------------------------------ |
| `zip`      | `application/zip`             | ZIP archive                          |
| `tar`      | `application/x-tar`           | POSIX (ustar) or GNU tar archive     |
| `gzip`     | `application/gzip`            | gzip stream, for example a `.tar.gz` |
| `bzip2`    | `application/x-bzip2`         | bzip2 stream                         |
| `xz`       | `application/x-xz`            | XZ stream                            |
| `zstd`     | `application/zstd`            | Zstandard frame                      |
| `lz4`      | `application/x-lz4`           | LZ4 frame                            |
| `7z`       | `application/x-7z-compressed` | 7z archive                           |
| `rar`      | `application/vnd.rar`         | RAR archive, version 4 or 5          |

A ZIP-based office document, for example a DOCX, XLSX, or ODT file, is not a
`zip` archive of this family: `detect` returns `null` in Node.js and `None` in
Python for it. Use the [office family](./office) to identify it. A tar archive
that a compressor wrapped, for example a `.tar.gz` file, is identified by its
compression format.

## `detect`

Identifies the archive format of `data` from its leading bytes. Returns `null`
in Node.js and `None` in Python when the format is not recognized.
If a ZIP data descriptor stops the header scan, pass the complete file so
that detection can use the central directory to rule out XLSX.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles-archive'

await detect(await readFile('release.tar.gz'))
// => { format: 'gzip', mimeType: 'application/gzip' }
```

`detect` copies the prefix for the libuv thread pool. When a ZIP data
descriptor stops prefix detection, it checks the central directory before
returning. You can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_archive

anyfiles_archive.detect(Path("release.tar.gz").read_bytes())
# => DetectedFormat(format='gzip', mime_type='application/gzip')
```

## `detectFile`

Identifies the archive format of the file at `path`. The function reads
the prefix and may check the ZIP central directory when a data descriptor
stops prefix detection. Returns `null` in Node.js and `None` in Python when the format is not
recognized.

### Node.js

```ts
function detectFile(path: string | URL): Promise<DetectedFormat | null>
function detectFileSync(path: string | URL): DetectedFormat | null
```

```js
import { detectFile } from '@swc/anyfiles-archive'

await detectFile('release.tar.gz')
// => { format: 'gzip', mimeType: 'application/gzip' }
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
import anyfiles_archive

anyfiles_archive.detect_file("release.tar.gz")
# => DetectedFormat(format='gzip', mime_type='application/gzip')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the archive format of a stream, for example an upload or an HTTP
response. By default, the function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-archive'

const { result, stream } = await detectStream(createReadStream('release.tar.gz'))
// result => { format: 'gzip', mimeType: 'application/gzip' }
// stream gives all of the bytes of release.tar.gz.
```

In prefix mode, the function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`. When the returned
stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

The default mode uses only the requested prefix, even if the last chunk
contains more data. If `complete` is false, the detector did not see the
end of the input. A ZIP data descriptor can hide an Office document in this
case. Use `{ mode: 'complete', maxInputBytes: 16 * 1024 * 1024 }` to check the
whole file in memory. This example cancels the input and rejects with
`ERR_OUT_OF_RANGE` if the file exceeds 16 MiB. Both modes replay all bytes.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyfiles_archive

with open("release.tar.gz", "rb") as f:
    anyfiles_archive.detect_stream(f)
    # => DetectedFormat(format='gzip', mime_type='application/gzip')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the detection prefix, and checks the ZIP directory if a data descriptor
stops the header scan. It then seeks back to the recorded position.
When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles_archive.detect_prefix_len(data):
    chunk = f.read(anyfiles_archive.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_archive.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value can grow when more bytes
are available.

The value is at least 262 bytes, the end of the `magic` field of a tar header.
For a ZIP archive, the value is the value of the office family: the local file
headers up to the entry that identifies an office format, or the local file
headers and the data of up to 64 entries. The maximum value is 16 MiB.

Use this function to read a prefix. When a ZIP data descriptor stops the
header scan, a prefix can end before the central directory that file
detection uses to identify XLSX.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: bytes | bytearray | memoryview) -> int
```

## `DetectedFormat`

A format identified by `detect`.

| Node.js    | Python      | Type     | Description                                                         |
| ---------- | ----------- | -------- | ------------------------------------------------------------------- |
| `format`   | `format`    | `string` | The stable lowercase identifier of the format, for example `"zip"`. |
| `mimeType` | `mime_type` | `string` | The most common MIME type of the format.                            |

In Python, `DetectedFormat` is a final class with read-only properties, and the
type of each property is `str`.

## `supportedFormats`

Returns the identifier of each format that `detect` can return.

### Node.js

```ts
function supportedFormats(): string[]
```

```js
import { supportedFormats } from '@swc/anyfiles-archive'

supportedFormats()
// => ['zip', 'tar', 'gzip', 'bzip2', 'xz', 'zstd', 'lz4', '7z', 'rar']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyfiles_archive

anyfiles_archive.supported_formats()
# => ['zip', 'tar', 'gzip', 'bzip2', 'xz', 'zstd', 'lz4', '7z', 'rar']
```

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from adm-zip](../guide/node/migrate-from-adm-zip),
  [Migrate from archiver](../guide/node/migrate-from-archiver), and
  [Migrate from node-tar](../guide/node/migrate-from-tar).
- Python:
  [Migrate from zipfile and tarfile](../guide/python/migrate-from-zipfile-and-tarfile).
