"""Workbook metadata, streaming, read/write/scan options, and info XLSX types."""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
from os import PathLike
from typing import Callable, Iterable, Literal, Mapping, Sequence, TypedDict

from ._types_core import XlsxRun, XlsxScalar, XlsxStyle
from ._types_layout import XlsxColumnSpan, XlsxFormulaGroup, XlsxInputRow, XlsxLayout
from ._types_objects import XlsxChart, XlsxObject, XlsxRule


@dataclass
class XlsxLimits:
    max_input_bytes: int = 512 << 20
    max_expanded_bytes: int = 4 << 30
    max_cells: int = 10_000_000


@dataclass
class XlsxStreamChartSheet:
    name: str
    chart: XlsxChart
    visibility: Literal["visible", "hidden", "veryHidden"] = "visible"


class _XlsxDefinedNameRequired(TypedDict):
    name: str
    formula: str


class XlsxDefinedName(_XlsxDefinedNameRequired, total=False):
    hidden: bool
    comment: str
    sheet: str


class XlsxSheetEnd(TypedDict, total=False):
    columns: Sequence[XlsxColumnSpan]
    formula_groups: Sequence[XlsxFormulaGroup]
    layout: XlsxLayout
    defined_names: Sequence[XlsxDefinedName]
    auto_filter: str
    rules: Sequence[XlsxRule]
    objects: Sequence[XlsxObject]


class _XlsxStreamSheetRequired(TypedDict):
    name: str


class _SheetSettings(TypedDict, total=False):
    formula_groups: Sequence[XlsxFormulaGroup]
    layout: XlsxLayout
    merges: Sequence[str]
    columns: Sequence[XlsxColumnSpan]
    styles: Mapping[str, XlsxStyle]
    rules: Sequence[XlsxRule]
    finish: Callable[[int], Sequence[XlsxRule] | XlsxSheetEnd]
    visibility: Literal["visible", "hidden", "veryHidden"]
    objects: Sequence[XlsxObject]


class XlsxStreamSheet(_XlsxStreamSheetRequired, _SheetSettings):
    pass


@dataclass
class XlsxDataSheet:
    name: str
    rows: Iterable[XlsxInputRow]
    settings: _SheetSettings | XlsxStreamSheet | None = None


class XlsxBookView(TypedDict, total=False):
    x: int
    y: int
    width: int
    height: int
    first_tab: int
    visibility: str


class XlsxCalculation(TypedDict, total=False):
    mode: str
    full_calc_on_load: bool
    force_full_calc: bool
    iterate: bool
    iterate_count: int
    iterate_delta: float


class XlsxCoreProperties(TypedDict, total=False):
    title: str
    subject: str
    creator: str
    last_modified_by: str
    description: str
    keywords: str
    category: str
    status: str
    identifier: str
    language: str
    revision: str
    version: str
    created: datetime
    modified: datetime
    last_printed: datetime
    company: str
    manager: str


class XlsxExtendedProperties(TypedDict, total=False):
    application: str
    app_version: str
    shared_doc: bool
    links_up_to_date: bool
    hyperlinks_changed: bool
    scale_crop: bool
    doc_security: int


class XlsxWorkbookProtection(TypedDict, total=False):
    lock_structure: bool
    lock_windows: bool
    password: str


@dataclass
class XlsxPropertyNumber:
    type: Literal["i4", "r8"]
    value: int | float


@dataclass
class XlsxLinkedProperty:
    link_target: str
    cached: str | int | float | bool | datetime | XlsxPropertyNumber | None = None


class XlsxCoercion(TypedDict, total=False):
    legacy_array_formulas: bool
    future_functions: Literal["preserve", "expand"]
    empty_string: str
    strings_to_numbers: bool
    strings_to_formulas: bool
    strings_to_urls: bool
    non_finite: Literal["reject", "error", "nativeError"]
    large_integers: str
    timezone: str
    long_text: Literal["reject", "truncate", "truncateUtf16"]
    dynamic_functions: Literal["preserve", "detect"]
    date_format: str
    one_based_rows: bool
    nulls: Literal["skip", "clear", "error", "stub"]
    xml_characters: Literal["preserve", "strip", "stripDiscouraged"]
    formula_cache: XlsxScalar
    hyperlink_style: bool
    append_after: Literal["value", "stored", "declared"]
    date_fields: Literal["utc", "local"]


