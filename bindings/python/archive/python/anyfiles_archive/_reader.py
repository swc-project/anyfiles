"""Indexed archive access and Python stream adapters."""

from __future__ import annotations

import io
import json
import os
from dataclasses import dataclass, fields
from datetime import datetime, timezone
from tempfile import TemporaryFile
from threading import Lock, local
from typing import BinaryIO, Callable, Iterable, Iterator, Literal, Protocol, TypeAlias, TypedDict


from . import _native
from ._native import ArchiveError

ArchiveFormat: TypeAlias = Literal["zip", "tar", "tar.gz"]
ArchivePath: TypeAlias = str | os.PathLike[str]
EntryKind: TypeAlias = Literal["file", "directory", "symlink", "hardlink", "other"]
EntryKey: TypeAlias = str | int


class RangeSource(Protocol):
    @property
    def size(self) -> int: ...

    def read_at(self, offset: int, length: int) -> bytes: ...


ArchiveSource: TypeAlias = bytes | ArchivePath | BinaryIO | Iterable[bytes] | RangeSource


def _error(code, message):
    exc = ArchiveError(message)
    exc.code, exc.index, exc.entry_name = code, None, None
    return exc


def _uint(name, n):
    if type(n) is not int:
        raise TypeError(f"{name} must be an integer")
    if not 0 <= n < 1 << 64:
        raise ValueError(f"{name} is outside the unsigned 64-bit range")
    return n


@dataclass(frozen=True, kw_only=True)
class ArchiveLimits:
    max_entries: int = 1_000_000
    max_input_bytes: int = 8 << 30
    max_entry_bytes: int = 8 << 30
    max_total_bytes: int = 32 << 30

    def __post_init__(self):
        for field in fields(self):
            _uint(field.name, getattr(self, field.name))

    def _options(self):
        return {f.name: (self.max_entries if f.name == "max_entries" else str(getattr(self, f.name)))
                for f in fields(self)}


@dataclass(frozen=True)
class ArchiveEntry:
    entry_count: int | None
    index: int
    name: str
    kind: EntryKind
    size: int
    mtime: datetime | None
    mode: int | None
    link_target: str | None
    raw_comment: bytes | None
    dos_attributes: int | None
    compressed_size: int | None
    crc32: int | None
    comment: str | None
    compression: str | None


class ExtractionReport:
    """Per-entry indexes and transformed file bytes. Use one report per extraction."""

    def __init__(self) -> None:
        self.written: list[int] = []
        self.skipped: list[int] = []
        self.failed: list[int] = []
        self.deferred: list[int] = []
        self.bytes_written = 0


class ExtractOverride(TypedDict, total=False):
    name: str
    mode: int


MapEntry = Callable[[ArchiveEntry], ExtractOverride | Literal[False]]
Transform = Callable[[ArchiveEntry, BinaryIO], BinaryIO | Iterable[bytes]]


def _entry(raw, index, count):
    z = raw["zip"]
    ms = raw["mtime"]
    return ArchiveEntry(count, index, raw["name"], raw["kind"], int(raw["size"]),
                        datetime.fromtimestamp(ms / 1000, timezone.utc) if ms is not None else None,
                        raw["mode"], raw["link_target"], bytes(z["raw_comment"]) if z else None,
                        z["dos_attributes"] if z else None, int(z["compressed_size"]) if z else None,
                        z["crc32"] if z else None, z["comment"] if z else None,
                        {0: "store", 8: "deflate"}.get(z["method"], str(z["method"])) if z else None)


class _Source:
    def __init__(self, size, read):
        self.size = _uint("size", size)
        self.read = read
        self.errors = local()

    def read_at(self, offset, length):
        length = min(length, self.size - offset, 64 * 1024)
        if length <= 0:
            return b""
        try:
            data = self.read(offset, length)
            if not isinstance(data, bytes) or len(data) != length:
                raise ValueError("range source must return the exact bytes requested")
            return data
        except BaseException as exc:
            self.errors.cause = exc
            raise

    def call(self, method, *args, **kwargs):
        try:
            return method(*args, **kwargs)
        finally:
            cause = getattr(self.errors, "cause", None)
            if cause is not None:
                del self.errors.cause
                raise cause


