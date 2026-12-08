"""Forward-only archive cursor."""

from __future__ import annotations

import io
import json
import os
from dataclasses import dataclass, field
from typing import BinaryIO, Iterator

from . import _native
from ._reader import ArchiveEntry, ArchiveFormat, ArchiveLimits, ArchiveSource, _entry, _error, _open_options, _positioned


class _Input:
    def __init__(self, source):
        self.close_source = None
        self.range = self.file = self.chunks = None
        self.size = None
        self.pending = memoryview(b"")
        if isinstance(source, (str, os.PathLike)):
            source = open(source, "rb")
            self.close_source = source.close
        if isinstance(source, bytes):
            self.size = len(source)
            self.range = lambda offset, length: source[offset:offset + length]
        elif hasattr(source, "read_at"):
            self.size, self.range = source.size, source.read_at
        elif hasattr(source, "seekable") and source.seekable():
            ref = _positioned(source)
            self.size, self.range = ref.size, ref.read_at
        elif hasattr(source, "read"):
            self.file = source
        else:
            self.chunks = iter(source)
            self.close_source = getattr(self.chunks, "close", None)

    def read(self, offset, length):
        if offset is not None:
            data = self.range(offset, length)
        elif self.file is not None:
            data = self.file.read(length)
        else:
            while not self.pending:
                try:
                    chunk = next(self.chunks)
                except StopIteration:
                    return b""
                if not isinstance(chunk, bytes):
                    raise TypeError("archive input must yield bytes")
                self.pending = memoryview(chunk)
            data = self.pending[:length].tobytes()
            self.pending = self.pending[length:]
        if not isinstance(data, bytes) or len(data) > length or (offset is not None and len(data) != length):
            raise ValueError("invalid archive source read")
        return data


class _Payload(io.RawIOBase):
    def __init__(self, cursor, index):
        self.cursor, self.index = cursor, index
        self.pending = b""
        self.eof = False

    def readable(self):
        return True

    def readinto(self, data):
        self._checkClosed()
        self.cursor._current(self.index)
        view = memoryview(data).cast("B")
        if not view or self.eof:
            return 0
        if not self.pending:
            self.pending = self.cursor._chunk(self.index)
            if not self.pending:
                self.eof = True
                return 0
        n = min(len(view), len(self.pending))
        view[:n] = self.pending[:n]
        self.pending = self.pending[n:]
        return n

    def close(self):
        self.pending = b""
        self.cursor = None
        super().close()


@dataclass(frozen=True)
class ScannedEntry(ArchiveEntry):
    _cursor: ScanCursor = field(repr=False, compare=False)

    def stream(self) -> BinaryIO:
        """Open the current regular member before advancing the cursor."""
        cursor = self._cursor
        cursor._current(self.index)
        if self.kind != "file":
            raise _error("WRONG_ENTRY_KIND", "only regular files have a member stream")
        if cursor._opened:
            raise _error("CLOSED", "member stream was already opened")
        cursor._opened = True
        return _Payload(cursor, self.index)


class ScanCursor(Iterator[ScannedEntry]):
    def __init__(self, source, options):
        self._input = _Input(source)
        self._session = None
        self._index = -1
        self._opened = False
        try:
            self._session = _native.NativeScan(self._input.size, options)
            _, metadata, _ = self._event()
            self._format, self._count = json.loads(metadata)
        except BaseException:
            self.close()
            raise

    entry_count = property(lambda self: self._count)

    def _event(self):
        while True:
            kind, offset, length, metadata, data = self._session.event()
            if kind != "input":
                return kind, metadata, data
            self._session.data(self._input.read(offset, length))

    def __next__(self):
        if self._session is None:
            raise StopIteration
        try:
            self._session.request(False)
            kind, metadata, _ = self._event()
            if kind == "end":
                raise StopIteration
            self._index += 1
            self._opened = False
            entry = _entry(json.loads(metadata), self._index, self._count)
            return ScannedEntry(**vars(entry), _cursor=self)
        except BaseException:
            self.close()
            raise

    def _current(self, index):
        if self._session is None or self._index != index:
            raise _error("CLOSED", "member stream is no longer current")

    def _chunk(self, index):
        self._current(index)
        try:
            self._session.request(True)
            return self._event()[2]
        except BaseException:
            self.close()
            raise

    def close(self):
        self._session = None
        source, self._input = self._input, None
        if source and source.close_source:
            source.close_source()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


def scan_archive(source: ArchiveSource, *, format: ArchiveFormat | None = None,
                 limits: ArchiveLimits | None = None, tar_encoding: str = "utf-8",
                 zip_encoding: str = "cp437", zip_comment_encoding: str | None = None,
                 zip_timestamp: str = "auto", dos_timezone: str = "utc", zip_separators: str = "strict") -> ScanCursor:
    """Visit one member at a time. Close the cursor after early exit."""
    return ScanCursor(source, _open_options(format, limits, tar_encoding, zip_encoding,
                                            zip_comment_encoding, zip_timestamp, dos_timezone, zip_separators))
