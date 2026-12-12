# Any format

The `@swc/anyfiles` (Node.js) and `anyfiles` (Python) packages
identify the format of a file of any family. Use them when a file can be of
any family, for example a file that a user uploads. They replace `file-type`
in Node.js, and `python-magic` (which needs libmagic) or `filetype` in Python,
for the formats that anyfiles supports.

| Language | Package         | Module          |
| -------- | --------------- | --------------- |
| Node.js  | `@swc/anyfiles` | `@swc/anyfiles` |
| Python   | `anyfiles`      | `anyfiles`      |

The package contains the detection code of every family and nothing else. To
decode, encode, or compare files, install the package of the family, for
example [`@swc/anyfiles-image`](./image).

## Supported formats

`detect` returns these formats. The first extension of each format is the most
common one.

| Family  | Identifier | MIME type                                                                   | Extensions            |
| ------- | ---------- | --------------------------------------------------------------------------- | --------------------- |
| Image   | `png`      | `image/png`                                                                 | `png`                 |
| Image   | `jpeg`     | `image/jpeg`                                                                | `jpg`, `jpeg`         |
| Image   | `gif`      | `image/gif`                                                                 | `gif`                 |
| Image   | `webp`     | `image/webp`                                                                | `webp`                |
| Image   | `avif`     | `image/avif`                                                                | `avif`                |
| Image   | `heic`     | `image/heic`                                                                | `heic`, `heif`        |
| Image   | `jxl`      | `image/jxl`                                                                 | `jxl`                 |
| Image   | `tiff`     | `image/tiff`                                                                | `tiff`, `tif`         |
| Image   | `bmp`      | `image/bmp`                                                                 | `bmp`                 |
| Image   | `ico`      | `image/vnd.microsoft.icon`                                                  | `ico`                 |
| Image   | `qoi`      | `image/qoi`                                                                 | `qoi`                 |
| Video   | `mp4`      | `video/mp4`                                                                 | `mp4`, `m4v`          |
| Video   | `mov`      | `video/quicktime`                                                           | `mov`, `qt`           |
| Video   | `3gp`      | `video/3gpp`                                                                | `3gp`, `3g2`          |
| Video   | `webm`     | `video/webm`                                                                | `webm`                |
| Video   | `mkv`      | `video/x-matroska`                                                          | `mkv`                 |
| Video   | `avi`      | `video/x-msvideo`                                                           | `avi`                 |
| Video   | `flv`      | `video/x-flv`                                                               | `flv`                 |
| Video   | `ts`       | `video/mp2t`                                                                | `ts`, `m2ts`, `mts`   |
| Video   | `mpg`      | `video/mpeg`                                                                | `mpg`, `mpeg`         |
| Audio   | `mp3`      | `audio/mpeg`                                                                | `mp3`                 |
| Audio   | `aac`      | `audio/aac`                                                                 | `aac`                 |
| Audio   | `m4a`      | `audio/mp4`                                                                 | `m4a`, `m4b`          |
| Audio   | `flac`     | `audio/flac`                                                                | `flac`                |
| Audio   | `wav`      | `audio/wav`                                                                 | `wav`                 |
| Audio   | `aiff`     | `audio/aiff`                                                                | `aiff`, `aif`, `aifc` |
| Audio   | `opus`     | `audio/opus`                                                                | `opus`                |
| Audio   | `ogg`      | `audio/ogg`                                                                 | `ogg`, `oga`          |
| Audio   | `midi`     | `audio/midi`                                                                | `mid`, `midi`         |
| Audio   | `amr`      | `audio/amr`                                                                 | `amr`                 |
| Font    | `ttf`      | `font/ttf`                                                                  | `ttf`                 |
| Font    | `otf`      | `font/otf`                                                                  | `otf`                 |
| Font    | `ttc`      | `font/collection`                                                           | `ttc`                 |
| Font    | `woff`     | `font/woff`                                                                 | `woff`                |
| Font    | `woff2`    | `font/woff2`                                                                | `woff2`               |
| Font    | `eot`      | `application/vnd.ms-fontobject`                                             | `eot`                 |
| Archive | `zip`      | `application/zip`                                                           | `zip`                 |
| Archive | `tar`      | `application/x-tar`                                                         | `tar`                 |
| Archive | `gzip`     | `application/gzip`                                                          | `gz`, `tgz`           |
| Archive | `bzip2`    | `application/x-bzip2`                                                       | `bz2`, `tbz2`         |
| Archive | `xz`       | `application/x-xz`                                                          | `xz`, `txz`           |
| Archive | `zstd`     | `application/zstd`                                                          | `zst`, `tzst`         |
| Archive | `lz4`      | `application/x-lz4`                                                         | `lz4`                 |
| Archive | `7z`       | `application/x-7z-compressed`                                               | `7z`                  |
| Archive | `rar`      | `application/vnd.rar`                                                       | `rar`                 |
| PDF     | `pdf`      | `application/pdf`                                                           | `pdf`                 |
| Office  | `docx`     | `application/vnd.openxmlformats-officedocument.wordprocessingml.document`   | `docx`                |
| Office  | `xlsx`     | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`         | `xlsx`                |
| Office  | `pptx`     | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | `pptx`                |
| Office  | `odt`      | `application/vnd.oasis.opendocument.text`                                   | `odt`                 |
| Office  | `ods`      | `application/vnd.oasis.opendocument.spreadsheet`                            | `ods`                 |
| Office  | `odp`      | `application/vnd.oasis.opendocument.presentation`                           | `odp`                 |
| Office  | `cfb`      | `application/x-cfb`                                                         | `doc`, `xls`, `ppt`   |
| Office  | `rtf`      | `application/rtf`                                                           | `rtf`                 |

## How `detect` works

`detect` tries the `detect` function of each family in this order and returns
the first match: [image](./image), [video](./video), [audio](./audio),
[font](./font), [archive](./archive), [PDF](./pdf), [office](./office). The
family packages use the same detection code. For PDF files, `detect` uses the
same check as `isPdf` of the PDF family.

Some container formats belong to more than one family. For example, an ISO
BMFF file is an image (AVIF, HEIC), a video (MP4, MOV, 3GP), or audio (M4A).
The `ftyp` brands of the file select the family, and the brands of the
families do not overlap. The order makes the result stable if two families
match the same file in a later version.

A ZIP-based office document, for example a DOCX file, is also a ZIP archive.
The archive family does not identify a ZIP archive that the office family
identifies, so `detect` returns the office format. The archive family comes
before the PDF family: a tar archive of a PDF file has a PDF header in its
first 1024 bytes, and `detect` returns `tar` for it.

`detect` usually needs only the leading bytes of a file:

- Most formats need at most the first 1032 bytes, because a PDF header can
  start anywhere in the first 1024 bytes.
- ZIP-based office documents need the local file headers up to the entry that
  identifies the format. This is usually in the first few kilobytes. For
  other ZIP archives, `detect` reads the local file headers and the data of
  up to 64 entries, at most 16 MiB, to make sure that the archive is not an
  office document. If a ZIP data descriptor stops the header scan, pass the
  complete file so that detection can use the central directory.
- An audio file with an ID3v2 tag needs the whole tag and a few bytes after it.

[`detectPrefixLenSync`](#detectprefixlensync) tells how many leading bytes
`detect` needs for a file. [`detectStream`](#detectstream) uses this prefix.
[`detectFile`](#detectfile) can also seek to the ZIP central directory.

## `detect`

Identifies the format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

`families` limits the detection to these families. The function tries them in
the order above, not in the order of `families`. An empty list matches no
file. An unknown family name is an error: `ERR_INVALID_ARG_VALUE` in Node.js
and `ValueError` in Python.

### Node.js

```ts
type Family = 'image' | 'audio' | 'video' | 'font' | 'archive' | 'pdf' | 'office'

