def is_pdf(data: bytes) -> bool:
    """Returns `True` when `data` starts with a PDF file header."""

def detect_version(data: bytes) -> str | None:
    """Reads the version, for example `"1.7"`, from the PDF header of `data`.

    Returns `None` when the first 1024 bytes of `data` do not contain a PDF
    header.
    """
