# Archive

The archive family identifies archive and compression formats from the leading
bytes of a file.

| Language | Package                 | Module                  |
| -------- | ----------------------- | ----------------------- |
| Node.js  | `@swc/anyfiles-archive` | `@swc/anyfiles-archive` |
| Python   | `anyfiles-archive`      | `anyfiles_archive`      |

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
def detect(data: bytes) -> DetectedFormat | None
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
response. The function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-archive'

const { result, stream } = await detectStream(createReadStream('release.tar.gz'))
// result => { format: 'gzip', mimeType: 'application/gzip' }
// stream gives all of the bytes of release.tar.gz.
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
import anyfiles_archive

with open("release.tar.gz", "rb") as f:
    anyfiles_archive.detect_stream(f)
    # => DetectedFormat(format='gzip', mime_type='application/gzip')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and seeks back to the
recorded position. When `f.seekable()` is false, the function raises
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
def detect_prefix_len(data: bytes) -> int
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

## Read archive members

Open a ZIP, tar, or tar.gz file to list its members, read a member, or verify
the archive. Entries appear in archive order. A name selects the last member
with that name. An index selects one occurrence. ZIP supports stored and
DEFLATE data. A member stream accepts a half-open byte range and can finish
after the archive reader closes.

### Node.js

```js
import { openArchive } from '@swc/anyfiles-archive'

const archive = await openArchive('release.tar.gz')
try {
  const entries = await archive.entries()
  for (const entry of entries) console.log(entry.name, entry.size)
  const manifest = await archive.read('package.json')
  await archive.verify()
} finally {
  await archive.close()
}
```

Use `openArchiveSync`, `entriesSync`, `readSync`, `verifySync`, and
`closeSync` for synchronous access. Both open functions accept a path,
file URL, or byte array. The asynchronous function also accepts an async
iterable of byte chunks and remote objects with a bigint `size` and an async
`readAt(offset, length)` method. Both functions can borrow a Node.js file
handle and preserve its position. Readers opened on async range sources
expose asynchronous operations.

### Python

```python
from anyfiles_archive import open_archive

with open_archive("release.tar.gz") as archive:
    for entry in archive.entries():
        print(entry.name, entry.size)
    manifest = archive.read("package.json")
    archive.verify()
```

Python accepts paths, bytes, binary files, byte iterables, and objects with
a byte size and a positional `read_at(offset, length)` method. Keep borrowed
file and range sources available until their last member stream closes.
Nonseekable streams use temporary storage. Opening a tar.gz file also needs
temporary space for the expanded tar.

## Create an archive

Supply entries in the order they should appear in the archive. File and
directory paths, byte buffers, and member streams can supply the contents.
A directory path includes its descendants by default. The file writer stages
the result next to the destination and publishes it when encoding succeeds.

### Node.js

```js
import { createArchiveFile } from '@swc/anyfiles-archive'

await createArchiveFile('release.zip', [
  { name: 'dist', path: './dist' },
  { name: 'version.txt', data: Buffer.from('1.0') },
], { format: 'zip', reproducible: true })
```

Use `createArchive` to return a buffer or `createArchiveStream` for a Web
stream. Each has a synchronous form. `prepareArchive` accepts a fixed list
and returns its stored ZIP length when all member sizes are known.

### Python

```python
from anyfiles_archive import WriteEntry, create_archive_file

create_archive_file("release.zip", [
    WriteEntry("dist", path="./dist"),
    WriteEntry("version.txt", data=b"1.0"),
], format="zip", reproducible=True)
```

Use `create_archive` to return bytes or `create_archive_stream` for an
iterator of byte chunks. `prepare_archive` exposes its planned length as
`content_length` and its one-shot output through `stream()`.

## Scan entries in archive order

Use a cursor to process one member at a time. ZIP reads its directory on
demand and exposes the total entry count. A nonseekable ZIP input needs
temporary storage. For tar and tar.gz, a cursor can yield the first member
before the transport reaches EOF. The count is unknown for these formats.

### Node.js

```js
import { scanArchive } from '@swc/anyfiles-archive'

const cursor = await scanArchive(source)
for await (const entry of cursor) {
  if (entry.name === 'manifest.json' && entry.kind === 'file') {
    console.log(await new Response(await entry.stream()).json())
    break
  }
}
```

