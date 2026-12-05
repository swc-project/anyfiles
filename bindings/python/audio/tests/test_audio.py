import errno
import io
import sys
from pathlib import Path

import pytest

import anyformat_audio

SAMPLE = b"fLaC\x00\x00\x00\x22"


def test_detects_flac_header() -> None:
    result = anyformat_audio.detect(SAMPLE)
    assert result is not None
    assert result.format == "flac"
    assert result.mime_type == "audio/flac"


def test_results_compare_by_value() -> None:
    assert anyformat_audio.detect(SAMPLE) == anyformat_audio.detect(SAMPLE)
    assert "format='flac'" in repr(anyformat_audio.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyformat_audio.detect(b"plain text") is None
    assert anyformat_audio.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "flac" in anyformat_audio.supported_formats()


MODULE = anyformat_audio

_OGG_OPUS = bytearray(36)
_OGG_OPUS[:4] = b"OggS"
_OGG_OPUS[26] = 1
_OGG_OPUS[28:36] = b"OpusHead"

# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    b"\xff\xfb\x90\x64",
    b"ID3\x04\0\0\0\0\0\x02\0\0\xff\xfb\x90\x64",
    b"ID3\x04\0\0\0\0\0\x00fLaC\0\0\0\x22",
    b"\xff\xf1\x50\x80",
    b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42",
    b"fLaC\0\0\0\x22",
    b"RIFF\x24\0\0\0WAVEfmt ",
    b"FORM\0\0\0\x2eAIFFCOMM",
    bytes(_OGG_OPUS),
    b"OggS\0\x02" + bytes(20) + b"\x01\x1e\x01vorbis",
    b"MThd\0\0\0\x06",
    b"#!AMR\n",
    b"plain text",
]


def _mp3_with_tag() -> bytes:
    """An MP3 file with a 200 KiB ID3v2 tag."""
    size = 200 * 1024
    header = b"ID3\x04\0\0" + bytes((size >> (7 * i)) & 0x7F for i in (3, 2, 1, 0))
    return header + bytes(size) + b"\xff\xfb\x90\x64" + bytes(100)


def test_detect_stream_reads_a_whole_id3v2_tag() -> None:
    data = _mp3_with_tag()
    assert MODULE.detect_prefix_len(data) == 10 + 200 * 1024 + 4096
    f = io.BytesIO(data)
    result = MODULE.detect_stream(f)
    assert result is not None
    assert result.format == "mp3"
    assert f.tell() == 0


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
