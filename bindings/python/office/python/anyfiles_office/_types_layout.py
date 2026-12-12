"""Worksheet layout, protection, notes, cell, row, and record XLSX types."""

from __future__ import annotations

from dataclasses import dataclass
from decimal import Decimal
from fractions import Fraction
from typing import TYPE_CHECKING, Any, Callable, Literal, Mapping, Sequence, TypedDict, Union

from ._types_core import (
    XlsxAnchor,
    XlsxAxisLayout,
    XlsxLink,
    XlsxRun,
    XlsxScannedRowLayout,
    XlsxStyle,
    XlsxValue,
)

if TYPE_CHECKING:
    from ._types_objects import XlsxFilter


class _XlsxEditableRangeRequired(TypedDict):
    name: str
    range: str


class XlsxEditableRange(_XlsxEditableRangeRequired, total=False):
    password: str


class XlsxProtection(TypedDict, total=False):
    password: str
    allowed: Sequence[str]
    editable_ranges: Sequence[XlsxEditableRange]
    spin_count: int


class XlsxMargins(TypedDict, total=False):
    left: float
    right: float
    top: float
    bottom: float
    header: float
    footer: float


class XlsxHeaders(TypedDict, total=False):
    odd_header: str
    even_header: str
    first_header: str
    odd_footer: str
    even_footer: str
    first_footer: str
    different_first: bool
    different_odd_even: bool


class XlsxView(TypedDict, total=False):
    active_cell: str
    selection: str
    top_left: str
    pane_top_left: str
    split_x: float
    split_y: float
    zoom: float
    normal_zoom: float
    right_to_left: bool
    state: str
    active_pane: str
    mode: Literal["normal", "pageBreakPreview", "pageLayout"]
    show_headings: bool
    show_ruler: bool
    show_zeros: bool


class XlsxIgnoredError(TypedDict):
    range: str
    types: Sequence[str]


class _XlsxHeaderImageRequired(TypedDict):
    section: Literal["left", "center", "right"]
    page: Literal[
        "oddHeader",
        "evenHeader",
        "firstHeader",
        "oddFooter",
        "evenFooter",
        "firstFooter",
    ]
    data: bytes
    media_type: str


class XlsxHeaderImage(_XlsxHeaderImageRequired, total=False):
    width: float
    height: float


class XlsxPageBreak(TypedDict, total=False):
    after: int
    first: int
    last: int


class XlsxLayout(TypedDict, total=False):
    default_rows_hidden: bool
    draft_quality: bool
    horizontal_dpi: int
    vertical_dpi: int
    print_errors: Literal["displayed", "blank", "dash", "NA"]
    print_areas: Sequence[str]
    print_area_encoding: Literal["union", "exceljs"]
    freeze_rows: int
    freeze_columns: int
    auto_filter: str | None
    orientation: Literal["portrait", "landscape"]
    paper_size: int
    print_area: str | None
    repeat_rows: str | None
    repeat_columns: str | None
    grid_lines: bool
    fit_width: int
    fit_height: int
    filter: XlsxFilter
    protection: XlsxProtection | None
    view: XlsxView
    tab_color: str
    default_row_height: float
    default_column_width: float
    summary_below: bool
    summary_right: bool
    print_grid_lines: bool
    margins: XlsxMargins
    headers: XlsxHeaders
    center_horizontal: bool
    center_vertical: bool
    row_breaks: Sequence[int]
    column_breaks: Sequence[int]
    scale: int
    default_date_format: str
    ignored_errors: Sequence[XlsxIgnoredError]
    page_order: Literal["downThenOver", "overThenDown"]
    first_page_number: int
    print_headings: bool
    black_and_white: bool
    cell_comments: Literal["none", "atEnd", "asDisplayed"]
    headers_images: Sequence[XlsxHeaderImage]
    row_break_spans: Sequence[XlsxPageBreak]
    column_break_spans: Sequence[XlsxPageBreak]


class XlsxNoteBox(TypedDict, total=False):
    anchor: XlsxAnchor
    width: float
    height: float
    margins: XlsxMargins
    locked: bool
    lock_text: bool
    positioning: str


class XlsxNoteEntry(TypedDict, total=False):
    author: str
    text: str
    runs: Sequence[XlsxRun]


@dataclass
class XlsxNote:
    author: str
    text: str
    runs: Sequence[XlsxRun] | None = None
    visible: bool | None = None
    box: XlsxNoteBox | None = None
    entries: Sequence[XlsxNoteEntry] | None = None


class _XlsxFormulaGroupRequired(TypedDict):
    master: str
    range: str
    kind: str


class XlsxFormulaGroup(_XlsxFormulaGroupRequired, total=False):
    formula: str
    input1: str
    input2: str
    row_input: bool
    two_dimensional: bool
    deleted1: bool
    deleted2: bool


class _XlsxStoredCellRequired(TypedDict):
    address: str
    index: int
    column: int
    value: XlsxValue


class XlsxStoredCell(_XlsxStoredCellRequired, total=False):
    shared_string_index: int
    formula_group: XlsxFormulaGroup
    style: XlsxStyle
    link: XlsxLink
    note: XlsxNote
    style_name: str


@dataclass
class XlsxRow:
    index: int
    values: list[XlsxValue]
    date_system: Literal["1900", "1904"] = "1900"
    cells: Sequence[XlsxStoredCell] | None = None
    layout: XlsxScannedRowLayout | None = None


@dataclass
class XlsxSparseRow:
    index: int
    values: Mapping[int, XlsxValue]


class XlsxCellWrite(TypedDict, total=False):
    value: XlsxValue | Decimal | Fraction
    style: XlsxStyle
    style_name: str
    link: XlsxLink
    note: XlsxNote
    skip: bool
    row_span: int
    column_span: int
    span_borders: Literal["anchor", "copy"]
    height: float


XlsxInputCell = Union[XlsxValue, XlsxCellWrite, Decimal, Fraction]


class _XlsxRowWriteRequired(TypedDict):
    values: Sequence[XlsxInputCell]


class XlsxRowWrite(_XlsxRowWriteRequired, total=False):
    index: int
    layout: XlsxAxisLayout | XlsxScannedRowLayout


XlsxInputRow = Union[Sequence[XlsxInputCell], XlsxRowWrite]


class XlsxColumnSpan(TypedDict):
    first: int
    last: int
    layout: XlsxAxisLayout | XlsxScannedRowLayout


class XlsxColumn(TypedDict, total=False):
    key: str
    header: str | XlsxCellWrite
    width: float
    cell: Callable[[Any, int], XlsxInputCell]


@dataclass
class XlsxRecord:
    index: int
    values: dict[str, XlsxValue]
