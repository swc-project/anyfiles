"""Prefix detection for forward-only binary readers."""

from __future__ import annotations

import io
from typing import BinaryIO, Literal, NamedTuple, Sequence, overload

from . import _native
from ._native import DetectedFile, detect, detect_prefix_len

Family = Literal["image", "audio", "video", "font", "archive", "pdf", "office"]


class DetectionStream(NamedTuple):
    """A detection result, a replacement stream and whether detection reached EOF."""

    result: DetectedFile | None
    stream: io.BufferedReader
    complete: bool


def _read(source: BinaryIO, size: int) -> bytes:
    chunk = source.read(size)
    if chunk is None:
        raise BlockingIOError("detection requires a blocking binary reader")
    if not isinstance(chunk, bytes):
        raise TypeError("a binary reader must return bytes")
    if len(chunk) > size:
        raise ValueError("the reader returned more bytes than requested")
    return chunk


class _Replay(io.RawIOBase):
    def __init__(self, prefix: bytearray, source: BinaryIO) -> None:
        self._prefix = memoryview(prefix)
        self._source = source

    def readable(self) -> bool:
        return True

    def readinto(self, buffer) -> int:
        self._checkClosed()
        if not buffer:
            return 0
        if self._prefix:
            data = self._prefix[:len(buffer)]
            self._prefix = self._prefix[len(data):]
            buffer[:len(data)] = data
            if not self._prefix:
                self._prefix = memoryview(b"")
            return len(data)
        chunk = _read(self._source, len(buffer))
        buffer[:len(chunk)] = chunk
        return len(chunk)


@overload
def detect_stream(
    f: BinaryIO, *, families: Sequence[Family] | None = None, replay: Literal[False] = False
) -> DetectedFile | None: ...


@overload
def detect_stream(
    f: BinaryIO, *, families: Sequence[Family] | None = None, replay: Literal[True]
) -> DetectionStream: ...


@overload
def detect_stream(
    f: BinaryIO, *, families: Sequence[Family] | None = None, replay: bool
) -> DetectedFile | DetectionStream | None: ...


def detect_stream(
    f: BinaryIO, *, families: Sequence[Family] | None = None, replay: bool = False
) -> DetectedFile | DetectionStream | None:
    """Detect a seekable file and restore its position, or replay a prefix.

    Set replay=True for a blocking forward-only reader. Then read from the
    returned stream. Closing it leaves the original source open. Prefix
    detection can miss the central directory of a ZIP file.
    """
    if not isinstance(replay, bool):
        raise TypeError("replay must be a bool")
    if not replay:
        return _native.detect_stream(f, families=families)
    selected = None if families is None else tuple(families)
    data = bytearray()
    complete = False
    while not complete:
        target = detect_prefix_len(data, families=selected)
        if len(data) >= target:
            break
        while len(data) < target:
            chunk = _read(f, target - len(data))
            if not chunk:
                complete = True
                break
            data.extend(chunk)
    result = detect(data, families=selected)
    return DetectionStream(result, io.BufferedReader(_Replay(data, f)), complete)
