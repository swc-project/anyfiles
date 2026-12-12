"""Streaming XLSX scanner and writer entry points."""

from __future__ import annotations

import json
from contextlib import ExitStack
from typing import Any, Callable, Generator, Iterable, Iterator, Literal, Mapping, Sequence

from . import _native
from ._pandas import scanned_sheet_to_frame
from ._types import (
    XlsxCursor,
    XlsxDataError,
    XlsxDataSheet,
    XlsxDeclareSheet,
    XlsxLimits,
    XlsxProjection,
    XlsxRecord,
    XlsxRecordOptions,
    XlsxRow,
    XlsxRowEvent,
    XlsxScanOptions,
    XlsxSharedStringEntry,
    XlsxSource,
    XlsxStreamChartSheet,
    XlsxStreamSheet,
    XlsxTab,
    XlsxWriteOptions,
)
from ._xlsx_codec import (
    _SCAN_BATCH_SIZE,
    _bytes_chunks,
    _decode_record,
    _decode_row,
    _decode_run,
    _dict_to_camel,
    _encode_input_row,
    _encode_limits,
    _encode_scalar,
    _workbook_source,
    _snake_to_camel_key,
)
from ._xlsx_objects import (
    _encode_chart,
    _encode_sheet_end,
    _encode_stream_sheet,
    _encode_write_options,
)


class XlsxScannedSheet:
    """Streaming view over one worksheet in `scan_xlsx_sheets`."""

    def __init__(
        self,
        scanner: Any,
        tab: XlsxTab,
        date_system: Literal["1900", "1904"],
        declared_range: str | None,
    ) -> None:
        self._scanner = scanner
        self._mode: str | None = None
        self.tab: XlsxTab = tab
        self.date_system: Literal["1900", "1904"] = date_system
        self.declared_range: str | None = declared_range
        self.rows: XlsxCursor[XlsxRow] = XlsxCursor(self._iter_rows())

    def _check(self, expected: str | None = None) -> None:
        if expected and self._mode != expected:
            raise XlsxDataError(f"Cannot resume {expected} after {self._mode}", code="ERR_XLSX_CURSOR")
        if self._scanner is None:
            raise XlsxDataError("The sheet cursor has expired", code="ERR_XLSX_CURSOR")

    def _start(self, mode: str) -> None:
        self._check()
        if self._mode and (mode != "merges" or self._mode == "merges"):
            raise XlsxDataError(f"Cannot read {mode} after {self._mode}", code="ERR_XLSX_CURSOR")
        self._mode = mode

    def _iter_rows(self) -> Iterator[XlsxRow]:
        self._start("rows")
        while True:
            self._check("rows")
            raw = self._scanner.next_row_batch(_SCAN_BATCH_SIZE)
            batch = json.loads(raw)
            if not batch:
                break
            for item in batch:
                self._check("rows")
                yield _decode_row(item)

    def records(self, options: XlsxRecordOptions | None = None) -> XlsxCursor[XlsxRecord]:
        opts_json: str | None = None
        if options is not None:
            d = _dict_to_camel(options, preserve_map_keys=frozenset({"aliases"}))
            if "fallback" in d and d["fallback"] is not None:
                d["fallback"] = _encode_scalar(options["fallback"])
            opts_json = json.dumps(d)
        self._start("records")

        def records() -> Iterator[XlsxRecord]:
            while True:
                self._check("records")
                batch = json.loads(self._scanner.collect_records(opts_json))
                if not batch:
                    break
                for item in batch:
                    self._check("records")
                    yield _decode_record(item)

        return XlsxCursor(records())

    def merge_ranges(self) -> XlsxCursor[str]:
        self._start("merges")
        merges = self._scanner.take_merge_ranges()

        def ranges() -> Iterator[str]:
            for item in merges:
                self._check()
                yield item

        return XlsxCursor(ranges())

    def to_frame(
        self,
        *,
        header: int | Sequence[int] | None = 0,
        names: Sequence[Any] | None = None,
        index_col: int | str | Sequence[int] | None = None,
        usecols: str | Sequence[int] | Sequence[str] | Callable[[Any], bool] | None = None,
        skiprows: int | Sequence[int] | Callable[[int], bool] | None = None,
        nrows: int | None = None,
        skipfooter: int = 0,
        na_values: Any = None,
        keep_default_na: bool = True,
        na_filter: bool = True,
        true_values: Iterable[Any] | None = None,
        false_values: Iterable[Any] | None = None,
        dtype: Any = None,
        dtype_backend: Literal["numpy_nullable", "pyarrow"] | None = None,
        converters: Mapping[Any, Callable[[Any], Any]] | None = None,
        decimal: str = ".",
        thousands: str | None = None,
        parse_dates: bool | Sequence[Any] = False,
        date_format: str | Mapping[Any, str] | None = None,
        comment: str | None = None,
        formulas: Literal["cached", "text"] = "cached",
    ) -> Any:
        return scanned_sheet_to_frame(
            self,
            header=header,
            names=names,
            index_col=index_col,
            usecols=usecols,
            skiprows=skiprows,
            nrows=nrows,
            skipfooter=skipfooter,
            na_values=na_values,
            keep_default_na=keep_default_na,
            na_filter=na_filter,
            true_values=true_values,
            false_values=false_values,
            dtype=dtype,
            dtype_backend=dtype_backend,
            converters=converters,
            decimal=decimal,
            thousands=thousands,
            parse_dates=parse_dates,
            date_format=date_format,
            comment=comment,
            formulas=formulas,
        )