A synchronous cursor returned by `scanArchiveSync` exposes the current
member through `entry.chunksSync()`. Advancing the cursor expires that stream.
Breaking either loop closes the cursor.

### Python

```python
import json
from anyfiles_archive import scan_archive

with scan_archive(source) as cursor:
    for entry in cursor:
        if entry.name == "manifest.json" and entry.kind == "file":
            with entry.stream() as member:
                print(json.load(member))
            break
```

## Extract to a directory

Use direct extraction for a one-pass tar or tar.gz input. ZIP requires its
central directory, so a nonseekable ZIP source uses temporary storage.
Use an indexed reader to select members by name or index. The reader resolves
all selections before writing, processes each selected index once in archive
order, and accepts an empty selection.

### Node.js

```js
import { extractArchive, openArchive } from '@swc/anyfiles-archive'

await extractArchive('release.tar.gz', 'staging', { stripComponents: 1 })

const archive = await openArchive('release.zip')
try {
  await archive.extract('manifests', { entries: ['package.json'], ifExists: 'replace' })
} finally {
  await archive.close()
}
```

Use `extractArchiveSync` or the indexed reader's `extractSync` for synchronous
sources. An asynchronous transform receives a Web stream and returns a stream
or async iterable of bytes. Synchronous transforms take and return iterables.

### Python

```python
from anyfiles_archive import extract_archive, open_archive

extract_archive("release.tar.gz", "staging", strip_components=1)

with open_archive("release.zip") as archive:
    archive.extract("manifests", entries=["package.json"], if_exists="replace")
```

A Python transform receives the entry and a borrowed binary stream. Return
a readable binary object or an iterable of byte chunks.

### Destination and publication

The caller controls the destination directory tree for the entire call,
including callbacks and deferred link creation. Choose a trusted destination
path and prevent other writers from moving or replacing directories or
installing links in the tree during extraction. An existing directory is a
valid destination. Missing directories are created.

The archive itself can be untrusted. Extraction checks original and mapped
names before stripping components. It rejects absolute paths, parent
traversal, ambiguous path spellings, special files, and writes through
symlinks or Windows reparse points. Windows requires the native Node.js
binding for extraction so it can inspect reparse points. On filesystems such
as FAT or exFAT, use the native binding for exclusive publication. WASI needs
hard-link support to publish a new file with the `error` or `skip` policy.

| Node.js | Python | Behavior |
| --- | --- | --- |
| `mapEntry` | `map_entry` | Return an object with a new `name` or `mode`, an empty object to keep the entry, or false to skip it. |
| `stripComponents` | `strip_components` | Remove leading components from the mapped name. An empty result skips the entry. |
| `ifExists` | `if_exists` | Existing directories merge. For a regular file, `error` is the default. Choose `replace`, `skip`, or `keep-newer`. The last policy keeps the existing file if it is strictly newer or the member lacks a modification time. |
| `links` | `links` | `reject` is the default. Choose `skip` to omit links. With `safe`, links must resolve to selected, confined targets. A symlink can target an implied directory. A hardlink requires a regular file. |
| `permissions` | `permissions` | On POSIX, `archive` restores ordinary permission bits, `default` uses process defaults, and `executable` preserves executable intent subject to the umask. A mapped mode overrides the policy. Windows uses filesystem permissions inherited from the destination. |
| `preserveMtime` | `preserve_mtime` | Restore modification times when available. Defaults to true. Directory metadata is applied after children. |
| `transform` | `transform` | Replace the contents of each selected regular file. The extractor reads the original to EOF and applies byte limits to both the input contents and the transformed output. |

Each regular file is staged and published after its contents pass validation.
If the call fails, previously published files can remain. For example, a gzip
trailer error can arrive after several tar members have been published.

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from adm-zip](../guide/node/migrate-from-adm-zip),
  [Migrate from archiver](../guide/node/migrate-from-archiver), and
  [Migrate from node-tar](../guide/node/migrate-from-tar).
- Python:
  [Migrate from zipfile and tarfile](../guide/python/migrate-from-zipfile-and-tarfile).
