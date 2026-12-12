"""High-performance PDF processing.

This module is the public API of the anyfiles-pdf package. The native
extension module `anyfiles_pdf._native` implements it. Optional feature
packages will connect to the public API here.
"""

import os
import sys
from typing import TYPE_CHECKING, Iterable, SupportsIndex

from ._native import (
    PageIndexError,
    PdfError,
    PdfInfo,
    PdfSummary,
    PdfPageInfo,
    PdfParseError,
    PdfPart,
    PdfPasswordError,
    PdfRect,
    UnsupportedPdfError,
    detect_version,
    detect_version_file,
    is_pdf,
    is_pdf_file,
    is_pdf_stream,
    merge_pdfs,
    parse_page_ranges,
    read_pdf_info,
    read_pdf_summary,
    remove_pages,
    rotate_pages,
    select_pages,
    split_pdf,
)

if sys.version_info >= (3, 12):
    from collections.abc import Buffer
elif TYPE_CHECKING:
    from typing_extensions import Buffer
else:
    # `collections.abc.Buffer` is new in Python 3.12. The package does not
    # depend on typing_extensions at run time.
    Buffer = bytes | bytearray | memoryview

# A PDF file: an object with the buffer protocol (bytes, bytearray,
# memoryview, mmap), or the path of a file. A `str` is a path.
PdfSource = Buffer | str | os.PathLike[str]

# An item of a page selection. Annotate a mixed list as
# `list[PageSelectionItem]`, because a type checker infers `list[object]`.
PageSelectionItem = SupportsIndex | slice

# A 0-based page index (negative counts from the end), a slice, or an
# iterable of them (a list, a range, a generator, a NumPy array). A `tuple`
# raises `TypeError`.
PageSelection = SupportsIndex | slice | Iterable[SupportsIndex | slice]

# A password to open an encrypted PDF. A `str` is encoded as the security
# handler requires. `bytes` are used as is.
PdfPassword = str | bytes

__all__ = [
    "PageIndexError",
    "PageSelection",
    "PageSelectionItem",
    "PdfError",
    "PdfInfo",
    "PdfSummary",
    "PdfPageInfo",
    "PdfParseError",
    "PdfPart",
    "PdfPassword",
    "PdfPasswordError",
    "PdfRect",
    "PdfSource",
    "UnsupportedPdfError",
    "detect_version",
    "detect_version_file",
    "is_pdf",
    "is_pdf_file",
    "is_pdf_stream",
    "merge_pdfs",
    "parse_page_ranges",
    "read_pdf_info",
    "read_pdf_summary",
    "remove_pages",
    "rotate_pages",
    "select_pages",
    "split_pdf",
]
