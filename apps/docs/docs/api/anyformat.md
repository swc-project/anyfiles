# Any format

The `@swc/anyformat` (Node.js) and `anyformat-core` (Python) packages
identify the format of a file of any family. Use them when a file can be of
any family, for example a file that a user uploads. They replace `file-type`
in Node.js, and `python-magic` (which needs libmagic) or `filetype` in Python,
for the formats that anyformat supports.

| Language | Package          | Module           |
| -------- | ---------------- | ---------------- |
| Node.js  | `@swc/anyformat` | `@swc/anyformat` |
| Python   | `anyformat-core` | `anyformat_core` |

The package contains the detection code of every family and nothing else. To
decode, encode, or compare files, install the package of the family, for
example [`@swc/anyformat-image`](./image).

## Supported formats

`detect` returns these formats. The first extension of each format is the most
common one.

| Family | Identifier | MIME type                                                                   | Extensions            |
| ------ | ---------- | --------------------------------------------------------------------------- | --------------------- |
| Image  | `png`      | `image/png`                                                                 | `png`                 |
| Image  | `jpeg`     | `image/jpeg`                                                                | `jpg`, `jpeg`         |
| Image  | `gif`      | `image/gif`                                                                 | `gif`                 |
| Image  | `webp`     | `image/webp`                                                                | `webp`                |
| Image  | `avif`     | `image/avif`                                                                | `avif`                |
| Image  | `heic`     | `image/heic`                                                                | `heic`, `heif`        |
| Image  | `jxl`      | `image/jxl`                                                                 | `jxl`                 |
| Image  | `tiff`     | `image/tiff`                                                                | `tiff`, `tif`         |
| Image  | `bmp`      | `image/bmp`                                                                 | `bmp`                 |
| Image  | `ico`      | `image/vnd.microsoft.icon`                                                  | `ico`                 |
| Image  | `qoi`      | `image/qoi`                                                                 | `qoi`                 |
| Video  | `mp4`      | `video/mp4`                                                                 | `mp4`, `m4v`          |
| Video  | `mov`      | `video/quicktime`                                                           | `mov`, `qt`           |
| Video  | `3gp`      | `video/3gpp`                                                                | `3gp`, `3g2`          |
| Video  | `webm`     | `video/webm`                                                                | `webm`                |
| Video  | `mkv`      | `video/x-matroska`                                                          | `mkv`                 |
| Video  | `avi`      | `video/x-msvideo`                                                           | `avi`                 |
| Video  | `flv`      | `video/x-flv`                                                               | `flv`                 |
| Video  | `ts`       | `video/mp2t`                                                                | `ts`, `m2ts`, `mts`   |
| Video  | `mpg`      | `video/mpeg`                                                                | `mpg`, `mpeg`         |
| Audio  | `mp3`      | `audio/mpeg`                                                                | `mp3`                 |
| Audio  | `aac`      | `audio/aac`                                                                 | `aac`                 |
| Audio  | `m4a`      | `audio/mp4`                                                                 | `m4a`, `m4b`          |
| Audio  | `flac`     | `audio/flac`                                                                | `flac`                |
| Audio  | `wav`      | `audio/wav`                                                                 | `wav`                 |
| Audio  | `aiff`     | `audio/aiff`                                                                | `aiff`, `aif`, `aifc` |
| Audio  | `opus`     | `audio/opus`                                                                | `opus`                |
| Audio  | `ogg`      | `audio/ogg`                                                                 | `ogg`, `oga`          |
| Audio  | `midi`     | `audio/midi`                                                                | `mid`, `midi`         |
| Audio  | `amr`      | `audio/amr`                                                                 | `amr`                 |
| Font   | `ttf`      | `font/ttf`                                                                  | `ttf`                 |
| Font   | `otf`      | `font/otf`                                                                  | `otf`                 |
| Font   | `ttc`      | `font/collection`                                                           | `ttc`                 |
| Font   | `woff`     | `font/woff`                                                                 | `woff`                |
| Font   | `woff2`    | `font/woff2`                                                                | `woff2`               |
| Font   | `eot`      | `application/vnd.ms-fontobject`                                             | `eot`                 |
| PDF    | `pdf`      | `application/pdf`                                                           | `pdf`                 |
| Office | `docx`     | `application/vnd.openxmlformats-officedocument.wordprocessingml.document`   | `docx`                |
| Office | `xlsx`     | `application/vnd.openxmlformats-officedocument.spreadsheetml.sheet`         | `xlsx`                |
| Office | `pptx`     | `application/vnd.openxmlformats-officedocument.presentationml.presentation` | `pptx`                |
| Office | `odt`      | `application/vnd.oasis.opendocument.text`                                   | `odt`                 |
| Office | `ods`      | `application/vnd.oasis.opendocument.spreadsheet`                            | `ods`                 |
| Office | `odp`      | `application/vnd.oasis.opendocument.presentation`                           | `odp`                 |
| Office | `cfb`      | `application/x-cfb`                                                         | `doc`, `xls`, `ppt`   |
| Office | `rtf`      | `application/rtf`                                                           | `rtf`                 |

