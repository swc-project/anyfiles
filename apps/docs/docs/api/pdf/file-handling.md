# PDF output, encryption, and errors

Data that page operations copy, support for encrypted and damaged files, and errors.

## What the output contains

### Data that belongs to the copied pages

All page functions copy this data, also without a base document.

- **Pages.** Each copied page keeps every entry of its page dictionary, for
  example the content streams, the resources, the annotations, `/Group`,
  `/AA`, and `/Metadata`. Inherited resources and the entries of
  [Page boxes](/api/pdf/metadata#page-boxes) are copied onto each page. Stream data is copied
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
| An errno name            | An `OSError` subclass            | A path cannot be read. See [Input](/api/pdf/page-operations#input).                                                                   |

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
