from __future__ import annotations
import os
from typing import BinaryIO, final

@final
class DetectedFormat:
    """A format identified by `detect`."""

    @property
    def format(self) -> str:
        """The stable lowercase identifier of the format, for example `"docx"`."""

    @property
    def mime_type(self) -> str:
        """The most common MIME type of the format."""

def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None:
    """Identifies the office document format of `data` from its leading bytes.

    Returns `None` when the format is not recognized.
    """

def detect_prefix_len(data: bytes | bytearray | memoryview) -> int:
    """The number of leading bytes that `detect` needs to give its final result
    for this input. The value can grow when more bytes are available. The
    maximum value is 16 MiB.
    """

def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None:
    """Identifies the office document format of the file at `path`. Reads the prefix and may
    check the ZIP central directory.

    Returns `None` when the format is not recognized.
    """

def detect_stream(f: BinaryIO) -> DetectedFormat | None:
    """Identifies the office document format of the seekable binary file object `f`. Reads
    the bytes that `detect_prefix_len` asks for from the position of `f`, and
    then seeks back to that position.

    Returns `None` when the format is not recognized.
    """

def supported_formats() -> list[str]:
    """Returns the identifiers of every format that `detect` can return."""

from dataclasses import dataclass
from datetime import date, datetime, time, timedelta
from os import PathLike
from typing import Hashable, Any, Callable, Generic, TypeVar, TYPE_CHECKING, BinaryIO, Iterable, Iterator, Literal, Mapping, Sequence, TypedDict, Union

if TYPE_CHECKING:
    from pandas import DataFrame
    from pandas.io.formats.style import Styler
from decimal import Decimal
from fractions import Fraction
_T = TypeVar("_T")
class XlsxCursor(Iterator[_T], Generic[_T]):
    def close(self) -> None: ...
    def __enter__(self) -> XlsxCursor[_T]: ...
    def __exit__(self, *exc: object) -> None: ...
XlsxSource = Union[bytes, str, PathLike[str], BinaryIO]
@dataclass
class XlsxTemporal:
    serial: float
    kind: Literal["date","datetime","time","duration"]
@dataclass
class XlsxError:
    error: str
XlsxScalar = Union[None, str, bool, float, int, date, datetime, time, timedelta, XlsxTemporal, XlsxError,"XlsxNumberToken"]
@dataclass
class XlsxFormula:
    formula: str
    cached: XlsxScalar = None
    range: str | None = None
    kind: Literal["normal","array","dynamic"] = "normal"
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
    scheme: Literal['major','minor','none']
    family: int
    charset: int
    outline: bool
    shadow: bool
class XlsxBorder(TypedDict):
    style: str
class XlsxColoredBorder(XlsxBorder, total=False):
    color: str
class XlsxStyle(TypedDict, total=False):
    number_format: str
    font: XlsxFont
    fill: str
    borders: Mapping[str,XlsxColoredBorder]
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
@dataclass
class XlsxSeries:
    values: str
    name: str | None = None
    categories: str | None = None
    x_values: str | None = None
    bubble_sizes: str | None = None
    axis: Literal["primary","secondary"] = "primary"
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
    display_blanks: Literal['gap','zero','span'] | None = None
    show_hidden_data: bool | None = None
    data_table: XlsxChartDataTable | None = None
    wireframe: bool | None = None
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
@dataclass
class XlsxRule:
    kind: Literal["validation","conditionalFormat"]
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
XlsxObject = Union[XlsxTable,XlsxChart,XlsxImage,XlsxRule,"XlsxTextBox","XlsxSparkline"]
class XlsxLayout(TypedDict, total=False):
    default_rows_hidden: bool
    draft_quality: bool
    horizontal_dpi: int
    vertical_dpi: int
    print_errors: Literal["displayed", "blank", "dash", "NA"]
    print_areas: Sequence[str]
    print_area_encoding: Literal["union","exceljs"]
    freeze_rows: int
    freeze_columns: int
    auto_filter: str | None
    orientation: Literal["portrait","landscape"]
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
    page_order: Literal['downThenOver','overThenDown']
    first_page_number: int
    print_headings: bool
    black_and_white: bool
    cell_comments: Literal['none','atEnd','asDisplayed']
    headers_images: Sequence[XlsxHeaderImage]
    row_break_spans: Sequence[XlsxPageBreak]
    column_break_spans: Sequence[XlsxPageBreak]
