"""High-performance archive processing.

This module is the public API of the anyfiles-archive package. The native
extension module `anyfiles_archive._native` implements it. Optional feature
packages will connect to the public API here.
"""

from ._native import (
    DetectedFormat,
    detect,
    detect_file,
    detect_prefix_len,
    detect_stream,
    supported_formats,
)

from ._reader import (
    ArchiveEntry,
    ExtractionReport,
    ArchiveError,
    ArchiveFormat,
    ArchiveLimits,
    ArchivePath,
    ArchiveReader,
    ArchiveSource,
    EntryKey,
    EntryKind,
    ExtractOverride,
    RangeSource,
    open_archive,
)

from ._writer import (
    PreparedArchive,
    WriteEntry,
    create_archive,
    create_archive_file,
    create_archive_stream,
    prepare_archive,
)

from ._scan import ScanCursor, ScannedEntry, scan_archive

from ._extract import extract_archive

__all__ = [
    "extract_archive",
    "ExtractOverride",
    "ScanCursor",
    "ScannedEntry",
    "scan_archive",
    "PreparedArchive",
    "WriteEntry",
    "create_archive",
    "create_archive_file",
    "create_archive_stream",
    "prepare_archive",
    "ArchiveEntry",
    "ExtractionReport",
    "ArchiveError",
    "ArchiveFormat",
    "ArchiveLimits",
    "ArchivePath",
    "ArchiveReader",
    "ArchiveSource",
    "EntryKey",
    "EntryKind",
    "RangeSource",
    "open_archive",
    "DetectedFormat",
    "detect",
    "detect_file",
    "detect_prefix_len",
    "detect_stream",
    "supported_formats",
]
