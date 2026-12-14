import errno
import io
import random
import sys
import sysconfig
import threading
import tracemalloc
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles

PNG = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
M4A = b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"
MP4 = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2"
PDF = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n"


def test_detects_png() -> None:
    result = anyfiles.detect(PNG)
    assert result is not None
    assert result.family == "image"
    assert result.format == "png"
    assert result.mime_type == "image/png"
    assert result.extensions == ("png",)


def test_detects_m4a_as_audio_and_mp4_as_video() -> None:
    m4a = anyfiles.detect(M4A)
    assert m4a is not None
    assert (m4a.family, m4a.format) == ("audio", "m4a")
    mp4 = anyfiles.detect(MP4)
    assert mp4 is not None
    assert (mp4.family, mp4.format) == ("video", "mp4")


def test_detects_pdf() -> None:
    result = anyfiles.detect(PDF)
    assert result is not None
    assert result.family == "pdf"
    assert result.format == "pdf"
    assert result.mime_type == "application/pdf"
    assert result.extensions == ("pdf",)


def test_detects_a_format_of_each_family() -> None:
    samples = [
        ("font", "woff2", b"wOF2OTTO"),
        ("archive", "gzip", b"\x1f\x8b\x08\0"),
        ("office", "rtf", b"{\\rtf1\\ansi"),
        ("image", "jpeg", b"\xff\xd8\xff\xe0\0\x10JFIF\0"),
    ]
    for family, format, data in samples:
        result = anyfiles.detect(data)
        assert result is not None
        assert (result.family, result.format) == (family, format)
    jpeg = anyfiles.detect(b"\xff\xd8\xff")
    assert jpeg is not None
    assert jpeg.extensions == ("jpg", "jpeg")


def test_accepts_bytes_like_objects() -> None:
    for data in (bytearray(PNG), memoryview(PNG)):
        result = anyfiles.detect(data)
        assert result is not None
        assert result.format == "png"


def test_results_compare_by_value() -> None:
    assert anyfiles.detect(PNG) == anyfiles.detect(PNG)
    assert hash(anyfiles.detect(PNG)) == hash(anyfiles.detect(PNG))
    assert repr(anyfiles.detect(PNG)) == (
        "DetectedFile(family='image', format='png', mime_type='image/png', extensions=('png',))"
    )


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles.detect(b"plain text") is None
    assert anyfiles.detect(b"") is None
    # 16 bytes from a fixed seed, so that the test is repeatable.
    assert anyfiles.detect(random.Random(29).randbytes(16)) is None


def test_limits_the_detection_to_the_families() -> None:
    assert anyfiles.detect(PNG, families=["audio"]) is None
    assert anyfiles.detect(PNG, families=[]) is None
    result = anyfiles.detect(PNG, families=("audio", "image"))
    assert result is not None
    assert result.format == "png"
    assert anyfiles.detect(PNG, families=None) == anyfiles.detect(PNG)


def test_rejects_arguments_of_a_wrong_type() -> None:
    with pytest.raises(TypeError):
        anyfiles.detect("text")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles.detect(PNG, families="image")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles.detect(PNG, ["image"])  # type: ignore[misc]
    with pytest.raises(ValueError, match="unknown family 'zip'"):
        anyfiles.detect(PNG, families=["zip"])  # type: ignore[list-item]


def test_lists_the_formats_of_every_family() -> None:
    formats = anyfiles.SUPPORTED_FORMATS
    assert isinstance(formats, tuple)
    assert list(dict.fromkeys(format.family for format in formats)) == [
        "image",
        "video",
        "audio",
        "font",
        "archive",
        "pdf",
        "office",
    ]
    assert formats[0] == anyfiles.detect(PNG)
    assert any(format.family == "pdf" and format.format == "pdf" for format in formats)
    for format in formats:
        assert format.extensions
    keys = [(format.family, format.format) for format in formats]
    assert len(set(keys)) == len(keys)


def test_returns_an_entry_of_supported_formats() -> None:
    for data in (PNG, M4A, MP4, PDF):
        result = anyfiles.detect(data)
        assert result in anyfiles.SUPPORTED_FORMATS


# An MP3 file that starts with an ID3v2 tag: a header of 10 bytes and a body of
# 100000 bytes. The audio family needs the whole tag and 4096 more bytes.
ID3_LEN = 10 + 100_000
MP3 = b"ID3\x04\0\0\x00\x06\x0d\x20" + bytes(ID3_LEN - 10) + b"\xff\xfb\x90\x00" + bytes(8192)

SAMPLES = [PNG, M4A, MP4, PDF, MP3, b"plain text", b""]
FAMILY_LISTS = [None, ["image"], ["audio", "pdf"], []]


def test_detect_prefix_len_gives_the_largest_prefix_of_the_families() -> None:
    assert anyfiles.detect_prefix_len(MP3) == ID3_LEN + 4096
    assert anyfiles.detect_prefix_len(MP3, families=["image"]) < 1024
    assert anyfiles.detect_prefix_len(MP3, families=[]) == 0
    prefix = MP3[: anyfiles.detect_prefix_len(MP3)]
    result = anyfiles.detect(prefix)
    assert result is not None
    assert result.format == "mp3"
    with pytest.raises(ValueError):
        anyfiles.detect_prefix_len(PNG, families=["zip"])


def test_detect_file_gives_the_result_of_detect(tmp_path: Path) -> None:
    for index, data in enumerate(SAMPLES):
        path = tmp_path / f"sample-{index}"
        path.write_bytes(data)
        for families in FAMILY_LISTS:
            expected = anyfiles.detect(data, families=families)
            assert anyfiles.detect_file(path, families=families) == expected, index
            assert anyfiles.detect_file(str(path), families=families) == expected, index