def _positioned(file):
    start = file.tell()
    try:
        size = file.seek(0, os.SEEK_END) - start
    finally:
        file.seek(start)
    lock = Lock()

    def read(offset, length):
        with lock:
            saved = file.tell()
            try:
                file.seek(start + offset)
                chunks = bytearray()
                while len(chunks) < length:
                    chunk = file.read(length - len(chunks))
                    if not chunk:
                        break
                    chunks.extend(chunk)
                return bytes(chunks)
            finally:
                file.seek(saved)
    return _Source(size, read)


class _Member(io.RawIOBase):
    def __init__(self, native, call, index, start, end):
        self._native, self._call, self._index = native, call, index
        self._start, self._end, self._position = start, end, 0
        self._member = call(native.member, index, start, end, False)

    def readable(self):
        return True

    def seekable(self):
        return True

    def tell(self):
        self._checkClosed()
        return self._position

    def readinto(self, b):
        self._checkClosed()
        view = memoryview(b).cast("B")
        if not view:
            return 0
        data = self._call(self._member.chunk, len(view))
        view[:len(data)] = data
        self._position += len(data)
        return len(data)

    def seek(self, offset, whence=os.SEEK_SET):
        self._checkClosed()
        size = self._end - self._start
        base = {os.SEEK_SET: 0, os.SEEK_CUR: self._position, os.SEEK_END: size}.get(whence)
        if base is None or base + offset < 0:
            raise ValueError("invalid seek")
        position = base + offset
        self._member = self._call(self._native.member, self._index,
                                  self._start + min(position, size), self._end, False)
        self._position = position
        return position

    def close(self):
        self._member = self._native = self._call = None
        super().close()


class ArchiveReader:
    def __init__(self, native, source, limits):
        self._limits = limits
        self._native, self._source = native, source
        self._format, self._count, self._comment, raw = json.loads(native.info())
        self._raw = None if raw is None else bytes(raw)
        self._entries = None

    format = property(lambda self: self._format)
    entry_count = property(lambda self: self._count)
    comment = property(lambda self: self._comment)
    raw_comment = property(lambda self: self._raw)

    def _handle(self):
        native = self._native
        if native is None:
            raise _error("CLOSED", "archive reader is closed")
        return native

    def entries(self) -> tuple[ArchiveEntry, ...]:
        native = self._handle()
        if self._entries is None:
            self._entries = tuple(_entry(v, i, self._count) for i, v in enumerate(json.loads(native.entries())))
        return self._entries

    def entry(self, key: EntryKey) -> ArchiveEntry:
        """Return metadata for one index or the last member with this name."""
        native = self._handle()
        index = self._index(native, key)
        if self._entries is not None:
            return self._entries[index]
        return _entry(json.loads(native.entry(index)), index, self._count)

    def has(self, key: EntryKey) -> bool:
        """Return false only for a missing entry, not for an invalid key type."""
        try:
            self._index(self._handle(), key)
        except ArchiveError as exc:
            if exc.code == "ENTRY_NOT_FOUND":
                return False
            raise
        return True

    def find_all(self, name: str) -> tuple[ArchiveEntry, ...]:
        """Return all occurrences of a name in archive order."""
        return tuple(self.entry(i) for i in self._handle().matching(name))

    def iter_entries(self) -> Iterator[ArchiveEntry]:
        """Convert one metadata record at a time while the reader is open."""
        self._handle()
        for i in range(self._count):
            yield self.entry(i)

    def _index(self, native, key):
        if isinstance(key, str):
            return native.find(key)
        if type(key) is not int:
            raise TypeError("key must be a name or integer index")
        if not 0 <= key < self.entry_count:
            raise _error("ENTRY_NOT_FOUND", "invalid member index")
        return key

    def read(self, key: EntryKey, *, follow_links: bool = False) -> bytes:
        native = self._handle()
        return self._call(native.read, self._index(native, key), follow_links)

    def _call(self, method, *args):
        return self._source.call(method, *args) if self._source else method(*args)

    def stream(self, key: EntryKey, *, start: int = 0, end: int | None = None,
               follow_links: bool = False) -> BinaryIO:
        native = self._handle()
        index = native.resolved_index(self._index(native, key), follow_links)
        end = self.entry(index).size if end is None else _uint("end", end)
        call = self._source.call if self._source else _call_direct
        return io.BufferedReader(_Member(native, call, index, _uint("start", start), end))

    def extract(self, destination: ArchivePath, *, entries: Iterable[EntryKey] | None = None,
                report: ExtractionReport | None = None,
                strip_components: int = 0, if_exists: Literal["error", "replace", "skip", "keep-newer"] = "error",
                map_entry: MapEntry | None = None, transform: Transform | None = None,
                links: Literal["reject", "skip", "safe"] = "reject",
                permissions: Literal["archive", "default", "executable"] = "archive", preserve_mtime: bool = True) -> None:
        """Extract selected entries. Keep destination directories in place until this call returns."""
        from ._extract import _extract
        with ArchiveReader(self._handle(), self._source, self._limits) as reader:
            selected = reader.entries()
            if entries is not None:
                indices = sorted({reader._index(reader._native, key) for key in entries})
                selected = tuple(selected[i] for i in indices)
            _extract(selected, lambda e: reader.stream(e.index), destination, self._limits, strip_components=strip_components,
                     if_exists=if_exists, map_entry=map_entry, transform=transform, links=links,
                     permissions=permissions, preserve_mtime=preserve_mtime, report=report)

    def verify(self) -> None:
        native = self._handle()
        try:
            self._call(native.verify)
        except ArchiveError as exc:
            if exc.index is not None:
                exc.entry_name = self.entries()[exc.index].name
            raise

    def close(self) -> None:
        self._native = self._source = self._entries = None

    def __enter__(self):
        self._handle()
        return self

    def __exit__(self, *exc):
        self.close()