@dataclass
class XlsxRow:
    index: int
    values: list[XlsxValue]
    date_system: Literal["1900","1904"] = "1900"
    cells: Sequence[XlsxStoredCell] | None = None
    layout: XlsxScannedRowLayout | None = None
@dataclass
class XlsxNote:
    author: str
    text: str
    runs: Sequence[XlsxRun] | None = None
    visible: bool | None = None
    box: XlsxNoteBox | None = None
    entries: Sequence[XlsxNoteEntry] | None = None
@dataclass
class XlsxLink:
    target: str | None = None
    tooltip: str | None = None
    location: str | None = None
class XlsxWorkbook:
    @property
    def indexed_colors(self) -> Sequence[str]: ...
    @property
    def custom_number_formats(self) -> Mapping[int, str]: ...
    def __init__(self) -> None: ...
    @property
    def sheets(self) -> Sequence[XlsxSheet]: ...
    date_system: Literal["1900","1904"]
    def sheet(self, key: str | int, *, exact_name: bool = False) -> XlsxSheet: ...
    def add_sheet(self, name: str, *, collision: Literal["error","number","appendNumber"] = "error") -> XlsxSheet: ...
    def remove_sheet(self, name: str) -> None: ...
    def move_sheet(self, name: str, index: int) -> None: ...
    @property
    def names(self) -> Mapping[str,str]: ...
    def define_name(self, name: str, formula: str | None) -> None: ...
    def xml(self,part:str|None=None) -> XlsxXml: ...
    calculation_chain: Sequence[XlsxChainEntry]
    tabs: Sequence[XlsxTab]
    active_tab: str
    view: XlsxBookView
    properties: XlsxCoreProperties
    extended_properties: XlsxExtendedProperties
    protection: XlsxWorkbookProtection | None
    selected_tabs: Sequence[str]
    def apply_theme(self,preset:Literal["office2023"]) -> None: ...
    custom_properties: Mapping[str,str|int|float|bool|datetime|XlsxPropertyNumber|XlsxLinkedProperty]
    privacy: bool
    calculation: XlsxCalculation
    theme: bytes | None
    default_style: XlsxStyle
    named_styles: Mapping[str,XlsxStyle]
    def sheet_by_id(self, id:int) -> XlsxSheet: ...
    def copy_sheet(self, source:XlsxSheet, new_name:str) -> XlsxSheet: ...
    def add_chart_sheet(self, name:str, chart:XlsxChart) -> XlsxChartSheet: ...
    def chart_sheet(self, name:str) -> XlsxChartSheet: ...
    defined_names: Sequence[XlsxDefinedName]
    def put_name(self, definition:XlsxDefinedName) -> None: ...
    def delete_name(self, name:str, sheet:str|None=None) -> None: ...
    def names_at(self, sheet:str, address:XlsxAddress) -> Sequence[XlsxDefinedName]: ...
