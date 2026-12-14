import errno
import io
import sys
import sysconfig
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_audio

SAMPLE = b"fLaC\x00\x00\x00\x22"


def test_detects_flac_header() -> None:
    result = anyfiles_audio.detect(SAMPLE)
    assert result is not None
    assert result.format == "flac"
    assert result.mime_type == "audio/flac"


def test_results_compare_by_value() -> None:
    assert anyfiles_audio.detect(SAMPLE) == anyfiles_audio.detect(SAMPLE)
    assert "format='flac'" in repr(anyfiles_audio.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_audio.detect(b"plain text") is None
    assert anyfiles_audio.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "flac" in anyfiles_audio.supported_formats()


MODULE = anyfiles_audio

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


def _mp3_with_large_tag(frame: bytes = b"\xff\xfb\x90\x64") -> bytes:
    """An MP3 file with an ID3v2 tag larger than the 16 MiB prefix limit."""
    size = (16 << 20) + 1000
    header = b"ID3\x04\0\0" + bytes((size >> (7 * i)) & 0x7F for i in (3, 2, 1, 0))
    return header + bytes(size) + frame + bytes(4096)


def test_detects_files_with_tags_larger_than_the_prefix_limit(tmp_path: Path) -> None:
    data = _mp3_with_large_tag()
    assert MODULE.detect_prefix_len(data[:10]) == 16 << 20
    expected = MODULE.detect(data)
    assert expected is not None
    assert expected.format == "mp3"

    path = tmp_path / "large-tag.mp3"
    path.write_bytes(data)
    assert MODULE.detect_file(path) == expected

    f = io.BytesIO(b"junk" + data)
    f.seek(4)
    assert MODULE.detect_stream(f) == expected
    assert f.tell() == 4
    with path.open("rb") as file:
        assert MODULE.detect_stream(file) == expected
        assert file.tell() == 0

    # Another stream after the tag, and no stream.
    flac = _mp3_with_large_tag(b"fLaC\0\0\0\x22")
    result = MODULE.detect_stream(io.BytesIO(flac))
    assert result is not None
    assert result.format == "flac"
    assert MODULE.detect_stream(io.BytesIO(_mp3_with_large_tag(b"\xff\xd8\xff\xe0"))) is None


def test_detect_stream_rejects_an_incomplete_large_tag() -> None:
    # The header declares a tag of 20 MiB, but the file ends in it.
    data = b"ID3\x04\0\0\x0a\0\0\0" + bytes(1 << 20) + b"\xff\xfb\x90\x64"
    assert MODULE.detect(data) is None
    assert MODULE.detect_stream(io.BytesIO(data)) is None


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


# ---------------------------------------------------------------------------
# read_audio_info
# ---------------------------------------------------------------------------


def _synchsafe(n: int) -> bytes:
    return bytes((n >> (7 * i)) & 0x7F for i in (3, 2, 1, 0))


def _frame(frame_id: str, body: "str | bytes") -> bytes:
    """An ID3v2.4 frame with UTF-8 text, or with raw data."""
    data = b"\x03" + body.encode() if isinstance(body, str) else body
    return frame_id.encode() + _synchsafe(len(data)) + b"\0\0" + data


def _mp3_file() -> bytes:
    """An ID3v2.4 tag and 100 frames of MPEG-1 Layer III at 128 kbit/s and
    44.1 kHz, 417 bytes each."""
    frames = b"".join(
        [
            _frame("TIT2", "Song"),
            _frame("TPE1", "A\0B"),
            _frame("TRCK", "3/12"),
            _frame("TDRC", "2024-05-01"),
            _frame("APIC", b"\x03image/png\0\x03\0\x89PNG"),
        ]
    )
    tag = b"ID3\x04\0\0" + _synchsafe(len(frames)) + frames
    frame = b"\xff\xfb\x90\x44" + bytes(413)
    return tag + frame * 100


def _flac_file() -> bytes:
    """10 seconds at 44.1 kHz, 2 channels, 16 bits, and a Vorbis comment."""
    info = (
        b"\x10\0\x10\0" + bytes(6) + b"\x0a\xc4\x42\xf0"
        + (441_000).to_bytes(4, "big") + b"\xab" * 16
    )
    comments = [b"TITLE=Flac song", b"GENRE=Jazz"]
    comment = (
        (4).to_bytes(4, "little") + b"test" + len(comments).to_bytes(4, "little")
        + b"".join(len(c).to_bytes(4, "little") + c for c in comments)
    )
    return (
        b"fLaC"
        + b"\x00" + len(info).to_bytes(3, "big") + info
        + b"\x84" + len(comment).to_bytes(3, "big") + comment
        + bytes(1000)
    )


def test_read_audio_info_reads_an_mp3_file() -> None:
    info = MODULE.read_audio_info(_mp3_file())
    assert isinstance(info, MODULE.Mp3Info)
    assert isinstance(info, MODULE.AudioInfo)
    assert info.format == "mp3"
    assert info.mime_type == "audio/mpeg"
    assert info.codec == "mp3"
    assert info.sample_rate == 44100
    assert info.channels == 2
    assert info.bitrate == 128_000
    assert info.duration_exact is False
    assert info.sample_frames is None
    assert info.duration == pytest.approx(41_700 * 8 / 128_000)
    assert info.mpeg_version == "1"
    assert info.layer == 3
    assert info.channel_mode == "joint-stereo"
    assert info.vbr_header is None
    assert info.tags == {
        "title": ["Song"],
        "artist": ["A", "B"],
        "track-number": ["3"],
        "track-total": ["12"],
        "date": ["2024-05-01"],
    }
    assert list(info.tags) == ["title", "artist", "track-number", "track-total", "date"]
    info.tags["title"].append("changed")
    assert info.tags["title"] == ["Song"]
    assert info.common.title == "Song"
    assert info.common.artist == "A"
    assert info.common.track_number == 3
    assert info.common.year == 2024
    assert info.common.album is None
    (picture,) = info.pictures
    assert picture.picture_type == "front-cover"
    assert picture.mime_type == "image/png"
    assert picture.size == 4
    assert picture.data is None
    (block,) = info.tag_blocks
    assert block.kind == "id3v2"
    assert block.version == "2.4"
    assert block.entries[1].key == "TPE1"
    assert block.entries[1].values == ["A", "B"]
    assert "format='mp3'" in repr(info)


def test_read_audio_info_reads_flac_details() -> None:
    info = MODULE.read_audio_info(_flac_file())
    assert isinstance(info, MODULE.FlacInfo)
    assert info.duration == 10.0
    assert "duration=10.0)" in repr(info)
    assert info.duration_exact is True
    assert info.sample_frames == 441_000
    assert info.bits_per_sample == 16
    assert info.md5 == "ab" * 16
    assert info.tags == {"title": ["Flac song"], "genre": ["Jazz"]}


def test_read_audio_info_accepts_buffers() -> None:
    data = _flac_file()
    expected = MODULE.read_audio_info(data).tags
    assert MODULE.read_audio_info(bytearray(data)).tags == expected
    assert MODULE.read_audio_info(memoryview(data)).tags == expected
    with pytest.raises(TypeError):
        MODULE.read_audio_info("text")  # type: ignore[arg-type]


def test_read_one_picture(tmp_path):
    path = tmp_path / "sample.mp3"
    path.write_bytes(_mp3_file())
    selected = MODULE.read_audio_info_file(path, tags=False, picture_index=0)
    assert selected.tags == {} and selected.tag_blocks == []
    assert selected.pictures[0].data == b"\x89PNG"
    assert MODULE.read_audio_info(_mp3_file(), picture_index=1).pictures[0].data is None
    for index in (-1, 2**32):
        with pytest.raises(ValueError, match="picture_index"):
            MODULE.read_audio_info_file(path, picture_index=index)
    with pytest.raises(TypeError, match="picture_index"):
        MODULE.read_audio_info_file(path, picture_index=True)


def test_read_audio_info_applies_the_options() -> None:
    data = _mp3_file()
    assert MODULE.read_audio_info(data, pictures="data").pictures[0].data == b"\x89PNG"
    assert MODULE.read_audio_info(data, pictures="none").pictures == []
    no_tags = MODULE.read_audio_info(data, tags=False)
    assert no_tags.tags == {}
    assert no_tags.tag_blocks == []
    assert no_tags.common.title is None
    exact = MODULE.read_audio_info(data, duration="exact")
    assert exact.duration_exact is True
    assert exact.sample_frames == 115_200
    defaults = MODULE.read_audio_info(data, tags=None, pictures=None, duration=None, max_tag_bytes=None)
    assert defaults.tags == MODULE.read_audio_info(data).tags
    with pytest.raises(MODULE.AudioLimitError) as limit:
        MODULE.read_audio_info(data, max_tag_bytes=10)
    assert limit.value.format == "mp3"
    with pytest.raises(MODULE.UnsupportedFormatError) as unsupported:
        MODULE.read_audio_info(data, formats=["flac"])
    assert unsupported.value.format == "mp3"


def test_read_audio_info_checks_the_options() -> None:
    data = _mp3_file()
    with pytest.raises(ValueError, match="pictures must be 'none', 'info', or 'data', not 'all'"):
        MODULE.read_audio_info(data, pictures="all")  # type: ignore[arg-type]
    with pytest.raises(ValueError):
        MODULE.read_audio_info(data, duration="slow")  # type: ignore[arg-type]
    with pytest.raises(ValueError):
        MODULE.read_audio_info(data, formats=["mp4"])  # type: ignore[list-item]
    with pytest.raises(ValueError):
        MODULE.read_audio_info(data, max_tag_bytes=-1)
    with pytest.raises(TypeError):
        MODULE.read_audio_info(data, max_tag_bytes=1.5)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        MODULE.read_audio_info(data, max_tag_bytes=True)
    with pytest.raises(TypeError):
        MODULE.read_audio_info(data, tags=1)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        MODULE.read_audio_info(data, formats="mp3")  # type: ignore[arg-type]


def test_read_audio_info_reports_files_that_it_cannot_read() -> None:
    with pytest.raises(MODULE.UnsupportedFormatError) as unknown:
        MODULE.read_audio_info(b"plain text")
    assert unknown.value.format is None
    with pytest.raises(MODULE.AudioDecodeError) as midi:
        MODULE.read_audio_info(b"MThd\0\0\0\x06")
    assert midi.value.format == "midi"
    with pytest.raises(MODULE.AudioDecodeError) as decode:
        MODULE.read_audio_info(_flac_file()[:20])
    assert decode.value.format == "flac"
    assert isinstance(decode.value, ValueError)
    assert MODULE.AudioDecodeError("x").format is None


def test_read_audio_info_file_gives_the_result_of_read_audio_info(tmp_path: Path) -> None:
    path = tmp_path / "song.mp3"
    data = _mp3_file()
    path.write_bytes(data)
    expected = MODULE.read_audio_info(data)
    for source in (path, str(path)):
        info = MODULE.read_audio_info_file(source)
        assert info.tags == expected.tags
        assert info.duration == expected.duration
        assert info.bitrate == expected.bitrate
    assert MODULE.read_audio_info_file(path, tags=False).tags == {}
    with pytest.raises(FileNotFoundError):
        MODULE.read_audio_info_file(tmp_path / "missing.mp3")
    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.read_audio_info_file(path, formats=["flac"])


def test_lists_the_operations_of_each_format() -> None:
    support = {s.format: s for s in MODULE.FORMAT_SUPPORT}
    assert list(support) == MODULE.supported_formats()
    assert support["mp3"].read_info is True
    assert support["mp3"].write_tags is False
    assert support["mp3"].mime_type == "audio/mpeg"
    assert support["midi"].read_info is True
    assert "format='mp3'" in repr(support["mp3"])
    assert MODULE.DEFAULT_MAX_TAG_BYTES == 64 * 1024 * 1024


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


def test_read_audio_info_works_from_many_threads() -> None:
    data = _mp3_file()
    expected = MODULE.read_audio_info(data).tags
    infos = _call_in_threads(lambda: MODULE.read_audio_info(data))
    assert [info.tags for info in infos] == [expected] * 8


def test_audio_info_gives_the_same_objects_to_all_threads() -> None:
    # The first access of these attributes makes their objects. When threads
    # make them at the same time, all threads must get the objects of one
    # thread.
    info = MODULE.read_audio_info(_mp3_file())
    commons = _call_in_threads(lambda: info.common)
    assert all(common is commons[0] for common in commons)
    pictures = _call_in_threads(lambda: info.pictures)
    assert all(p[0] is pictures[0][0] for p in pictures)
    blocks = _call_in_threads(lambda: info.tag_blocks)
    assert all(b[0] is blocks[0][0] for b in blocks)


def test_frame_and_sequence_properties(tmp_path: Path) -> None:
    aac = MODULE.read_audio_info(bytes.fromhex("fff15080011ffc00"))
    assert (aac.codec, aac.sample_rate, aac.channels) == ("aac", 44100, 2)
    path = tmp_path / "audio.amr"
    path.write_bytes(b"#!AMR-WB\n" + bytes(18))
    amr = MODULE.read_audio_info_file(path)
    assert (amr.codec, amr.duration) == ("amr-wb", 0.02)
    midi = MODULE.read_audio_info(bytes.fromhex("4d546864000000060000000100604d54726b0000000460ff2f00"))
    assert midi.duration == 0.5
    assert midi.codec is None