def _call_direct(method, *args):
    return method(*args)


def _open_options(format, limits, tar_encoding, zip_encoding, zip_comment_encoding, zip_timestamp, dos_timezone, zip_separators):
    limits = ArchiveLimits() if limits is None else limits
    return json.dumps(dict(format=format, limits=limits._options(), tar_encoding=tar_encoding,
                           zip_encoding=zip_encoding, zip_comment_encoding=zip_comment_encoding,
                           zip_timestamp=zip_timestamp, dos_timezone=dos_timezone, zip_separators=zip_separators))


def open_archive(source: ArchiveSource, *, format: ArchiveFormat | None = None,
                 limits: ArchiveLimits | None = None, tar_encoding: str = "utf-8",
                 zip_encoding: str = "cp437", zip_comment_encoding: str | None = None,
                 zip_timestamp: str = "auto", dos_timezone: str = "utc",
                 zip_separators: str = "strict") -> ArchiveReader:
    """Open an indexed reader. Close it when finished."""
    limits = ArchiveLimits() if limits is None else limits
    opts = _open_options(format, limits, tar_encoding, zip_encoding, zip_comment_encoding, zip_timestamp, dos_timezone, zip_separators)
    positioned = None
    if isinstance(source, bytes):
        native = _native.open_reader(opts, data=source)
    elif isinstance(source, (str, os.PathLike)):
        try:
            native = _native.open_reader(opts, path=source)
        except OSError as exc:
            exc.filename = os.fspath(source)
            raise
    else:
        if hasattr(source, "read_at"):
            positioned = _Source(source.size, source.read_at)
        elif hasattr(source, "seekable") and source.seekable():
            positioned = _positioned(source)
        else:
            spool = TemporaryFile()
            chunks = iter(lambda: source.read(65536), b"") if hasattr(source, "read") else iter(source)
            try:
                for chunk in chunks:
                    if not isinstance(chunk, bytes):
                        raise TypeError("archive source must yield bytes")
                    if spool.tell() + len(chunk) > limits.max_input_bytes:
                        raise _error("LIMIT_EXCEEDED", "archive exceeds the input byte limit")
                    spool.write(chunk)
                spool.seek(0)
                positioned = _positioned(spool)
            except BaseException:
                spool.close()
                raise
            finally:
                if chunks is not source or not hasattr(source, "read"):
                    close = getattr(chunks, "close", None)
                    if close:
                        close()
        native = positioned.call(_native.open_reader, opts, positioned=(positioned, positioned.size))
    return ArchiveReader(native, positioned, limits)