class XlsxSheet:
    """A live worksheet with A1 addressing."""
    name: str
    visibility: Literal["visible","hidden","veryHidden"]
    @property
    def used_range(self) -> str | None: ...
    def get(self, address: XlsxAddress, *, projection: XlsxProjection | None = None) -> XlsxValue: ...
    def set(self, address: XlsxAddress, value: XlsxValue) -> None: ...
    def rows(self, *, range: str | None = None, formulas: Literal["formula","cached"] = "formula", empty_rows: bool = False, projection: XlsxProjection | None = None) -> XlsxCursor[XlsxRow]: ...
    def write_rows(self, start: XlsxAddress, rows: Iterable[XlsxInputRow], *, coercion: XlsxCoercion | None = None) -> None: ...
    def get_style(self, address: str) -> XlsxStyle: ...
    def set_style(self, range: str, patch: XlsxStyle) -> None: ...
    @property
    def merges(self) -> Sequence[str]: ...
    def merge(self, range: str, *, covered: str = "reject") -> None: ...
    def unmerge(self, range: str) -> None: ...
    def axis(self, axis: Literal["row","column"], index: int) -> XlsxAxisLayout: ...
    def set_axis(self, axis: Literal["row","column"], first: int, last: int, patch: XlsxAxisLayout | XlsxScannedRowLayout) -> None: ...
    @property
    def layout(self) -> XlsxLayout: ...
    def set_layout(self, patch: XlsxLayout) -> None: ...
    def get_link(self, address: str) -> XlsxLink | None: ...
    def set_link(self, address: str, link: XlsxLink | None) -> None: ...
    def get_note(self, address: str) -> XlsxNote | None: ...
    def set_note(self, address: str, note: XlsxNote | None) -> None: ...
    @property
    def objects(self) -> Sequence[XlsxObject]: ...
    def put_object(self, object: XlsxObject) -> None: ...
    def remove_object(self, kind: str, name: str) -> None: ...
    id: int
    def xml(self,kind:str|None=None,key:str|None=None) -> XlsxXml: ...
    declared_range: str | None
    def master(self,address:XlsxAddress) -> str: ...
    def stored_cell(self,address:XlsxAddress) -> XlsxStoredCell|None: ...
    def formula_references(self, address: XlsxAddress) -> Sequence[str]: ...
    def cells(self,range:str|None=None) -> XlsxCursor[XlsxStoredCell]: ...
    def set_stored_cell(self,address:XlsxAddress,cell:XlsxCellWrite|None) -> None: ...
    def set_formula_group(self,group:XlsxFormulaGroup) -> None: ...
    def scalar_matrix(self,options:XlsxScalarOptions|None=None) -> list[list[str|int|float|bool|date|datetime|None]]: ...
    def sparse_rows(self,options:XlsxProjection|None=None) -> XlsxCursor[XlsxSparseRow]: ...
    def formula_list(self,range:str|None=None,*,constants:bool=True,temporals:Literal["serial","display"]="serial") -> list[str]: ...
    def splice_cells(self,start:XlsxAddress,delete_count:int,values:Sequence[XlsxInputCell],*,references:Literal["update","literal"]="update") -> None: ...
    def matrix(self,options:XlsxProjection|None=None) -> list[list[XlsxValue]]: ...
    def records(self,options:XlsxRecordOptions|None=None) -> XlsxCursor[XlsxRecord]: ...
    def write_records(self, records:Iterable[Any], *, start:XlsxAddress|None=None, columns:Sequence[XlsxColumn]|None=None, keys:Sequence[str]|None=None, header:bool=True, coercion:XlsxCoercion|None=None) -> list[str]: ...
    def append_rows(self,rows:Iterable[XlsxInputRow],*,coercion:XlsxCoercion|None=None) -> None: ...
    def splice(self,axis:Literal["row","column"],first:int,delete_count:int,insert_count:int,*,inherit:Literal["before","after","none"]="none",references:Literal["update","literal"]="update") -> None: ...
    def move_range(self,source:str,target:XlsxAddress,*,formulas:Literal["literal","translate"]="literal",external_references:Literal["literal","update"]="literal") -> None: ...
    def copy_range(self,source:str,target:XlsxAddress,*,formulas:Literal["translate","literal"]="translate") -> None: ...
    def replace_rows(self,rows:Iterable[XlsxInputRow]) -> None: ...
    def edit_table(self,name:str,axis:str,edit:XlsxTableEdit) -> None: ...
    def set_style_name(self,range:str,name:str) -> None: ...
    def autofit(self,first:int,last:int,max_pixels:int|None=None) -> None: ...
    def put_image(self,image:XlsxImage,*,source:XlsxSource|None=None) -> None: ...
    def to_frame(self, *, header:int|Sequence[int]|None=0, names:Sequence[Hashable]|None=None, index_col:int|str|Sequence[int]|None=None, usecols:str|Sequence[int]|Sequence[str]|Callable[[Hashable],bool]|None=None, skiprows:int|Sequence[int]|Callable[[int],bool]|None=None, nrows:int|None=None, skipfooter:int=0, na_values:Any=None, keep_default_na:bool=True, na_filter:bool=True, true_values:Iterable[Hashable]|None=None, false_values:Iterable[Hashable]|None=None, dtype:Any=None, dtype_backend:Literal["numpy_nullable","pyarrow"]|None=None, converters:Mapping[Any,Callable[[Any],Any]]|None=None, decimal:str=".", thousands:str|None=None, parse_dates:bool|Sequence[Any]=False, date_format:str|Mapping[Hashable,str]|None=None, comment:str|None=None, formulas:Literal["cached","text"]="cached") -> DataFrame: ...
    def write_frame(self, frame:DataFrame|Styler, *, columns:Sequence[Hashable]|None=None, header:bool|Sequence[Hashable]=True, index:bool=True, index_label:Hashable|Sequence[Hashable]|None=None, startrow:int=0, startcol:int=0, na_rep:str="", inf_rep:str="inf", float_format:str|None=None, merge_cells:bool|Literal["columns"]=True, freeze_panes:tuple[int,int]|None=None, autofilter:bool=False, date_format:str|None=None, datetime_format:str|None=None, error_strings:Literal["text","error"]="text", coercion:XlsxCoercion|None=None) -> None: ...
