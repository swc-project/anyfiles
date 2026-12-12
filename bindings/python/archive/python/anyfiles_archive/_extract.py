"""Publish validated members under a caller-managed destination."""

from __future__ import annotations

import io
import json
import os
from typing import Literal

from . import _native
from ._reader import ArchiveError, ArchiveFormat, ArchiveLimits, ArchivePath, ArchiveSource, ExtractionReport, MapEntry, Transform
from ._scan import scan_archive


class _Borrowed(io.RawIOBase):
    """Let a transform close its view while extraction retains the original."""

    def __init__(self, source):
        self.source = source
        self.failure = None

    def readable(self):
        return True

    def readinto(self, buffer):
        self._checkClosed()
        try:
            return self.source.readinto(buffer)
        except BaseException as exc:
            self.failure = exc
            raise


def _output(entry, source, transform):
    if transform is None:
        yield from iter(lambda: source.read(65536), b"")
        return
    borrowed = _Borrowed(source)
    with io.BufferedReader(borrowed) as view:
        result = transform(entry, view)
        if hasattr(result, "read"):
            yield from iter(lambda: result.read(65536), b"")
        else:
            yield from result
    if borrowed.failure is not None:
        raise borrowed.failure
    while source.read(65536):
        pass


def _transfer(session, event, entry, source, transform):
    size = 0
    with source:
        data = _output(entry, source, transform)
        try:
            for chunk in data:
                if not isinstance(chunk, bytes):
                    raise TypeError("an extraction transform must return byte chunks")
                size += len(chunk)
                for i in range(0, len(chunk), 65536):
                    session.data(chunk[i:i + 65536])
                    event()
        finally:
            data.close()
    session.data(None)
    return event(), size


def _extract(members, open_member, destination, limits, *, strip_components=0, if_exists="error",
             links="reject", permissions="archive", preserve_mtime=True, map_entry=None, transform=None, report=None):
    if report is not None and not isinstance(report, ExtractionReport):
        raise TypeError("expected an ExtractionReport")
    if type(strip_components) is not int or strip_components < 0:
        raise ValueError("strip_components must be a nonnegative integer")
    opts = dict(strip=strip_components, collision=if_exists, links=links,
                permissions=permissions, preserve_mtime=preserve_mtime)
    session = _native.NativeWriter.extraction(destination, json.dumps(opts), json.dumps(limits._options()))

    def event():
        try:
            return session.event()[0]
        except OSError as exc:
            exc.filename = os.fspath(destination)
            raise
        except ArchiveError as exc:
            if entry is not None and exc.index == entry.index:
                exc.entry_name = entry.name
            raise

    entry = None
    try:
        event()
        for item in members:
            entry = item
            mapped = map_entry(entry) if map_entry else {}
            if mapped is False:
                if report is not None:
                    report.skipped.append(entry.index)
                entry = None
                continue
            if not isinstance(mapped, dict) or mapped.keys() - {"name", "mode"}:
                raise TypeError("map_entry must return False or a name/mode mapping")
            meta = dict(index=entry.index, name=entry.name, mapped_name=mapped.get("name"),
                        mapped_mode=mapped.get("mode"), kind=entry.kind, mode=entry.mode,
                        link_target=entry.link_target,
                        mtime=None if entry.mtime is None else round(entry.mtime.timestamp() * 1000))
            session.extract_entry(json.dumps(meta))
            status, size = event(), 0
            if status == "data":
                status, size = _transfer(session, event, entry, open_member(entry), transform)
            if report is not None:
                getattr(report, status).append(entry.index)
                if status == "written":
                    report.bytes_written += size
            entry = None
        session.extract_entry(None)
        event()
    except Exception:
        if report is not None and entry is not None:
            report.failed.append(entry.index)
        raise
    finally:
        session.close()


def extract_archive(source: ArchiveSource, destination: ArchivePath, *, format: ArchiveFormat | None = None,
                    limits: ArchiveLimits | None = None, tar_encoding: str = "utf-8", zip_encoding: str = "cp437",
                    zip_comment_encoding: str | None = None, zip_timestamp: Literal["auto", "dos"] = "auto",
                    dos_timezone: Literal["utc", "local"] = "utc", zip_separators: Literal["strict", "windows"] = "strict",
                    strip_components: int = 0, if_exists: Literal["error", "replace", "skip", "keep-newer"] = "error",
                    map_entry: MapEntry | None = None, transform: Transform | None = None,
                    links: Literal["reject", "skip", "safe"] = "reject",
                    permissions: Literal["archive", "default", "executable"] = "archive",
                    preserve_mtime: bool = True, report: ExtractionReport | None = None) -> None:
    """Extract in archive order. Keep destination directories in place until this call returns."""
    limits = limits or ArchiveLimits()
    with scan_archive(source, format=format, limits=limits, tar_encoding=tar_encoding,
                      zip_encoding=zip_encoding, zip_comment_encoding=zip_comment_encoding,
                      zip_timestamp=zip_timestamp, dos_timezone=dos_timezone, zip_separators=zip_separators) as cursor:
        _extract(cursor, lambda entry: entry.stream(), destination, limits, strip_components=strip_components,
                 if_exists=if_exists, links=links, permissions=permissions, preserve_mtime=preserve_mtime,
                 map_entry=map_entry, transform=transform, report=report)
