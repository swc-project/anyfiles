import tracemalloc
from pathlib import Path
from struct import pack
from typing import Callable

import pytest

from anyfiles_video import read_video_info, read_video_info_file


def atom(name: bytes, body: bytes) -> bytes:
    return pack(">I", len(body) + 8) + name + body


def test_movie(tmp_path: Path) -> None:
    clock = bytes(12) + pack(">II", 1000, 1500)
    media = atom(b"mdhd", clock + bytes(4)) + atom(b"hdlr", bytes(8) + b"soun")
    track = atom(b"tkhd", bytes(12) + pack(">I", 1)) + atom(b"mdia", media)
    movie = atom(b"mvhd", clock) + atom(b"trak", track)
    data = atom(b"ftyp", b"3gp4" + bytes(4)) + atom(b"moov", movie)
    path = tmp_path / "movie.3gp"
    path.write_bytes(data)
    info = read_video_info(memoryview(data))
    assert info == read_video_info_file(path)
    assert info.duration == 1.5
    assert info.fast_start is None
    assert info.tracks[0].handler == "soun"
    assert info.tracks[0].rotation is None
    with pytest.raises(ValueError):
        read_video_info(data[:-1])
    with pytest.raises(FileNotFoundError):
        read_video_info_file(tmp_path / "absent")


def _movie(payload: int, *, mdat_first: bool = False) -> bytes:
    clock = bytes(12) + pack(">II", 1000, 1500)
    media = atom(b"mdhd", clock + bytes(4)) + atom(b"hdlr", bytes(8) + b"soun")
    track = atom(b"tkhd", bytes(12) + pack(">I", 1)) + atom(b"mdia", media)
    moov = atom(b"moov", atom(b"mvhd", clock) + atom(b"trak", track))
    mdat = atom(b"mdat", bytes(payload))
    ftyp = atom(b"ftyp", b"isom" + bytes(4) + b"isom")
    return ftyp + (mdat + moov if mdat_first else moov + mdat)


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


@pytest.mark.parametrize("mdat_first", [False, True])
def test_movie_buffers_give_the_result_of_bytes(mdat_first: bool) -> None:
    for payload in (1 << 20, 16 << 20):
        data = _movie(payload, mdat_first=mdat_first)
        expected = read_video_info(data)
        assert expected.duration == 1.5
        padded = bytearray(b"skip" + data + b"tail")
        strided = bytearray(2 * len(data))
        strided[::2] = data
        for buffer in (
            bytearray(data),
            memoryview(data),
            memoryview(padded)[4 : 4 + len(data)],
            memoryview(strided)[::2],
        ):
            assert read_video_info(buffer) == expected
            # The parser skips the media payload, and so does the copy.
            assert _peak_allocation(lambda: read_video_info(buffer)) < 1 << 20


def test_movie_buffers_give_the_errors_of_bytes() -> None:
    data = _movie(1 << 16)
    truncated = data[: data.index(b"moov") + 20]
    for bad in (truncated, data[:-1], data[:10], b"", bytes(100), b"\x89PNG\r\n\x1a\n" + bytes(600)):
        with pytest.raises(ValueError) as expected:
            read_video_info(bad)
        for buffer in (bytearray(bad), memoryview(bad), memoryview(b"x" + bad)[1:]):
            with pytest.raises(ValueError) as error:
                read_video_info(buffer)
            assert str(error.value) == str(expected.value)
    with pytest.raises(TypeError, match="bytes-like"):
        read_video_info("text")  # type: ignore[arg-type]
    with pytest.raises(TypeError, match="bytes-like"):
        read_video_info(12)  # type: ignore[arg-type]