@dataclass
class XlsxLimits:
    max_input_bytes: int = 512 << 20
    max_expanded_bytes: int = 4 << 30
    max_cells: int = 10_000_000
@dataclass
class XlsxStreamChartSheet:
    name: str
    chart: XlsxChart
    visibility: Literal["visible","hidden","veryHidden"] = "visible"
@dataclass
class XlsxDataSheet:
    name: str
    rows: Iterable[XlsxInputRow]
    settings: XlsxStreamSheet | None = None
def read_xlsx(source: XlsxSource, *, limits: XlsxLimits | None = None, opaque: Sequence[str] = (), spool: str = "auto") -> XlsxWorkbook:
    """Read an editable workbook."""
def write_xlsx(book: XlsxWorkbook, *, options: XlsxWriteOptions | None = None) -> bytes:
    """Return an owned XLSX package."""
def write_xlsx_file(path: str | PathLike[str], book: XlsxWorkbook, *, options: XlsxWriteOptions | None = None) -> None:
    """Publish a complete XLSX at path."""
def write_xlsx_stream(book: XlsxWorkbook, *, options: XlsxWriteOptions | None = None) -> XlsxCursor[bytes]:
    """Yield ZIP chunks for a workbook snapshot."""
def scan_xlsx_rows(source: XlsxSource, *, sheet: str | int = 0, range: str | None = None, formulas: Literal["formula","cached"] = "formula", empty_rows: bool = False, limits: XlsxLimits | None = None, projection: XlsxProjection | None = None, exact_name: bool = False, metadata: bool = False, active: bool = False) -> XlsxCursor[XlsxRow]:
    """Read one worksheet incrementally."""
def stream_xlsx_rows(sheets: Iterable[XlsxDataSheet | XlsxStreamChartSheet], *, options: XlsxWriteOptions | None = None) -> XlsxCursor[bytes]:
    """Write ordered sheets incrementally."""
class XlsxMarker(TypedDict, total=False):
    cell: str
    x: float
    y: float
    fraction_x: float
    fraction_y: float
    fraction_metric: Literal["cell","exceljs"]
class XlsxAnchor(TypedDict, total=False):
    from_: XlsxMarker
    to: XlsxMarker
    x: float
    y: float
    width: float
    height: float
    positioning: str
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
class XlsxStop(TypedDict):
    position: float
    color: str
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
    direction: Literal['context','leftToRight','rightToLeft']
    bar_border: bool
    border_color: str
    axis_position: Literal['automatic','middle','none']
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
    date_groups: Sequence[XlsxDateGroup]
class XlsxSortKey(TypedDict, total=False):
    column: int
    descending: bool
class _XlsxFilterRequired(TypedDict):
    range: str
class XlsxFilter(_XlsxFilterRequired, total=False):
    columns: Sequence[XlsxFilterColumn]
    sort: Sequence[XlsxSortKey]
class XlsxProtection(TypedDict, total=False):
    password: str
    allowed: Sequence[str]
    editable_ranges: Sequence[XlsxEditableRange]
    spin_count: int
class _XlsxEditableRangeRequired(TypedDict):
    name: str
    range: str
