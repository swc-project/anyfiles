import errno
import io
import sys
from pathlib import Path

import pytest

import anyformat_pdf


def test_reads_header_version() -> None:
    assert anyformat_pdf.detect_version(b"%PDF-1.7\n") == "1.7"
    assert anyformat_pdf.detect_version(b"%PDF-2.0\n") == "2.0"


def test_detects_pdf_data() -> None:
    assert anyformat_pdf.is_pdf(b"%PDF-1.4\n")
    assert not anyformat_pdf.is_pdf(b"plain text")


def test_returns_none_for_unknown_data() -> None:
    assert anyformat_pdf.detect_version(b"plain text") is None
    assert anyformat_pdf.detect_version(b"") is None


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
    assert anyformat_pdf.is_pdf(_LATE_HEADER)
    assert not anyformat_pdf.is_pdf(_TOO_LATE_HEADER)
    for index, data in enumerate(SAMPLES):
        path = tmp_path / f"sample-{index}.pdf"
        path.write_bytes(data)
        for argument in (path, str(path)):
            assert anyformat_pdf.is_pdf_file(argument) == anyformat_pdf.is_pdf(data), index
            assert anyformat_pdf.detect_version_file(argument) == anyformat_pdf.detect_version(data), index


def test_file_functions_report_a_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing.pdf"
    with pytest.raises(FileNotFoundError) as info:
        anyformat_pdf.is_pdf_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT
    with pytest.raises(FileNotFoundError):
        anyformat_pdf.detect_version_file(path)


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_file_functions_report_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        anyformat_pdf.is_pdf_file(tmp_path)


def test_is_pdf_stream_gives_the_result_of_is_pdf() -> None:
    for index, data in enumerate(SAMPLES):
        f = io.BytesIO(b"junk" + data)
        f.seek(4)
        assert anyformat_pdf.is_pdf_stream(f) == anyformat_pdf.is_pdf(data), index
        assert f.tell() == 4


def test_is_pdf_stream_reads_only_the_first_1031_bytes() -> None:
    f = _CountingReader(_TOO_LATE_HEADER)
    assert not anyformat_pdf.is_pdf_stream(f)
    assert f.bytes_read == 1031
    assert f.tell() == 0


def test_is_pdf_stream_requires_a_seekable_file() -> None:
    with pytest.raises(io.UnsupportedOperation):
        anyformat_pdf.is_pdf_stream(_Unseekable())
