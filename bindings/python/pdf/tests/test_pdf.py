import errno
import io
import sys
import sysconfig
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_pdf


def test_reads_header_version() -> None:
    assert anyfiles_pdf.detect_version(b"%PDF-1.7\n") == "1.7"
    assert anyfiles_pdf.detect_version(b"%PDF-2.0\n") == "2.0"


def test_detects_pdf_data() -> None:
    assert anyfiles_pdf.is_pdf(b"%PDF-1.4\n")
    assert not anyfiles_pdf.is_pdf(b"plain text")


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_pdf.detect_version(b"plain text") is None
    assert anyfiles_pdf.detect_version(b"") is None


# A header that starts at byte 1023, the last position that the functions
# search, and a header that starts after it.
_LATE_HEADER = b" " * 1023 + b"%PDF-1.4\n" + b" " * 1000
_TOO_LATE_HEADER = b" " * 1024 + b"%PDF-1.4\n" + b" " * 1000

SAMPLES = [
    b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n",
    b"%PDF-2.0\n",
    _LATE_HEADER,
    _TOO_LATE_HEADER,
    b"plain text",
    b"",
]


class _CountingReader(io.BytesIO):
    """A binary file object that counts the bytes that `read` returns."""

    def __init__(self, data: bytes) -> None:
        super().__init__(data)
        self.bytes_read = 0

    def read(self, size: "int | None" = -1) -> bytes:
        chunk = super().read(size)
        self.bytes_read += len(chunk)
        return chunk


class _Unseekable(io.RawIOBase):
    def readable(self) -> bool:
        return True

    def seekable(self) -> bool:
        return False


def test_file_functions_give_the_result_of_the_bytes_functions(tmp_path: Path) -> None:
    assert anyfiles_pdf.is_pdf(_LATE_HEADER)
    assert not anyfiles_pdf.is_pdf(_TOO_LATE_HEADER)
    for index, data in enumerate(SAMPLES):
        path = tmp_path / f"sample-{index}.pdf"
        path.write_bytes(data)
        for argument in (path, str(path)):
            assert anyfiles_pdf.is_pdf_file(argument) == anyfiles_pdf.is_pdf(data), index
            assert anyfiles_pdf.detect_version_file(argument) == anyfiles_pdf.detect_version(data), index


def test_file_functions_report_a_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing.pdf"
    with pytest.raises(FileNotFoundError) as info:
        anyfiles_pdf.is_pdf_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT
    with pytest.raises(FileNotFoundError):
        anyfiles_pdf.detect_version_file(path)


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_file_functions_report_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        anyfiles_pdf.is_pdf_file(tmp_path)


def test_is_pdf_stream_gives_the_result_of_is_pdf() -> None:
    for index, data in enumerate(SAMPLES):
        f = io.BytesIO(b"junk" + data)
        f.seek(4)
        assert anyfiles_pdf.is_pdf_stream(f) == anyfiles_pdf.is_pdf(data), index
        assert f.tell() == 4


def test_is_pdf_stream_reads_only_the_first_1031_bytes() -> None:
    f = _CountingReader(_TOO_LATE_HEADER)
    assert not anyfiles_pdf.is_pdf_stream(f)
    assert f.bytes_read == 1031
    assert f.tell() == 0


def test_is_pdf_stream_requires_a_seekable_file() -> None:
    with pytest.raises(io.UnsupportedOperation):
        anyfiles_pdf.is_pdf_stream(_Unseekable())


T = TypeVar("T")


def _call_in_threads(function: Callable[[], T], threads: int = 8) -> list[T]:
    """Calls `function` from `threads` threads at the same time."""
    barrier = threading.Barrier(threads)

    def call(_: int) -> T:
        barrier.wait()
        return function()

    with ThreadPoolExecutor(max_workers=threads) as executor:
        return list(executor.map(call, range(threads)))


@pytest.mark.skipif(
    not sysconfig.get_config_var("Py_GIL_DISABLED"),
    reason="needs a free-threaded build of Python",
)
def test_import_keeps_the_gil_disabled() -> None:
    # A free-threaded Python enables the GIL when it imports an extension
    # module that does not declare support for free threading.
    assert not sys._is_gil_enabled()


def test_detect_version_works_from_many_threads() -> None:
    results = _call_in_threads(lambda: anyfiles_pdf.detect_version(_LATE_HEADER))
    assert results == ["1.4"] * 8


def test_family_detection_and_stream_version(tmp_path):
    data = b" " * 1023 + b"%PDF-2.0"
    path = tmp_path / "example.pdf"
    path.write_bytes(data)
    assert anyfiles_pdf.supported_formats() == ["pdf"]
    assert anyfiles_pdf.detect_prefix_len(data) == 1031
    assert anyfiles_pdf.detect(b" " + data) is None
    match = anyfiles_pdf.detect(bytearray(data))
    assert match.format == "pdf" and match.mime_type == "application/pdf"
    assert anyfiles_pdf.detect_file(path) == match
    stream = io.BytesIO(b"junk" + data)
    stream.seek(4)
    assert anyfiles_pdf.detect_stream(stream) == match
    assert anyfiles_pdf.detect_version_stream(stream) == "2.0"
    assert stream.tell() == 4
    with pytest.raises(io.UnsupportedOperation):
        anyfiles_pdf.detect_version_stream(_Unseekable())