def test_detect_file_reports_errors(tmp_path: Path) -> None:
    path = tmp_path / "missing"
    with pytest.raises(FileNotFoundError) as info:
        anyfiles.detect_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT
    with pytest.raises(TypeError):
        anyfiles.detect_file(42)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        anyfiles.detect_file(path, families="image")  # type: ignore[arg-type]


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_detect_file_reports_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        anyfiles.detect_file(tmp_path)


class _CountingReader(io.BytesIO):
    """A binary file object that counts the bytes that `read` returns."""

    def __init__(self, data: bytes) -> None:
        super().__init__(data)
        self.bytes_read = 0

    def read(self, size: "int | None" = -1) -> bytes:
        chunk = super().read(size)
        self.bytes_read += len(chunk)
        return chunk


def test_detect_stream_gives_the_result_of_detect() -> None:
    for index, data in enumerate(SAMPLES):
        for families in FAMILY_LISTS:
            f = io.BytesIO(b"junk" + data)
            f.seek(4)
            expected = anyfiles.detect(data, families=families)
            assert anyfiles.detect_stream(f, families=families) == expected, index
            assert f.tell() == 4


def test_detect_stream_reads_only_the_prefix() -> None:
    for families in FAMILY_LISTS:
        f = _CountingReader(MP3)
        anyfiles.detect_stream(f, families=families)
        assert f.bytes_read == anyfiles.detect_prefix_len(MP3, families=families)
        assert f.tell() == 0


def test_detect_stream_requires_a_seekable_file() -> None:
    class Unseekable(io.BytesIO):
        def seekable(self) -> bool:
            return False

    with pytest.raises(io.UnsupportedOperation):
        anyfiles.detect_stream(Unseekable(PNG))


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
    expected = anyfiles.detect(PNG)
    assert _call_in_threads(lambda: anyfiles.detect(PNG)) == [expected] * 8


def test_zip_directory_from_current_position() -> None:
    class Writer(io.BytesIO):
        def seek(self, *args: int) -> int:
            raise io.UnsupportedOperation

    output = Writer()
    with zipfile.ZipFile(output, "w") as archive:
        archive.writestr("[Content_Types].xml", bytes(4096))
        archive.writestr("xl/workbook.xml", b"<workbook/>")
    stream = io.BytesIO(b"skip" + output.getvalue())
    stream.seek(4)
    for families in (None, ["office"], ["archive"], ["image"]):
        detected = anyfiles.detect_stream(stream, families=families)
        assert detected == anyfiles.detect(output.getvalue(), families=families)
        assert stream.tell() == 4
    detected = anyfiles.detect_stream(stream)
    assert detected is not None and detected.format == "xlsx"


def _peak_allocation(call: Callable[[], object]) -> int:
    """Returns the most memory that `call` holds at once, in bytes."""
    tracemalloc.start()
    try:
        tracemalloc.reset_peak()
        before = tracemalloc.get_traced_memory()[0]
        call()
        return tracemalloc.get_traced_memory()[1] - before
    finally:
        tracemalloc.stop()


def _zip(*names: str) -> bytes:
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as archive:
        for name in names:
            archive.writestr(name, b"x" * 100)
    return out.getvalue()


def test_buffers_give_the_results_of_bytes() -> None:
    samples = [
        b"",
        PNG,
        MP4,
        M4A,
        PDF,
        b"ID3\x03\0\0\0\0\x20\0" + bytes(0x20) + b"\xff\xfb\x90\0" + bytes(5000),
        b"\0\0\0\x20ftypisom" + bytes(2000),
        _zip("[Content_Types].xml", "word/document.xml"),
        _zip("a.txt", "b.txt"),
        bytes(10000),
    ]
    family_sets = [None, ["video"], ["image", "video"], ["office", "archive"], []]
    for data in samples:
        backing = bytearray(2 * len(data))
        backing[::2] = data
        buffers = [bytearray(data), memoryview(data), memoryview(backing)[::2]]
        for families in family_sets:
            detected = anyfiles.detect(data, families=families)
            prefix_len = anyfiles.detect_prefix_len(data, families=families)
            for buffer in buffers:
                assert anyfiles.detect(buffer, families=families) == detected
                assert anyfiles.detect_prefix_len(buffer, families=families) == prefix_len


def test_buffers_use_the_zip_directory_after_data_descriptors() -> None:
    class Writer(io.BytesIO):
        def seek(self, *args: int) -> int:
            raise io.UnsupportedOperation

    output = Writer()
    with zipfile.ZipFile(output, "w") as archive:
        archive.writestr("[Content_Types].xml", bytes(4096))
        archive.writestr("xl/workbook.xml", b"<workbook/>")
    data = output.getvalue()
    for families in (None, ["office"], ["archive"]):
        detected = anyfiles.detect(data, families=families)
        for buffer in (bytearray(data), memoryview(data), memoryview(data)[:]):
            assert anyfiles.detect(buffer, families=families) == detected
    detected = anyfiles.detect(bytearray(data))
    assert detected is not None and detected.format == "xlsx"


def test_detection_copies_only_the_prefix_of_large_buffers() -> None:
    data = bytearray(MP4 + bytes(16 << 20))
    view = memoryview(data)
    for families in (None, ["video"]):
        detected = anyfiles.detect(view, families=families)
        assert detected is not None and detected.format == "mp4"
        assert anyfiles.detect(bytes(data), families=families) == detected
        assert _peak_allocation(lambda: anyfiles.detect(view, families=families)) < 1 << 20
        assert _peak_allocation(lambda: anyfiles.detect_prefix_len(view, families=families)) < 1 << 20
