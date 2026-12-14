# Office

Identify Office documents or [inspect, scan, edit, and write XLSX workbooks](#xlsx-processing).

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

A ZIP entry under `word/`, `xl/`, or `ppt/` is not enough to identify an Office
document. The format is identified by its main part: `word/document.xml`,
`xl/workbook.xml`, or `ppt/presentation.xml`. When the data ends before the main
part, detection uses the central directory if `data` has it. Without the central
directory, the first entry under one of these directories decides.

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
descriptor stops prefix detection, it copies all of `data`, and the thread
pool checks the central directory. You can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None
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
HTTP response. By default, the function reads only the leading bytes that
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
import { detectStream } from '@swc/anyfiles-office'

const { result, stream } = await detectStream(createReadStream('report.docx'))
// result => { format: 'docx', mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' }
// stream gives all of the bytes of report.docx.
```

In prefix mode, detection stops when the requested prefix is available or
the input ends. A larger last chunk does not change the detection result.
Use the returned `stream` to replay all input bytes. Consume or cancel it
to release the lock on an input Web stream.

If `complete` is false, the detector did not see the end of the input.
A ZIP data descriptor can hide an Office document in this case.
Use `{ mode: 'complete', maxInputBytes: 16 * 1024 * 1024 }` to check the
whole file in memory. This example cancels the input and rejects with
`ERR_OUT_OF_RANGE` if the file exceeds 16 MiB. Both modes replay all bytes.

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
def detect_prefix_len(data: bytes | bytearray | memoryview) -> int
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

## XLSX Processing

`@swc/anyfiles-office` and `anyfiles-office` provide a clean-room XLSX
(SpreadsheetML) engine for reading, editing, inspecting, scanning, and
writing spreadsheets.

### Choose a worksheet view

`book.sheet(0)` selects the first worksheet. To select by name, use
`book.sheet("Data")`. Cell coordinates are **one-based**, in row, column
order: `sheet.get("C2")` is `sheet.get([2, 3])` in Node.js and
`sheet.get((2, 3))` in Python. `set` uses the same addresses.

| Task | Node.js | Python |
| --- | --- | --- |
| Inspect stored cells | `cells()`, `storedCell("A1")` | `cells()`, `stored_cell("A1")` |
| Read rows with gaps | `sparseRows()` | `sparse_rows()` |
| Collect a rectangle | `matrix()` | `matrix()` |
| Map headers to records | `records()` | `records()` |
| Add data | `appendRows(rows)` | `append_rows(rows)` |
| Copy cells | `copyRange("A1:B2", "D1")` | `copy_range("A1:B2", "D1")` |

In Node.js, `sparseRows()` returns `XlsxSparseRow` objects. A column with no
stored value leaves a hole in `row.values`. Reading that position gives
`undefined`, so check for it before using the cell value.

For date cells, pass `{ dates: 'native' }` to `get` in Node.js, or
`projection={"dates": "native"}` in Python. Choose `number` for a numeric
serial. Check `book.dateSystem` (`book.date_system`) before interpreting
serials: workbooks can use the 1900 or 1904 date system.

### Memory and cancellation

A row scan batches rows. It does not make the ZIP input a one-pass source.
Pass a path for large files to avoid assembling a complete input buffer in
the binding. The input byte limit does not limit the size of an editable
workbook or the memory used by a collected matrix.

The workbook, row, and event **output** streams in both languages finish the
whole ZIP in memory before yielding the first chunk. Row spooling can reduce
intermediate storage. It does not bound the final ZIP buffer. A slow consumer
can delay delivery but cannot slow ZIP generation, and canceling delivery
does not undo work already done. This also applies to synchronous iterators.

### `readXlsx` / `readXlsxSync` / `read_xlsx`

Opens an editable [`XlsxWorkbook`](#xlsxworkbook). Both languages accept paths
and bytes. Node.js also accepts file URLs. The asynchronous Node.js readers,
inspectors, and scanners copy byte inputs before returning the promise, so
you can reuse the buffer immediately. Only their asynchronous forms accept
`Blob` and stream inputs. Python accepts readable binary streams.

For stream inputs to workbook reads, inspection, and scans, `spool` defaults
to `auto`: the binding keeps up to 4 MiB in memory, then switches to a private
temporary file. Choose `disk` to write from the first chunk, or `memory` to
avoid temporary files. Set `limits.maxInputBytes` (`max_input_bytes` in Python)
to bound the total. Input must finish before the ZIP reader can start. These
settings do not limit the size of the parsed workbook. Python scanners keep
any temporary file until the cursor closes. Use `with` to release it when
stopping a scan early. In Node.js, disk spooling writes Web Stream chunks
synchronously so a producer can reuse its buffer between pulls. Use an async
iterable for asynchronous disk writes. In the WebAssembly build, file-backed
scans run each batch on the calling thread so the ZIP handle stays valid.

#### Node.js

```ts
function readXlsx(source: XlsxSource | Blob | XlsxStream, options?: XlsxReadOptions): Promise<XlsxWorkbook>
function readXlsxSync(source: XlsxSource, options?: XlsxReadOptions): XlsxWorkbook
```

#### Python

```python
def read_xlsx(
    source: XlsxSource,
    *,
    limits: XlsxLimits | None = None,
    opaque: Sequence[str] = (),
    spool: str = "auto",
) -> XlsxWorkbook
```

### `writeXlsx` / `writeXlsxSync` / `write_xlsx`

Serializes an independent snapshot of an `XlsxWorkbook` to owned XLSX bytes.

#### Node.js

```ts
function writeXlsx(book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<Buffer>
function writeXlsxSync(book: XlsxWorkbook, options?: XlsxWriteOptions): Buffer
```

#### Python

```python
def write_xlsx(book: XlsxWorkbook, *, options: XlsxWriteOptions | None = None) -> bytes
```

### `writeXlsxFile` / `writeXlsxFileSync` / `write_xlsx_file`

Publishes a complete XLSX snapshot atomically to a path.

#### Node.js

```ts
function writeXlsxFile(path: XlsxPath, book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<void>
function writeXlsxFileSync(path: XlsxPath, book: XlsxWorkbook, options?: XlsxWriteOptions): void
```

#### Python

```python
def write_xlsx_file(
    path: str | PathLike[str],
    book: XlsxWorkbook,
    *,
    options: XlsxWriteOptions | None = None,
) -> None
```

### `writeXlsxStream` / `write_xlsx_stream`

Encodes an independent XLSX snapshot, then returns its bytes in chunks.

#### Node.js

```ts
function writeXlsxStream(book: XlsxWorkbook, options?: XlsxWriteOptions): Promise<ReadableStream<Uint8Array>>
```

#### Python

```python
def write_xlsx_stream(book: XlsxWorkbook, *, options: XlsxWriteOptions | None = None) -> XlsxCursor[bytes]
```

### `inspectXlsx` / `inspectXlsxSync` / `inspect_xlsx`

Reads tab metadata, active tab, date system, and document properties without
decoding worksheet cell payloads.

#### Node.js

```ts
function inspectXlsx(source: XlsxSource | Blob | XlsxStream, options?: XlsxReadOptions): Promise<XlsxInfo>
function inspectXlsxSync(source: XlsxSource, options?: XlsxReadOptions): XlsxInfo
```

#### Python

```python
def inspect_xlsx(
    source: XlsxSource,
    *,
    spool: Literal["auto", "disk", "memory"] = "auto",
    limits: XlsxLimits | None = None,
) -> XlsxInfo
```

### `scanXlsxSharedStrings` / `scanXlsxSharedStringsSync` / `scan_xlsx_shared_strings`

Streams original shared-string table entries in file order without loading the
entire workbook.

#### Node.js

```ts
function scanXlsxSharedStrings(
  source: XlsxSource | Blob | XlsxStream,
  options?: { limits?: XlsxLimits; spool?: 'auto' | 'disk' | 'memory' },
): Promise<AsyncIterableIterator<XlsxSharedStringEntry>>
function scanXlsxSharedStringsSync(
  source: XlsxSource,
  options?: { limits?: XlsxLimits },
): IterableIterator<XlsxSharedStringEntry>
```

#### Python

```python
def scan_xlsx_shared_strings(
    source: XlsxSource,
    *,
    spool: Literal["auto", "disk", "memory"] = "auto",
    limits: XlsxLimits | None = None,
) -> XlsxCursor[XlsxSharedStringEntry]
```

### `scanXlsxRows` / `scanXlsxRowsSync` / `scan_xlsx_rows`

Read rows from one worksheet in batches. To read a stream without keeping
all its bytes in memory, pass `spool="disk"`. For a local file, pass the path
instead. The scanner can then open the ZIP directly.

```python
from anyfiles_office import scan_xlsx_rows

with scan_xlsx_rows("book.xlsx", sheet=0, formulas="cached") as rows:
    for row in rows:
        print(row.index, row.values)
```

#### Node.js

```ts
function scanXlsxRows(source: XlsxSource | Blob | XlsxStream, options?: XlsxScanOptions): Promise<AsyncIterableIterator<XlsxRow>>
function scanXlsxRowsSync(source: XlsxSource, options?: XlsxScanOptions): IterableIterator<XlsxRow>
```

#### Python

```python
def scan_xlsx_rows(
    source: XlsxSource,
    *,
    spool: Literal["auto", "disk", "memory"] = "auto",
    sheet: str | int = 0,
    range: str | None = None,
    formulas: Literal["formula", "cached"] | None = None,
    empty_rows: bool | None = None,
    limits: XlsxLimits | None = None,
    projection: XlsxProjection | None = None,
    exact_name: bool = False,
    metadata: bool = False,
    active: bool = False,
) -> XlsxCursor[XlsxRow]
```

### `scanXlsxSheets` / `scanXlsxSheetsSync` / `scan_xlsx_sheets`

Iterate worksheets in workbook order. Finish reading a sheet before you advance
or close the outer cursor. An expired sheet raises `ERR_XLSX_CURSOR`.

Read either `rows` or `records()`, not both. Both views read in batches.
`records()` retains the headers and reads at most 128 data rows per batch.
With letter headers and missing-cell padding, it first scans the selected rows
to find the widest row. This extra pass does not store the rows.
Read `mergeRanges()` (Python: `merge_ranges()`) last. It skips any unread rows.
Each view is single-use.

```js
import { scanXlsxSheets } from '@swc/anyfiles-office'

const sheets = await scanXlsxSheets('book.xlsx', { formulas: 'cached' })
for await (const sheet of sheets) {
  for await (const record of sheet.records()) console.log(record)
}
```

#### Node.js

```ts
function scanXlsxSheets(source: XlsxSource | Blob | XlsxStream, options?: XlsxScanOptions): Promise<AsyncIterableIterator<XlsxScannedSheet>>
function scanXlsxSheetsSync(source: XlsxSource, options?: XlsxScanOptions): IterableIterator<XlsxScannedSheetSync>
```

#### Python

```python
def scan_xlsx_sheets(
    source: XlsxSource,
    *,
    options: XlsxScanOptions | None = None,
    sheet: str | int | None = None,
    exact_name: bool | None = None,
    active: bool | None = None,
    range: str | None = None,
    formulas: Literal["formula", "cached"] | None = None,
    empty_rows: bool | None = None,
    projection: XlsxProjection | None = None,
    metadata: bool | None = None,
    limits: XlsxLimits | None = None,
    spool: Literal["auto", "disk", "memory"] | None = None,
) -> XlsxCursor[XlsxScannedSheet]
```

Use the same keywords as `scan_xlsx_rows`. Without `sheet` or `active=True`,
this function visits all worksheets. You can still pass an `options` mapping.
Set each option only once. `None` leaves an option unset.

```python
from anyfiles_office import scan_xlsx_sheets

with scan_xlsx_sheets("book.xlsx", sheet="Sales", formulas="cached") as sheets:
    for sheet in sheets:
        for row in sheet.rows:
            print(row.values)
```

### `streamXlsxRows` / `streamXlsxRowsSync` / `stream_xlsx_rows`

Consumes ordered sheet row sources before yielding XLSX ZIP chunks,
supporting per-sheet `finish(lastRow)` callbacks and chart sheets.
Set `name` on the data sheet. You can omit it from `settings`. If you set
both names, they must match. Only the asynchronous Node.js writers accept
`finish` callbacks that return a promise.

#### Node.js

```ts
function streamXlsxRows(
  sheets: Iterable<XlsxDataSheet | XlsxStreamChartSheet>,
  options?: XlsxWriteOptions,
): Promise<ReadableStream<Uint8Array>>
function streamXlsxRowsSync(
  sheets: Iterable<{ name: string; rows: Iterable<XlsxInputRow>; settings?: XlsxRowSettings } | XlsxStreamChartSheet>,
  options?: XlsxWriteOptions,
): IterableIterator<Uint8Array>
```

#### Python

```python
def stream_xlsx_rows(
    sheets: Iterable[XlsxDataSheet | XlsxStreamChartSheet],
    *,
    options: XlsxWriteOptions | None = None,
) -> XlsxCursor[bytes]
```

### `streamXlsxEvents` / `streamXlsxEventsSync` / `stream_xlsx_events`

Demultiplexes interleaved per-sheet row events and dynamic sheet declarations
into ordered sheet spools and encodes a single XLSX package.

#### Node.js

```ts
function streamXlsxEvents(
  sheets: readonly (XlsxAsyncStreamSheet | XlsxStreamChartSheet)[],
  rows: AsyncIterable<XlsxRowEvent | XlsxAsyncDeclareSheet> | Iterable<XlsxRowEvent | XlsxAsyncDeclareSheet>,
  options?: XlsxWriteOptions,
): Promise<ReadableStream<Uint8Array>>
function streamXlsxEventsSync(
  sheets: readonly (XlsxStreamSheet | XlsxStreamChartSheet)[],
  rows: Iterable<XlsxRowEvent | XlsxDeclareSheet>,
  options?: XlsxWriteOptions,
): IterableIterator<Uint8Array>
```

#### Python

```python
def stream_xlsx_events(
    sheets: Sequence[XlsxStreamSheet | XlsxStreamChartSheet],
    rows: Iterable[XlsxRowEvent | XlsxDeclareSheet],
    *,
    options: XlsxWriteOptions | None = None,
) -> XlsxCursor[bytes]
```

### Check cached formulas before export

`formulas: "cachedValues"` replaces formulas with their **stored results**.
It does not recalculate. If `C1` stores `A1*2` with a cached result of 10,
changing `A1` from 5 to 20 still exports 10, not 40. The default, `preserve`,
keeps the formula.

Check `book.hasContentEdits` (`book.has_content_edits` in Python) before
exporting constants. If true, keep formulas or refresh their cached results
first. This workbook-wide flag tracks edits, not formula dependencies. Writing
a snapshot does not reset it. False cannot guarantee that the original file
had current cached results.

### `XlsxWorkbook`

Editable workbook handle providing worksheet management (`sheet`, `sheetById` /
`sheet_by_id`, `addSheet` / `add_sheet`, `removeSheet` / `remove_sheet`,
`moveSheet` / `move_sheet`, `copySheet` / `copy_sheet`, `addChartSheet` /
`add_chart_sheet`, `chartSheet` / `chart_sheet`), defined names (`putName` /
`put_name`, `deleteName` / `delete_name`, `defineName` / `define_name`,
`namesAt` / `names_at`), styles and themes (`defaultStyle` / `default_style`,
`namedStyles` / `named_styles`, `applyTheme` / `apply_theme`), document
properties, and the lossless `xml()` escape hatch.