function detect(
  data: Uint8Array | import('node:buffer').Blob,
  options?: { families?: readonly Family[] | null } | null,
): Promise<DetectedFile | null>
function detectSync(
  data: Uint8Array,
  options?: { families?: readonly Family[] | null } | null,
): DetectedFile | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles'

await detect(await readFile('photo.jpg'))
// => { family: 'image', format: 'jpeg', mimeType: 'image/jpeg', extensions: ['jpg', 'jpeg'] }

await detect(await readFile('photo.jpg'), { families: ['audio', 'video'] })
// => null
```

For a `Blob` or `File`, `await detect(blob)` reads all bytes to support ZIP
central-directory checks. For a large upload, use `detectStream(blob.stream())`
for prefix detection. `detectSync` accepts bytes only.

For byte arrays, `detect` copies the prefix for the libuv thread pool. When a ZIP data
descriptor stops prefix detection, it checks the central directory before
returning. You can change `data` after the call. `detectSync` blocks the event loop. An argument of a wrong type rejects
the promise of `detect` and makes `detectSync` throw.

### Python

```python
Family = Literal["image", "audio", "video", "font", "archive", "pdf", "office"]

def detect(data: Buffer, *, families: Sequence[Family] | None = None) -> DetectedFile | None
```

`data` is `bytes` or any other object with the buffer protocol, for example
`bytearray` or `memoryview`.

```python
from pathlib import Path

