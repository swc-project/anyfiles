# PDF

The PDF family reads the header of a PDF file. It finds the header and its
version. The MIME type of PDF files is `application/pdf`.

The family also merges, splits, selects, removes, reorders, duplicates, and
rotates the pages of PDF files, and it reads the page count, the page boxes,
and the page rotations. It keeps the content of each page unchanged, and it
keeps the document data that belongs to the copied pages: outlines, links,
named destinations, page labels, form fields, optional content, and article
threads. It also opens encrypted files. For these tasks, it replaces the page
operations of pdf-lib in Node.js and of pypdf in Python. See
[Page functions](#page-functions).

| Language | Package             | Module              |
| -------- | ------------------- | ------------------- |
| Node.js  | `@swc/anyfiles-pdf` | `@swc/anyfiles-pdf` |
| Python   | `anyfiles-pdf`      | `anyfiles_pdf`      |

The PDF specification lets the `%PDF-M.m` header start anywhere in the first
1024 bytes of a file. The detection functions (`isPdf`, `detectVersion`, and
their variants) search that range, so they read the first 1031 bytes: a
header that starts at byte 1023 ends at byte 1030.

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
def is_pdf(data: bytes) -> bool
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
def detect_version(data: bytes) -> str | None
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
import { isPdfStream } from '@swc/anyfiles-pdf'

const { result, stream } = await isPdfStream(createReadStream('paper.pdf'))
// result => true
// stream gives all of the bytes of paper.pdf.
```

The function reads chunks until it has 1031 bytes, or until the input ends.
Then it calls `isPdf`. The returned `stream` gives all of the bytes of the
input, including the bytes that the function read, so use the returned stream
and not the input stream. The input can be a web `ReadableStream` or an async
iterable, for example a Node.js `Readable`. Each chunk must be a `Uint8Array`,
for example a `Buffer`. When the returned stream ends or is canceled, the
function releases its lock on an input `ReadableStream`.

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

## Page functions

The page functions read PDF files and write new PDF files. They do not
change the content of a page: the content streams, the resources, and the
annotations of each page stay as they are.

| Purpose                                        | Node.js (asynchronous / synchronous)  | Python              |
| ---------------------------------------------- | ------------------------------------- | ------------------- |
| Read the page count, boxes, and rotations      | `readPdfInfo` / `readPdfInfoSync`     | `read_pdf_info`     |
| Copy the pages of files, in order, to one file | `mergePdfs` / `mergePdfsSync`         | `merge_pdfs`        |
| Extract, reorder, reverse, or duplicate pages  | `selectPages` / `selectPagesSync`     | `select_pages`      |
| Remove pages                                   | `removePages` / `removePagesSync`     | `remove_pages`      |
| Split a file into files                        | `splitPdf` / `splitPdfSync`           | `split_pdf`         |
| Rotate pages                                   | `rotatePages` / `rotatePagesSync`     | `rotate_pages`      |
| Parse a page range that a person typed         | `parsePageRanges`                     | `parse_page_ranges` |

These functions do not draw on pages (text, images, watermarks, overlays),
change the size or the boxes of a page, make blank pages or new documents,
extract text or images, render pages, fill or flatten forms, edit metadata,
encrypt or sign the output, or write incremental updates.

### Input

Each function takes a PDF file as its bytes or as the path of the file.

- Node.js: the type `PdfSource` is a `Uint8Array` (for example a `Buffer`),
  an `ArrayBuffer`, a path `string`, or a `URL` with the `file:` scheme. A
  `URL` with another scheme fails with `ERR_INVALID_URL_SCHEME`, as in
  `fs.readFile`.
- Python: the type `PdfSource` is an object with the buffer protocol
  (`bytes`, `bytearray`, `memoryview`, `mmap`, a NumPy array), a path `str`,
  or an `os.PathLike` object, for example a `pathlib.Path`. A `bytes` object
  is always bytes, not a path: to pass a `bytes` path, use `os.fsdecode(p)`.
  A file object is not accepted and raises `TypeError`: pass `f.read()`, or
  `bio.getbuffer()` for an `io.BytesIO`.

A string is always a path, never the content of a file or a URL. A string
that starts with `%PDF`, `JVBER` (base64 of `%PDF`), `data:`, `http://`, or
`https://` fails with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`). The
message tells what to pass:

| The string                | Node.js                                                      | Python                                       |
| ------------------------- | ------------------------------------------------------------ | -------------------------------------------- |
| The content of a PDF file | The bytes of the file                                        | The bytes of the file                        |
| Base64 of a PDF file      | `Buffer.from(text, 'base64')`                                | `base64.b64decode(text)`                     |
| A data URI                | `Buffer.from(text.slice(text.indexOf(',') + 1), 'base64')`   | `base64.b64decode(text.partition(",")[2])`   |
| A URL                     | `new Uint8Array(await (await fetch(url)).arrayBuffer())`     | `urllib.request.urlopen(url).read()`         |

To pass a path that starts with one of these prefixes, write `./` in front of
it, or pass `pathToFileURL(path)` in Node.js or a `pathlib.Path` in Python.
The `data:`, `http://`, and `https://` prefixes are not case-sensitive.

A call reads each path completely into memory, as `fs.readFile` and
`open().read()` do, and closes the file before it opens the next path. It
does not map files. So a file that another process changes during the call
cannot crash the process, no file is open after the call returns, and you
can write the output to an input path. Python converts a path as `open()`
does, so a file name with surrogate escapes from `os.listdir` works.

A path that cannot be read fails with the error of the file system:

- Node.js: an `Error` (type `PdfFileError`) whose `code` is the errno name,
  for example `ENOENT`, `EACCES`, or `EISDIR`, or `ERR_IO` for an error that
  has no errno name. Its `path` property is the path of the file.
- Python: the `OSError` subclass that `open()` raises, for example
  `FileNotFoundError`, with the `filename` attribute.

In `mergePdfs` (Python: `merge_pdfs`), the error also has `input`, the index
of the input. In Python, read it with `getattr(e, "input", None)`, because
the type of the built-in `OSError` does not declare it.

In the [WebAssembly build](../guide/node/webassembly#limits), the limits of
the file functions also apply to paths.

### Asynchronous calls, threads, and memory

- In Node.js, the functions without the `Sync` suffix return a `Promise` and
  run on the libuv thread pool. They never throw: every error, also an
  argument error, rejects the promise. The `Sync` forms block the event
  loop. `parsePageRanges` is synchronous: it only parses a short string.
- The asynchronous Node.js functions copy each `Uint8Array` and
  `ArrayBuffer` input once before they start, so you can change it after
  the call. The `Sync` forms do not copy their inputs.
- The Node.js functions return a `Buffer` that is backed by an
  `ArrayBuffer`, never by a `SharedArrayBuffer`.
- In Python, the functions release the GIL while they read, parse, and
  write. Threads can run several calls in parallel. A `bytes` input is used
  without a copy. The package uses the stable ABI of Python 3.10, which has
  no buffer API, so each other buffer object (`bytearray`, `memoryview`,
  `mmap`, a NumPy array) is copied once for each call, before the GIL is
  released. The other anyfiles packages do the same.
- The peak memory of a call is about the size of its inputs plus the size of
  its outputs. `splitPdf` returns all of its outputs at the same time.
- The functions cannot be cancelled. The work of a call is linear in the
  size of its inputs.

### Options

- In Node.js, an option that is `null` or `undefined` has its default value.
  The functions read the options by name and ignore unknown names, so check
  the spelling of each option.
- In Python, the options are keyword-only arguments. An option that is
  `None` has its default value.

These options apply to each function that writes a PDF file:

| Node.js         | Python           | Default | Description                                                                                                                                                                                                                                                  |
| --------------- | ---------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `objectStreams` | `object_streams` | See text | `true` writes the objects in compressed object streams and the cross-reference table as a stream (PDF 1.5). `false` writes a classic cross-reference table. Default: with a base document, as the base document does, so a PDF/A-1 file stays without object streams; without a base document, `true`; `false` when `version` is lower than `"1.5"`. |
| `version`       | `version`        | See text | The version in the header of the output: `"1.0"` to `"1.7"`, or `"2.0"`. Default: the highest version of the inputs, and at least `"1.5"` when the output has object streams or optional content. An explicit version is always written. A version lower than `"1.5"` together with `objectStreams: true` fails with `ERR_INVALID_ARG_VALUE`. |
| `password`      | `password`       | Empty password | The password of the input. See [Encryption](#encryption). Not in `mergePdfs`: each part has its own `password`.                                                                                                                                           |

These options also apply to `mergePdfs`, `selectPages`, and `splitPdf`, which
copy pages to a new page list:

| Node.js      | Python        | Default    | Description                                                                                                                                                                                                                         |
| ------------ | ------------- | ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `outlines`   | `outlines`    | `true`     | Copy the outline items (bookmarks) that point at copied pages. In `mergePdfs`, a part that sets its own `outlines` overrides this option. `false`, with no part that sets `true`: the output has no outline items from the inputs, also with a base document. |
| `pageLabels` | `page_labels` | `true`     | `true`: each page keeps the label that it had in a labeled input. `false`: the output has no page labels, also with a base document. See [What the output contains](#data-that-belongs-to-the-copied-pages).                                                                |
| `formFields` | `form_fields` | `'rename'` | What to do when a copied form field has the same full name as a field from another input, or from another copy of the same page. `'rename'` adds `_2`, `_3`, and so on to the name of the later top-level field, so that the fields keep separate values. `'join'` makes the fields one field with the value of the first field. See [What the output contains](#data-that-belongs-to-the-copied-pages). |

### Types

- The TypeScript declarations export the types of the arguments and the
  results, for example `PdfSource`, `PageSelection`, `PageRange`, `PdfPart`,
  `PdfInput`, `PageAngles`, `PdfInfo`, and the options types. They use the
  `Buffer` type, so a TypeScript project needs `@types/node`.
- `PdfError` and `PdfFileError` describe the errors, and `PdfErrorCode` lists
  their codes. The package exports no error class: check `code`.
- In Python, `anyfiles_pdf` exports the type aliases `PdfSource`,
  `PageSelection`, `PageSelectionItem`, and `PdfPassword`. Annotate a list
  that mixes indices and slices as `list[PageSelectionItem]`, because a type
  checker infers `list[object]` for it.

## Page selections

A page selection (type `PageSelection`) selects pages in a given order.
`selectPages`, `removePages`, `rotatePages`, the parts of `mergePdfs`, and the
`ranges` of `splitPdf` take one.

- Node.js: a page index (a `number`), a `PageRange` object
  `{ start, end, step }`, or an array of them.
- Python: a page index (an `int`, or any object with `__index__`, for
  example a NumPy integer), a `slice`, or an iterable of them (a `list`, a
  `range`, a generator, a NumPy array). A generator is read once.

The rules:

- Page indices are 0-based. A negative index counts from the end: -1 is the
  last page. An index outside the document fails with `ERR_PDF_PAGE_INDEX`
  (Python: `PageIndexError`).
- In Node.js, an index must be an integer. NaN, a non-integer, or an
  infinite index fails with `ERR_INVALID_ARG_VALUE`.
- A `PageRange` (Python: a `slice`) follows the rules of a Python slice:
  `start` is included and `end` is excluded. Values outside the document
  are clamped, and a range can select no pages. `step` must not be 0.
  Defaults: `step` is 1. With a positive step, `start` is 0 and `end` is the
  page count. With a negative step, `start` is the last page and `end` is
  before the first page, so `{ step: -1 }` (Python: `slice(None, None, -1)`)
  selects all pages in reverse order.
- In Node.js, `start` and `end` are integers, `Infinity`, or `-Infinity`;
  `step` is a non-zero finite integer. Another number fails with
  `ERR_INVALID_ARG_VALUE`.
- An array (Python: an iterable) concatenates its items. A page can occur
  more than once. `{}` (Python: `slice(None)`) selects all pages.
- Python: a `tuple` raises `TypeError`, because pypdf reads `(start, end)` as
  a range. Use `slice(start, end)` for a range, or a `list` for several
  pages. A `str` raises `TypeError`: parse a text with `parse_page_ranges`.

A selection that selects no pages:

- `mergePdfs` copies nothing from that part. An empty `inputs` list, or
  inputs that give no pages, fail with `ERR_INVALID_ARG_VALUE`.
- `selectPages` and `splitPdf` fail with `ERR_INVALID_ARG_VALUE`.
- `rotatePages` and `removePages` change nothing. `removePages` that removes
  every page fails with `ERR_INVALID_ARG_VALUE`.

A document with no pages (`qpdf --empty` makes one) is valid. On such a
document, a selection that has no page index (only ranges, or an empty
array, for example `{}`, `[{}]`, `slice(None)`, `range(0)`, or the result of
`parsePageRanges('1-z')`) selects no pages and is not an error. A page index
fails with `ERR_PDF_PAGE_INDEX`. `selectPages` then writes a copy with no
pages, `splitPdf` returns an empty array, `rotatePages` and `removePages`
write the copy unchanged, and `mergePdfs` writes a document with no pages
when every input has no pages, also with `base`.

## `readPdfInfo`

Reads the version, the page count, the boxes and the rotation of each page,
and whether the file is encrypted or damaged. Rejects with `ERR_PDF_PASSWORD`
(Python: raises `PdfPasswordError`) when the password, or the empty password,
does not open the file.

### Node.js

```ts
function readPdfInfo(data: PdfSource, options?: ReadPdfInfoOptions | null): Promise<PdfInfo>
function readPdfInfoSync(data: PdfSource, options?: ReadPdfInfoOptions | null): PdfInfo

interface ReadPdfInfoOptions {
  password?: PdfPassword | null
}
```

```js
import { readPdfInfo } from '@swc/anyfiles-pdf'

const info = await readPdfInfo('paper.pdf')
info.pageCount // => 12
info.pages[0].width // => 612
info.pages[0].rotation // => 0
```

### Python

```python
def read_pdf_info(data: PdfSource, *, password: PdfPassword | None = None) -> PdfInfo
```

```python
import anyfiles_pdf

info = anyfiles_pdf.read_pdf_info("paper.pdf")
info.page_count  # => 12
info.pages[0].width  # => 612.0
info.pages[0].rotation  # => 0
```

## `PdfInfo`

The result of `readPdfInfo`.

| Node.js     | Python       | Type            | Description                                                                                                                      |
| ----------- | ------------ | --------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `version`   | `version`    | `string`        | The version of the PDF header, for example `'1.7'`.                                                                               |
| `pageCount` | `page_count` | `number`        | The number of pages: the length of `pages`.                                                                                       |
| `encrypted` | `encrypted`  | `boolean`       | True when the file has an encryption dictionary, also when the empty password opens it (a file with only an owner password).      |
| `repaired`  | `repaired`   | `boolean`       | True when the parser had to correct the cross-reference data or the page tree, because the file is damaged. See [Damaged files](#damaged-files). |
| `pages`     | `pages`      | `PdfPageInfo[]` | One item for each page, in page order, from a walk of the page tree.                                                              |

The page count is the number of pages that a walk of the page tree finds.
Every page function uses this count. The `/Count` entries of the file are
not used.

### `PdfPageInfo`

The boxes and the rotation of a page. The boxes are in user space units,
before rotation. See [Page boxes](#page-boxes).

| Node.js        | Python          | Type      | Description                                                                                                                                       |
| -------------- | --------------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `width`        | `width`         | `number`  | The width of the page as a viewer shows it, in points (1/72 inch): the width of the crop box times `userUnit`, or its height times `userUnit` when `rotation` is 90 or 270. It is not the media box width. |
| `height`       | `height`        | `number`  | The height of the page as a viewer shows it, in points. See `width`.                                                                              |
| `rotation`     | `rotation`      | `number`  | The clockwise rotation of the page: 0, 90, 180, or 270.                                                                                          |
| `mediaBox`     | `media_box`     | `PdfRect` | The media box.                                                                                                                                    |
| `cropBox`      | `crop_box`      | `PdfRect` | The crop box, intersected with the media box. Default: the media box.                                                                             |
| `bleedBox`     | `bleed_box`     | `PdfRect` | The bleed box, intersected with the media box. Default: the crop box.                                                                             |
| `trimBox`      | `trim_box`      | `PdfRect` | The trim box, intersected with the media box. Default: the crop box.                                                                              |
| `artBox`       | `art_box`       | `PdfRect` | The art box, intersected with the media box. Default: the crop box.                                                                               |
| `userUnit`     | `user_unit`     | `number`  | The size of a user space unit in points. Default: 1.                                                                                              |
| `definedBoxes` | `defined_boxes` | See text  | The boxes that the page, or a `/Pages` node above it, defines with a valid value: `'media'`, `'crop'`, `'bleed'`, `'trim'`, and `'art'`. A box that is not in it has its default value. Use it to find out, for example, whether a page has a trim box (PDF/X). Node.js: an array in this order. Python: a `frozenset`. |

### `PdfRect`

A rectangle in PDF user space: `x`, `y`, `width`, and `height`. `x` and `y`
are the lower-left corner. `width` and `height` are positive.

In Python, `PdfInfo`, `PdfPageInfo`, and `PdfRect` are frozen classes. They
compare by value and have a hash and a repr. They are not iterable.
`PdfInfo.pages` returns a new list of the same objects at each access.

## `selectPages`

Makes a copy of the document with only the selected pages, in the order of
the selection. Use it to extract, reorder, reverse, or duplicate pages. The
output keeps all [document data](#document-data-of-a-base-document).
`selectPages(data, pages)` is the same as
`mergePdfs([{ data, pages }], { base: 0 })`.

### Node.js

```ts
function selectPages(data: PdfSource, pages: PageSelection, options?: SelectPagesOptions | null): Promise<Buffer>
function selectPagesSync(data: PdfSource, pages: PageSelection, options?: SelectPagesOptions | null): Buffer

interface SelectPagesOptions {
  password?: PdfPassword | null
  outlines?: boolean | null
  pageLabels?: boolean | null
  formFields?: 'rename' | 'join' | null
  objectStreams?: boolean | null
  version?: string | null
}
```

```js
import { writeFile } from 'node:fs/promises'
import { selectPages } from '@swc/anyfiles-pdf'

// Pages 1 to 3 and the last page.
await writeFile('out.pdf', await selectPages('in.pdf', [{ start: 0, end: 3 }, -1]))
// All pages in reverse order.
const reversed = await selectPages('in.pdf', { step: -1 })
```

### Python

```python
def select_pages(
    data: PdfSource,
    pages: PageSelection,
    *,
    password: PdfPassword | None = None,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes
```

```python
from pathlib import Path

import anyfiles_pdf

# Pages 1 to 3 and the last page.
Path("out.pdf").write_bytes(anyfiles_pdf.select_pages("in.pdf", [slice(0, 3), -1]))
# All pages in reverse order.
reversed_pdf = anyfiles_pdf.select_pages("in.pdf", slice(None, None, -1))
```

## `removePages`

Removes the selected pages. The other pages keep their order and their page
labels. The output keeps all
[document data](#document-data-of-a-base-document). A page that the
selection gives twice is removed once.

### Node.js

```ts
function removePages(data: PdfSource, pages: PageSelection, options?: RemovePagesOptions | null): Promise<Buffer>
function removePagesSync(data: PdfSource, pages: PageSelection, options?: RemovePagesOptions | null): Buffer

interface RemovePagesOptions {
  password?: PdfPassword | null
  objectStreams?: boolean | null
  version?: string | null
}
```

```js
import { removePages } from '@swc/anyfiles-pdf'

// Remove the last page.
const out = await removePages(data, -1)
```

### Python

```python
def remove_pages(
    data: PdfSource,
    pages: PageSelection,
    *,
    password: PdfPassword | None = None,
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes
```

```python
# Remove the last page.
out = anyfiles_pdf.remove_pages(data, -1)
```

## `mergePdfs`

Copies the pages of the inputs, in order, to a new PDF file. An input is a
PDF file (all of its pages), or a part: the pages of a file, with options for
those pages.

### Node.js

```ts
function mergePdfs(inputs: readonly PdfInput[], options?: MergePdfsOptions | null): Promise<Buffer>
function mergePdfsSync(inputs: readonly PdfInput[], options?: MergePdfsOptions | null): Buffer

type PdfInput = PdfSource | PdfPart

interface PdfPart {
  data: PdfSource
  pages?: PageSelection | null
  rotate?: number | null
  rotateMode?: 'add' | 'set' | null
  password?: PdfPassword | null
  outline?: string | null
  outlines?: boolean | null
  separate?: boolean | null
}

interface MergePdfsOptions {
  base?: number | null
  outlines?: boolean | null
  pageLabels?: boolean | null
  formFields?: 'rename' | 'join' | null
  objectStreams?: boolean | null
  version?: string | null
}
```

```js
import { writeFile } from 'node:fs/promises'
import { mergePdfs } from '@swc/anyfiles-pdf'

await writeFile('merged.pdf', await mergePdfs(['a.pdf', 'b.pdf']))

// Insert a file after page 2 of a document, and keep the document's data.
const out = await mergePdfs(
  [{ data: doc, pages: { end: 2 } }, insert, { data: doc, pages: { start: 2 } }],
  { base: 0 },
)
```

`inputs` must be an array. A `PdfPart` is a plain object with a `data`
property.

### Python

```python
def merge_pdfs(
    inputs: Iterable[PdfSource | PdfPart],
    *,
    base: SupportsIndex | None = None,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes

class PdfPart:
    def __init__(
        self,
        data: PdfSource,
        *,
        pages: PageSelection | None = None,
        rotate: SupportsIndex | None = 0,
        rotate_mode: Literal["add", "set"] | None = "add",
        password: PdfPassword | None = None,
        outline: str | None = None,
        outlines: bool | None = None,
        separate: bool | None = False,
    ) -> None
```

```python
from pathlib import Path

import anyfiles_pdf
from anyfiles_pdf import PdfPart

Path("merged.pdf").write_bytes(anyfiles_pdf.merge_pdfs(["a.pdf", "b.pdf"]))

# Insert a file after page 2 of a document, and keep the document's data.
out = anyfiles_pdf.merge_pdfs(
    [PdfPart(doc, pages=slice(0, 2)), insert, PdfPart(doc, pages=slice(2, None))],
    base=0,
)
```

`inputs` is an iterable of sources and parts, for example a `list`. A single
`str`, `bytes`, buffer, or `os.PathLike` raises `TypeError`: to copy the
pages of one file, use `select_pages`, or pass `[data]`.

`PdfPart` is a frozen class. Its constructor checks the types, the tuple
rule, and the angle, and raises `TypeError` or `ValueError` at once; these
errors have no `input`, because the part is not in a list yet. It converts
`pages` to a list, so a generator is read once. Its properties return the
values; `data` returns the object that was given, not a copy, and `pages`
returns a `list` of `int` and `slice` items, or `None`. The part keeps a
reference to `data`, but not a buffer export, so you can still resize a
`bytearray` after you make the part.

### `PdfPart`

| Node.js      | Python        | Default        | Description                                                                                                                                                                                                                                                  |
| ------------ | ------------- | -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `data`       | `data`        | Required       | The PDF file.                                                                                                                                                                                                                                                |
| `pages`      | `pages`       | All pages      | The pages to copy, in order. See [Page selections](#page-selections).                                                                                                                                                                                         |
| `rotate`     | `rotate`      | `0`            | An angle in degrees, clockwise, a multiple of 90.                                                                                                                                                                                                             |
| `rotateMode` | `rotate_mode` | `'add'`        | `'add'` turns each copied page by `rotate` in addition to its current rotation. `'set'` sets the rotation of each copied page to `rotate`.                                                                                                                    |
| `password`   | `password`    | See text       | The password of `data`. It applies to every part with the same source, so give it once. Default: the password that another part with the same source gives, or the empty password. Two parts of one source with two different passwords fail with `ERR_INVALID_ARG_VALUE`. |
| `outline`    | `outline`     | `null`         | Add an outline item (bookmark) with this title that points at the first copied page of this part. The outline items of `data` that are copied with this part become its children.                                                                         |
| `outlines`   | `outlines`    | The option     | Copy the outline items of `data` with this part. A value here overrides the `outlines` option. For the base document, only the value of `inputs[base]` counts: `false` removes the outline of the base document; on the other parts of the base document it has no effect. |
| `separate`   | `separate`    | `false`        | `true`: the part is a separate copy of its source. See [Repeated sources](#repeated-sources).                                                                                                                                                                 |

### `base`

`base` is the index in `inputs` of the base document. A negative index counts
from the end, as in Python. An index that is not in `inputs` fails with
`ERR_INVALID_ARG_VALUE`. Default: `null` (Python: `None`).

- With `base`, the output keeps all of the
  [document data](#document-data-of-a-base-document) of the base document,
  as `selectPages` does, and adds the pages of the other inputs to it. Also
  the embedded files, the JavaScript, the open action, and the structure tree
  of the base document stay. No option copies only its document information
  and XMP metadata.
- `inputs[base]` is always part of the base document. When it is not
  `separate`, each other part of the same source that is not `separate` is
  part of the base document too. When it is `separate`, no other part is.
- Without `base`, the output is a new document. It has only the
  [data that belongs to the copied pages](#data-that-belongs-to-the-copied-pages).

A part with no pages makes a source the base document without a copy of a
page from it:

```js
const out = await mergePdfs([{ data, pages: [] }, other, { data, pages: [3, 1] }], { base: 0 })
```

```python
out = anyfiles_pdf.merge_pdfs([PdfPart(data, pages=[]), other, PdfPart(data, pages=[3, 1])], base=0)
```

### Repeated sources

The functions read and parse each source once. Two parts have the same
source when their `data` is the same object (Node.js: the same `Uint8Array`
or `ArrayBuffer`; Python: `is`), or the same path after it is made absolute.
The `.` and `..` segments are removed, as `path.resolve` and
`os.path.abspath` do, but symbolic links are not resolved, so `in.pdf`,
`./in.pdf`, and `dir/../in.pdf` are the same source. Different buffer
objects are different sources, also when their bytes are equal.

The copies of the pages of one source share their content streams and
resources in the output.

- The parts of one source that are not `separate` share one copy of its
  outline and its named destinations, and links point at the first
  occurrence of a page. The form widgets of a second or later occurrence of
  a page follow `formFields`.
- A part with `separate: true` is handled as another file: its outline goes
  under its own `outline` item (or at the top level when it has none), and
  its links, named destinations, and form fields refer to its own pages. The
  file is still read and parsed once, and the content streams and resources
  are still shared.

To repeat a whole file as independent copies, as pypdf `append` called twice
does, set `separate` on each part.

## `splitPdf`

Splits a PDF file into new PDF files: one file for each selection of
`ranges`, one file for each `every` pages, or by default one file for each
page.

### Node.js

```ts
function splitPdf(data: PdfSource, options?: SplitPdfOptions | null): Promise<Buffer[]>
function splitPdfSync(data: PdfSource, options?: SplitPdfOptions | null): Buffer[]

interface SplitPdfOptions {
  ranges?: readonly PageSelection[] | null
  every?: number | null
  password?: PdfPassword | null
  documentData?: boolean | null
  outlines?: boolean | null
  pageLabels?: boolean | null
  formFields?: 'rename' | 'join' | null
  objectStreams?: boolean | null
  version?: string | null
}
```

```js
import { writeFile } from 'node:fs/promises'
import { splitPdf } from '@swc/anyfiles-pdf'

const files = await splitPdf('in.pdf')
await Promise.all(files.map((f, i) => writeFile(`page-${i + 1}.pdf`, f)))

// Pages 1 to 3, and pages 4 and 6.
const [first, second] = await splitPdf('in.pdf', { ranges: [{ end: 3 }, [3, 5]] })
```

### Python

```python
def split_pdf(
    data: PdfSource,
    *,
    ranges: Iterable[PageSelection] | None = None,
    every: SupportsIndex | None = None,
    password: PdfPassword | None = None,
    document_data: bool | None = False,
    outlines: bool | None = True,
    page_labels: bool | None = True,
    form_fields: Literal["rename", "join"] | None = "rename",
    object_streams: bool | None = None,
    version: str | None = None,
) -> list[bytes]
```

```python
from pathlib import Path

import anyfiles_pdf

for i, f in enumerate(anyfiles_pdf.split_pdf("in.pdf")):
    Path(f"page-{i + 1}.pdf").write_bytes(f)

# Pages 1 to 3, and pages 4 and 6.
first, second = anyfiles_pdf.split_pdf("in.pdf", ranges=[slice(0, 3), [3, 5]])
```

### Split options

| Node.js        | Python          | Default         | Description                                                                                                                                                                                                                         |
| -------------- | --------------- | --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ranges`       | `ranges`        | One file a page | One output file for each selection. Each selection must select one page or more, and the list must not be empty. Python: a `tuple` raises `TypeError`, because `ranges=(0, 3)` would give two one-page files where a pypdf user means pages 0 to 2. |
| `every`        | `every`         | `null`          | One output file for each `every` pages, in order. The last file can have fewer pages. It must be a positive integer. Do not set it together with `ranges`.                                                                          |
| `documentData` | `document_data` | `false`         | `true`: each output is `selectPages` of the input, with all of its document data, also the embedded files, so each output repeats them. `false`: each output is a new document with only the data that belongs to its pages, as `mergePdfs` without `base` makes. |

## `rotatePages`

Rotates pages clockwise. Each angle is in degrees and a multiple of 90. The
function changes only the rotation attribute (`/Rotate`) of the pages, not
their content. The output keeps all
[document data](#document-data-of-a-base-document).

`angles` is one of these:

- One angle for the pages of the `pages` option, or for all pages when
  `pages` is not set. A page that `pages` gives twice is rotated once.
- A map from a page index to the angle of that page. Node.js: a `Map`, or an
  object such as `{ 0: 90, 3: 180 }`. Python: a `Mapping`, for example a
  `dict`. A key can be negative.
- An array (Python: a sequence) whose item `i` is the angle of page `i`.
  `null` and `undefined` (Python: `None`), and holes in a JavaScript array,
  leave a page unchanged. The array can be longer than the page count only
  with such items past the end; a number there fails with
  `ERR_PDF_PAGE_INDEX`, whose `page` is the index of the first number past
  the end.

With a map or an array, `pages` must not be set, or the function fails with
`ERR_INVALID_ARG_VALUE`. Two keys of a map for the same page, for example
`3` and `-1` on 4 pages, fail with `ERR_INVALID_ARG_VALUE`.

### Node.js

```ts
function rotatePages(data: PdfSource, angles: PageAngles, options?: RotatePagesOptions | null): Promise<Buffer>
function rotatePagesSync(data: PdfSource, angles: PageAngles, options?: RotatePagesOptions | null): Buffer

type PageAngles =
  | number
  | readonly (number | null | undefined)[]
  | Readonly<Record<number, number>>
  | ReadonlyMap<number, number>

interface RotatePagesOptions {
  pages?: PageSelection | null
  mode?: 'add' | 'set' | null
  password?: PdfPassword | null
  objectStreams?: boolean | null
  version?: string | null
}
```

```js
import { readPdfInfo, rotatePages } from '@swc/anyfiles-pdf'

// Rotate the landscape pages to portrait.
const info = await readPdfInfo(data)
const landscape = info.pages.flatMap((p, i) => (p.width > p.height ? [i] : []))
const out = await rotatePages(data, 90, { pages: landscape })

// Rotate pages by different angles in one pass (a document with 10 pages).
const out2 = await rotatePages(data, { 0: 90, 3: 180, [-1]: -90 })
```

The overloads of the declarations reject `pages` together with a map or an
array at compile time. A key of an object that is not an integer fails with
`ERR_INVALID_ARG_VALUE`; for a pdf-lib `degrees()` object, the message says
to pass its `angle`. An angle that is not a number fails with
`ERR_INVALID_ARG_TYPE`.

### Python

```python
def rotate_pages(
    data: PdfSource,
    angles: SupportsIndex | Mapping[int, SupportsIndex] | Sequence[SupportsIndex | None],
    *,
    pages: PageSelection | None = None,
    mode: Literal["add", "set"] | None = "add",
    password: PdfPassword | None = None,
    object_streams: bool | None = None,
    version: str | None = None,
) -> bytes
```

```python
import anyfiles_pdf

# Rotate the landscape pages to portrait.
info = anyfiles_pdf.read_pdf_info(data)
landscape = [i for i, p in enumerate(info.pages) if p.width > p.height]
out = anyfiles_pdf.rotate_pages(data, 90, pages=landscape)

# Rotate pages by different angles in one pass (a document with 10 pages).
out2 = anyfiles_pdf.rotate_pages(data, {0: 90, 3: 180, -1: -90})
```

An angle can be any object with `__index__`. A key of a mapping must have
`__index__`, or the function raises `TypeError`.

### Rotation

- `mode: 'add'` (the default) turns each page by its angle in addition to its
  current rotation. `mode: 'set'` sets the rotation of each page to its
  angle. The result is normalized to 0, 90, 180, or 270 and written as an
  integer `/Rotate` on the page.
- An angle that is not a multiple of 90 fails with `ERR_INVALID_ARG_VALUE`
  (Python: `ValueError`).
- The functions read a `/Rotate` value of an input, an integer or a real
  number, as PDFium (Chrome) does: they divide it by 90 with truncation
  toward zero. So 80 and -45 are read as 0, 135 as 90, and 90.0 as 90. qpdf
  and pikepdf read such values in other ways.
- A page object that the page tree of the input lists more than once (a page
  that two `/Pages` nodes share) stays one object in the output of
  `rotatePages`, so all of its occurrences show the same rotation. The angle
  of its first occurrence that `angles` gives applies; the angles of the
  other occurrences are ignored.

## `parsePageRanges`

Parses a page selection that a person typed, with 1-based page numbers, for
example `"1-3, 5, 8-"`, to a 0-based selection. The result is an array
(Python: a `list`) that the other page functions take as `pages`. Throws
`ERR_INVALID_ARG_VALUE` (Python: raises `ValueError`) for a text that is not
valid, and for a text that needs `pageCount` when `pageCount` is not given.

### Node.js

```ts
function parsePageRanges(text: string, options: { pageCount: number }): number[]
function parsePageRanges(text: string, options?: ParsePageRangesOptions | null): (number | PageRange)[]

interface ParsePageRangesOptions {
  pageCount?: number | null
}
```

```js
import { parsePageRanges, readPdfInfo, selectPages } from '@swc/anyfiles-pdf'

parsePageRanges('1-3, 5, 8-')
// => [{ start: 0, end: 3 }, 4, { start: 7 }]

const { pageCount } = await readPdfInfo(data)
const out = await selectPages(data, parsePageRanges('1-10, x3-4, 15-z', { pageCount }))
```

### Python

```python
@overload
def parse_page_ranges(text: str, *, page_count: SupportsIndex) -> list[int]: ...
@overload
def parse_page_ranges(text: str, *, page_count: None = None) -> list[int | slice]: ...
```

```python
import anyfiles_pdf

anyfiles_pdf.parse_page_ranges("1-3, 5, 8-")
# => [slice(0, 3, None), 4, slice(7, None, None)]

n = anyfiles_pdf.read_pdf_info(data).page_count
out = anyfiles_pdf.select_pages(data, anyfiles_pdf.parse_page_ranges("1-10, x3-4, 15-z", page_count=n))
```

`pageCount` (Python: `page_count`) is the page count of the document, an
integer from 0 to 2^20. Another value fails with `ERR_INVALID_ARG_VALUE`
(Python: `ValueError`). With it, the function also accepts the texts that
need the page count, it returns an array of page indices, and it fails with
`ERR_PDF_PAGE_INDEX` (Python: `PageIndexError`) for a page number larger than
the page count.

### Page selection text

The text is a list of groups separated by commas, with an optional `:odd` or
`:even` at the end of the whole text. Spaces are ignored, and letters are
not case-sensitive. Page numbers are 1-based. Below, `a`, `b`, and `k` stand
for page numbers.

A page reference is a page number `a`; `z` or `N`, the last page (`N` is the
spelling of PyMuPDF and MuPDF); or `rk`, the k-th page from the end (`r1` is
the last page). A group is one of these:

| Group          | Pages                                                                                                                                       |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `p`            | The page p, where p is a page reference.                                                                                                    |
| `p-q`, `p to q` | p to q, inclusive. In reverse order when p comes after q.                                                                                  |
| `a-`           | a to the last page.                                                                                                                         |
| `-b`           | 1 to b.                                                                                                                                     |
| `all`          | All pages.                                                                                                                                  |
| `x<group>`     | Removes the pages of the group from the nearest earlier group that does not start with `x`. More `x` groups that follow remove from the same group. |

A trailing `:odd` or `:even` keeps the 1st, 3rd, 5th, ... (or the 2nd, 4th,
...) pages of the whole list, by position in the list, not by page number.
These are the rules of qpdf, so qpdf text gives the same pages:
`"5,7-9,12:odd"` gives pages 5, 8, and 12, and `"4-10,x7-9,12-8,xr5"` on a
15-page file gives pages 4, 5, 6, 10, 12, 10, 9, and 8.

These texts fail with `ERR_INVALID_ARG_VALUE` (Python: `ValueError`): an
empty text, an empty group (`"1,,3"`, `"1,3,"`), a `:` anywhere but in
`:odd` or `:even` at the end, an `x` group first, the page number 0, and
`r0`.

Without `pageCount`, the function returns page indices and ranges when the
result does not depend on the page count:

| Text                        | Node.js result                                                    | Python result                                       |
| --------------------------- | ----------------------------------------------------------------- | --------------------------------------------------- |
| `"3"`, `"z"`, `"N"`, `"r2"` | `[2]`, `[-1]`, `[-1]`, `[-2]`                                     | `[2]`, `[-1]`, `[-1]`, `[-2]`                       |
| `"2-5"`, `"2 to 5"`         | `[{ start: 1, end: 5 }]`                                          | `[slice(1, 5)]`                                     |
| `"5-2"`                     | `[{ start: 4, end: 0, step: -1 }]`                                | `[slice(4, 0, -1)]`                                 |
| `"3-1"`                     | `[{ start: 2, end: null, step: -1 }]`                             | `[slice(2, None, -1)]`                              |
| `"3-"`, `"3-z"`             | `[{ start: 2 }]`                                                  | `[slice(2, None)]`                                  |
| `"-4"`                      | `[{ end: 4 }]`                                                    | `[slice(None, 4)]`                                  |
| `"z-1"`                     | `[{ start: -1, end: null, step: -1 }]`                            | `[slice(-1, None, -1)]`                             |
| `"r3-r1"`, `"r1-r3"`        | `[{ start: -3 }]`, `[{ start: -1, end: -4, step: -1 }]`           | `[slice(-3, None)]`, `[slice(-1, -4, -1)]`          |
| `"1-r2"`                    | `[{ start: 0, end: -1 }]`                                         | `[slice(0, -1)]`                                    |
| `"all"`, `"1-z"`            | `[{}]`, `[{ start: 0 }]`                                          | `[slice(None)]`, `[slice(0, None)]`                 |
| `"1-z:odd"`, `"1-z:even"`   | `[{ step: 2 }]`, `[{ start: 1, step: 2 }]`                        | `[slice(None, None, 2)]`, `[slice(1, None, 2)]`     |
| `"1-10,x3-4"`               | `[{ start: 0, end: 2 }, { start: 4, end: 10 }]`                   | `[slice(0, 2), slice(4, 10)]`                       |
| `"1-z,x3-4"`                | `[{ start: 0, end: 2 }, { start: 4 }]`                            | `[slice(0, 2), slice(4, None)]`                     |
| `"1-9,3:even"`              | `[{ start: 1, end: 9, step: 2 }, 2]` (pages 2, 4, 6, 8, 3)        | `[slice(1, 9, 2), 2]`                               |

The text needs `pageCount` when its result depends on the page count:

- A range between `rk` (k of 2 or more) and a page number other than 1, for
  example `"3-r2"`. `r1` is the same reference as `z`, so `"3-r1"` does not
  need it.
- An `x` group, when the function finds no compact result that gives the
  qpdf pages for every page count. It finds one for most texts, for example
  `"1-z,x3-4"`, `"z-3,x5"`, `"1-z,xr1"`, and `"-4,x2"`. `"1-z,x5-r2"` needs
  `pageCount`: with 5 pages it gives pages 1 to 3, and with 6 pages or more,
  pages 1 to 4 and the last page. Some texts need `pageCount` although a
  compact result exists, for example `"r4-r4,xr2-2"`.
- A trailing `:odd` or `:even`, when the text has more than one group (`x`
  groups count) and a group uses `z`, `N`, `rk`, `all`, or an open end
  (`a-`), for example `"1-z,3:odd"`.

Without `pageCount`, the length of the result is at most linear in the
length of the text: `"1-1000000000,x5"` gives two ranges, not a large array.
With `pageCount`, the result is an array of page indices, and each group can
give up to `pageCount` indices. For text from untrusted users, pass
`pageCount`, and limit the length of the text or check the length of the
result.

With `pageCount`, a page number past the end, and an `rk` before the first
page, fail with `ERR_PDF_PAGE_INDEX`. Its `page` is the index that the
reference gives: `"13"` gives `page: 12`, and `"r20"` gives `page: -20`, so
`page + pageCount + 1` is the qpdf page number. Without `pageCount`, the
function that takes the selection clamps a range past the end, and fails
with `ERR_PDF_PAGE_INDEX` for a single page past the end. Text that refers
to pages outside the document then has no defined qpdf result. To get the
pages and the errors of qpdf, pass `pageCount`.

The grammar reads the page ranges of print dialogs, PDFium (`"1,3,5-7"`),
pdf-merger-js (`"3 to 5"`, `"1to3"`, `"all"`, `"3-"`, `"-3"`), qpdf, and
PyMuPDF (`N`). Differences:

- pdf-merger-js 5.1.2 gives no pages for `"5-3"`. This grammar gives pages
  5, 4, and 3.
- MuPDF reads `"-2"` as the second page from the end. This grammar reads it
  as pages 1 to 2. Write `r2`.
- The 0-based slice text of pypdf (`"0:3"`) is not accepted, because `"-1"`
  means the last page there and pages 1 to 1 here.

## Page boxes

- The media, crop, bleed, trim, and art boxes and `/Rotate` are read from the
  page, or else from the nearest `/Pages` node above it, as MuPDF does.
  `/UserUnit` is read only from the page. ISO 32000 makes only the media
  box, the crop box, and `/Rotate` inheritable; pdf-lib, qpdf, and the
  PyMuPDF box properties follow it.
- A missing or invalid media box (not four numbers, or zero width or height)
  is read as US Letter, 0 0 612 792, as PDFium and most viewers do.
- The crop, bleed, trim, and art boxes are intersected with the media box. A
  box that is missing, invalid, empty, or that does not overlap the media box
  has its default value: the media box for the crop box, and the crop box
  for the other boxes.
- The boxes are normalized, so `width` and `height` are positive. They are
  in user space units, before rotation. `PdfPageInfo.width` and `height` are
  in points, after rotation.
- A copied page gets each of these entries that the page or a `/Pages` node
  above it defines, with the value of the file (not normalized, not
  intersected). So `readPdfInfo` gives the same `PdfPageInfo` for a copied
  page as for its source page, unless the function changed its rotation.

## What the output contains

### Data that belongs to the copied pages

All page functions copy this data, also without a base document.

- **Pages.** Each copied page keeps every entry of its page dictionary, for
  example the content streams, the resources, the annotations, `/Group`,
  `/AA`, and `/Metadata`. Inherited resources and the entries of
  [Page boxes](#page-boxes) are copied onto each page. Stream data is copied
  byte for byte, apart from decryption. The `/StructParents` entry of the
  page and the `/StructParent` entries of its annotations are removed from a
  page that does not come from the base document, and from a second or later
  occurrence of a base document page.
- **Repeated pages.** Each occurrence of a page is a separate page object
  that shares the content streams and resources. Its annotations are copied
  for each occurrence. Its form widgets follow `formFields`.
- **Links and destinations.** A link or a destination that points at a
  copied page points at its first occurrence in the output. A link
  annotation that points at a page that is not in the output is removed. A
  go-to action or destination in another annotation, a widget, a field, or a
  page action that points at a page that is not in the output is removed
  (the entry, not the annotation). A page that is not in the output is never
  written.
- **Named destinations.** The names that point at copied pages are copied.
  A name whose value is not a page reference, or that points at a page that
  is not in the output, is not copied, and the links that use it are
  removed. When two sources use the same name, the name of the later source
  gets `_2`, `_3`, and so on, and its links, outline items, and actions use
  the new name. The names of a base document always keep their names: the
  names of the other sources get the suffix, also when they come before the
  base document.
- **Outlines.** For each source whose `outlines` value is true, its outline
  items are copied once, at the position of the first part of that source
  whose `outlines` value is true. When that part has `outline`, the items
  become children of its new item. An item that points at a page that is not
  in the output is removed, unless a descendant stays; then it stays without
  a destination. Items with another action, for example a URI, stay. The
  outline of a base document is placed in the same way, at the position of
  `inputs[base]`, and it is not split: when a file is inserted into a base
  document, the items of the inserted file come after all of the base items
  (or before them, when the inserted part comes before `inputs[base]`). So
  the outline order can differ from the page order.
- **Page labels.** When `pageLabels` is true and a copied page comes from a
  labeled input, each page from a labeled input keeps its label, and each
  page from an input without labels gets its 1-based output page number as
  a decimal label. When no copied page comes from a labeled input, the
  output has no page labels, so a merge of unlabeled files shows 1 to N.
  `removePages` and `rotatePages` always keep the labels of the remaining
  pages.
- **Form fields.** The fields whose widgets are on copied pages are copied to
  the form of the output, with the form defaults of their source (`/DR`,
  `/DA`, `/Q`, `/NeedAppearances`). A widget on a page that is not in the
  output is removed from its field; the field and its value stay when one of
  its widgets stays. Values and appearances do not change. The form
  resources of the sources are merged by name, and a name that two sources
  use for different resources is renamed in the second source. The
  calculation order (`/CO`) keeps the order of the base document and then of
  the other sources, for each copy of a calculated field.
- **Field names.** A conflict is a top-level field of another source, of a
  `separate` part, or of a second or later occurrence of a page, whose full
  name is already in the output. Two fields of one source never conflict
  with each other. The fields of a base document come first and keep their
  names. With `'rename'`, only the partial name (`/T`) of the later
  top-level field changes: it gets `_2`, or the next free number. All
  top-level fields with one name in one occurrence of a source get the same
  new name, so a flat radio-button group stays one group. With `'join'`,
  the widgets of the later field become widgets of the first field, which
  keeps its value. When both fields have kids, they are joined kid by kid by
  name. When one is a terminal field and the other has field kids, the later
  field is renamed as with `'rename'`.
- **Radio buttons.** In a source that is not the base document, radio-button
  widgets that have the same name and no parent field (flat radio-button
  groups, as LaTeX hyperref writes them) become one field with the widgets
  as its kids, similar to PyMuPDF `Page.repair_flat_rbgs`.
- **XFA forms.** The `/XFA` entry of a form stays only when the output has
  the same fields as the source: each page of the source is in the output
  once, and no field is renamed, joined, or split. Pages of other sources
  without fields can be in the output too. In other cases, `/XFA` is removed,
  because it would describe fields that are not in the output, and viewers
  show the AcroForm fields.
- **Optional content.** The optional content groups (layers) that copied
  pages use are copied, with their default state. A base document keeps all
  of its optional content groups and configurations. The default version is
  at least 1.5 when the output has optional content, except in the output of
  `rotatePages`, which keeps the version of the input.
- **Article threads.** The beads of copied pages and the threads that still
  have a bead are copied. The beads of a repeated page go to its first
  occurrence. With a base document, the beads of removed pages are removed,
  and a thread without beads is removed.

### Document data of a base document

`selectPages`, `removePages`, `rotatePages`, `splitPdf` with
`documentData: true`, and `mergePdfs` with `base` keep all of the
document data of the base document: the document information dictionary,
the XMP metadata, the viewer preferences, the page layout and page mode, the
language, the output intents (PDF/A), the structure tree (tagged PDF), the
embedded files, the document JavaScript, the open action, the form settings,
and the other entries of the catalog.

References to pages that are not in the output are removed: the structure
elements of removed pages, and an open action that points at a removed
page. When the pages or their order change, the `/PrintPageRange` entry of
the viewer preferences is removed, because it holds page numbers. The
structure tree refers to the first occurrence of a repeated page. The pages
of other inputs are not tagged.

Without a base document, the output has none of this data, and no document
information dictionary.

### Output file

- The output is a full rewrite, not an incremental update, so digital
  signatures of the input become invalid. Objects that the output does not
  use are not written. Unused entries of a shared resource dictionary are
  not removed. The XMP metadata is copied unchanged.
- The output is not encrypted, also when an input is. The functions do not
  add a `Producer` or `Creator` entry.
- The page tree of the output has correct `/Count` entries, also when the
  input's are wrong.
- The output is deterministic: the same inputs and options give the same
  bytes. The file identifier `/ID` is a digest of the output. With a base
  document, the first element of `/ID` is the first element of the `/ID` of
  the base document.
- With a base document, the catalog `/Version` entry is set to the header
  version.

## Encryption

- The functions open files of the standard security handler, revisions 2 to
  6: RC4 40 to 128 bits, AES-128, and AES-256, also the deprecated revision
  5, with the crypt filters V2, AESV2, AESV3, and Identity, also with
  `/EncryptMetadata false`.
- Another security handler, or a version or revision of the standard
  security handler that is not in this list, fails with
  `ERR_PDF_UNSUPPORTED` (Python: `UnsupportedPdfError`). A damaged
  encryption dictionary, for example one without `/Filter`, fails with
  `ERR_PDF_PARSE`.
- The functions accept the user password or the owner password. Without
  `password`, they try the empty password, which opens most files that only
  restrict permissions. An empty `password` is the same as no password. The
  functions do not enforce the permissions of the input.
- The type `PdfPassword` is a string or bytes (Node.js: `Uint8Array`; Python:
  `bytes`). Bytes are used as is. A string is encoded in PDFDocEncoding for
  revisions 2 to 4, and then tried again in UTF-8 and Latin-1. For revisions
  5 and 6, it is normalized with SASLprep and encoded in UTF-8; when that
  fails, or when SASLprep rejects the string, the raw UTF-8 bytes are tried.
  Both forms are cut to 127 bytes, as the specification requires.
- A wrong password fails with `ERR_PDF_PASSWORD` (Python:
  `PdfPasswordError`). A password for a file that is not encrypted is
  ignored.
- In `mergePdfs`, a string and bytes are two different passwords, also when
  they encode to the same bytes. The check of two passwords for one source
  also applies to a file that is not encrypted.

To find out whether a file needs a password, call `readPdfInfo` without a
password. `ERR_PDF_PASSWORD` means that the file needs one, and
`encrypted: true` means that the file has an encryption dictionary but opens
without a password.

```js
let password
try {
  await readPdfInfo(data)
} catch (e) {
  if (e.code !== 'ERR_PDF_PASSWORD') throw e
  password = await ask()
}
const out = await removePages(data, 0, { password })
```

```python
password = None
try:
    anyfiles_pdf.read_pdf_info(data)
except anyfiles_pdf.PdfPasswordError:
    password = ask()
out = anyfiles_pdf.remove_pages(data, 0, password=password)
```

To write a decrypted copy of a whole file, select all pages:

```js
const out = await selectPages(data, {}, { password })
```

```python
out = anyfiles_pdf.select_pages(data, slice(None), password=password)
```

## Damaged files

- The parser reconstructs a damaged cross-reference table from a scan of the
  objects of the file, as most viewers do, with no warning. `repaired` of
  `readPdfInfo` is true when the parser corrected the cross-reference data
  in any way, or when the page tree is damaged. An application can reject or
  flag damaged files with it before a page operation. qpdf and pypdf in
  strict mode also reject other syntax errors that `repaired` does not
  report.
- A reference to an object that is not in the file is read as null, as ISO
  32000-1 requires. An object that cannot be parsed, for example a truncated
  stream, is read as null too, and `repaired` is true. So a page whose
  resources are partly missing is still copied, as PDFium does.
- The page tree is walked from the catalog `/Pages`. A dictionary with a
  `/Kids` entry is a `/Pages` node; a dictionary without `/Kids` whose
  `/Type` is `/Pages` is a `/Pages` node with no kids, so no blank page is
  invented. Any other dictionary is a page. A `/Kids` item that is null, not
  a dictionary, or already on the path from the root (a cycle) is skipped.
  When the root has a `/Parent` that is a `/Pages` node, the walk starts at
  the topmost node, as qpdf does. A catalog without `/Pages` gives a
  document with no pages.
- A `/Pages` node or a page that two parents share is walked once for each
  parent, as MuPDF, PDFium, and pypdf do, so its pages occur more than once.
  qpdf and pikepdf fail on a shared `/Pages` node.
- These limits keep the work of a call bounded. The walk fails with
  `ERR_PDF_PARSE` when the page tree is deeper than 1024 levels, when it
  finds more than 2^20 pages, visits `/Pages` nodes more than 2^20 times, or
  reads more than 2^22 `/Kids` items. A decompressed object stream or
  cross-reference stream larger than 256 MiB fails with `ERR_PDF_PARSE`.
- A file that the parser cannot read fails with `ERR_PDF_PARSE` (Python:
  `PdfParseError`).

## Errors

| Node.js `code`           | Python exception                 | Cause                                                                                                         |
| ------------------------ | -------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| `ERR_PDF_PARSE`          | `PdfParseError`                  | The data is not a PDF file that the parser can read, or a limit of [Damaged files](#damaged-files) is reached. |
| `ERR_PDF_PASSWORD`       | `PdfPasswordError`               | The file is encrypted, and the password does not open it.                                                     |
| `ERR_PDF_UNSUPPORTED`    | `UnsupportedPdfError`            | The file uses a feature that the functions do not support, for example an unknown security handler.          |
| `ERR_PDF_PAGE_INDEX`     | `PageIndexError`                 | A page index is not in the document.                                                                          |
| `ERR_INVALID_ARG_VALUE`  | `ValueError`                     | An argument or an option has a value that is not valid.                                                       |
| `ERR_INVALID_ARG_TYPE`   | `TypeError`                      | An argument or an option has a wrong type.                                                                    |
| `ERR_INVALID_URL_SCHEME` | Not in Python                    | A `URL` source does not use the `file:` scheme.                                                               |
| An errno name            | An `OSError` subclass            | A path cannot be read. See [Input](#input).                                                                   |

In Node.js, an error of the table (type `PdfError`) has these properties:

- `code`: the code of the table.
- `input`: in `mergePdfs`, the index of the input that caused the error, also
  for `ERR_INVALID_URL_SCHEME` and for argument errors of one input.
- `page` (`ERR_PDF_PAGE_INDEX`): the page index as the caller gave it, not
  normalized: `selectPages(data, -20)` on 15 pages gives -20. From
  `parsePageRanges`, the index that the text gives.
- `pageCount` (`ERR_PDF_PAGE_INDEX`): the number of pages of the document.

In Python:

- `PdfError` is the base class of `PdfParseError`, `PdfPasswordError`,
  `UnsupportedPdfError`, and `PageIndexError`. It is a subclass of
  `ValueError`. Its attribute `input` is the index of the input in
  `merge_pdfs` that caused the error, or `None`.
- `PageIndexError` is also a subclass of `IndexError`. It has the attributes
  `page` and `page_count`, as `page` and `pageCount` in Node.js.
- A value error that the argument checks of the binding find is a plain
  `ValueError`: a `str` source with a rejected prefix, a `mode`,
  `rotate_mode`, or `form_fields` that is not valid, `pages` together with a
  mapping or a sequence of angles, `ranges` together with `every`, a
  negative `every`, and a `page_count` that is not valid. A value error that
  the page functions find later is a `PdfError` with the kind of the error,
  for example a selection that selects no pages, an angle that is not a
  multiple of 90, `every=0`, a text that `parse_page_ranges` cannot parse, or
  two passwords for one source. Catch `ValueError` to catch both.
- In `merge_pdfs`, the `ValueError` of a rejected `str` prefix is a
  `PdfError` with `input`, and the `TypeError` of a source has the attribute
  `input`. The errors that the `PdfPart` constructor raises have no `input`.

## Examples

### Add a cover page and keep the document's data

```js
const out = await mergePdfs([cover, doc], { base: 1 })
```

```python
out = anyfiles_pdf.merge_pdfs([cover, doc], base=1)
```

### Apply a page range in qpdf syntax without the page count

```js
const odd = await selectPages(data, parsePageRanges('1-z:odd'))
```

```python
odd = anyfiles_pdf.select_pages(data, anyfiles_pdf.parse_page_ranges("1-z:odd"))
```

### Collate the front and back scans of a duplex document

```ts
import { mergePdfs, readPdfInfo, type PdfPart } from '@swc/anyfiles-pdf'

const n = (await readPdfInfo(front)).pageCount
const parts: PdfPart[] = []
for (let i = 0; i < n; i++) {
  parts.push({ data: front, pages: i }, { data: back, pages: n - 1 - i })
}
const out = await mergePdfs(parts)
```

```python
from anyfiles_pdf import PdfPart

n = anyfiles_pdf.read_pdf_info(front).page_count
parts: list[PdfPart] = []
for i in range(n):
    parts += [PdfPart(front, pages=i), PdfPart(back, pages=n - 1 - i)]
out = anyfiles_pdf.merge_pdfs(parts)
```

### Merge with a bookmark for each file

```js
import { basename } from 'node:path'

const out = await mergePdfs(files.map((path) => ({ data: path, outline: basename(path, '.pdf') })))
```

```python
from pathlib import Path

out = anyfiles_pdf.merge_pdfs([PdfPart(p, outline=Path(p).stem) for p in paths])
```

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from pdf-lib](../guide/node/migrate-from-pdf-lib) and
  [Migrate from pdf-merger-js](../guide/node/migrate-from-pdf-merger-js).
- Python: [Migrate from pypdf](../guide/python/migrate-from-pypdf) and
  [Migrate from PyMuPDF](../guide/python/migrate-from-pymupdf).
