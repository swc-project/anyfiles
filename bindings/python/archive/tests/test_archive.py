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

import anyfiles_archive

SAMPLE = b"\x1f\x8b\x08\0\0\0\0\0\0\x03"


def _zip_archive(name: bytes, content: bytes) -> bytes:
    """Returns a ZIP archive with one entry, without the central directory."""
    header = bytearray(30)
    header[0:4] = b"PK\x03\x04"
    header[4:6] = (20).to_bytes(2, "little")
    header[18:22] = len(content).to_bytes(4, "little")
    header[22:26] = len(content).to_bytes(4, "little")
    header[26:28] = len(name).to_bytes(2, "little")
    return bytes(header) + name + content


def test_detects_gzip_header() -> None:
    result = anyfiles_archive.detect(SAMPLE)
    assert result is not None
    assert result.format == "gzip"
    assert result.mime_type == "application/gzip"


def test_detects_zip_archive() -> None:
    result = anyfiles_archive.detect(_zip_archive(b"readme.txt", b"hello"))
    assert result is not None
    assert result.format == "zip"
    assert result.mime_type == "application/zip"


def test_returns_none_for_office_document() -> None:
    assert anyfiles_archive.detect(_zip_archive(b"word/document.xml", b"<w:document/>")) is None


def test_results_compare_by_value() -> None:
    assert anyfiles_archive.detect(SAMPLE) == anyfiles_archive.detect(SAMPLE)
    assert "format='gzip'" in repr(anyfiles_archive.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_archive.detect(b"plain text") is None
    assert anyfiles_archive.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "gzip" in anyfiles_archive.supported_formats()


MODULE = anyfiles_archive

_TAR = bytearray(512)
_TAR[0:9] = b"hello.txt"
_TAR[257:265] = b"ustar\x0000"
_GNU_TAR = bytearray(512)
_GNU_TAR[0:9] = b"hello.txt"
_GNU_TAR[257:265] = b"ustar  \0"

# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    _zip_archive(b"readme.txt", b"hello"),
    b"PK\x05\x06\0\0\0\0\0\0\0\0",
    bytes(_TAR),
    bytes(_GNU_TAR),
    b"\x1f\x8b\x08\0\0\0\0\0\0\x03",
    b"BZh91AY&SY",
    b"BZh9\x17\x72\x45\x38\x50\x90",
    b"\xfd7zXZ\0\0\x04",
    b"\x28\xb5\x2f\xfd\x24\x05",
    b"\x04\x22\x4d\x18\x64\x40",
    b"7z\xbc\xaf\x27\x1c\0\x04",
    b"Rar!\x1a\x07\0\xcf",
    b"Rar!\x1a\x07\x01\0\x33",
    # An office document is not a ZIP archive of this family.
    _zip_archive(b"word/document.xml", b"<w:document/>"),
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
    expected = anyfiles_archive.detect(SAMPLE)
    assert expected is not None
    assert _call_in_threads(lambda: anyfiles_archive.detect(SAMPLE)) == [expected] * 8


def test_indexed_zip_lifetime_and_position():
    from io import BytesIO
    from zipfile import ZipFile, ZIP_DEFLATED
    from anyfiles_archive import ArchiveError, open_archive

    file = BytesIO()
    with ZipFile(file, "w", ZIP_DEFLATED) as archive:
        archive.writestr("first", b"letters")
    source = BytesIO(b"prefix" + file.getvalue())
    source.seek(6)
    with open_archive(source) as reader:
        assert reader.format == "zip"
        assert reader.entries()[0].size == 7
        assert reader.read("first") == b"letters"
        reader.verify()
        member = reader.stream(0, start=1, end=5)
    with member:
        assert member.read(2) == b"et"
        assert member.seek(1) == 1
        assert member.read() == b"tte"
    assert source.tell() == 6
    with pytest.raises(ArchiveError) as exc:
        reader.read(0)
    assert exc.value.code == "CLOSED"


def test_indexed_tar_and_input_limit():
    import io
    import tarfile
    from anyfiles_archive import ArchiveError, ArchiveLimits, open_archive

    for mode, expected in [("w", "tar"), ("w:gz", "tar.gz")]:
        sink = io.BytesIO()
        with tarfile.open(fileobj=sink, mode=mode) as tar:
            for data in (b"first", b"last"):
                header = tarfile.TarInfo("same")
                header.size = len(data)
                tar.addfile(header, io.BytesIO(data))
        with open_archive(iter([sink.getvalue()])) as reader:
            assert reader.format == expected
            assert reader.entry_count == 2
            assert reader.read(0) == b"first"
            assert reader.read("same") == b"last"
        with pytest.raises(ArchiveError) as exc:
            open_archive(sink.getvalue(), limits=ArchiveLimits(max_entries=1))
        assert exc.value.code == "LIMIT_EXCEEDED"


def test_writer_interoperability_and_prepared_length(tmp_path):
    import tarfile
    import zipfile
    from anyfiles_archive import WriteEntry, create_archive_file, prepare_archive

    (tmp_path / "a").write_bytes(b"body")
    items = [WriteEntry("a", path=tmp_path / "a"), WriteEntry("extra", produce=lambda f: f.write(b"!"), size=1)]
    for fmt in ["zip", "tar", "tar.gz"]:
        target = tmp_path / ("archive." + fmt)
        opts = dict(format=fmt, level=0, reproducible=True)
        create_archive_file(target, items, **opts)
        if fmt == "zip":
            with zipfile.ZipFile(target) as z:
                assert z.read("a") == b"body"
                assert z.read("extra") == b"!"
        else:
            with tarfile.open(target) as tar:
                assert tar.extractfile("a").read() == b"body"
                assert tar.extractfile("extra").read() == b"!"
        prepared = prepare_archive(items, **opts)
        assert prepared.content_length == (target.stat().st_size if fmt == "zip" else None)
        assert b"".join(prepared.stream()) == target.read_bytes()


def test_archive_file_inside_source_directory(tmp_path):
    from zipfile import ZipFile
    from anyfiles_archive import WriteEntry, create_archive_file
    (tmp_path / "doc").write_bytes(b"hello")
    output = tmp_path / "bundle.zip"
    create_archive_file(output, [WriteEntry(".", path=tmp_path)], format="zip")
    with ZipFile(output) as archive:
        assert archive.namelist() == ["doc"]


def test_scan_before_transport_eof():
    import anyfiles_archive as a

    tar = a.create_archive([a.WriteEntry("member", data=b"payload")], format="tar")
    closed = []
    def transport():
        try:
            yield tar[:519]
            pytest.fail("scan consumed the transport tail")
        finally:
            closed.append(True)
    with a.scan_archive(transport()) as cursor:
        assert cursor.entry_count is None
        entry = next(cursor)
        assert entry.name == "member"
        with entry.stream() as member:
            assert member.read() == b"payload"
    assert closed

    for fmt in ["zip", "tar.gz"]:
        data = a.create_archive([a.WriteEntry("member", data=b"x")], format=fmt)
        with a.scan_archive(iter([data])) as cursor:
            assert cursor.entry_count == (1 if fmt == "zip" else None)
            assert [e.stream().read() for e in cursor] == [b"x"]


@pytest.mark.parametrize("format", ["tar", "tar.gz"])
def test_scan_tar_at_payload_limit(format):
    import anyfiles_archive as a

    data = a.create_archive([a.WriteEntry("PKG-INFO", data=b"hello")], format=format)
    with a.scan_archive(iter([data]), limits=a.ArchiveLimits(max_total_bytes=5)) as cursor:
        assert [(e.name, e.stream().read()) for e in cursor] == [("PKG-INFO", b"hello")]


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
    assert anyfiles_archive.detect_stream(stream) is None
    assert stream.tell() == 4