class XlsxEditableRange(_XlsxEditableRangeRequired, total=False):
    password: str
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
    mode: Literal['normal','pageBreakPreview','pageLayout']
    show_headings: bool
    show_ruler: bool
    show_zeros: bool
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
class XlsxChartAxis(TypedDict, total=False):
    type: Literal["category","date","value","series"]
    base_time_unit: Literal["days","months","years"]
    major_time_unit: Literal["days","months","years"]
    minor_time_unit: Literal["days","months","years"]
    min: float
    max: float
    major_unit: float
    minor_unit: float
    log_base: float
    reverse: bool
    title: str
    number_format: str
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
class XlsxWriteOptions(TypedDict, total=False):
    spool_directory: str | PathLike[str]
    sheet_ranges: Mapping[str,str]
    external_links: Literal["preserve","remove"]
    formulas: Literal["preserve","cachedValues"]
    active_tab: str
    selected_tabs: Sequence[str]
    defined_names: Sequence[XlsxDefinedName]
    custom_properties: Mapping[str,str|int|float|bool|datetime|XlsxPropertyNumber|XlsxLinkedProperty]
    calculation: XlsxCalculation
    view: XlsxBookView
    protection: XlsxWorkbookProtection | None
    extended_properties: XlsxExtendedProperties
    privacy: bool
    theme: bytes
    default_style: XlsxStyle
    named_styles: Mapping[str,XlsxStyle]
    strings: Literal['inline','shared']
    compression: int
    date_storage: Literal['serial','iso']
    zip64: Literal['auto','always','never']
    spool: Literal['auto','memory','disk']
    date_system: Literal["1900","1904"]
    coercion: XlsxCoercion
    properties: XlsxCoreProperties
class XlsxProjection(TypedDict, total=False):
    leap_day_1900: Literal["convert", "number", "temporalNumber"]
    invalid_dates: Literal["raise","error","serial"]
    dates: Literal['serial','native','number']
    date_format: str
    numbers: Literal['native','text','token']
    text: Literal['preserve','trim']
    rich_text: Literal['runs','text']
    errors: Literal['preserve','null']
    blanks: Literal['preserve','null']
    visible_only: bool
    display_format: Literal['excel','numeric']
    formulas: Literal["formula","cached"]
    range: str
    empty_rows: bool
    precision: Literal['millisecond','microsecond','jsMillisecond','sheetjsMillisecond']
    date_epoch: Literal['excel','linear1900']
    iso_time_anchor: Literal['workbook','1899-12-31']
    durations: Literal['serial','nativeDate']
    width: Literal["ragged","declared"]
    date_fields: Literal["utc","local"]
class XlsxRecordOptions(TypedDict, total=False):
    header_row: int
    headers: Sequence[str]
    aliases: Mapping[str,str]
    missing: Literal["omit","null"]
    blanks: Literal["omit","null"]
    duplicate_headers: str
    row_numbers: bool
    projection: XlsxProjection
    range: str
    visible_only: bool
    header_mode: Literal['disambiguate','sheetjs','letters']
    value_policy: Literal["native","sheetjs"]
    fallback: XlsxScalar
class XlsxCoercion(TypedDict, total=False):
    legacy_array_formulas: bool
    future_functions: Literal["preserve","expand"]
    empty_string: str
    strings_to_numbers: bool
    strings_to_formulas: bool
    strings_to_urls: bool
    non_finite: Literal["reject","error","nativeError"]
    large_integers: str
    timezone: str
    long_text: Literal["reject","truncate","truncateUtf16"]
    dynamic_functions: Literal["preserve","detect"]
    date_format: str
    one_based_rows: bool
    nulls: Literal['skip','clear','error','stub']
    xml_characters: Literal['preserve','strip','stripDiscouraged']
    formula_cache: XlsxScalar
    hyperlink_style: bool
    append_after: Literal['value','stored','declared']
    date_fields: Literal["utc","local"]
class _XlsxDefinedNameRequired(TypedDict):
    name: str
    formula: str
class XlsxDefinedName(_XlsxDefinedNameRequired, total=False):
    hidden: bool
    comment: str
    sheet: str
class XlsxIgnoredError(TypedDict):
    range: str
    types: Sequence[str]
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
class XlsxCellWrite(TypedDict, total=False):
    value: XlsxValue | Decimal | Fraction
    style: XlsxStyle
    style_name: str
    link: XlsxLink
    note: XlsxNote
    skip: bool
    row_span: int
    column_span: int
    span_borders: Literal["anchor","copy"]
    height: float
class _XlsxRowWriteRequired(TypedDict):
    values: Sequence[XlsxInputCell]
class XlsxRowWrite(_XlsxRowWriteRequired, total=False):
    index: int
    layout: XlsxAxisLayout | XlsxScannedRowLayout
class XlsxNoteBox(TypedDict, total=False):
    anchor: XlsxAnchor
    width: float
    height: float
    margins: XlsxMargins
    locked: bool
    lock_text: bool
    positioning: str
