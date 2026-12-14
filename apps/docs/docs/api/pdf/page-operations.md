# PDF page operations

Select, remove, merge, split, and rotate pages.

## Page functions

The page functions read PDF files and write new PDF files. They do not
change the content of a page: the content streams, the resources, and the
annotations of each page stay as they are.

| Purpose                                        | Node.js (asynchronous / synchronous)  | Python              |
| ---------------------------------------------- | ------------------------------------- | ------------------- |
| Read document properties and count pages       | `readPdfSummary` / `readPdfSummarySync` | `read_pdf_summary` |
| Read the page count, boxes, and rotations      | `readPdfInfo` / `readPdfInfoSync`     | `read_pdf_info`     |
| Copy the pages of files, in order, to one file | `mergePdfs` / `mergePdfsSync`         | `merge_pdfs`        |
| Extract, reorder, reverse, or duplicate pages  | `selectPages` / `selectPagesSync`     | `select_pages`      |
| Remove pages                                   | `removePages` / `removePagesSync`     | `remove_pages`      |
| Split a file into files                        | `splitPdf` / `splitPdfSync`           | `split_pdf`         |
| Rotate pages                                   | `rotatePages` / `rotatePagesSync`     | `rotate_pages`      |
| Copy pages from one-based range text          | `selectPageRanges` / `selectPageRangesSync` | `select_page_ranges` |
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

A path source can give at most 1 GiB (2^30 bytes). A file that is longer, and
a source that has no end or a file that grows past the limit, fails with the
error `EFBIG` before more bytes are read. A source in memory has no such
limit.

A path that cannot be read fails with the error of the file system:

- Node.js: an `Error` (type `PdfFileError`) whose `code` is the errno name,
  for example `ENOENT`, `EACCES`, or `EISDIR`, or `ERR_IO` for an error that
  has no errno name. Its `path` property is the path of the file.
- Python: the `OSError` subclass that `open()` raises, for example
  `FileNotFoundError`, with the `filename` attribute.

In `mergePdfs` (Python: `merge_pdfs`), the error also has `input`, the index
of the input. In Python, read it with `getattr(e, "input", None)`, because
the type of the built-in `OSError` does not declare it.

In the [WebAssembly build](/guide/node/webassembly#limits), the limits of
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
| `password`      | `password`       | Empty password | The password of the input. See [Encryption](/api/pdf/file-handling#encryption). Not in `mergePdfs`: each part has its own `password`.                                                                                                                                           |

These options also apply to `mergePdfs`, `selectPages`, and `splitPdf`, which
copy pages to a new page list:

| Node.js      | Python        | Default    | Description                                                                                                                                                                                                                         |
| ------------ | ------------- | ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `outlines`   | `outlines`    | `true`     | Copy the outline items (bookmarks) that point at copied pages. In `mergePdfs`, a part that sets its own `outlines` overrides this option. `false`, with no part that sets `true`: the output has no outline items from the inputs, also with a base document. |
| `pageLabels` | `page_labels` | `true`     | `true`: each page keeps the label that it had in a labeled input. `false`: the output has no page labels, also with a base document. See [What the output contains](/api/pdf/file-handling#data-that-belongs-to-the-copied-pages).                                                                |
| `formFields` | `form_fields` | `'rename'` | What to do when a copied form field has the same full name as a field from another input, or from another copy of the same page. `'rename'` adds `_2`, `_3`, and so on to the name of the later top-level field, so that the fields keep separate values. `'join'` makes the fields one field with the value of the first field. See [What the output contains](/api/pdf/file-handling#data-that-belongs-to-the-copied-pages). |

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
- In Node.js, use a plain object with only `start`, `end`, and `step` keys.
  All three are optional. `{}` selects all pages. Unknown keys cause an error.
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

## Select pages from text

For **one-based** page numbers, use `await selectPageRanges(data, 'z,1,1,3-r2')`
(or `selectPageRangesSync`) in Node.js, or `select_page_ranges(data, "z,1,1,3-r2")`
in Python. On a five-page document, the result contains pages 5, 1, 1, 3, 4.
These functions accept the [syntax of `parsePageRanges`](#page-selection-text)
and the options of `selectPages`. They resolve the page count without
reopening the file. Use `parsePageRanges` (`parse_page_ranges`) separately
when you need a selection for another operation, such as a merge.

For **zero-based** page indices, keep using `selectPages` or `select_pages`.
In Python, pass `[1, 2]` or a generator, not `(1, 2)`. Type checkers cannot
exclude tuples from `Iterable`, but the function rejects them at runtime.

## `selectPages`

Makes a copy of the document with only the selected pages, in the order of
the selection. Use it to extract, reorder, reverse, or duplicate pages. A
selection can give at most 4,194,304 pages (2^22), or one page per page of the
document when that is larger. A longer selection fails with
`ERR_INVALID_ARG_VALUE` (Python: `ValueError`). The same limit applies to a
selection in `mergePdfs`, `splitPdf`, `rotatePages`, and `removePages`. The
output keeps all [document data](/api/pdf/file-handling#document-data-of-a-base-document).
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
[document data](/api/pdf/file-handling#document-data-of-a-base-document). A page that the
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
  [document data](/api/pdf/file-handling#document-data-of-a-base-document) of the base document,
  as `selectPages` does, and adds the pages of the other inputs to it. Also
  the embedded files, the JavaScript, the open action, and the structure tree
  of the base document stay. No option copies only its document information
  and XMP metadata.
- `inputs[base]` is always part of the base document. When it is not
  `separate`, each other part of the same source that is not `separate` is
  part of the base document too. When it is `separate`, no other part is.
- Without `base`, the output is a new document. It has only the
  [data that belongs to the copied pages](/api/pdf/file-handling#data-that-belongs-to-the-copied-pages).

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
or `ArrayBuffer`; Python: `is`), or the same file after its path is resolved
(`fs.realpathSync.native` in Node.js, `realpath` in Python). The `.` and
`..` segments and symbolic links are resolved as the operating system does,
so `in.pdf`, `./in.pdf`, and `dir/../in.pdf` are the same source, but
`link/../in.pdf` is another source when `link` is a symbolic link to a
directory somewhere else. In the [WebAssembly build](/guide/node/webassembly#limits),
the runtime removes `..` segments before it follows a symbolic link, so it
reads `in.pdf` for `link/../in.pdf`. A path that does not exist is not resolved, and
reading it fails. Different buffer objects are different sources, also when
their bytes are equal.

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
[document data](/api/pdf/file-handling#document-data-of-a-base-document).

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
import { parsePageRanges, readPdfSummary } from '@swc/anyfiles-pdf'

parsePageRanges('1-3, 5, 8-')
// => [{ start: 0, end: 3 }, 4, { start: 7 }]

const { pageCount } = await readPdfSummary(data)
const pages = parsePageRanges('1-10, x3-4, 15-z', { pageCount })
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

n = anyfiles_pdf.read_pdf_summary(data).page_count
pages = anyfiles_pdf.parse_page_ranges("1-10, x3-4, 15-z", page_count=n)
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
give up to `pageCount` indices. The result can have at most 4,194,304 pages
(2^22), and a text that gives more fails with `ERR_INVALID_ARG_VALUE` (Python:
`ValueError`) before the function builds the result. For text from untrusted
users, pass `pageCount`, and limit the length of the text.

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
const odd = await selectPageRanges(data, '1-z:odd')
```

```python
odd = anyfiles_pdf.select_page_ranges(data, "1-z:odd")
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
