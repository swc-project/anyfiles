import errno
import io
import sys
import sysconfig
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyformat_font

SAMPLE = b"wOF2OTTO"


def test_detects_woff2_header() -> None:
    result = anyformat_font.detect(SAMPLE)
    assert result is not None
    assert result.format == "woff2"
    assert result.mime_type == "font/woff2"


def test_results_compare_by_value() -> None:
    assert anyformat_font.detect(SAMPLE) == anyformat_font.detect(SAMPLE)
    assert "format='woff2'" in repr(anyformat_font.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyformat_font.detect(b"plain text") is None
    assert anyformat_font.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "woff2" in anyformat_font.supported_formats()


MODULE = anyformat_font

_EOT = bytearray(36)
_EOT[8:12] = (0x00020001).to_bytes(4, "little")
_EOT[34:36] = b"LP"

# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    b"\0\x01\0\0\0\x0f\0\x80",
    b"true\0\x0f\0\x80",
    b"OTTO\0\x0b\0\x80",
    b"ttcf\0\x01\0\0",
    b"wOFF\0\x01\0\0",
    b"wOF2OTTO",
    bytes(_EOT),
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
    expected = anyformat_font.detect(SAMPLE)
    assert expected is not None
    assert _call_in_threads(lambda: anyformat_font.detect(SAMPLE)) == [expected] * 8
