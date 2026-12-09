import copy
import errno
import io
import json
import pickle
import sys
import sysconfig
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from fractions import Fraction
from pathlib import Path
from typing import Callable, TypeVar

import pytest

import anyfiles_video

SAMPLE = b"\x1a\x45\xdf\xa3\x9f\x42\x82\x84webm"


def test_detects_webm_header() -> None:
    result = anyfiles_video.detect(SAMPLE)
    assert result is not None
    assert result.format == "webm"
    assert result.mime_type == "video/webm"


def test_results_compare_by_value() -> None:
    assert anyfiles_video.detect(SAMPLE) == anyfiles_video.detect(SAMPLE)
    assert "format='webm'" in repr(anyfiles_video.detect(SAMPLE))


def test_returns_none_for_unknown_data() -> None:
    assert anyfiles_video.detect(b"plain text") is None
    assert anyfiles_video.detect(b"") is None


def test_lists_supported_formats() -> None:
    assert "webm" in anyfiles_video.supported_formats()


MODULE = anyfiles_video

_TS = bytearray(188 * 2 + 1)
_TS[0] = _TS[188] = _TS[376] = 0x47

# The samples of the detection tests of the Rust crate, and some unknown data.
SAMPLES = [
    b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2",
    b"\0\0\0\x14ftypmp42\0\0\0\0mp42",
    b"\0\0\0\x14ftypqt  \0\0\x02\0qt  ",
    b"\0\0\0\x14ftyp3gp5\0\0\0\0",
    b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01\x42\x82\x84webm",
    b"\x1a\x45\xdf\xa3\xa3\x42\x86\x81\x01\x42\x82\x88matroska",
    b"RIFF\0\0\0\0AVI LIST",
    b"FLV\x01\x05\0\0\0\x09",
    b"\0\0\x01\xba\x44\0\x04",
    bytes(_TS),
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
    expected = anyfiles_video.detect(SAMPLE)
    assert expected is not None
    assert _call_in_threads(lambda: anyfiles_video.detect(SAMPLE)) == [expected] * 8


# ---------------------------------------------------------------------------
# Read info
# ---------------------------------------------------------------------------

FIXTURES = Path(__file__).parent / "fixtures"
MP4 = FIXTURES / "h264-aac.mp4"
FRAGMENTED = FIXTURES / "fragmented.mp4"
WEBM = FIXTURES / "vp9-opus.webm"
M2TS = FIXTURES / "h264-aac.m2ts"

PNG = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" + bytes(100)
WAV = b"RIFF\x24\0\0\0WAVEfmt " + bytes(40)
UNKNOWN = b"not a video file" * 10

UTC = timezone.utc


def _restore() -> Callable[..., object]:
    """The function that `pickle` calls to rebuild a result object."""
    function, _ = MODULE.FORMAT_SUPPORT[0].__reduce__()
    return function


class _BytesReader:
    """A forward-only binary file object with only a `read` method."""

    def __init__(self, data: bytes, chunk: "int | None" = None) -> None:
        self._data = data
        self._position = 0
        self._chunk = chunk

    def read(self, size: int = -1) -> bytes:
        if size < 0:
            size = len(self._data)
        if self._chunk is not None:
            size = min(size, self._chunk)
        chunk = self._data[self._position : self._position + size]
        self._position += len(chunk)
        return chunk


class _GreedyReader(_BytesReader):
    """A forward-only file object whose `read` returns more than it is asked
    for."""

    def read(self, size: int = -1) -> bytes:
        return super().read(-1 if size < 0 else size + 1000)


class _FailingReader(io.BytesIO):
    def __init__(self, data: bytes, error: BaseException) -> None:
        super().__init__(data)
        self.error = error

    def read(self, size: "int | None" = -1) -> bytes:
        raise self.error


class _NonBlocking(io.RawIOBase):
    def readable(self) -> bool:
        return True

    def seekable(self) -> bool:
        return False

    def readinto(self, buffer: "bytearray | memoryview") -> "int | None":  # type: ignore[override]
        return None


class _UnseekableReader(io.RawIOBase):
    """A forward-only raw file object over bytes."""

    def __init__(self, data: bytes) -> None:
        self._inner = io.BytesIO(data)

    def readable(self) -> bool:
        return True

    def seekable(self) -> bool:
        return False

    def readinto(self, buffer: "bytearray | memoryview") -> int:  # type: ignore[override]
        return self._inner.readinto(buffer)


def test_lists_format_support() -> None:
    support = MODULE.FORMAT_SUPPORT
    assert isinstance(support, tuple)
    assert [entry.format for entry in support] == MODULE.supported_formats()
    by_format = {entry.format: entry for entry in support}
    assert by_format["mov"].long_name == "QuickTime / MOV"
    assert by_format["mp4"].mime_type == "video/mp4"
    assert by_format["webm"].long_name == "Matroska / WebM"
    assert by_format["ts"].long_name == "MPEG-TS (MPEG-2 Transport Stream)"
    for entry in support:
        assert isinstance(entry, MODULE.FormatSupport)
        assert isinstance(entry.read_info, bool)
        assert entry.long_name


def test_format_support_is_frozen_and_picklable() -> None:
    entry = MODULE.FORMAT_SUPPORT[0]
    with pytest.raises(AttributeError):
        entry.format = "webm"  # type: ignore[misc]
    assert pickle.loads(pickle.dumps(entry)) == entry
    assert copy.copy(entry) == entry
    assert copy.deepcopy(entry) == entry
    assert entry != MODULE.FORMAT_SUPPORT[1]
    assert repr(entry).startswith("FormatSupport(format='mp4', ")
    assert entry.to_dict() == {
        "format": "mp4",
        "mime_type": "video/mp4",
        "long_name": "QuickTime / MOV",
        "read_info": entry.read_info,
    }


def test_exports_the_defaults() -> None:
    assert MODULE.DEFAULT_MAX_HEADER_BYTES == 268435456
    assert MODULE.DEFAULT_PROBE_SIZE == 5000000


def test_exports_every_public_name() -> None:
    for name in MODULE.__all__:
        assert hasattr(MODULE, name), name


def test_error_classes() -> None:
    assert issubclass(MODULE.VideoError, ValueError)
    for error in (
        MODULE.UnsupportedFormatError,
        MODULE.VideoDecodeError,
        MODULE.VideoLimitError,
    ):
        assert issubclass(error, MODULE.VideoError)
        assert error("message").format is None
    assert MODULE.UnsupportedFormatError("message").detected is None


def test_reports_what_detect_found_for_other_files() -> None:
    with pytest.raises(MODULE.UnsupportedFormatError) as info:
        MODULE.read_video_info(PNG)
    assert info.value.format is None
    detected = info.value.detected
    assert isinstance(detected, MODULE.DetectedFile)
    assert (detected.family, detected.format, detected.mime_type) == (
        "image",
        "png",
        "image/png",
    )
    assert detected.to_dict() == {
        "family": "image",
        "format": "png",
        "mime_type": "image/png",
    }
    assert pickle.loads(pickle.dumps(detected)) == detected
    assert repr(detected) == "DetectedFile(family='image', format='png', mime_type='image/png')"

    with pytest.raises(MODULE.UnsupportedFormatError) as info:
        MODULE.read_video_info(WAV)
    assert info.value.detected is not None
    assert info.value.detected.family == "audio"
    assert info.value.detected.format == "wav"


def test_reports_unknown_files() -> None:
    for data in (UNKNOWN, b""):
        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info(data)
        assert info.value.format is None
        assert info.value.detected is None


def test_rejects_a_format_that_is_not_allowed() -> None:
    with pytest.raises(MODULE.UnsupportedFormatError) as info:
        MODULE.read_video_info(MP4.read_bytes(), formats=["webm", "mkv"])
    assert info.value.format == "mp4"
    assert info.value.detected is None


def test_accepts_any_buffer() -> None:
    for data in (PNG, bytearray(PNG), memoryview(PNG)):
        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info(data)
        assert info.value.detected is not None
        assert info.value.detected.format == "png"


@pytest.mark.parametrize(
    ("options", "error"),
    [
        ({"formats": "mp4"}, TypeError),
        ({"formats": [1]}, TypeError),
        ({"formats": ["mp3"]}, ValueError),
        ({"tags": 1}, TypeError),
        ({"chapters": "yes"}, TypeError),
        ({"attachment_data": 0}, TypeError),
        ({"first_packets": 1}, TypeError),
        ({"scan": "no"}, TypeError),
        ({"probe_size": -1}, ValueError),
        ({"probe_size": 1.5}, TypeError),
        ({"probe_size": True}, TypeError),
        ({"max_header_bytes": -1}, ValueError),
        ({"max_header_bytes": 1 << 64}, ValueError),
        ({"timeout": -1}, ValueError),
        ({"timeout": float("nan")}, ValueError),
        ({"timeout": "1"}, TypeError),
        ({"timeout": True}, TypeError),
        ({"unknown": 1}, TypeError),
    ],
)
def test_checks_the_options(options: dict, error: type) -> None:
    with pytest.raises(error):
        MODULE.read_video_info(PNG, **options)
    with pytest.raises(error):
        MODULE.read_video_info_source(lambda offset, length: PNG, **options)


def test_accepts_none_for_every_option() -> None:
    options = dict.fromkeys(
        [
            "formats",
            "tags",
            "chapters",
            "attachment_data",
            "first_packets",
            "probe_size",
            "scan",
            "max_header_bytes",
            "timeout",
        ]
    )
    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.read_video_info(PNG, **options)
    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.read_video_info_source(
            lambda offset, length: PNG, size=None, block_size=None, **options
        )


def test_rejects_data_that_is_not_a_buffer() -> None:
    for data in ("text", 42, None):
        with pytest.raises(TypeError):
            MODULE.read_video_info(data)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        MODULE.read_video_info(PNG, None)  # type: ignore[misc]


def test_read_file_accepts_paths(tmp_path: Path) -> None:
    path = tmp_path / "image.png"
    path.write_bytes(PNG)
    for value in (path, str(path), bytes(path)):
        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info_file(value)
        assert info.value.detected is not None
        assert info.value.detected.format == "png"


def test_read_file_reports_a_missing_file(tmp_path: Path) -> None:
    path = tmp_path / "missing.mp4"
    with pytest.raises(FileNotFoundError) as info:
        MODULE.read_video_info_file(path)
    assert info.value.filename == path
    assert info.value.errno == errno.ENOENT


@pytest.mark.skipif(sys.platform == "win32", reason="Windows cannot open a directory as a file")
def test_read_file_reports_a_directory(tmp_path: Path) -> None:
    with pytest.raises(IsADirectoryError):
        MODULE.read_video_info_file(tmp_path)


def test_read_file_rejects_a_path_of_a_wrong_type() -> None:
    with pytest.raises(TypeError):
        MODULE.read_video_info_file(42)  # type: ignore[arg-type]


def test_timeout_raises_timeout_error(tmp_path: Path) -> None:
    path = tmp_path / "image.png"
    path.write_bytes(PNG)
    with pytest.raises(TimeoutError):
        MODULE.read_video_info_file(path, timeout=0)
    with pytest.raises(TimeoutError):
        MODULE.read_video_info_stream(io.BytesIO(PNG), timeout=0)
    with pytest.raises(TimeoutError):
        MODULE.read_video_info_stream(_BytesReader(PNG), timeout=0)

    calls = []

    def read(offset: int, length: int) -> bytes:
        calls.append((offset, length))
        return PNG[offset : offset + length]

    with pytest.raises(TimeoutError):
        MODULE.read_video_info_source(read, timeout=0)
    assert calls == []


def test_timeout_stops_between_reads() -> None:
    calls = []

    # An ID3v2 tag of 256 KiB: `detect` needs the bytes after it, so the
    # function reads more than one block.
    data = b"ID3\x04\x00\x00\x00\x10\x00\x00" + bytes(300_000)

    def read(offset: int, length: int) -> bytes:
        calls.append((offset, length))
        time.sleep(0.2)
        return data[offset : offset + length]

    with pytest.raises(MODULE.UnsupportedFormatError):
        MODULE.read_video_info_source(read, block_size=4096)
    assert len(calls) > 1
    calls.clear()
    # The deadline passes during the first read.
    with pytest.raises(TimeoutError):
        MODULE.read_video_info_source(read, block_size=4096, timeout=0.1)
    assert len(calls) == 1


def test_a_long_timeout_does_not_fire() -> None:
    for timeout in (60, 1e300, float("inf")):
        with pytest.raises(MODULE.UnsupportedFormatError):
            MODULE.read_video_info(PNG, timeout=timeout)


class _ReadError(Exception):
    pass


def test_source_errors_pass_through() -> None:
    error = _ReadError("network down")

    def read(offset: int, length: int) -> bytes:
        raise error

    with pytest.raises(_ReadError) as info:
        MODULE.read_video_info_source(read)
    assert info.value is error

    def read_os_error(offset: int, length: int) -> bytes:
        raise ConnectionResetError("reset")

    with pytest.raises(ConnectionResetError):
        MODULE.read_video_info_source(read_os_error)


def test_source_checks_the_result_of_read() -> None:
    for value in ("text", None, 42):
        with pytest.raises(TypeError):
            MODULE.read_video_info_source(lambda offset, length, value=value: value)


def test_source_checks_its_arguments() -> None:
    with pytest.raises(TypeError):
        MODULE.read_video_info_source(PNG)  # type: ignore[arg-type]
    with pytest.raises(ValueError):
        MODULE.read_video_info_source(lambda offset, length: PNG, size=-1)
    with pytest.raises(ValueError):
        MODULE.read_video_info_source(lambda offset, length: PNG, block_size=0)
    with pytest.raises(TypeError):
        MODULE.read_video_info_source(lambda offset, length: PNG, size="1")  # type: ignore[arg-type]


def test_source_reads_aligned_blocks() -> None:
    data = PNG
    for size in (None, len(data)):
        for block_size in (None, 4096, 100_000):
            calls = []

            def read(offset: int, length: int) -> bytes:
                calls.append((offset, length))
                return data[offset : offset + length]

            with pytest.raises(MODULE.UnsupportedFormatError) as info:
                MODULE.read_video_info_source(read, size=size, block_size=block_size)
            assert info.value.detected is not None
            assert info.value.detected.format == "png"
            expected = block_size or 262144
            assert calls
            for offset, length in calls:
                assert offset % expected == 0
                assert length >= expected


def test_source_accepts_any_buffer_and_longer_results() -> None:
    for convert in (bytes, bytearray, memoryview):

        def read(offset: int, length: int, convert: Callable = convert) -> object:
            # More than `length` bytes is allowed.
            return convert(PNG[offset:] + bytes(10))

        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info_source(read)
        assert info.value.detected is not None
        assert info.value.detected.format == "png"


def test_stream_reads_from_the_current_position() -> None:
    f = io.BytesIO(b"junk" + PNG)
    f.seek(4)
    with pytest.raises(MODULE.UnsupportedFormatError) as info:
        MODULE.read_video_info_stream(f)
    assert info.value.detected is not None
    assert info.value.detected.format == "png"
    # The function seeks back to the start position, also after an error.
    assert f.tell() == 4


def test_stream_seeks_back_after_an_error_of_read() -> None:
    error = _ReadError("broken")
    f = _FailingReader(b"junk" + PNG, error)
    f.seek(4)
    with pytest.raises(_ReadError) as info:
        MODULE.read_video_info_stream(f)
    assert info.value is error
    assert f.tell() == 4


def test_stream_reads_a_real_file(tmp_path: Path) -> None:
    path = tmp_path / "image.png"
    path.write_bytes(b"junk" + PNG)
    with path.open("rb") as f:
        f.seek(4)
        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info_stream(f)
        assert info.value.detected is not None
        assert info.value.detected.format == "png"
        assert f.tell() == 4
    with path.open("rb", buffering=0) as f:
        f.seek(4)
        with pytest.raises(MODULE.UnsupportedFormatError):
            MODULE.read_video_info_stream(f)
        assert f.tell() == 4


def test_stream_reads_forward_when_it_cannot_seek() -> None:
    for f in (
        _BytesReader(PNG),
        _BytesReader(PNG, chunk=3),
        _GreedyReader(PNG),
        _UnseekableReader(PNG),
        io.BufferedReader(_UnseekableReader(PNG)),
    ):
        with pytest.raises(MODULE.UnsupportedFormatError) as info:
            MODULE.read_video_info_stream(f)  # type: ignore[arg-type]
        assert info.value.detected is not None, f
        assert info.value.detected.format == "png"


def test_stream_errors_pass_through_when_it_reads_forward() -> None:
    error = _ReadError("broken")

    class Failing:
        def read(self, size: int = -1) -> bytes:
            raise error

    with pytest.raises(_ReadError) as info:
        MODULE.read_video_info_stream(Failing())  # type: ignore[arg-type]
    assert info.value is error


def test_stream_rejects_a_text_file() -> None:
    f = io.StringIO("text")
    with pytest.raises(TypeError):
        MODULE.read_video_info_stream(f)  # type: ignore[arg-type]
    assert f.tell() == 0

    class TextReader:
        def read(self, size: int = -1) -> str:
            return "text"

    with pytest.raises(TypeError):
        MODULE.read_video_info_stream(TextReader())  # type: ignore[arg-type]


def test_stream_rejects_an_object_without_read() -> None:
    with pytest.raises(TypeError):
        MODULE.read_video_info_stream(PNG)  # type: ignore[arg-type]


def test_stream_reports_a_non_blocking_file() -> None:
    with pytest.raises(BlockingIOError):
        MODULE.read_video_info_stream(_NonBlocking())  # type: ignore[arg-type]


def test_read_functions_work_from_many_threads() -> None:
    def read() -> str:
        try:
            MODULE.read_video_info_source(lambda offset, length: PNG[offset : offset + length])
        except MODULE.UnsupportedFormatError as error:
            assert error.detected is not None
            return error.detected.format
        return "none"

    assert _call_in_threads(read) == ["png"] * 8


# The values of a result object, built with the function that `pickle`
# uses. The keys are in the order of the attributes, which is also the order
# of `to_dict()`.

DISPOSITION = {
    "default": True,
    "dub": False,
    "original": False,
    "comment": False,
    "lyrics": False,
    "karaoke": False,
    "forced": False,
    "hearing_impaired": False,
    "visual_impaired": False,
    "clean_effects": False,
    "attached_picture": False,
    "timed_thumbnails": False,
    "captions": False,
    "descriptions": False,
    "metadata": False,
    "dependent": False,
    "still_image": False,
    "non_diegetic": False,
    "multilayer": False,
}


def _stream_base(kind: str, codec: str) -> dict:
    return {
        "index": 0,
        "id": 1,
        "kind": kind,
        "codec": codec,
        "codec_long_name": "H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10",
        "codec_tag": "avc1",
        "codec_string": "avc1.64000b",
        "profile": "High",
        "level": "1.1",
        "level_idc": 11,
        "time_base": Fraction(1, 12800),
        "start_time": 0.0,
        "start_pts": 0,
        "duration": 1.0,
        "duration_ts": 12800,
        "bitrate": 40088,
        "frame_count": 25,
        "size": 5011,
        "language": "und",
        "language_tag": None,
        "title": None,
        "disposition": _restore()("Disposition", tuple(DISPOSITION.values())),
        "encrypted": False,
        "attachment": None,
        "tags": {"language": "und", "handler_name": "VideoHandler"},
    }


VIDEO = {
    "width": 160,
    "height": 120,
    "display_width": 160,
    "display_height": 120,
    "sample_aspect_ratio": Fraction(1, 1),
    "display_aspect_ratio": Fraction(4, 3),
    "rotation": 0,
    "mirrored": False,
    "frame_rate": 29.97002997002997,
    "frame_rate_rational": Fraction(30000, 1001),
    "base_frame_rate": Fraction(30000, 1001),
    "guessed_frame_rate": Fraction(30000, 1001),
    "variable_frame_rate": False,
    "bit_depth": 8,
    "chroma_subsampling": "4:2:0",
    "pixel_format": "yuv420p",
    "color_primaries": None,
    "color_transfer": None,
    "color_space": None,
    "color_range": "tv",
    "hdr_formats": ("hdr10",),
    "mastering_display": None,
    "content_light_level": None,
    "dolby_vision": None,
    "tier": None,
    "has_b_frames": True,
    "interlaced": False,
    "field_order": "progressive",
    "has_alpha": False,
    "closed_captions": False,
    "stereo3d": None,
    "spherical": None,
}


def _video_stream() -> object:
    return _restore()(
        "VideoStream",
        tuple(_stream_base("video", "h264").values()),
        tuple(VIDEO.values()),
    )


def _plain(value: object) -> object:
    """The value of `to_dict()` for an attribute value."""
    if isinstance(value, Fraction):
        return {"numerator": value.numerator, "denominator": value.denominator}
    if isinstance(value, tuple):
        return [_plain(item) for item in value]
    if hasattr(value, "to_dict"):
        return value.to_dict()  # type: ignore[attr-defined]
    return value


def test_result_objects_have_the_attributes_in_order() -> None:
    stream = _video_stream()
    assert isinstance(stream, MODULE.VideoStream)
    assert isinstance(stream, MODULE.Stream)
    expected = {**_stream_base("video", "h264"), **VIDEO}
    for name, value in expected.items():
        assert getattr(stream, name) == value, name
    as_dict = stream.to_dict()  # type: ignore[attr-defined]
    assert list(as_dict) == list(expected)
    assert as_dict == {name: _plain(value) for name, value in expected.items()}
    assert as_dict["frame_rate_rational"] == {"numerator": 30000, "denominator": 1001}
    assert as_dict["disposition"] == DISPOSITION
    assert as_dict["hdr_formats"] == ["hdr10"]
    assert json.loads(json.dumps(as_dict)) == as_dict


def test_result_objects_are_frozen_values() -> None:
    stream = _video_stream()
    with pytest.raises(AttributeError):
        stream.width = 1  # type: ignore[attr-defined]
    # `tags` returns a new dict at each access.
    tags = stream.tags  # type: ignore[attr-defined]
    tags["language"] = "eng"
    assert stream.tags["language"] == "und"  # type: ignore[attr-defined]
    assert stream.tags is not stream.tags  # type: ignore[attr-defined]
    stream.to_dict()["tags"]["language"] = "eng"  # type: ignore[attr-defined]
    assert stream.tags["language"] == "und"  # type: ignore[attr-defined]

    assert stream == _video_stream()
    assert stream != MODULE.FORMAT_SUPPORT[0]
    other = _restore()(
        "VideoStream",
        tuple(_stream_base("video", "hevc").values()),
        tuple(VIDEO.values()),
    )
    assert stream != other
    with pytest.raises(TypeError):
        hash(stream)

    assert copy.copy(stream) is stream
    assert copy.deepcopy(stream) is stream
    restored = pickle.loads(pickle.dumps(stream))
    assert type(restored) is MODULE.VideoStream
    assert restored == stream
    text = repr(stream)
    assert text.startswith("VideoStream(index=0, id=1, kind='video', codec='h264', ")
    assert "frame_rate_rational=Fraction(30000, 1001)" in text


def test_info_objects_convert_times_and_nested_objects() -> None:
    restore = _restore()
    stream = _video_stream()
    location = restore("Location", (35.0, 139.0, None))
    chapter = restore("Chapter", (1, 0.0, 1.0, "Intro", {"title": "Intro"}))
    created = datetime(2024, 5, 1, 12, 34, 56, 789000, tzinfo=UTC)
    base = {
        "format": "mp4",
        "format_long_name": "QuickTime / MOV",
        "mime_type": "video/mp4",
        "codecs": "avc1.64000b",
        "size": 15058,
        "truncated": False,
        "duration": 1.0,
        "duration_exact": True,
        "start_time": 0.0,
        "bitrate": 120464,
        "streams": (stream,),
        "video": stream,
        "audio": None,
        "tags": {"title": "anyfiles test"},
        "creation_time": created,
        "modification_time": None,
        "location": location,
        "timecode": None,
        "chapters": (chapter,),
    }
    mp4 = {
        "major_brand": "isom",
        "minor_version": 512,
        "compatible_brands": ("isom", "iso2", "avc1", "mp41"),
        "fast_start": True,
        "fragmented": False,
        "all_fragments_read": True,
        "timescale": 1000,
    }
    info = restore("Mp4Info", tuple(base.values()), tuple(mp4.values()))
    assert isinstance(info, MODULE.Mp4Info)
    assert isinstance(info, MODULE.VideoInfo)
    assert info.video is info.streams[0]
    assert info.creation_time == created
    as_dict = info.to_dict()
    assert list(as_dict) == [*base, *mp4]
    assert as_dict["creation_time"] == "2024-05-01T12:34:56.789Z"
    assert as_dict["modification_time"] is None
    assert as_dict["streams"] == [stream.to_dict()]  # type: ignore[attr-defined]
    assert as_dict["video"] == stream.to_dict()  # type: ignore[attr-defined]
    assert as_dict["location"] == {"latitude": 35.0, "longitude": 139.0, "altitude": None}
    assert as_dict["chapters"] == [
        {"id": 1, "start": 0.0, "end": 1.0, "title": "Intro", "tags": {"title": "Intro"}}
    ]
    assert as_dict["compatible_brands"] == ["isom", "iso2", "avc1", "mp41"]
    json.dumps(as_dict)

    restored = pickle.loads(pickle.dumps(info))
    assert type(restored) is MODULE.Mp4Info
    assert restored == info
    # `video` stays the same object as the stream in `streams`.
    assert restored.video is restored.streams[0]

    # A format without its own class gives a `VideoInfo`.
    other = restore("VideoInfo", tuple({**base, "format": "ts"}.values()))
    assert type(other) is MODULE.VideoInfo
    assert other != info
    assert pickle.loads(pickle.dumps(other)) == other


def test_attachment_data_stays_bytes() -> None:
    restore = _restore()
    attachment = restore("Attachment", ("cover.jpg", "image/jpeg", None, 3, b"\xff\xd8\xff"))
    assert attachment.data == b"\xff\xd8\xff"
    assert attachment.to_dict()["data"] == b"\xff\xd8\xff"
    assert "data=<3 bytes>" in repr(attachment)
    assert pickle.loads(pickle.dumps(attachment)) == attachment


# ---------------------------------------------------------------------------
# Read info of the fixture files.
# ---------------------------------------------------------------------------


def _all_inputs(path: Path, **options: object) -> list:
    """Reads `path` with each read function that reads it as a local file."""
    data = path.read_bytes()
    results = [
        MODULE.read_video_info(data, **options),
        MODULE.read_video_info(bytearray(data), **options),
        MODULE.read_video_info_file(path, **options),
    ]
    with path.open("rb") as f:
        results.append(MODULE.read_video_info_stream(f, **options))
        assert f.tell() == 0
    return results


def test_reads_an_mp4_file() -> None:
    info = MODULE.read_video_info_file(MP4)
    assert type(info) is MODULE.Mp4Info
    assert info.format == "mp4"
    assert info.format_long_name == "QuickTime / MOV"
    assert info.mime_type == "video/mp4"
    assert info.codecs == "avc1.64000b,mp4a.40.2"
    assert info.size == 15058
    assert info.truncated is False
    assert info.duration == 1.0
    assert info.duration_exact is True
    assert info.start_time == 0.0
    assert info.bitrate == 120464
    assert info.creation_time == datetime(2024, 5, 1, 12, 34, 56, tzinfo=UTC)
    assert info.modification_time == datetime(2024, 5, 1, 12, 34, 56, tzinfo=UTC)
    assert info.location is None
    assert info.timecode is None
    assert info.chapters == ()
    assert info.tags == {
        "major_brand": "isom",
        "minor_version": "512",
        "compatible_brands": "isomiso2avc1mp41",
        "creation_time": "2024-05-01T12:34:56.000000Z",
        "title": "anyfiles test",
    }
    assert info.major_brand == "isom"
    assert info.minor_version == 512
    assert info.compatible_brands == ("isom", "iso2", "avc1", "mp41")
    assert info.fast_start is True
    assert info.fragmented is False
    assert info.all_fragments_read is True
    assert info.timescale == 1000

    assert len(info.streams) == 2
    video, audio = info.streams
    assert info.video is video
    assert info.audio is audio

    assert type(video) is MODULE.VideoStream
    assert video.kind == "video"
    assert (video.index, video.id) == (0, 1)
    assert video.codec == "h264"
    assert video.codec_long_name == "H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10"
    assert video.codec_tag == "avc1"
    assert video.codec_string == "avc1.64000b"
    assert video.profile == "High"
    assert video.level == "1.1"
    assert video.level_idc == 11
    assert video.time_base == Fraction(1, 12800)
    assert (video.start_time, video.start_pts) == (0.0, 0)
    assert (video.duration, video.duration_ts) == (1.0, 12800)
    assert video.bitrate == 40088
    assert video.frame_count == 25
    assert video.language == "und"
    assert video.language_tag is None
    assert video.disposition.default is True
    assert video.disposition.attached_picture is False
    assert video.encrypted is False
    assert video.attachment is None
    assert video.tags == {
        "creation_time": "2024-05-01T12:34:56.000000Z",
        "language": "und",
        "handler_name": "VideoHandler",
        "vendor_id": "[0][0][0][0]",
        "encoder": "Lavc libx264",
    }
    assert (video.width, video.height) == (160, 120)
    assert (video.display_width, video.display_height) == (160, 120)
    assert video.sample_aspect_ratio == Fraction(1, 1)
    assert video.display_aspect_ratio == Fraction(4, 3)
    assert video.rotation == 0
    assert video.mirrored is False
    assert video.frame_rate == 25.0
    assert video.frame_rate_rational == Fraction(25)
    assert video.base_frame_rate == Fraction(25)
    assert video.guessed_frame_rate == Fraction(25)
    assert video.variable_frame_rate is False
    assert video.bit_depth == 8
    assert video.chroma_subsampling == "4:2:0"
    assert video.pixel_format == "yuv420p"
    assert video.hdr_formats == ()
    assert video.has_b_frames is True
    assert video.field_order == "progressive"
    assert video.interlaced is False
    assert video.closed_captions is False

    assert type(audio) is MODULE.AudioStream
    assert audio.kind == "audio"
    assert (audio.index, audio.id) == (1, 2)
    assert audio.codec == "aac"
    assert audio.codec_long_name == "AAC (Advanced Audio Coding)"
    assert audio.codec_tag == "mp4a"
    assert audio.codec_string == "mp4a.40.2"
    assert audio.profile == "LC"
    assert audio.time_base == Fraction(1, 48000)
    assert (audio.duration, audio.duration_ts) == (1.0, 48000)
    assert audio.bitrate == 62577
    assert audio.frame_count == 48
    assert audio.sample_rate == 48000
    assert audio.channels == 2
    assert audio.channel_layout == "stereo"
    assert audio.bits_per_sample is None
    assert audio.tags["handler_name"] == "SoundHandler"


def test_every_input_gives_the_same_result() -> None:
    results = _all_inputs(MP4)
    assert all(result == results[0] for result in results)
    data = MP4.read_bytes()
    source = MODULE.read_video_info_source(
        lambda offset, length: data[offset : offset + length], size=len(data)
    )
    assert source == results[0]


def test_stream_seeks_back_to_the_start_position() -> None:
    f = io.BytesIO(b"junk" + MP4.read_bytes() + b"trailer")
    f.seek(4)
    info = MODULE.read_video_info_stream(f)
    assert f.tell() == 4
    assert info.format == "mp4"
    # The size is the rest of the file object from the start position.
    assert info.size == MP4.stat().st_size + len(b"trailer")


def test_reads_an_mp4_file_forward() -> None:
    expected = MODULE.read_video_info_file(MP4)
    for f in (_BytesReader(MP4.read_bytes()), _GreedyReader(MP4.read_bytes())):
        info = MODULE.read_video_info_stream(f)  # type: ignore[arg-type]
        assert info.streams == expected.streams
        assert info.duration == expected.duration


def test_options_change_the_result() -> None:
    info = MODULE.read_video_info_file(MP4, tags=False)
    assert info.tags == {}
    assert all(stream.tags == {} for stream in info.streams)
    info = MODULE.read_video_info_file(MP4, first_packets=False)
    assert info.video is not None
    assert info.video.closed_captions is None
    with pytest.raises(MODULE.VideoLimitError) as error:
        MODULE.read_video_info_file(MP4, max_header_bytes=16)
    assert error.value.format == "mp4"


def test_mp4_results_are_frozen_values() -> None:
    info = MODULE.read_video_info_file(MP4)
    with pytest.raises(AttributeError):
        info.duration = 2.0  # type: ignore[misc]
    info.tags["title"] = "changed"
    assert info.tags["title"] == "anyfiles test"
    assert pickle.loads(pickle.dumps(info)) == info
    assert copy.deepcopy(info) == info
    as_dict = info.to_dict()
    assert as_dict["creation_time"] == "2024-05-01T12:34:56.000Z"
    assert as_dict["streams"][0]["kind"] == "video"
    assert as_dict["streams"][0]["frame_rate"] == 25.0
    assert as_dict["streams"][0]["frame_rate_rational"] == {"numerator": 25, "denominator": 1}
    assert as_dict["streams"][0]["time_base"] == {"numerator": 1, "denominator": 12800}
    assert as_dict["video"] == as_dict["streams"][0]
    assert json.loads(json.dumps(as_dict)) == as_dict
    assert repr(info).startswith("Mp4Info(format='mp4', ")


def test_reads_a_truncated_upload() -> None:
    data = MP4.read_bytes()
    info = MODULE.read_video_info(data[: len(data) - 1000])
    assert info.truncated is True


def test_reads_from_many_threads() -> None:
    data = MP4.read_bytes()
    expected = MODULE.read_video_info(data)
    assert _call_in_threads(lambda: MODULE.read_video_info(data)) == [expected] * 8


def test_reads_a_fragmented_mp4_file() -> None:
    for info in _all_inputs(FRAGMENTED):
        assert type(info) is MODULE.Mp4Info
        assert info.major_brand == "iso5"
        assert info.minor_version == 512
        assert info.compatible_brands == ("iso5", "iso6", "mp41")
        assert info.fragmented is True
        # A local input reads every fragment (there is no sidx box).
        assert info.all_fragments_read is True
        assert info.duration == 1.08
        assert info.start_time == 0.0
        video, audio = info.streams
        assert video.codec == "h264"
        assert (video.width, video.height) == (160, 120)
        assert video.frame_rate_rational == Fraction(25)
        assert video.base_frame_rate == Fraction(25)
        assert (video.start_time, video.start_pts) == (0.08, 1024)
        assert (video.duration, video.duration_ts) == (1.0, 12800)
        assert video.bitrate == 67512
        assert video.frame_count == 25
        assert audio.codec == "aac"
        assert (audio.duration, audio.duration_ts) == (1.08, 51840)
        assert audio.bitrate == 59178
        assert audio.frame_count == 48

    # A `read` callable reads the first fragment only.
    data = FRAGMENTED.read_bytes()
    info = MODULE.read_video_info_source(
        lambda offset, length: data[offset : offset + length], size=len(data)
    )
    assert info.fragmented is True
    assert info.all_fragments_read is False
    assert info.video is not None
    assert info.video.frame_count is None
    scanned = MODULE.read_video_info_source(
        lambda offset, length: data[offset : offset + length], size=len(data), scan=True
    )
    assert scanned.all_fragments_read is True
    assert scanned.video is not None
    assert scanned.video.frame_count == 25


def test_reads_a_webm_file() -> None:
    for info in _all_inputs(WEBM):
        assert type(info) is MODULE.MatroskaInfo
        assert info.format == "webm"
        assert info.format_long_name == "Matroska / WebM"
        assert info.mime_type == "video/webm"
        assert info.doc_type == "webm"
        assert info.doc_type_version == 4
        assert info.muxing_app == "Lavf"
        assert info.writing_app == "Lavf"
        assert info.duration == 1.008
        assert info.start_time == -0.007
        assert info.size == 22487
        assert info.tags == {"encoder": "Lavf"}
        video, audio = info.streams
        assert type(video) is MODULE.VideoStream
        assert (video.index, video.id) == (0, 1)
        assert video.codec == "vp9"
        assert video.codec_long_name == "Google VP9"
        assert video.codec_tag == "V_VP9"
        assert video.profile == "Profile 0"
        assert video.time_base == Fraction(1, 1000)
        assert (video.width, video.height) == (160, 120)
        assert video.sample_aspect_ratio == Fraction(1, 1)
        assert video.display_aspect_ratio == Fraction(4, 3)
        assert video.frame_rate_rational == Fraction(25)
        assert video.base_frame_rate == Fraction(25)
        assert video.pixel_format == "yuv420p"
        assert video.color_range == "tv"
        assert video.field_order == "progressive"
        assert (video.start_time, video.start_pts) == (0.0, 0)
        assert video.duration == 1.0
        assert video.language is None
        assert video.tags == {"ENCODER": "Lavc libvpx-vp9", "DURATION": "00:00:01.000000000"}
        assert type(audio) is MODULE.AudioStream
        assert (audio.index, audio.id) == (1, 2)
        assert audio.codec == "opus"
        assert audio.codec_tag == "A_OPUS"
        assert audio.codec_string == "opus"
        assert audio.time_base == Fraction(1, 1000)
        assert (audio.start_time, audio.start_pts) == (-0.007, -7)
        assert audio.duration == 1.008
        assert audio.sample_rate == 48000
        assert audio.channels == 2
        assert audio.channel_layout == "stereo"
        assert audio.tags == {"ENCODER": "Lavc libopus", "DURATION": "00:00:01.008000000"}


def test_reads_an_mpeg_ts_file() -> None:
    for info in _all_inputs(M2TS):
        assert type(info) is MODULE.VideoInfo
        assert info.format == "ts"
        assert info.format_long_name == "MPEG-TS (MPEG-2 Transport Stream)"
        assert info.mime_type == "video/mp2t"
        assert info.size == 24576
        video, audio = info.streams
        assert type(video) is MODULE.VideoStream
        assert (video.index, video.id) == (0, 0x1011)
        assert video.codec == "h264"
        assert video.profile == "Main"
        assert video.level_idc == 11
        assert video.time_base == Fraction(1, 90000)
        assert (video.width, video.height) == (160, 120)
        assert video.frame_rate_rational == Fraction(25)
        assert video.pixel_format == "yuv420p"
        assert type(audio) is MODULE.AudioStream
        assert (audio.index, audio.id) == (1, 0x1100)
        assert audio.codec == "aac"
        assert audio.profile == "LC"
        assert audio.sample_rate == 48000
        assert audio.channels == 2
        assert audio.channel_layout == "stereo"
