# anyfiles-pdf

PDF page operations for Python, written in Rust. `anyfiles-pdf` merges,
splits, selects, removes, reorders, duplicates, and rotates the pages of PDF
files, and reads the page count, the page boxes, and the page rotations. It
also checks if a file is a PDF file and reads the PDF version from the file
header.

- It replaces the page operations of pypdf, for example
  `PdfWriter.append` and `PageObject.rotate`.
- It keeps the content of each page unchanged, and it keeps the document
  data that belongs to the copied pages: outlines, links, named
  destinations, page labels, form fields, optional content, and article
  threads.
- It opens encrypted files with the user or the owner password, and it
  writes unencrypted files.
- It releases the GIL, so Python threads process files in parallel.

The package has no Python dependencies.

## Install

```sh
pip install anyfiles-pdf
```

## Merge files

```python
from pathlib import Path

import anyfiles_pdf

Path("merged.pdf").write_bytes(anyfiles_pdf.merge_pdfs(["a.pdf", "b.pdf"]))
```

The inputs can be paths or bytes. To copy only some pages of an input, or
to add a bookmark for it, pass a `PdfPart`:

```python
from anyfiles_pdf import PdfPart

out = anyfiles_pdf.merge_pdfs([
    PdfPart("a.pdf", pages=slice(0, 3), outline="Chapter 1"),
    PdfPart("b.pdf", outline="Chapter 2"),
])
```

## Select, remove, split, and rotate pages

Page indices are zero-based. A negative index counts from the end. Range
text uses one-based page numbers, and `z` means the last page.

```python
import anyfiles_pdf

# Pages 1 to 3 and the last page, with all document data.
out = anyfiles_pdf.select_pages("in.pdf", [slice(0, 3), -1])

# The same pages, from text that a person typed.
out = anyfiles_pdf.select_page_ranges("in.pdf", "1-3, z")

# Remove the last page.
out = anyfiles_pdf.remove_pages("in.pdf", -1)

# One file for each page.
files = anyfiles_pdf.split_pdf("in.pdf")

# Rotate all pages by 90 degrees clockwise.
out = anyfiles_pdf.rotate_pages("in.pdf", 90)
```

## Read document properties

```python
import anyfiles_pdf

summary = anyfiles_pdf.read_pdf_summary("paper.pdf")
print(summary.page_count, summary.title, summary.author)
```

The summary reads the page tree and the document's `/Info` dictionary. It
skips page geometry and does not combine these fields with XMP metadata.

## Read the pages

```python
import anyfiles_pdf

info = anyfiles_pdf.read_pdf_info("paper.pdf")
info.page_count  # => 12
info.pages[0].width  # => 612.0
info.pages[0].rotation  # => 0
```

## Check a file

```python
import anyfiles_pdf

anyfiles_pdf.is_pdf_file("paper.pdf")
# => True

anyfiles_pdf.detect_version_file("paper.pdf")
# => '1.7'
```

These functions read only the leading bytes of the file. When the file is
not a PDF file, `detect_version_file` returns `None`.

For a seekable binary stream, use `detect_stream` for the format or
`detect_version_stream` for the version. Both restore the original position.

## Documentation

- [Getting started](https://anyfiles.swc.rs/guide/python/getting-started)
- [API reference](https://anyfiles.swc.rs/api/pdf)
- [Migrate from pypdf](https://anyfiles.swc.rs/guide/python/migrate-from-pypdf)
- [Migrate from PyMuPDF](https://anyfiles.swc.rs/guide/python/migrate-from-pymupdf)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyfiles packages

anyfiles processes the file formats of the web. To identify a file of any
family, use [`anyfiles`](https://pypi.org/project/anyfiles/). The
other families are [`anyfiles-image`](https://pypi.org/project/anyfiles-image/),
[`anyfiles-audio`](https://pypi.org/project/anyfiles-audio/),
[`anyfiles-video`](https://pypi.org/project/anyfiles-video/),
[`anyfiles-font`](https://pypi.org/project/anyfiles-font/),
[`anyfiles-archive`](https://pypi.org/project/anyfiles-archive/), and
[`anyfiles-office`](https://pypi.org/project/anyfiles-office/).

## License

Apache-2.0.