import anyfiles

anyfiles.detect(Path("photo.jpg").read_bytes())
# => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))

anyfiles.detect(Path("photo.jpg").read_bytes(), families=["audio", "video"])
# => None
```

## `detectFile`

Identifies the format of the file at `path`. The function reads
the prefix and may check the ZIP central directory when a data descriptor
stops prefix detection. The `families` option applies to this check. Returns `null` in Node.js and
`None` in Python when the format is not recognized.

### Node.js

```ts
function detectFile(
  path: string | URL,
  options?: { families?: readonly Family[] | null } | null,
): Promise<DetectedFile | null>
function detectFileSync(
  path: string | URL,
  options?: { families?: readonly Family[] | null } | null,
): DetectedFile | null
```

```js
import { detectFile } from '@swc/anyfiles'

await detectFile('upload.bin')
// => { family: 'image', format: 'jpeg', mimeType: 'image/jpeg', extensions: ['jpg', 'jpeg'] }

await detectFile('upload.bin', { families: ['audio', 'video'] })
// => null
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
def detect_file(
    path: str | os.PathLike[str], *, families: Sequence[Family] | None = None
) -> DetectedFile | None
```

```python
import anyfiles

anyfiles.detect_file("upload.bin")
# => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the format of a stream, for example an upload or an HTTP response.
By default, the function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for. The `families` option
is the same as the option of `detect`. With fewer families, the function can
read fewer bytes.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: DetectOptions & import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: DetectedFile | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { detectStream } from '@swc/anyfiles'

const response = await fetch('https://example.com/file')
const { result, stream } = await detectStream(response.body)
// result => { family: 'pdf', format: 'pdf', mimeType: 'application/pdf', extensions: ['pdf'] }
// stream gives all of the bytes of the response.
```

In prefix mode, the function reads chunks until it has the bytes that `detectPrefixLenSync`
asks for, or until the input ends. Then it calls `detectSync`. The returned
`stream` gives all of the bytes of the input, including the bytes that the
function read, so use the returned stream and not the input stream. The input
can be a web `ReadableStream` or an async iterable, for example a Node.js
`Readable`. Each chunk must be a `Uint8Array`, for example a `Buffer`. When the
returned stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

The default mode uses only the requested prefix, even if the last chunk
contains more data. If `complete` is false, the detector did not see the
end of the input. A ZIP data descriptor can hide an Office document in this
case. Use `{ mode: 'complete', maxInputBytes: 16 * 1024 * 1024 }` to check the
whole file in memory. This example cancels the input and rejects with
`ERR_OUT_OF_RANGE` if the file exceeds 16 MiB. Both modes replay all bytes.

### Python

```python
def detect_stream(
    f: BinaryIO, *, families: Sequence[Family] | None = None, replay: bool = False
) -> DetectedFile | DetectionStream | None
```

```python
import anyfiles

with open("upload.bin", "rb") as f:
    anyfiles.detect_stream(f)
    # => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))
    # f.tell() is the same as before the call.
```

With `replay=False` (the default):

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the detection prefix, and checks the ZIP directory if a data descriptor
stops the header scan. It then seeks back to the recorded position.
When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles.detect_prefix_len(data):
    chunk = f.read(anyfiles.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles.detect(data)
```

For a blocking reader that cannot seek, call
`detect_stream` with `replay=True` instead:

