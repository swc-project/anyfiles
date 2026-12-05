import os
from typing import BinaryIO

def is_pdf(data: bytes) -> bool:
    """Returns `True` when `data` starts with a PDF file header."""

def detect_version(data: bytes) -> str | None:
    """Reads the version, for example `"1.7"`, from the PDF header of `data`.

    Returns `None` when the first 1024 bytes of `data` do not contain a PDF
    header.
    """

def is_pdf_file(path: str | os.PathLike[str]) -> bool:
    """Returns `True` when the file at `path` starts with a PDF file header.
    Reads only the first 1031 bytes.
    """

def detect_version_file(path: str | os.PathLike[str]) -> str | None:
    """Reads the version, for example `"1.7"`, from the PDF header of the file at
    `path`. Reads only the first 1031 bytes.

    Returns `None` when the first 1024 bytes of the file do not contain a PDF
    header.
    """

def is_pdf_stream(f: BinaryIO) -> bool:
    """Returns `True` when the seekable binary file object `f` starts with a PDF
    file header. Reads up to 1031 bytes from the position of `f`, and then
    seeks back to that position.
    """