def scan_xlsx_shared_strings(
    source: XlsxSource,
    *,
    spool: Literal["auto", "disk", "memory"] = "auto",
    limits: XlsxLimits | None = None,
) -> XlsxCursor[XlsxSharedStringEntry]:
    """Yield original shared-string entries in file order."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    opts_json = json.dumps({"limits": lim_dict}) if lim_dict is not None else None
    with ExitStack() as cleanup, _workbook_source(
        source, max_in, spool, cursor=cleanup
    ) as (kind, payload):
        scanner = (
            _native._xlsx_scan_sst_file(payload, opts_json)
            if kind == "path"
            else _native._xlsx_scan_sst_bytes(payload, opts_json)
        )
        cleanup.callback(scanner.close)
        close_scanner = cleanup.pop_all().close

    def _gen() -> Iterator[XlsxSharedStringEntry]:
        while True:
            raw = scanner.next_batch(_SCAN_BATCH_SIZE)
            batch = json.loads(raw)
            if not batch:
                break
            for item in batch:
                runs = [_decode_run(r) for r in item["runs"]] if "runs" in item else None
                yield XlsxSharedStringEntry(
                    index=item["index"],
                    text=item["text"],
                    runs=runs,
                )

    return XlsxCursor(_gen(), on_close=close_scanner)


def scan_xlsx_rows(
    source: XlsxSource,
    *,
    spool: Literal["auto", "disk", "memory"] = "auto",
    sheet: str | int = 0,
    range: str | None = None,
    formulas: Literal["formula", "cached"] | None = None,
    empty_rows: bool | None = None,
    limits: XlsxLimits | None = None,
    projection: XlsxProjection | None = None,
    exact_name: bool = False,
    metadata: bool = False,
    active: bool = False,
) -> XlsxCursor[XlsxRow]:
    """Read one worksheet incrementally."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    opts: dict[str, Any] = {
        "exactName": exact_name,
        "metadata": metadata,
        "active": active,
    }
    if formulas is not None:
        opts["formulas"] = formulas
    if empty_rows is not None:
        opts["emptyRows"] = empty_rows
    if not active:
        opts["sheet"] = sheet
    if range is not None:
        opts["range"] = range
    if lim_dict is not None:
        opts["limits"] = lim_dict
    if projection is not None:
        opts["projection"] = _dict_to_camel(projection)
    opts_json = json.dumps(opts)
    with ExitStack() as cleanup, _workbook_source(
        source, max_in, spool, cursor=cleanup
    ) as (kind, payload):
        scanner = (
            _native._xlsx_scan_rows_file(payload, opts_json)
            if kind == "path"
            else _native._xlsx_scan_rows_bytes(payload, opts_json)
        )
        cleanup.callback(scanner.close)
        close_scanner = cleanup.pop_all().close

    def _gen() -> Iterator[XlsxRow]:
        while True:
            raw = scanner.next_batch(_SCAN_BATCH_SIZE)
            batch = json.loads(raw)
            if not batch:
                break
            for item in batch:
                yield _decode_row(item)

    return XlsxCursor(_gen(), on_close=close_scanner)


def scan_xlsx_sheets(
    source: XlsxSource,
    *,
    options: XlsxScanOptions | None = None,
    sheet: str | int | None = None,
    exact_name: bool | None = None,
    active: bool | None = None,
    range: str | None = None,
    formulas: Literal["formula", "cached"] | None = None,
    empty_rows: bool | None = None,
    projection: XlsxProjection | None = None,
    metadata: bool | None = None,
    limits: XlsxLimits | None = None,
    spool: Literal["auto", "disk", "memory"] | None = None,
) -> XlsxCursor[XlsxScannedSheet]:
    """Scan worksheets in order. Set each option once, directly or in options."""
    direct = {
        "sheet": sheet, "exact_name": exact_name, "active": active, "range": range,
        "formulas": formulas, "empty_rows": empty_rows, "projection": projection,
        "metadata": metadata, "limits": limits, "spool": spool,
    }
    opts: dict[str, Any] = {}
    max_in: int | None = None
    for group in (options if options is not None else {}, direct):
        for key, value in group.items():
            if value is None:
                continue
            name = _snake_to_camel_key(key)
            if name in opts:
                raise TypeError(f"duplicate scan option: {key}")
            if name == "limits":
                encoded = _encode_limits(value)
                if encoded is not None:
                    opts[name] = encoded
                    max_in = encoded.get("maxInputBytes")
            else:
                opts[name] = _dict_to_camel(value)
    spool_mode = opts.pop("spool", "auto")
    opts_json = json.dumps(opts) if opts else None
    with ExitStack() as cleanup, _workbook_source(
        source, max_in, spool_mode, cursor=cleanup
    ) as (kind, payload):
        scanner = (
            _native._xlsx_scan_sheets_file(payload, opts_json)
            if kind == "path"
            else _native._xlsx_scan_sheets_bytes(payload, opts_json)
        )
        cleanup.callback(scanner.close)
        close_scanner = cleanup.pop_all().close

    def _gen() -> Generator[XlsxScannedSheet, None, None]:
        while True:
            meta_raw = scanner.next_sheet()
            if meta_raw is None:
                break
            meta = json.loads(meta_raw)
            sheet = XlsxScannedSheet(
                scanner,
                meta["tab"],
                meta["dateSystem"],
                meta.get("declaredRange"),
            )
            try:
                yield sheet
            finally:
                sheet._scanner = None

    sheets = _gen()

    def close() -> None:
        try:
            sheets.close()
        finally:
            close_scanner()

    return XlsxCursor(sheets, on_close=close)