```python
sample = anyfiles.detect_stream(f, replay=True, families=["image", "office"])
with sample.stream as replay:
    print(sample.result, sample.complete)
    save_upload(replay)
```

Read from `sample.stream` instead of `f`. It replays the prefix and reads the
rest on demand. Closing it does not close `f`. `complete` is true only if
detection observed EOF. Prefix detection can miss an Office file whose ZIP
directory is outside the prefix. A read error can leave `f` partly consumed.

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value is the largest value of
`detectPrefixLenSync` of the families in `families`. It can grow when more
bytes are available, for example for an ID3v2 tag. The maximum value is
16 MiB. When `families` is empty, the value is 0.

Use this function to read a prefix. When a ZIP data descriptor stops the
header scan, a prefix can end before the central directory that file
detection uses to identify XLSX.

### Node.js

```ts
function detectPrefixLenSync(
  data: Uint8Array,
  options?: { families?: readonly Family[] | null } | null,
): number
```

### Python

```python
def detect_prefix_len(data: Buffer, *, families: Sequence[Family] | None = None) -> int
```

## `DetectedFile`

A file format identified by `detect`, with its family.

| Node.js      | Python       | Type       | Description                                                                                                                                          |
| ------------ | ------------ | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `family`     | `family`     | `Family`   | The family of the format.                                                                                                                            |
| `format`     | `format`     | `string`   | The identifier of the format in its family, for example `"png"`. It is the same as `format` of `detect` of the family. For PDF files, it is `"pdf"`. |
| `mimeType`   | `mime_type`  | `string`   | The most common MIME type of the format.                                                                                                             |
| `extensions` | `extensions` | `string[]` | The usual file extensions of the format, without a dot, for example `["jpg", "jpeg"]`. The first extension is the most common one.                   |

Use `extensions` to check that the name of a file matches its content.

In Python, `DetectedFile` is a final class with read-only properties. The type
of `extensions` is `tuple[str, ...]`, and the type of the other properties is
`str`. Two objects with the same values are equal.


## `supportedFormats`

Every format that `detect` can return, grouped by family in the order that
`detect` tries the families. It contains every format of `supportedFormats`
of each family, and PDF. In Node.js, the array and its objects are frozen. In
Python, the constant is `SUPPORTED_FORMATS`, a tuple of `DetectedFile`.

### Node.js

```ts
const supportedFormats: readonly Readonly<DetectedFile>[]
```

```js
import { supportedFormats } from '@swc/anyfiles'

supportedFormats.filter((format) => format.family === 'font').map((format) => format.format)
// => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

### Python

```python
SUPPORTED_FORMATS: tuple[DetectedFile, ...]
```

```python
import anyfiles

[format.format for format in anyfiles.SUPPORTED_FORMATS if format.family == "font"]
# => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

## `formatCapabilitiesSync` and `format_capabilities`

Pass a family module and a format identifier. The detector does not install
or load the processor. Unknown IDs and IDs from another family return `null`
(`None`). The query checks format support, not the validity of a file.

```js
import { formatCapabilitiesSync } from '@swc/anyfiles'
import * as archive from '@swc/anyfiles-archive'

formatCapabilitiesSync(archive, 'gzip').readInfo // false
formatCapabilitiesSync(archive, 'tar.gz').create // true
```

```python
import anyfiles
import anyfiles_archive as archive

anyfiles.format_capabilities(archive, "gzip").read_info  # False
anyfiles.format_capabilities(archive, "tar.gz").create  # True
```

The result gives the `family` and `format`. `detect` says whether detection
can return that ID. For example, a gzip stream can contain a tar archive,
but detection returns `gzip`, not `tar.gz`. Do not open arbitrary gzip data
as an archive.

- `readInfo` (`read_info`) includes listing archive entries. `decode` and
  `encode` refer to image pixels. `edit` covers page edits, subsetting,
  workbook edits or tag writes. `create` covers new archives and workbooks.
- `sources` lists processing inputs: `bytes`, `path`, `stream` (can require
  spooling) or `range` (a positional reader). It excludes detection inputs.
- `streamOutput` (`stream_output`) is `incremental` for archive writers,
  `buffered` for workbook output, or `null` (`None`) without a stream writer.
