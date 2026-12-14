"""Charts, tables, filters, images, rules, text boxes, and sparklines XLSX types."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Literal, Sequence, TypedDict, Union

from ._types_core import (
    XlsxAnchor,
    XlsxLink,
    XlsxRun,
    XlsxScalar,
    XlsxSource,
    XlsxStyle,
)
from ._types_layout import XlsxInputRow


class _XlsxPointLabelRequired(TypedDict):
    cell: str


class XlsxPointLabel(_XlsxPointLabelRequired, total=False):
    cached: str
    position: str


class _XlsxSeriesPointRequired(TypedDict):
    index: int


class XlsxSeriesPoint(_XlsxSeriesPointRequired, total=False):
    label: XlsxPointLabel
    fill: str
    border: str


class XlsxChartMarker(TypedDict, total=False):
    symbol: str
    size: int
    fill: str
    border: str


class XlsxErrorBars(TypedDict, total=False):
    axis: Literal["x", "y"]
    type: Literal["standardError", "standardDeviation", "percentage", "fixed", "custom"]
    direction: Literal["both", "plus", "minus"]
    value: float
    plus: str
    minus: str


class XlsxTrendline(TypedDict, total=False):
    type: str
    order: int
    period: int


class XlsxLabel(TypedDict, total=False):
    value: bool
    category: bool
    series: bool
    percentage: bool
    position: str
    number_format: str


class XlsxChartAxis(TypedDict, total=False):
    type: Literal["category", "date", "value", "series"]
    base_time_unit: Literal["days", "months", "years"]
    major_time_unit: Literal["days", "months", "years"]
    minor_time_unit: Literal["days", "months", "years"]
    min: float
    max: float
    major_unit: float
    minor_unit: float
    log_base: float
    reverse: bool
    title: str
    number_format: str


class XlsxChartDataTable(TypedDict, total=False):
    horizontal: bool
    vertical: bool
    outline: bool
    legend_keys: bool


@dataclass
class XlsxSeries:
    values: str
    name: str | None = None
    categories: str | None = None
    x_values: str | None = None
    bubble_sizes: str | None = None
    axis: Literal["primary", "secondary"] = "primary"
    type: str | None = None
    color: str | None = None
    name_ref: XlsxPointLabel | None = None
    labels: XlsxLabel | None = None
    trendline: XlsxTrendline | None = None
    marker: XlsxChartMarker | None = None
    error_bars: Sequence[XlsxErrorBars] | None = None
    points: Sequence[XlsxSeriesPoint] | None = None
    category_cache: Sequence[str | None] | Sequence[float | None] | None = None
    value_cache: Sequence[float | None] | None = None


@dataclass
class XlsxChart:
    name: str
    anchor: str | XlsxAnchor
    type: str
    series: Sequence[XlsxSeries]
    title: str | None = None
    legend: str | None = None
    x_title: str | None = None
    y_title: str | None = None
    grouping: str | None = None
    style_index: int | None = None
    title_ref: XlsxPointLabel | None = None
    x_title_ref: XlsxPointLabel | None = None
    y_title_ref: XlsxPointLabel | None = None
    x_axis: XlsxChartAxis | None = None
    y_axis: XlsxChartAxis | None = None
    secondary_x_axis: XlsxChartAxis | None = None
    secondary_y_axis: XlsxChartAxis | None = None
    hole_size: int | None = None
    display_blanks: Literal["gap", "zero", "span"] | None = None
    show_hidden_data: bool | None = None
    data_table: XlsxChartDataTable | None = None
    wireframe: bool | None = None


class _XlsxChartCacheRequired(TypedDict):
    name: str


class XlsxChartCache(_XlsxChartCacheRequired, total=False):
    categories: Sequence[XlsxScalar]
    values: Sequence[XlsxScalar]
    x_values: Sequence[XlsxScalar]


class _XlsxDateGroupRequired(TypedDict):
    unit: Literal["year", "month", "day", "hour", "minute", "second"]
    year: int


class XlsxDateGroup(_XlsxDateGroupRequired, total=False):
    month: int
    day: int
    hour: int
    minute: int
    second: int


class XlsxFilterColumn(TypedDict, total=False):
    column: int
    type: str
    values: Sequence[str]
    operator: str
    value: str | float
    second_operator: str
    second_value: str | float
    join: str
    blank: bool
    top: bool
    percent: bool
    icon_set: str
    icon_id: int
    date_groups: Sequence[XlsxDateGroup]


class XlsxSortKey(TypedDict, total=False):
    column: int
    descending: bool


class _XlsxFilterRequired(TypedDict):
    range: str


class XlsxFilter(_XlsxFilterRequired, total=False):
    columns: Sequence[XlsxFilterColumn]
    sort: Sequence[XlsxSortKey]


@dataclass
class XlsxTableColumn:
    name: str
    formula: str | None = None
    total_function: str | None = None
    total_label: str | None = None
    filter_button: bool | None = None
    total_formula: str | None = None
    total_cached: XlsxScalar | None = None
    body_style: XlsxStyle | None = None


@dataclass
class XlsxTable:
    name: str
    range: str
    columns: Sequence[XlsxTableColumn]
    style: str | None = None
    totals: bool = False
    header: bool = True
    filter: bool = True
    stripes: bool = True
    first_column: bool | None = None
    last_column: bool | None = None
    row_bands: bool | None = None
    column_bands: bool | None = None
    filter_settings: XlsxFilter | None = None


class XlsxTableEdit(TypedDict, total=False):
    index: int
    delete_count: int
    rows: Sequence[XlsxInputRow]
    columns: Sequence[XlsxTableColumn]
    append: bool


@dataclass
class XlsxImage:
    name: str
    anchor: str | XlsxAnchor
    data: XlsxSource
    media_type: str
    alt: str | None = None
    title: str | None = None
    link: XlsxLink | None = None
    placement: str | None = None
    decorative: bool | None = None
    fallback_png: XlsxSource | None = None


class _XlsxThresholdRequired(TypedDict):
    type: str


class XlsxThreshold(_XlsxThresholdRequired, total=False):
    value: str | float
    color: str


class XlsxCondition(TypedDict, total=False):
    thresholds: Sequence[XlsxThreshold]
    colors: Sequence[str]
    icon_set: str
    reverse: bool
    icons_only: bool
    show_value: bool
    bar_color: str
    negative_color: str
    axis_color: str
    gradient: bool
    min_length: float
    max_length: float
    rank: float
    percent: bool
    bottom: bool
    text: str
    time_period: str
    above_average: bool
    equal_average: bool
    std_dev: float
    direction: Literal["context", "leftToRight", "rightToLeft"]
    bar_border: bool
    border_color: str
    axis_position: Literal["automatic", "middle", "none"]


@dataclass
class XlsxRule:
    kind: Literal["validation", "conditionalFormat"]
    name: str
    range: str
    type: str
    operator: str | None = None
    formulas: Sequence[str] = ()
    style: XlsxStyle | None = None
    allow_blank: bool = False
    message: str | None = None
    prompt_title: str | None = None
    prompt: str | None = None
    error_title: str | None = None
    error_text: str | None = None
    show_prompt: bool | None = None
    show_error: bool | None = None
    show_dropdown: bool | None = None
    error_style: str | None = None
    priority: int | None = None
    stop_if_true: bool | None = None
    condition: XlsxCondition | None = None


class _XlsxTextBoxRequired(TypedDict):
    kind: Literal["textBox"]
    name: str
    anchor: str | XlsxAnchor
    text: str


class XlsxTextBox(_XlsxTextBoxRequired, total=False):
    text_ref: str
    link: XlsxLink
    runs: Sequence[XlsxRun]
    style: XlsxStyle


class _XlsxSparklineRequired(TypedDict):
    kind: Literal["sparkline"]
    name: str
    targets: Sequence[str]
    sources: Sequence[str]


class XlsxSparkline(_XlsxSparklineRequired, total=False):
    range: str
    type: str
    color: str
    highlight_negative: bool
    negative_color: str


XlsxObject = Union[XlsxTable, XlsxChart, XlsxImage, XlsxRule, XlsxTextBox, XlsxSparkline]