def stream_xlsx_rows(
    sheets: Iterable[XlsxDataSheet | XlsxStreamChartSheet],
    *,
    options: XlsxWriteOptions | None = None,
) -> XlsxCursor[bytes]:
    """Write ordered sheets incrementally."""
    opts_json, round_ints, strip_tz = _encode_write_options(options)
    writer = _native._NativeXlsxStreamWriter(opts_json)

    for item in sheets:
        if isinstance(item, XlsxStreamChartSheet):
            writer.declare_chart_sheet(
                json.dumps(
                    {
                        "name": item.name,
                        "chart": _encode_chart(item.chart),
                        "visibility": item.visibility,
                    }
                )
            )
            continue
        if not isinstance(item, XlsxDataSheet):
            raise TypeError("sheets entries must be XlsxDataSheet or XlsxStreamChartSheet")
        settings_map: dict[str, Any] = dict(item.settings) if item.settings is not None else {}
        if settings_map.get("name", item.name) != item.name:
            raise ValueError("settings.name must match the sheet name")
        settings_map["name"] = item.name
        finish_cb = settings_map.get("finish")
        writer.declare_sheet(json.dumps(_encode_stream_sheet(settings_map)))
        batch: list[Any] = []
        for row in item.rows:
            batch.append(
                _encode_input_row(
                    row,
                    allow_coercing_types=True,
                    round_large_ints=round_ints,
                    strip_timezone=strip_tz,
                )
            )
            if len(batch) >= _SCAN_BATCH_SIZE:
                writer.push_rows(item.name, json.dumps(batch))
                batch.clear()
        if batch:
            writer.push_rows(item.name, json.dumps(batch))
        end_json: str | None = None
        if callable(finish_cb):
            last_row = writer.last_row_of(item.name)
            end_json = _encode_sheet_end(finish_cb(last_row))
        writer.finish_sheet(item.name, end_json)

    data = writer.finish_bytes()
    return XlsxCursor(_bytes_chunks(data))


def stream_xlsx_events(
    sheets: Sequence[XlsxStreamSheet | XlsxStreamChartSheet],
    rows: Iterable[XlsxRowEvent | XlsxDeclareSheet],
    *,
    options: XlsxWriteOptions | None = None,
) -> XlsxCursor[bytes]:
    """Write interleaved per-sheet row events to one workbook."""
    opts_json, round_ints, strip_tz = _encode_write_options(options)
    writer = _native._NativeXlsxStreamWriter(opts_json)
    finish_entries: list[tuple[str, Callable[[int], Any] | None]] = []

    def _declare(item: XlsxStreamSheet | XlsxStreamChartSheet) -> None:
        if isinstance(item, XlsxStreamChartSheet):
            writer.declare_chart_sheet(
                json.dumps(
                    {
                        "name": item.name,
                        "chart": _encode_chart(item.chart),
                        "visibility": item.visibility,
                    }
                )
            )
        elif isinstance(item, Mapping):
            writer.declare_sheet(json.dumps(_encode_stream_sheet(item)))
            finish_entries.append((item["name"], item.get("finish")))
        else:
            raise TypeError("sheet declaration must be XlsxStreamSheet or XlsxStreamChartSheet")

    for sh in sheets:
        _declare(sh)

    for ev in rows:
        if isinstance(ev, XlsxDeclareSheet):
            _declare(ev.declare)
        elif isinstance(ev, XlsxRowEvent):
            encoded = _encode_input_row(
                ev.row,
                allow_coercing_types=True,
                round_large_ints=round_ints,
                strip_timezone=strip_tz,
            )
            writer.push_rows(ev.sheet, json.dumps([encoded]))
        else:
            raise TypeError("event must be XlsxRowEvent or XlsxDeclareSheet")

    for name, cb in finish_entries:
        end_json = _encode_sheet_end(cb(writer.last_row_of(name))) if callable(cb) else None
        writer.finish_sheet(name, end_json)

    data = writer.finish_bytes()
    return XlsxCursor(_bytes_chunks(data))
