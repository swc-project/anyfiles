"""Core XLSX value, style, cursor, geometry, and exception types."""

from __future__ import annotations

import json
from dataclasses import dataclass
from datetime import date, datetime, time, timedelta
from os import PathLike
from typing import (
    BinaryIO,
    Callable,
    Generic,
    Iterator,
    Literal,
    Mapping,
    Sequence,
    TypedDict,
    TypeVar,
    Union,
)

_T = TypeVar("_T")


class XlsxCursor(Iterator[_T], Generic[_T]):
    """Closeable context-managed iterator over streaming XLSX items."""

    def __init__(
        self,
        iterator: Iterator[_T],
        on_close: Callable[[], None] | None = None,
    ) -> None:
        self._iter: Iterator[_T] | None = iterator
        self._on_close = on_close
        self._closed = False

    def __iter__(self) -> XlsxCursor[_T]:
        return self

    def __next__(self) -> _T:
        if self._closed or self._iter is None:
            raise StopIteration
        try:
            return next(self._iter)
        except StopIteration:
            self.close()
            raise

    def close(self) -> None:
        if not self._closed:
            self._closed = True
            self._iter = None
            if self._on_close is not None:
                cb = self._on_close
                self._on_close = None
                cb()

    def __enter__(self) -> XlsxCursor[_T]:
        return self

    def __exit__(self, *exc: object) -> None:
        self.close()

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:
            pass


XlsxSource = Union[bytes, bytearray, memoryview, str, PathLike[str], BinaryIO]


@dataclass
class XlsxTemporal:
    serial: float
    kind: Literal["date", "datetime", "time", "duration"]


@dataclass
class XlsxError:
    error: str


@dataclass
class XlsxNumberToken:
    number_text: str


XlsxScalar = Union[
    None,
    str,
    bool,
    float,
    int,
    date,
    datetime,
    time,
    timedelta,
    XlsxTemporal,
    XlsxError,
    XlsxNumberToken,
]


@dataclass
class XlsxFormula:
    formula: str
    cached: XlsxScalar = None
    range: str | None = None
    kind: Literal["normal", "array", "dynamic"] = "normal"


class XlsxFont(TypedDict, total=False):
    name: str
    size: float
    bold: bool
    italic: bool
    underline: bool
    color: str
    strike: bool
    underline_style: str
    script: str
    scheme: Literal["major", "minor", "none"]
    family: int
    charset: int
    outline: bool
    shadow: bool


class XlsxBorder(TypedDict):
    style: str


class XlsxColoredBorder(XlsxBorder, total=False):
    color: str


class XlsxStop(TypedDict):
    position: float
    color: str


class XlsxFill(TypedDict, total=False):
    type: str
    pattern: str
    foreground: str
    background: str
    gradient: str
    degree: float
    left: float
    top: float
    right: float
    bottom: float
    stops: Sequence[XlsxStop]


class XlsxStyle(TypedDict, total=False):
    number_format: str
    font: XlsxFont
    fill: str
    borders: Mapping[str, XlsxColoredBorder]
    horizontal: str
    vertical: str
    wrap: bool
    rotation: int
    indent: int
    locked: bool
    hidden: bool
    fill_pattern: XlsxFill
    number_format_id: int
    diagonal_up: bool
    diagonal_down: bool
    shrink_to_fit: bool
    reading_order: int
    checkbox: bool
    quote_prefix: bool


@dataclass
class XlsxRun:
    text: str
    font: XlsxFont | None = None


@dataclass
class XlsxRichText:
    rich_text: Sequence[XlsxRun]


XlsxValue = Union[XlsxScalar, XlsxFormula, XlsxRichText]


class _XlsxAxisFields(TypedDict, total=False):
    size: float
    outline_level: int
    style: XlsxStyle
    pixels: float
    collapsed: bool


class XlsxAxisLayout(_XlsxAxisFields, total=False):
    hidden: bool


class XlsxScannedRowLayout(_XlsxAxisFields):
    hidden: bool


class XlsxMarker(TypedDict, total=False):
    cell: str
    x: float
    y: float
    fraction_x: float
    fraction_y: float
    fraction_metric: Literal["cell", "exceljs"]


class XlsxAnchor(TypedDict, total=False):
    from_: XlsxMarker
    to: XlsxMarker
    x: float
    y: float
    width: float
    height: float
    positioning: str


@dataclass
class XlsxLink:
    target: str | None = None
    tooltip: str | None = None
    location: str | None = None


XlsxAddress = Union[str, tuple[int, int]]


class XlsxPoint(TypedDict, total=False):
    row: int
    column: int


class XlsxDataError(ValueError):
    """Structured XLSX data, validation, unsupported-operation, or limit error."""

    def __init__(
        self,
        message: str,
        *,
        code: str = "ERR_XLSX_VALUE",
        reason: str | None = None,
        sheet: str | None = None,
        address: str | None = None,
    ) -> None:
        super().__init__(message)
        self.code: str = code
        self.reason: str | None = reason
        self.sheet: str | None = sheet
        self.address: str | None = address


class XlsxLookupError(KeyError):
    """Structured XLSX missing sheet, tab, object, or part lookup error."""

    def __init__(
        self,
        message: str,
        *,
        code: str = "ERR_XLSX_LOOKUP",
        reason: str | None = None,
        requested: str | int = "",
        available: Sequence[str] = (),
    ) -> None:
        super().__init__(message)
        self.code: str = code
        self.reason: str | None = reason
        self.requested: str | int = requested
        self.available: tuple[str, ...] = tuple(available)

    def __str__(self) -> str:
        return self.args[0] if self.args else ""


def _make_xlsx_error(payload_json: str) -> Exception:
    data = json.loads(payload_json)
    code = data.get("code", "ERR_XLSX_VALUE")
    msg = data.get("message", "XLSX error")
    reason = data.get("reason")
    if code == "ERR_XLSX_LOOKUP":
        return XlsxLookupError(
            msg,
            code=code,
            reason=reason,
            requested=data.get("requested", ""),
            available=data.get("available", ()),
        )
    return XlsxDataError(
        msg,
        code=code,
        reason=reason,
        sheet=data.get("sheet"),
        address=data.get("address"),
    )
