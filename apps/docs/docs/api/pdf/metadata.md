# PDF metadata

Check the header to identify a PDF. Use [`readPdfSummary`](#readpdfsummary)
for document properties and the page count. Use [`readPdfInfo`](#readpdfinfo)
when you also need each page's boxes and rotation.

## Check a header

Use `detect`, `detectFile`, or `detectStream` (Python: `detect`, `detect_file`,
`detect_stream`) to get the format `pdf` and MIME type `application/pdf`, or
`null` (`None`) if the header is absent. `supportedFormats()` (`supported_formats()`)
lists the format. `detectPrefixLenSync(data)` (`detect_prefix_len(data)`) returns
1031. A header match does not validate the document.

For the version instead, use `const { result, stream } = await detectVersionStream(input)`.
Read the returned stream to get all the bytes, including the header. In Python,
`detect_version_stream(f)` returns the version and restores the position of `f`.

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
| `repaired`  | `repaired`   | `boolean`       | True when the parser had to correct the cross-reference data or the page tree, because the file is damaged. See [Damaged files](/api/pdf/file-handling#damaged-files). |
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

## `readPdfSummary`

Use `await readPdfSummary(source, { password })`, `readPdfSummarySync` or
`read_pdf_summary(source, password=password)` when you do not need page boxes.
These functions accept the same sources and passwords as `readPdfInfo`.
They still load the document and walk the page tree. They do not trust a
stored page count or build a geometry record for each page.

`PdfSummary` contains `version`, `pageCount` (`page_count`), `encrypted`, and
`repaired`. It also reads `title`, `author`, `subject`, `keywords`, `creator`,
`producer`, `creationDate` (`creation_date`) and `modDate` (`mod_date`) from
`/Info`. These fields are strings. Missing or unreadable entries are `null`
(`None`). Dates keep their original PDF text and keywords are not split.
The reader does not merge XMP metadata or modify the document.
