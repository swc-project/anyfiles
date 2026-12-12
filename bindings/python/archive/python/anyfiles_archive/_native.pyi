import os
from typing import BinaryIO, final

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"zip"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None:
    """Identifies the archive format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: bytes | bytearray | memoryview) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the archive format of the file at `path`. Reads the prefix and may
    check the ZIP central directory.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the archive format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""

class ArchiveError(ValueError):
    code: str
    index: int | None
    entry_name: str | None

class NativeMember:
    def chunk(self, length: int) -> bytes: ...

class NativeReader:
    def info(self) -> str: ...
    def entry(self, index: int) -> str: ...
    def matching(self, name: str) -> list[int]: ...
    def entries(self) -> str: ...
    def find(self, name: str) -> int: ...
    def resolved_index(self, index: int, follow: bool) -> int: ...
    def member(self, index: int, start: int, end: int | None, follow: bool) -> NativeMember: ...
    def read(self, index: int, follow: bool) -> bytes: ...
    def verify(self) -> None: ...

def open_reader(options: str, *, data: bytes | None = None, path: str | os.PathLike[str] | None = None,
                positioned: tuple[object, int] | None = None) -> NativeReader: ...

class NativeWriter:
    @staticmethod
    def extraction(path: str | os.PathLike[str], options: str, limits: str) -> NativeWriter: ...
    def extract_entry(self, metadata: str | None) -> None: ...
    def close(self) -> None: ...
    def __init__(self, options: str) -> None: ...
    def entry(self, metadata: str | None) -> None: ...
    def data(self, data: bytes | None) -> None: ...
    def event(self) -> tuple[str, bytes | None, str | None]: ...

def planned_length(options: str, entries: str) -> int | None: ...

class NativeScan:
    def __init__(self, size: int | None, options: str) -> None: ...
    def event(self) -> tuple[str, int | None, int, str | None, bytes | None]: ...
    def request(self, chunk: bool) -> None: ...
    def data(self, data: bytes) -> None: ...