## How `detect` works

`detect` tries the `detect` function of each family in this order and returns
the first match: [image](./image), [video](./video), [audio](./audio),
[font](./font), [PDF](./pdf), [office](./office). The family packages use
the same detection code. For PDF files, `detect` uses the same check as `isPdf`
of the PDF family.

Some container formats belong to more than one family. For example, an ISO
BMFF file is an image (AVIF, HEIC), a video (MP4, MOV, 3GP), or audio (M4A).
The `ftyp` brands of the file select the family, and the brands of the
families do not overlap. The order makes the result stable if two families
match the same file in a later version.

`detect` reads only the leading bytes of a file and does not check the rest of
the file:

- Most formats need at most the first 1032 bytes, because a PDF header can
  start anywhere in the first 1024 bytes.
- ZIP-based office documents need the local file headers up to the entry that
  identifies the format. This is usually in the first few kilobytes.
- An audio file with an ID3v2 tag needs the whole tag and a few bytes after it.

## `detect`

Identifies the format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

`families` limits the detection to these families. The function tries them in
the order above, not in the order of `families`. An empty list matches no
file. An unknown family name is an error: `ERR_INVALID_ARG_VALUE` in Node.js
and `ValueError` in Python.

### Node.js

```ts
type Family = 'image' | 'audio' | 'video' | 'font' | 'pdf' | 'office'

function detect(
  data: Uint8Array,
  options?: { families?: readonly Family[] | null } | null,
): Promise<DetectedFile | null>
function detectSync(
  data: Uint8Array,
  options?: { families?: readonly Family[] | null } | null,
): DetectedFile | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyformat'

await detect(await readFile('photo.jpg'))
// => { family: 'image', format: 'jpeg', mimeType: 'image/jpeg', extensions: ['jpg', 'jpeg'] }

await detect(await readFile('photo.jpg'), { families: ['audio', 'video'] })
// => null
```

`detect` detects the format on the libuv thread pool. It copies only the
leading bytes that the families need, so you can change `data` after the
call. `detectSync` blocks the event loop. An argument of a wrong type rejects
the promise of `detect` and makes `detectSync` throw.

### Python

```python
Family = Literal["image", "audio", "video", "font", "pdf", "office"]

def detect(data: Buffer, *, families: Sequence[Family] | None = None) -> DetectedFile | None
```

`data` is `bytes` or any other object with the buffer protocol, for example
`bytearray` or `memoryview`.

```python
from pathlib import Path

import anyformat_core

anyformat_core.detect(Path("photo.jpg").read_bytes())
# => DetectedFile(family='image', format='jpeg', mime_type='image/jpeg', extensions=('jpg', 'jpeg'))

anyformat_core.detect(Path("photo.jpg").read_bytes(), families=["audio", "video"])
# => None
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
import { supportedFormats } from '@swc/anyformat'

supportedFormats.filter((format) => format.family === 'font').map((format) => format.format)
// => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

### Python

```python
SUPPORTED_FORMATS: tuple[DetectedFile, ...]
```

```python
import anyformat_core

[format.format for format in anyformat_core.SUPPORTED_FORMATS if format.family == "font"]
# => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```
