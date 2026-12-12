"""Movie and track headers. Durations are in seconds."""

import json
import os
from dataclasses import dataclass

from . import _native


@dataclass(frozen=True)
class VideoTrack:
    """One track in movie order, including non-video tracks."""

    id: int
    handler: str
    codec: str | None
    duration: float | None
    language: str | None
    width: int | None
    height: int | None
    display_width: float | None
    display_height: float | None
    rotation: int | None
    frame_rate: tuple[int, int] | None
    variable_frame_rate: bool | None


@dataclass(frozen=True)
class VideoInfo:
    """Movie headers. The bitrate includes the container."""

    format: str
    duration: float | None
    bitrate: float | None
    fast_start: bool | None
    tracks: tuple[VideoTrack, ...]


def _parse(text: str) -> VideoInfo:
    movie = json.loads(text)
    tracks = []
    for item in movie["tracks"]:
        rate = item["frameRate"]
        tracks.append(VideoTrack(
            item["id"], item["handler"], item["codec"], item["duration"],
            item["language"], item["width"], item["height"], item["displayWidth"],
            item["displayHeight"], item["rotation"],
            (rate[0], rate[1]) if rate else None, item["variableFrameRate"],
        ))
    return VideoInfo(movie["format"], movie["duration"], movie["bitrate"],
                     movie["fastStart"], tuple(tracks))


def read_video_info(data: bytes | bytearray | memoryview) -> VideoInfo:
    """Read MP4, MOV, or 3GP headers from a buffer."""
    return _parse(_native._movie(data))


def read_video_info_file(path: str | os.PathLike[str]) -> VideoInfo:
    """Read movie headers without loading the entire file."""
    return _parse(_native._movie_file(path))
