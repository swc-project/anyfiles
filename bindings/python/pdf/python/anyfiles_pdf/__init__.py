"""High-performance PDF processing.

This module is the public API of the anyfiles-pdf package. The native
extension module `anyfiles_pdf._native` implements it. Optional feature
packages will connect to the public API here.
"""

import os
import sys
from typing import TYPE_CHECKING, BinaryIO, Iterable, Literal, NamedTuple, SupportsIndex

from ._native import (
    HEADER_PREFIX_LEN as _HEADER_PREFIX_LEN,
    detect_version_stream,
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
    select_page_ranges,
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


class DetectedFormat(NamedTuple):
    """A PDF header match. This does not validate the document."""

    format: Literal["pdf"] = "pdf"
    mime_type: Literal["application/pdf"] = "application/pdf"


def detect(data: Buffer) -> DetectedFormat | None:
    """Check the header of a byte buffer."""
    view = memoryview(data)
    prefix = view.cast("B")[:_HEADER_PREFIX_LEN] if view.c_contiguous else view
    return DetectedFormat() if is_pdf(prefix.tobytes()) else None


def detect_prefix_len(data: Buffer) -> int:
    """Return the fixed prefix size for PDF header detection."""
    memoryview(data)
    return _HEADER_PREFIX_LEN


def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Check a file header without reading the entire file."""
    return DetectedFormat() if is_pdf_file(path) else None


def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Check a seekable stream and restore its position."""
    return DetectedFormat() if is_pdf_stream(f) else None


def supported_formats() -> list[str]:
    return ["pdf"]


__all__ = [
    "DetectedFormat",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "detect_version_stream",
    "supported_formats",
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
    "select_page_ranges",
    "select_pages",
    "split_pdf",
]