class XlsxTab(TypedDict):
    id: int
    name: str
    kind: str
    visibility: Literal["visible","hidden","veryHidden"]
class XlsxPoint(TypedDict, total=False):
    row: int
    column: int
class _XlsxStreamSheetRequired(TypedDict):
    name: str
class XlsxStreamSheet(_XlsxStreamSheetRequired, total=False):
    formula_groups: Sequence[XlsxFormulaGroup]
    layout: XlsxLayout
    merges: Sequence[str]
    columns: Sequence[XlsxColumnSpan]
    styles: Mapping[str,XlsxStyle]
    rules: Sequence[XlsxRule]
    finish: Callable[[int],Sequence[XlsxRule] | XlsxSheetEnd]
    visibility: Literal["visible","hidden","veryHidden"]
    objects: Sequence[XlsxObject]
class XlsxColumnSpan(TypedDict):
    first: int
    last: int
    layout: XlsxAxisLayout | XlsxScannedRowLayout
class XlsxScanOptions(TypedDict, total=False):
    sheet: str | int
    exact_name: bool
    range: str
    formulas: Literal["formula","cached"]
    empty_rows: bool
    projection: XlsxProjection
    metadata: bool
    limits: XlsxLimits
    active: bool
class XlsxTableEdit(TypedDict, total=False):
    index: int
    delete_count: int
    rows: Sequence[XlsxInputRow]
    columns: Sequence[XlsxTableColumn]
    append: bool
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
class _XlsxChartCacheRequired(TypedDict):
    name: str
class XlsxChartCache(_XlsxChartCacheRequired, total=False):
    categories: Sequence[XlsxScalar]
    values: Sequence[XlsxScalar]
    x_values: Sequence[XlsxScalar]
class XlsxReadOptions(TypedDict, total=False):
    limits: XlsxLimits
    opaque: Sequence[str]
    spool: str
XlsxAddress = Union[str,tuple[int,int]]
XlsxInputCell = Union[XlsxValue,XlsxCellWrite,Decimal,Fraction]
XlsxInputRow = Union[Sequence[XlsxInputCell],XlsxRowWrite]
class XlsxColumn(TypedDict, total=False):
    key: str
    header: str | XlsxCellWrite
    width: float
    cell: Callable[[Any,int],XlsxInputCell]
@dataclass
class XlsxRecord:
    index: int
    values: dict[str,XlsxValue]
class XlsxChartSheet:
    id: int
    name: str
    chart: XlsxChart
    cache: Sequence[XlsxChartCache]
class XlsxScannedSheet:
    def merge_ranges(self) -> XlsxCursor[str]: ...
    tab: XlsxTab
    date_system: Literal["1900","1904"]
    rows: XlsxCursor[XlsxRow]
    def records(self, options: XlsxRecordOptions | None = None) -> XlsxCursor[XlsxRecord]: ...
    declared_range: str | None
    def to_frame(self, *, header:int|Sequence[int]|None=0, names:Sequence[Hashable]|None=None, index_col:int|str|Sequence[int]|None=None, usecols:str|Sequence[int]|Sequence[str]|Callable[[Hashable],bool]|None=None, skiprows:int|Sequence[int]|Callable[[int],bool]|None=None, nrows:int|None=None, skipfooter:int=0, na_values:Any=None, keep_default_na:bool=True, na_filter:bool=True, true_values:Iterable[Hashable]|None=None, false_values:Iterable[Hashable]|None=None, dtype:Any=None, dtype_backend:Literal["numpy_nullable","pyarrow"]|None=None, converters:Mapping[Any,Callable[[Any],Any]]|None=None, decimal:str=".", thousands:str|None=None, parse_dates:bool|Sequence[Any]=False, date_format:str|Mapping[Hashable,str]|None=None, comment:str|None=None, formulas:Literal["cached","text"]="cached") -> DataFrame: ...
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
def inspect_xlsx(source: XlsxSource, *, limits: XlsxLimits | None = None) -> XlsxInfo:
    """Read tab descriptors without parsing worksheet data."""
@dataclass
class XlsxSharedStringEntry:
    index: int
    text: str
    runs: Sequence[XlsxRun] | None = None
