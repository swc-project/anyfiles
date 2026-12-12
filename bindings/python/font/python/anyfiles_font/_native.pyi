import os
from typing import BinaryIO, final

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"woff2"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None:
    """Identifies the font format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: bytes | bytearray | memoryview) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the font format of the file at `path`. Reads only the leading
    bytes that `detect_prefix_len` asks for.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the font format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""


@final
class FontFile:
    """An immutable snapshot returned by open_font."""

    @property
    def format(self) -> str: ...
    @property
    def face_count(self) -> int: ...

class FontError(ValueError): ...
class FontParseError(FontError): ...
class UnsupportedFontError(FontError): ...
class FontLimitError(FontError): ...
class FontFaceError(FontError): ...


def process_font(input: bytes | str | os.PathLike[str] | FontFile, request: str) -> FontFile | bytes | str: ...
