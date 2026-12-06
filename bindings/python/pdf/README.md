# anyformat-pdf

PDF page operations for Python, written in Rust. `anyformat-pdf` merges,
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
pip install anyformat-pdf
```

## Merge files

```python
from pathlib import Path

import anyformat_pdf

Path("merged.pdf").write_bytes(anyformat_pdf.merge_pdfs(["a.pdf", "b.pdf"]))
```

The inputs can be paths or bytes. To copy only some pages of an input, or
to add a bookmark for it, pass a `PdfPart`:

```python
from anyformat_pdf import PdfPart

out = anyformat_pdf.merge_pdfs([
    PdfPart("a.pdf", pages=slice(0, 3), outline="Chapter 1"),
    PdfPart("b.pdf", outline="Chapter 2"),
])
```

## Select, remove, split, and rotate pages

Page indices are 0-based, and a negative index counts from the end.

```python
import anyformat_pdf

# Pages 1 to 3 and the last page, with all document data.
out = anyformat_pdf.select_pages("in.pdf", [slice(0, 3), -1])

# The same pages, from text that a person typed.
n = anyformat_pdf.read_pdf_info("in.pdf").page_count
out = anyformat_pdf.select_pages("in.pdf", anyformat_pdf.parse_page_ranges("1-3, z", page_count=n))

# Remove the last page.
out = anyformat_pdf.remove_pages("in.pdf", -1)

# One file for each page.
files = anyformat_pdf.split_pdf("in.pdf")

# Rotate all pages by 90 degrees clockwise.
out = anyformat_pdf.rotate_pages("in.pdf", 90)
```

## Read the pages

```python
import anyformat_pdf

info = anyformat_pdf.read_pdf_info("paper.pdf")
info.page_count  # => 12
info.pages[0].width  # => 612.0
info.pages[0].rotation  # => 0
```

## Check a file

```python
import anyformat_pdf

anyformat_pdf.is_pdf_file("paper.pdf")
# => True

anyformat_pdf.detect_version_file("paper.pdf")
# => '1.7'
```

These functions read only the leading bytes of the file. When the file is
not a PDF file, `detect_version_file` returns `None`.

## Documentation

- [Getting started](https://anyformat.swc.rs/guide/python/getting-started)
- [API reference](https://anyformat.swc.rs/api/pdf)
- [Migrate from pypdf](https://anyformat.swc.rs/guide/python/migrate-from-pypdf)
- [Migrate from PyMuPDF](https://anyformat.swc.rs/guide/python/migrate-from-pymupdf)

## Requirements

CPython 3.10 or later. The package also supports the free-threaded builds of
CPython 3.14 and 3.15 (3.14t and 3.15t). It does not enable the GIL, and you
can call its functions from many threads at the same time.

PyPI has wheels for Linux (x86_64 and aarch64, glibc and musl), macOS (x86_64
and arm64), and Windows (x64 and arm64). On other platforms, pip builds the
package from the source distribution, which needs a Rust toolchain.

## Other anyformat packages

anyformat processes the file formats of the web. To identify a file of any
family, use [`anyformat-core`](https://pypi.org/project/anyformat-core/). The
other families are [`anyformat-image`](https://pypi.org/project/anyformat-image/),
[`anyformat-audio`](https://pypi.org/project/anyformat-audio/),
[`anyformat-video`](https://pypi.org/project/anyformat-video/),
[`anyformat-font`](https://pypi.org/project/anyformat-font/), and
[`anyformat-office`](https://pypi.org/project/anyformat-office/).

## License

Apache-2.0.
