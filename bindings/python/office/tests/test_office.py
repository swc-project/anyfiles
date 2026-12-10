import errno
import io
import sys
import sysconfig
import threading
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_office

SAMPLE = b"{\\rtf1\\ansi"


def test_detects_rtf_header() -> None:
    result = anyfiles_office.detect(SAMPLE)
    assert result is not None
    assert result.format == "rtf"
    assert result.mime_type == "application/rtf"


def test_results_compare_by_value() -> None:
    assert anyfiles_office.detect(SAMPLE) == anyfiles_office.detect(SAMPLE)
    assert "format='rtf'" in repr(anyfiles_office.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_office.detect(b"plain text") is None
    assert anyfiles_office.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "rtf" in anyfiles_office.supported_formats()


MODULE = anyfiles_office


def _zip(entries: "list[tuple[bytes, bytes]]") -> bytes:
    """Makes a ZIP archive with stored entries."""
    out = b""
    for name, content in entries:
        size = len(content).to_bytes(4, "little")
        out += b"PK\x03\x04" + bytes([20] + [0] * 13) + size + size
        out += len(name).to_bytes(2, "little") + b"\0\0" + name + content
    return out


# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    _zip(
        [
            (b"[Content_Types].xml", b"<Types/>"),
            (b"_rels/.rels", b"<Relationships/>"),
            (b"word/document.xml", b"<w:document/>"),
        ]
    ),
    _zip([(b"[Content_Types].xml", b"x" * 5000), (b"xl/workbook.xml", b"<workbook/>")]),
    _zip([(b"ppt/presentation.xml", b"<p/>")]),
    _zip([(b"mimetype", b"application/vnd.oasis.opendocument.text")]),
    _zip([(b"mimetype", b"application/vnd.oasis.opendocument.spreadsheet")]),
    _zip([(b"mimetype", b"application/vnd.oasis.opendocument.presentation")]),
    b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
    b"{\\rtf1\\ansi",
    _zip([(b"readme.txt", b"hello")]),
    b"plain text",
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


class _ByteReader(io.BytesIO):
    """A binary file object whose `read` returns one byte at a time."""

    def read(self, size: "int | None" = -1) -> bytes:
        return super().read(1)


class _Unseekable(io.RawIOBase):
    def readable(self) -> bool:
        return True

    def seekable(self) -> bool:
        return False


def test_detect_file_gives_the_result_of_detect(tmp_path: Path) -> None:
    for index, data in enumerate(SAMPLES):
        path = tmp_path / f"sample-{index}"
        path.write_bytes(data)
        expected = MODULE.detect(data)
        assert MODULE.detect_file(path) == expected, index
        assert MODULE.detect_file(str(path)) == expected, index


def test_detect_file_reports_a_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing"
    with pytest.raises(FileNotFoundError) as info:
        MODULE.detect_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_detect_file_reports_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        MODULE.detect_file(tmp_path)


def test_detect_file_rejects_a_path_of_a_wrong_type() -> None:
    with pytest.raises(TypeError):
        MODULE.detect_file(42)  # type: ignore[arg-type]


def test_detect_stream_gives_the_result_of_detect() -> None:
    for index, data in enumerate(SAMPLES):
        for f in (io.BytesIO(b"junk" + data), _ByteReader(b"junk" + data)):
            f.seek(4)
            assert MODULE.detect_stream(f) == MODULE.detect(data), index
            assert f.tell() == 4


@pytest.mark.parametrize("entry", ["xl/workbook.xml", "unrelated.xml"])
def test_detect_stream_checks_zip_directory(tmp_path: Path, entry: str) -> None:
    class StreamingZip(io.BytesIO):
        def seek(self, *args: int) -> int:
            raise io.UnsupportedOperation("streaming ZIP output")

    out = StreamingZip()
    with zipfile.ZipFile(out, "w") as archive:
        archive.writestr("[Content_Types].xml", b"x" * (256 * 1024))
        archive.writestr(entry, b"<workbook/>")
    data = out.getvalue()
    path = tmp_path / "streamed.zip"
    path.write_bytes(data)
    expected = MODULE.detect(data)
    assert (expected.format if expected else None) == (
        "xlsx" if entry == "xl/workbook.xml" else None
    )
    f = _CountingReader(b"pad!" + data)
    f.seek(4)
    assert MODULE.detect_stream(f) == MODULE.detect_file(path) == expected
    assert f.tell() == 4
    assert f.bytes_read < len(data)


def test_detect_stream_reads_only_the_prefix() -> None:
    for data in SAMPLES:
        f = _CountingReader(data + bytes(100_000))
        MODULE.detect_stream(f)
        assert f.bytes_read == MODULE.detect_prefix_len(f.getvalue())
        assert f.tell() == 0


def test_detect_stream_reads_a_real_file(tmp_path: Path) -> None:
    path = tmp_path / "sample"
    path.write_bytes(SAMPLES[0])
    with path.open("rb") as f:
        f.seek(0)
        assert MODULE.detect_stream(f) == MODULE.detect(SAMPLES[0])
        assert f.tell() == 0


def test_detect_stream_requires_a_seekable_file() -> None:
    with pytest.raises(io.UnsupportedOperation):
        MODULE.detect_stream(_Unseekable())


def test_detect_stream_rejects_a_text_file() -> None:
    f = io.StringIO("text")
    with pytest.raises(TypeError):
        MODULE.detect_stream(f)  # type: ignore[arg-type]
    assert f.tell() == 0


def test_detect_prefix_len_gives_the_bytes_that_detect_needs() -> None:
    for data in SAMPLES:
        assert MODULE.detect_prefix_len(data) >= 1
    assert MODULE.detect_prefix_len(b"") >= 1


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


def test_detect_works_from_many_threads() -> None:
    expected = anyfiles_office.detect(SAMPLE)
    assert expected is not None
    assert _call_in_threads(lambda: anyfiles_office.detect(SAMPLE)) == [expected] * 8
