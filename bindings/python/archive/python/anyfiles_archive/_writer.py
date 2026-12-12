"""Create archives from Python bytes, streams and filesystem trees."""

from __future__ import annotations

import io
import json
import os
import stat
from contextlib import closing
from dataclasses import KW_ONLY, dataclass, replace
from datetime import datetime, timezone
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryFile
from typing import BinaryIO, Callable, Iterable, Iterator, Literal

from . import _native
from ._reader import ArchiveEntry, ArchiveFormat, ArchiveLimits, ArchivePath, ArchiveReader, EntryKey, EntryKind
from ._reader import _entry, _error, _uint


@dataclass(frozen=True)
class WriteEntry:
    name: str | None = None
    _: KW_ONLY
    source_reader: ArchiveReader | None = None
    key: EntryKey | None = None
    data: bytes | BinaryIO | Iterable[bytes] | None = None
    size: int | None = None
    produce: Callable[[BinaryIO], None] | None = None
    path: ArchivePath | None = None
    filter: Callable[[str, EntryKind], bool] | None = None
    recursive: bool = True
    follow_links: bool = False
    kind: Literal["directory", "symlink", "hardlink"] | None = None
    target: str | None = None
    mode: int | None = None
    mtime: datetime | None = None
    comment: str | bytes | None = None
    dos_attributes: int | None = None
    level: int | None = None
    compression: Literal["store", "deflate"] | None = None

    def __post_init__(self):
        sources = (self.source_reader, self.data, self.produce, self.path, self.kind)
        if sum(s is not None for s in sources) != 1:
            raise ValueError("supply exactly one entry source")
        if (self.source_reader is None) != (self.key is None):
            raise ValueError("a reader-backed entry requires a key")
        if self.name is None and self.source_reader is None:
            raise ValueError("an entry requires a name")
        if self.size is not None:
            _uint("size", self.size)
        if self.mtime is not None and self.mtime.utcoffset() is None:
            raise ValueError("mtime must include a timezone")


def _tree(entry, hardlinks, parents, excluded):
    path = Path(entry.path)
    info = path.stat() if entry.follow_links else path.lstat()
    if excluded is not None and os.path.samestat(info, excluded):
        return
    mode = info.st_mode
    if stat.S_ISDIR(mode):
        kind = "directory"
    elif stat.S_ISLNK(mode):
        kind = "symlink"
    elif stat.S_ISREG(mode):
        kind = "file"
    else:
        kind = "other"
    if entry.filter and not entry.filter(entry.name, kind):
        return
    ident = (info.st_dev, info.st_ino)
    if kind == "other":
        raise _error("UNSUPPORTED_FEATURE", "unsupported filesystem entry")
    if kind == "directory" and ident in parents:
        raise _error("UNSAFE_PATH", "directory cycle")
    common = dict(path=None, mode=entry.mode if entry.mode is not None else stat.S_IMODE(mode),
                  mtime=entry.mtime or datetime.fromtimestamp(info.st_mtime, timezone.utc))
    if kind == "file":
        first = hardlinks.get(ident) if hardlinks is not None else None
        if not entry.follow_links and info.st_nlink > 1 and info.st_ino:
            if first is not None and first != entry.name:
                yield replace(entry, kind="hardlink", target=first, **common)
                return
            if hardlinks is not None:
                hardlinks[ident] = entry.name
        yield replace(entry, size=info.st_size, data=_PathData(path, info), **common)
    elif kind == "symlink":
        yield replace(entry, kind=kind, target=os.readlink(path), **common)
    else:
        if entry.name != ".":
            yield replace(entry, kind=kind, **common)
        if entry.recursive:
            for child in sorted(path.iterdir(), key=lambda p: p.name):
                name = child.name if entry.name == "." else entry.name.rstrip("/") + "/" + child.name
                yield from _tree(WriteEntry(name, path=child, filter=entry.filter,
                                            follow_links=entry.follow_links), hardlinks, parents | {ident}, excluded)


@dataclass
class _PathData:
    path: Path
    stat: os.stat_result

    def __iter__(self):
        with self.path.open("rb") as file:
            current = os.fstat(file.fileno())
            if (current.st_dev, current.st_ino, current.st_size, current.st_mtime_ns) != (
                    self.stat.st_dev, self.stat.st_ino, self.stat.st_size, self.stat.st_mtime_ns):
                raise ValueError("file changed after its entry was prepared")
            yield from iter(lambda: file.read(65536), b"")


