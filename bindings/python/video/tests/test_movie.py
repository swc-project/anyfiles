from pathlib import Path
from struct import pack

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
