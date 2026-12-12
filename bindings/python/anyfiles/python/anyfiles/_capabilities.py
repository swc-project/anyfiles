"""Query an installed family without importing it on behalf of the caller."""

from dataclasses import dataclass
from types import ModuleType
from typing import Literal

from ._native import SUPPORTED_FORMATS


@dataclass(frozen=True, slots=True)
class FormatCapabilities:
    """Operations and processing inputs for one format in a family package."""

    family: str
    format: str
    detect: bool
    read_info: bool
    decode: bool
    encode: bool
    edit: bool
    create: bool
    sources: tuple[str, ...]
    stream_output: Literal["incremental", "buffered"] | None


def format_capabilities(processor: ModuleType, format: str) -> FormatCapabilities | None:
    """Pass the imported family module and an ID. Return None for unknown or mismatched IDs."""
    if not isinstance(format, str):
        raise TypeError("format must be a string")
    if not isinstance(processor, ModuleType):
        raise TypeError("processor must be a family module")

    def has(key: str) -> bool:
        return callable(getattr(processor, key, None))

    tar_gz = format == "tar.gz" and has("open_archive")
    family = "archive" if tar_gz else next(
        (item.family for item in SUPPORTED_FORMATS if item.format == format), None
    )
    if family is None:
        return None
    if not tar_gz and not (family == "pdf" and has("is_pdf")):
        if not has("supported_formats") or format not in processor.supported_formats():
            return None

    flags = next((item for item in getattr(processor, "FORMAT_SUPPORT", ()) if item.format == format), None)
    image = family == "image"
    font = family == "font" and format != "eot" and has("read_font_info")
    movie = family == "video" and format in ("mp4", "mov", "3gp") and has("read_video_info")
    pdf = family == "pdf" and has("read_pdf_info")
    workbook = family == "office" and format == "xlsx" and has("read_xlsx")
    archive = family == "archive" and format in ("zip", "tar", "tar.gz") and has("open_archive")
    read_info = bool(getattr(flags, "read_info", False) or font or movie or pdf or workbook or archive)
    sources = ["bytes", "path"] if read_info else []
    if workbook or archive:
        sources.append("stream")
    if archive:
        sources.append("range")
    return FormatCapabilities(
        family=family, format=format, detect=not tar_gz, read_info=read_info,
        decode=image and bool(getattr(flags, "decode", False)),
        encode=image and bool(getattr(flags, "encode", False)),
        edit=pdf or workbook or font or bool(getattr(flags, "write_tags", False)),
        create=archive or workbook, sources=tuple(sources),
        stream_output="incremental" if archive else "buffered" if workbook else None,
    )