def scan_xlsx_shared_strings(source: XlsxSource, *, limits: XlsxLimits | None = None) -> XlsxCursor[XlsxSharedStringEntry]:
    """Yield original shared-string entries in file order."""
def scan_xlsx_sheets(source: XlsxSource, *, options: XlsxScanOptions | None = None) -> XlsxCursor[XlsxScannedSheet]:
    """Consume sheet cursors in workbook order."""
def stream_xlsx_events(sheets: Sequence[XlsxStreamSheet | XlsxStreamChartSheet], rows: Iterable[XlsxRowEvent | XlsxDeclareSheet], *, options: XlsxWriteOptions | None = None) -> XlsxCursor[bytes]:
    """Write interleaved per-sheet row events to one workbook."""
class XlsxDataError(ValueError):
    code: str
    reason: str | None
    sheet: str | None
    address: str | None
class XlsxLookupError(KeyError):
    reason: str | None
    code: str
    requested: str | int
    available: Sequence[str]


class XlsxPageBreak(TypedDict, total=False):
    after: int
    first: int
    last: int
class _XlsxDateGroupRequired(TypedDict):
    unit: Literal["year","month","day","hour","minute","second"]
    year: int
class XlsxDateGroup(_XlsxDateGroupRequired, total=False):
    month: int
    day: int
    hour: int
    minute: int
    second: int
class _XlsxHeaderImageRequired(TypedDict):
    section: Literal["left","center","right"]
    page: Literal["oddHeader","evenHeader","firstHeader","oddFooter","evenFooter","firstFooter"]
    data: bytes
    media_type: str
class XlsxHeaderImage(_XlsxHeaderImageRequired, total=False):
    width: float
    height: float
class XlsxChartMarker(TypedDict, total=False):
    symbol: str
    size: int
    fill: str
    border: str
class XlsxErrorBars(TypedDict, total=False):
    axis: Literal["x","y"]
    type: Literal["standardError","standardDeviation","percentage","fixed","custom"]
    direction: Literal["both","plus","minus"]
    value: float
    plus: str
    minus: str
class XlsxNoteEntry(TypedDict, total=False):
    author: str
    text: str
    runs: Sequence[XlsxRun]
@dataclass
class XlsxNumberToken:
    number_text: str
@dataclass
class XlsxLinkedProperty:
    link_target: str
    cached: str | int | float | bool | datetime | XlsxPropertyNumber | None = None
@dataclass
class XlsxPropertyNumber:
    type: Literal["i4","r8"]
    value: int | float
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
class XlsxInfo:
    tabs: Sequence[XlsxTab]
    active_tab: str
    date_system: Literal["1900","1904"]
    properties: XlsxCoreProperties
    extended_properties: XlsxExtendedProperties
    custom_properties: Mapping[str,str|int|float|bool|datetime|XlsxPropertyNumber|XlsxLinkedProperty]

class XlsxXml:
    """Edit an OOXML element with qualified relative paths."""
    def read(self,path:str) -> str|None: ...
    def nodes(self,path:str) -> Sequence[str]: ...
    def set(self,path:str,value:str|None) -> None: ...
    def append(self,parent:str,xml:str) -> None: ...
    def replace(self,path:str,xml:str|None) -> None: ...
    def related(self,id:str) -> XlsxXml: ...
    def attach(self,type:str,media_type:str,data:bytes) -> str: ...

class XlsxChartDataTable(TypedDict, total=False):
    horizontal: bool
    vertical: bool
    outline: bool
    legend_keys: bool
@dataclass
class XlsxSparseRow:
    index: int
    values: Mapping[int,XlsxValue]

class XlsxSheetEnd(TypedDict, total=False):
    columns: Sequence[XlsxColumnSpan]
    formula_groups: Sequence[XlsxFormulaGroup]
    layout: XlsxLayout
    defined_names: Sequence[XlsxDefinedName]
    auto_filter: str
    rules: Sequence[XlsxRule]
    objects: Sequence[XlsxObject]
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
    text: Literal["preserve","trim"]
    blanks: Literal["preserve","null"]
    visible_only: bool
    precision: Literal["millisecond","microsecond","jsMillisecond","sheetjsMillisecond"]
    date_epoch: Literal["excel","linear1900"]
    iso_time_anchor: Literal["workbook","1899-12-31"]
    width: Literal["ragged","declared"]
    date_fields: Literal["utc","local"]