def _expand(entries, fmt, excluded=None):
    hardlinks = None if fmt == "zip" else {}
    for spec in entries:
        if spec.path is not None:
            yield from _tree(spec, hardlinks, set(), excluded)
        elif spec.source_reader is not None:
            reader = spec.source_reader
            index = reader._index(reader._handle(), spec.key)
            orig = reader.entries()[index]
            inherit = dict(name=spec.name if spec.name is not None else orig.name,
                           mode=spec.mode if spec.mode is not None else orig.mode, mtime=spec.mtime or orig.mtime)
            if fmt == "zip":
                inherit.update(comment=spec.comment if spec.comment is not None else orig.raw_comment,
                               dos_attributes=spec.dos_attributes if spec.dos_attributes is not None else orig.dos_attributes)
            if orig.kind == "file":
                inherit["size"] = orig.size
                yield replace(spec, **inherit)
            else:
                yield replace(spec, source_reader=None, key=None, kind=orig.kind, target=orig.link_target, **inherit)
        else:
            yield spec


class _Sink(io.RawIOBase):
    def __init__(self, file, limit):
        self.file = file
        self.limit = limit

    def writable(self):
        return True

    def tell(self):
        self._checkClosed()
        return self.file.tell()

    def write(self, data):
        if self.tell() + memoryview(data).nbytes > self.limit:
            raise _error("LIMIT_EXCEEDED", "producer exceeds its byte limit")
        return self.file.write(data)


def _chunks(entry, limit):
    if entry.source_reader is not None:
        with entry.source_reader.stream(entry.key) as source:
            yield from iter(lambda: source.read(65536), b"")
    elif entry.produce is not None:
        with TemporaryFile() as file:
            with _Sink(file, limit) as sink:
                entry.produce(sink)
            file.seek(0)
            yield from iter(lambda: file.read(65536), b"")
    elif isinstance(entry.data, bytes):
        for i in range(0, len(entry.data), 65536):
            yield entry.data[i:i + 65536]
    elif hasattr(entry.data, "read"):
        yield from iter(lambda: entry.data.read(65536), b"")
    elif entry.data is not None:
        yield from entry.data


def _header(entry):
    size = entry.size
    if size is None and isinstance(entry.data, bytes):
        size = len(entry.data)
    return dict(name=entry.name, kind=entry.kind or "file", size=None if size is None else str(size),
                mode=entry.mode, mtime=None if entry.mtime is None else round(entry.mtime.timestamp() * 1000),
                target=entry.target, comment=list(entry.comment) if isinstance(entry.comment, bytes) else entry.comment,
                method={None: None, "store": 0, "deflate": 8}[entry.compression],
                dos_attributes=entry.dos_attributes, level=entry.level)


def _settings(format, level, comment, tar_encoding, zip_encoding, reproducible, limits, zip64, zip_data_descriptors):
    if format != "zip" and (zip_encoding != "utf-8" or zip64 != "auto" or zip_data_descriptors != "auto"):
        raise ValueError("ZIP options require ZIP output")
    if format == "zip" and tar_encoding != "utf-8":
        raise ValueError("tar_encoding requires tar output")
    return json.dumps(dict(format=format, level=level, comment=list(comment) if isinstance(comment, bytes) else comment,
                           encoding=zip_encoding if format == "zip" else tar_encoding, reproducible=reproducible,
                           limits=limits._options(), zip64=zip64, zip_data_descriptors=zip_data_descriptors))


def _generate(entries, options, limits, on_progress, on_entry):
    session = _native.NativeWriter(options)
    current = None
    chunks = None
    count = total = 0
    try:
        while True:
            kind, data, metadata = session.event()
            if kind == "entry":
                current = next(entries, None)
                if current is None:
                    session.entry(None)
                else:
                    header = _header(current)
                    known = int(header["size"]) if header["size"] is not None else None
                    consumed = 0
                    chunks = _chunks(current, min(limits.max_entry_bytes, limits.max_total_bytes - total))
                    session.entry(json.dumps(header))
            elif kind == "data":
                chunk = next(chunks, None)
                if chunk is not None:
                    if not isinstance(chunk, bytes):
                        raise TypeError("member data must yield bytes")
                    consumed += len(chunk)
                    if on_progress:
                        on_progress(current.name, consumed, known)
                session.data(chunk)
            elif kind == "output":
                yield data
            elif kind == "completed":
                final = _entry(json.loads(metadata), count, None)
                if on_progress:
                    on_progress(final.name, final.size, final.size)
                if on_entry:
                    on_entry(final)
                chunks.close()
                chunks = None
                total += final.size
                count += 1
            else:
                return
    finally:
        del session
        if chunks is not None:
            chunks.close()
        close = getattr(entries, "close", None)
        if close:
            close()


def create_archive_stream(entries: Iterable[WriteEntry], *, format: ArchiveFormat, level: int = 6,
                          comment: str | bytes | None = None, reproducible: bool = False,
                          tar_encoding: str = "utf-8", zip_encoding: str = "utf-8",
                          on_progress: Callable[[str, int, int | None], None] | None = None,
                          on_entry: Callable[[ArchiveEntry], None] | None = None, limits: ArchiveLimits | None = None,
                          zip64: str = "auto", zip_data_descriptors: str = "auto") -> Iterator[bytes]:
    """Produce archive bytes as the consumer advances."""
    return _stream(entries, None, format=format, level=level, comment=comment, reproducible=reproducible,
                   tar_encoding=tar_encoding, zip_encoding=zip_encoding, on_progress=on_progress, on_entry=on_entry,
                   limits=limits, zip64=zip64, zip_data_descriptors=zip_data_descriptors)