class XlsxWriteOptions(TypedDict, total=False):
    spool_directory: str | PathLike[str]
    sheet_ranges: Mapping[str, str]
    external_links: Literal["preserve", "remove"]
    formulas: Literal["preserve", "cachedValues"]
    active_tab: str
    selected_tabs: Sequence[str]
    defined_names: Sequence[XlsxDefinedName]
    custom_properties: Mapping[
        str, str | int | float | bool | datetime | XlsxPropertyNumber | XlsxLinkedProperty
    ]
    calculation: XlsxCalculation
    view: XlsxBookView
    protection: XlsxWorkbookProtection | None
    extended_properties: XlsxExtendedProperties
    privacy: bool
    theme: bytes
    default_style: XlsxStyle
    named_styles: Mapping[str, XlsxStyle]
    strings: Literal["inline", "shared"]
    compression: int
    date_storage: Literal["serial", "iso"]
    zip64: Literal["auto", "always", "never"]
    spool: Literal["auto", "memory", "disk"]
    date_system: Literal["1900", "1904"]
    coercion: XlsxCoercion
    properties: XlsxCoreProperties


class XlsxProjection(TypedDict, total=False):
    leap_day_1900: Literal["convert", "number", "temporalNumber"]
    invalid_dates: Literal["raise", "error", "serial"]
    dates: Literal["serial", "native", "number"]
    date_format: str
    numbers: Literal["native", "text", "token"]
    text: Literal["preserve", "trim"]
    rich_text: Literal["runs", "text"]
    errors: Literal["preserve", "null"]
    blanks: Literal["preserve", "null"]
    visible_only: bool
    display_format: Literal["excel", "numeric"]
    formulas: Literal["formula", "cached"]
    range: str
    empty_rows: bool
    precision: Literal["millisecond", "microsecond", "jsMillisecond", "sheetjsMillisecond"]
    date_epoch: Literal["excel", "linear1900"]
    iso_time_anchor: Literal["workbook", "1899-12-31"]
    durations: Literal["serial", "nativeDate"]
    width: Literal["ragged", "declared"]
    date_fields: Literal["utc", "local"]


class XlsxRecordOptions(TypedDict, total=False):
    header_row: int
    headers: Sequence[str]
    aliases: Mapping[str, str]
    missing: Literal["omit", "null"]
    blanks: Literal["omit", "null"]
    duplicate_headers: str
    row_numbers: bool
    projection: XlsxProjection
    range: str
    visible_only: bool
    header_mode: Literal["disambiguate", "sheetjs", "letters"]
    value_policy: Literal["native", "sheetjs"]
    fallback: XlsxScalar


class XlsxTab(TypedDict):
    id: int
    name: str
    kind: str
    visibility: Literal["visible", "hidden", "veryHidden"]


class XlsxScanOptions(TypedDict, total=False):
    spool: Literal["auto", "disk", "memory"]
    sheet: str | int
    exact_name: bool
    range: str
    formulas: Literal["formula", "cached"]
    empty_rows: bool
    projection: XlsxProjection
    metadata: bool
    limits: XlsxLimits
    active: bool


class XlsxReadOptions(TypedDict, total=False):
    limits: XlsxLimits
    opaque: Sequence[str]
    spool: str


@dataclass
class XlsxRowEvent:
    sheet: str
    row: XlsxInputRow


@dataclass
class XlsxDeclareSheet:
    declare: XlsxStreamSheet | XlsxStreamChartSheet


@dataclass
class XlsxChainEntry:
    sheet_id: int
    address: str
    new_level: bool | None = None
    child_chain: bool | None = None
    new_thread: bool | None = None
    array: bool | None = None


@dataclass
class XlsxSharedStringEntry:
    index: int
    text: str
    runs: Sequence[XlsxRun] | None = None


@dataclass
class XlsxInfo:
    tabs: Sequence[XlsxTab]
    active_tab: str
    date_system: Literal["1900", "1904"]
    properties: XlsxCoreProperties
    extended_properties: XlsxExtendedProperties
    custom_properties: Mapping[
        str, str | int | float | bool | datetime | XlsxPropertyNumber | XlsxLinkedProperty
    ]


class XlsxScalarOptions(TypedDict, total=False):
    leap_day_1900: Literal["convert", "number", "temporalNumber"]
    numbers: Literal["native"]
    dates: Literal["native"]
    rich_text: Literal["text"]
    errors: Literal["null"]
    formulas: Literal["cached"]
    durations: Literal["nativeDate"]
    range: str
    date_format: str
    text: Literal["preserve", "trim"]
    blanks: Literal["preserve", "null"]
    visible_only: bool
    precision: Literal["millisecond", "microsecond", "jsMillisecond", "sheetjsMillisecond"]
    date_epoch: Literal["excel", "linear1900"]
    iso_time_anchor: Literal["workbook", "1899-12-31"]
    width: Literal["ragged", "declared"]
    date_fields: Literal["utc", "local"]