def _stream(entries, excluded, *, format, level=6, comment=None, reproducible=False, tar_encoding="utf-8",
            zip_encoding="utf-8", on_progress=None, on_entry=None, limits=None, zip64="auto", zip_data_descriptors="auto"):
    limits = limits or ArchiveLimits()
    opts = _settings(format, level, comment, tar_encoding, zip_encoding, reproducible, limits, zip64, zip_data_descriptors)
    return _generate(_expand(entries, format, excluded), opts, limits, on_progress, on_entry)


def create_archive(entries: Iterable[WriteEntry], *, format: ArchiveFormat, level: int = 6,
                          comment: str | bytes | None = None, reproducible: bool = False,
                          tar_encoding: str = "utf-8", zip_encoding: str = "utf-8",
                          on_progress: Callable[[str, int, int | None], None] | None = None,
                          on_entry: Callable[[ArchiveEntry], None] | None = None, limits: ArchiveLimits | None = None,
                          zip64: str = "auto", zip_data_descriptors: str = "auto") -> bytes:
    """Return a complete archive in memory."""
    with closing(create_archive_stream(
        entries, format=format, level=level, comment=comment, reproducible=reproducible,
        tar_encoding=tar_encoding, zip_encoding=zip_encoding, on_progress=on_progress, on_entry=on_entry,
        limits=limits, zip64=zip64, zip_data_descriptors=zip_data_descriptors
    )) as chunks:
        return b"".join(chunks)


def create_archive_file(path: ArchivePath, entries: Iterable[WriteEntry], *, format: ArchiveFormat, level: int = 6,
                          comment: str | bytes | None = None, reproducible: bool = False,
                          tar_encoding: str = "utf-8", zip_encoding: str = "utf-8",
                          on_progress: Callable[[str, int, int | None], None] | None = None,
                          on_entry: Callable[[ArchiveEntry], None] | None = None, limits: ArchiveLimits | None = None,
                          zip64: str = "auto", zip_data_descriptors: str = "auto",
                          exclusive: bool = False) -> None:
    """Publish a file after the writer finishes."""
    dest = Path(path)
    with NamedTemporaryFile(dir=dest.parent, prefix=".anyfiles-", delete=False) as staged:
        try:
            with closing(_stream(
                entries, os.fstat(staged.fileno()),
                format=format, level=level, comment=comment, reproducible=reproducible,
                tar_encoding=tar_encoding, zip_encoding=zip_encoding, on_progress=on_progress, on_entry=on_entry,
                limits=limits, zip64=zip64, zip_data_descriptors=zip_data_descriptors
            )) as chunks:
                for chunk in chunks:
                    staged.write(chunk)
            staged.close()
            if exclusive:
                os.link(staged.name, dest)
            else:
                os.replace(staged.name, dest)
        finally:
            staged.close()
            Path(staged.name).unlink(missing_ok=True)


class PreparedArchive:
    def __init__(self, entries, options, limits, progress, callback, length, mtime):
        self._entries = entries
        self._args = options, limits, progress, callback
        self._length = length
        self._mtime = mtime

    content_length = property(lambda self: self._length)
    last_modified = property(lambda self: self._mtime)

    def stream(self):
        if self._entries is None:
            raise _error("CLOSED", "prepared archive was already consumed")
        entries, self._entries = self._entries, None
        return _generate(iter(entries), *self._args)


def prepare_archive(entries: Iterable[WriteEntry], *, format: ArchiveFormat, level: int = 6,
                    comment: str | bytes | None = None, reproducible: bool = False,
                    tar_encoding: str = "utf-8", zip_encoding: str = "utf-8",
                    on_progress: Callable[[str, int, int | None], None] | None = None,
                    on_entry: Callable[[ArchiveEntry], None] | None = None, limits: ArchiveLimits | None = None,
                    zip64: str = "auto", zip_data_descriptors: str = "auto") -> PreparedArchive:
    """Inspect the layout of a fixed entry list before streaming its contents."""
    limits = limits or ArchiveLimits()
    opts = _settings(format, level, comment, tar_encoding, zip_encoding, reproducible, limits, zip64, zip_data_descriptors)
    planned = []
    latest = None
    epoch = datetime(1980 if format == "zip" else 1970, 1, 1, tzinfo=timezone.utc)
    for entry in _expand(entries, format):
        if len(planned) >= limits.max_entries:
            raise _error("LIMIT_EXCEEDED", "too many entries")
        planned.append(entry)
        dt = epoch if reproducible else entry.mtime or epoch
        latest = dt if latest is None else max(dt, latest)
    length = _native.planned_length(opts, json.dumps([_header(entry) for entry in planned]))
    return PreparedArchive(planned, opts, limits, on_progress, on_entry, length, latest)
