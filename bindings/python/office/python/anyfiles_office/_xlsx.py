"""Python implementation of the clean-room XLSX processing API."""

from __future__ import annotations

import base64
import json
import math
import os
import re
from datetime import date, datetime, time, timedelta
from decimal import Decimal
from fractions import Fraction
from os import PathLike
from typing import Any, Callable, Iterable, Iterator, Literal, Mapping, Sequence

from . import _native
from ._pandas import scanned_sheet_to_frame, sheet_to_frame, sheet_write_frame
from ._types import (
    XlsxAddress,
    XlsxAxisLayout,
    XlsxBookView,
    XlsxCalculation,
    XlsxCellWrite,
    XlsxChainEntry,
    XlsxChart,
    XlsxChartCache,
    XlsxCoercion,
    XlsxColumn,
    XlsxCoreProperties,
    XlsxCursor,
    XlsxDataError,
    XlsxDataSheet,
    XlsxDeclareSheet,
    XlsxDefinedName,
    XlsxError,
    XlsxExtendedProperties,
    XlsxFormula,
    XlsxFormulaGroup,
    XlsxImage,
    XlsxInfo,
    XlsxInputCell,
    XlsxInputRow,
    XlsxLayout,
    XlsxLimits,
    XlsxLink,
    XlsxLinkedProperty,
    XlsxLookupError,
    XlsxNote,
    XlsxNumberToken,
    XlsxObject,
    XlsxProjection,
    XlsxPropertyNumber,
    XlsxRecord,
    XlsxRecordOptions,
    XlsxRichText,
    XlsxRow,
    XlsxRowEvent,
    XlsxRule,
    XlsxRun,
    XlsxScalar,
    XlsxScalarOptions,
    XlsxScanOptions,
    XlsxSeries,
    XlsxSheetEnd,
    XlsxSharedStringEntry,
    XlsxSource,
    XlsxSparseRow,
    XlsxStoredCell,
    XlsxStreamChartSheet,
    XlsxStreamSheet,
    XlsxStyle,
    XlsxTab,
    XlsxTable,
    XlsxTableColumn,
    XlsxTableEdit,
    XlsxTemporal,
    XlsxValue,
    XlsxWorkbookProtection,
    XlsxWriteOptions,
)

_MAX_SAFE_INT = 1 << 53
_SCAN_BATCH_SIZE = 256
_STREAM_CHUNK_SIZE = 64 * 1024
_DEFAULT_MAX_INPUT_BYTES = 512 << 20
_CAMEL_RE = re.compile(r"([a-z0-9])([A-Z])")


def _col_to_letters(col: int) -> str:
    chars: list[str] = []
    n = col
    while n > 0:
        n, rem = divmod(n - 1, 26)
        chars.append(chr(65 + rem))
    return "".join(reversed(chars))


def _snake_to_camel_key(key: str) -> str:
    if key == "from_":
        return "from"
    if "_" not in key:
        return key
    parts = key.split("_")
    return parts[0] + "".join(p[:1].upper() + p[1:] for p in parts[1:] if p)


def _camel_to_snake_key(key: str) -> str:
    if key == "from":
        return "from_"
    return _CAMEL_RE.sub(r"\1_\2", key).lower()


def _dict_to_camel(obj: Any, *, preserve_map_keys: frozenset[str] = frozenset()) -> Any:
    if isinstance(obj, Mapping):
        out: dict[str, Any] = {}
        for k, v in obj.items():
            ck = _snake_to_camel_key(k) if isinstance(k, str) else k
            if ck in preserve_map_keys and isinstance(v, Mapping):
                out[ck] = {mk: _dict_to_camel(mv) for mk, mv in v.items()}
            else:
                out[ck] = _dict_to_camel(v, preserve_map_keys=preserve_map_keys)
        return out
    if isinstance(obj, (list, tuple)):
        return [_dict_to_camel(x, preserve_map_keys=preserve_map_keys) for x in obj]
    return obj


def _dict_to_snake(obj: Any, *, preserve_map_keys: frozenset[str] = frozenset()) -> Any:
    if isinstance(obj, Mapping):
        out: dict[str, Any] = {}
        for k, v in obj.items():
            sk = _camel_to_snake_key(k) if isinstance(k, str) else k
            if sk in preserve_map_keys and isinstance(v, Mapping):
                out[sk] = {mk: _dict_to_snake(mv) for mk, mv in v.items()}
            else:
                out[sk] = _dict_to_snake(v, preserve_map_keys=preserve_map_keys)
        return out
    if isinstance(obj, list):
        return [_dict_to_snake(x, preserve_map_keys=preserve_map_keys) for x in obj]
    return obj


def _resolve_source(
    source: XlsxSource,
    *,
    max_input_bytes: int | None = None,
) -> tuple[str, Any]:
    effective_limit = _DEFAULT_MAX_INPUT_BYTES if max_input_bytes is None else max_input_bytes
    if isinstance(source, (bytes, bytearray, memoryview)):
        data = bytes(source)
        if len(data) > effective_limit:
            raise XlsxDataError(
                f"input size {len(data)} exceeds max_input_bytes limit of {effective_limit}",
                code="ERR_XLSX_LIMIT",
            )
        return ("bytes", data)
    if isinstance(source, (str, PathLike)):
        return ("path", os.fspath(source))
    if hasattr(source, "read") and callable(source.read):
        chunks: list[bytes] = []
        total = 0
        while True:
            chunk = source.read(_STREAM_CHUNK_SIZE)
            if not chunk:
                break
            if not isinstance(chunk, (bytes, bytearray, memoryview)):
                raise TypeError("source stream must return bytes from read()")
            b = bytes(chunk)
            total += len(b)
            if total > effective_limit:
                raise XlsxDataError(
                    f"stream size exceeds max_input_bytes limit of {effective_limit}",
                    code="ERR_XLSX_LIMIT",
                )
            chunks.append(b)
        return ("bytes", b"".join(chunks))
    raise TypeError("source must be bytes, str, PathLike, or a readable binary stream")


def _encode_limits(limits: XlsxLimits | Mapping[str, Any] | None) -> dict[str, Any] | None:
    if limits is None:
        return None
    if isinstance(limits, XlsxLimits):
        return {
            "maxInputBytes": limits.max_input_bytes,
            "maxExpandedBytes": limits.max_expanded_bytes,
            "maxCells": limits.max_cells,
        }
    if isinstance(limits, Mapping):
        return _dict_to_camel(limits)
    raise TypeError("limits must be an XlsxLimits instance")


def _encode_scalar(
    val: Any,
    *,
    allow_coercing_types: bool = False,
    round_large_ints: bool = False,
    strip_timezone: bool = False,
) -> Any:
    if val is None:
        return None
    if isinstance(val, bool):
        return val
    if isinstance(val, int):
        if abs(val) > _MAX_SAFE_INT and not round_large_ints:
            raise XlsxDataError(
                f"integer {val} exceeds exact IEEE 754 binary64 range (+/- 2^53)",
                code="ERR_XLSX_VALUE",
            )
        return float(val)
    if isinstance(val, float):
        if math.isnan(val):
            return {"$t": "nan"}
        if math.isinf(val):
            return {"$t": "inf" if val > 0 else "-inf"}
        return val
    if isinstance(val, str):
        return val
    if allow_coercing_types and isinstance(val, (Decimal, Fraction)):
        f = float(val)
        if math.isnan(f):
            return {"$t": "nan"}
        if math.isinf(f):
            return {"$t": "inf" if f > 0 else "-inf"}
        return f
    if isinstance(val, datetime):
        if val.tzinfo is not None:
            if not strip_timezone:
                raise XlsxDataError(
                    "timezone-aware datetime rejected without coercion timezone='strip'",
                    code="ERR_XLSX_VALUE",
                )
        return {
            "$t": "dt",
            "y": val.year,
            "m": val.month,
            "d": val.day,
            "H": val.hour,
            "M": val.minute,
            "S": val.second,
            "us": val.microsecond,
            "kind": "datetime",
        }
    if isinstance(val, date):
        return {
            "$t": "dt",
            "y": val.year,
            "m": val.month,
            "d": val.day,
            "H": 0,
            "M": 0,
            "S": 0,
            "us": 0,
            "kind": "date",
        }
    if isinstance(val, time):
        if val.tzinfo is not None and not strip_timezone:
            raise XlsxDataError(
                "timezone-aware time rejected without coercion timezone='strip'",
                code="ERR_XLSX_VALUE",
            )
        return {
            "$t": "dt",
            "y": 1899,
            "m": 12,
            "d": 31,
            "H": val.hour,
            "M": val.minute,
            "S": val.second,
            "us": val.microsecond,
            "kind": "time",
        }
    if isinstance(val, timedelta):
        us = (val.days * 86400 + val.seconds) * 1_000_000 + val.microseconds
        return {"$t": "dur", "us": us}
    if isinstance(val, XlsxTemporal):
        return {"$t": "temporal", "kind": val.kind, "serial": float(val.serial)}
    if isinstance(val, XlsxError):
        return {"$t": "error", "error": val.error}
    if isinstance(val, XlsxNumberToken):
        return {"$t": "numtok", "numberText": val.number_text}
    raise TypeError(f"unsupported XLSX scalar type: {type(val).__name__}")


def _encode_value(
    val: Any,
    *,
    allow_coercing_types: bool = False,
    round_large_ints: bool = False,
    strip_timezone: bool = False,
) -> Any:
    if isinstance(val, XlsxFormula):
        out: dict[str, Any] = {"$t": "formula", "formula": val.formula}
        if val.cached is not None:
            out["cached"] = _encode_scalar(
                val.cached,
                allow_coercing_types=allow_coercing_types,
                round_large_ints=round_large_ints,
                strip_timezone=strip_timezone,
            )
        if val.range is not None:
            out["range"] = val.range
        if val.kind != "normal":
            out["kind"] = val.kind
        return out
    if isinstance(val, XlsxRichText):
        return {"$t": "rich", "runs": [_encode_run(r) for r in val.rich_text]}
    return _encode_scalar(
        val,
        allow_coercing_types=allow_coercing_types,
        round_large_ints=round_large_ints,
        strip_timezone=strip_timezone,
    )


def _decode_value(val: Any) -> Any:
    if val is None or isinstance(val, (bool, str, int, float)):
        return val
    if not isinstance(val, dict):
        return val
    tag = val.get("$t")
    if tag == "nan":
        return float("nan")
    if tag == "inf":
        return float("inf")
    if tag == "-inf":
        return float("-inf")
    if tag == "temporal":
        return XlsxTemporal(serial=float(val["serial"]), kind=val["kind"])
    if tag == "error":
        return XlsxError(error=val["error"])
    if tag == "numtok":
        return XlsxNumberToken(number_text=val["numberText"])
    if tag == "dt":
        kind = val.get("kind", "datetime")
        if kind == "date":
            return date(val["y"], val["m"], val["d"])
        if kind == "time":
            return time(val["H"], val["M"], val["S"], val["us"])
        return datetime(val["y"], val["m"], val["d"], val["H"], val["M"], val["S"], val["us"])
    if tag == "date":
        return datetime.utcfromtimestamp(val["ms"] / 1000.0)
    if tag == "dur":
        return timedelta(microseconds=val["us"])
    if tag == "formula":
        cached = _decode_value(val["cached"]) if "cached" in val else None
        return XlsxFormula(
            formula=val["formula"],
            cached=cached,
            range=val.get("range"),
            kind=val.get("kind", "normal"),
        )
    if tag == "rich":
        return XlsxRichText(rich_text=[_decode_run(r) for r in val.get("runs", ())])
    return val


def _encode_run(r: XlsxRun | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(r, XlsxRun):
        out: dict[str, Any] = {"text": r.text}
        if r.font is not None:
            out["font"] = _dict_to_camel(r.font)
        return out
    return _dict_to_camel(r)


def _decode_run(d: Mapping[str, Any]) -> XlsxRun:
    font = _dict_to_snake(d["font"]) if "font" in d and d["font"] is not None else None
    return XlsxRun(text=d.get("text", ""), font=font)


def _encode_link(l: XlsxLink | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(l, XlsxLink):
        out: dict[str, Any] = {}
        if l.target is not None:
            out["target"] = l.target
        if l.location is not None:
            out["location"] = l.location
        if l.tooltip is not None:
            out["tooltip"] = l.tooltip
        return out
    return _dict_to_camel(l)


def _decode_link(d: Mapping[str, Any]) -> XlsxLink:
    return XlsxLink(
        target=d.get("target"),
        tooltip=d.get("tooltip"),
        location=d.get("location"),
    )


def _encode_note(n: XlsxNote | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(n, XlsxNote):
        out: dict[str, Any] = {"author": n.author, "text": n.text}
        if n.runs is not None:
            out["runs"] = [_encode_run(r) for r in n.runs]
        if n.visible is not None:
            out["visible"] = n.visible
        if n.box is not None:
            out["box"] = _dict_to_camel(n.box)
        if n.entries is not None:
            entries_out = []
            for e in n.entries:
                ed = dict(e)
                if "runs" in ed and ed["runs"] is not None:
                    ed["runs"] = [_encode_run(r) for r in ed["runs"]]
                entries_out.append(_dict_to_camel(ed))
            out["entries"] = entries_out
        return out
    return _dict_to_camel(n)


def _decode_note(d: Mapping[str, Any]) -> XlsxNote:
    runs = [_decode_run(r) for r in d["runs"]] if "runs" in d and d["runs"] is not None else None
    box = _dict_to_snake(d["box"]) if "box" in d and d["box"] is not None else None
    entries = None
    if "entries" in d and d["entries"] is not None:
        entries = []
        for e in d["entries"]:
            ed = _dict_to_snake(e)
            if "runs" in ed and ed["runs"] is not None:
                ed["runs"] = [_decode_run(r) for r in e["runs"]]
            entries.append(ed)
    return XlsxNote(
        author=d.get("author", ""),
        text=d.get("text", ""),
        runs=runs,
        visible=d.get("visible"),
        box=box,
        entries=entries,
    )


def _encode_cell_write(
    cw: Mapping[str, Any],
    *,
    allow_coercing_types: bool = False,
    round_large_ints: bool = False,
    strip_timezone: bool = False,
) -> dict[str, Any]:
    out: dict[str, Any] = {"$t": "cell"}
    if "value" in cw:
        out["value"] = _encode_value(
            cw["value"],
            allow_coercing_types=allow_coercing_types,
            round_large_ints=round_large_ints,
            strip_timezone=strip_timezone,
        )
    if "style" in cw and cw["style"] is not None:
        out["style"] = _dict_to_camel(cw["style"])
    if "style_name" in cw and cw["style_name"] is not None:
        out["styleName"] = cw["style_name"]
    if "link" in cw and cw["link"] is not None:
        out["link"] = _encode_link(cw["link"])
    if "note" in cw and cw["note"] is not None:
        out["note"] = _encode_note(cw["note"])
    if "skip" in cw:
        out["skip"] = bool(cw["skip"])
    if "row_span" in cw and cw["row_span"] is not None:
        out["rowSpan"] = cw["row_span"]
    if "column_span" in cw and cw["column_span"] is not None:
        out["columnSpan"] = cw["column_span"]
    if "span_borders" in cw and cw["span_borders"] is not None:
        out["spanBorders"] = cw["span_borders"]
    if "height" in cw and cw["height"] is not None:
        out["height"] = cw["height"]
    return out


def _encode_input_cell(
    cell: Any,
    *,
    allow_coercing_types: bool = False,
    round_large_ints: bool = False,
    strip_timezone: bool = False,
) -> Any:
    if isinstance(cell, Mapping):
        return _encode_cell_write(
            cell,
            allow_coercing_types=allow_coercing_types,
            round_large_ints=round_large_ints,
            strip_timezone=strip_timezone,
        )
    return _encode_value(
        cell,
        allow_coercing_types=allow_coercing_types,
        round_large_ints=round_large_ints,
        strip_timezone=strip_timezone,
    )


def _encode_input_row(
    row: Any,
    *,
    allow_coercing_types: bool = False,
    round_large_ints: bool = False,
    strip_timezone: bool = False,
) -> Any:
    if isinstance(row, Mapping):
        if "values" not in row:
            raise TypeError("XlsxRowWrite dict must contain 'values'")
        out: dict[str, Any] = {
            "values": [
                _encode_input_cell(
                    c,
                    allow_coercing_types=allow_coercing_types,
                    round_large_ints=round_large_ints,
                    strip_timezone=strip_timezone,
                )
                for c in row["values"]
            ]
        }
        if "index" in row and row["index"] is not None:
            out["index"] = row["index"]
        if "layout" in row and row["layout"] is not None:
            out["layout"] = _dict_to_camel(row["layout"])
        return out
    if isinstance(row, Sequence) and not isinstance(row, (str, bytes, bytearray)):
        return [
            _encode_input_cell(
                c,
                allow_coercing_types=allow_coercing_types,
                round_large_ints=round_large_ints,
                strip_timezone=strip_timezone,
            )
            for c in row
        ]
    raise TypeError("row must be a sequence of cells or an XlsxRowWrite dict")


def _decode_stored_cell(d: Mapping[str, Any]) -> XlsxStoredCell:
    out: dict[str, Any] = {
        "address": d["address"],
        "index": d["index"],
        "column": d["column"],
        "value": _decode_value(d["value"]),
    }
    if "sharedStringIndex" in d:
        out["shared_string_index"] = d["sharedStringIndex"]
    if "formulaGroup" in d:
        out["formula_group"] = _dict_to_snake(d["formulaGroup"])
    if "style" in d:
        out["style"] = _dict_to_snake(d["style"])
    if "styleName" in d:
        out["style_name"] = d["styleName"]
    if "link" in d:
        out["link"] = _decode_link(d["link"])
    if "note" in d:
        out["note"] = _decode_note(d["note"])
    return out  # type: ignore[return-value]


def _decode_row(d: Mapping[str, Any]) -> XlsxRow:
    cells = [_decode_stored_cell(c) for c in d["cells"]] if "cells" in d else None
    layout = _dict_to_snake(d["layout"]) if "layout" in d else None
    return XlsxRow(
        index=d["index"],
        values=[_decode_value(v) for v in d["values"]],
        date_system=d.get("dateSystem", "1900"),
        cells=cells,
        layout=layout,
    )


def _decode_sparse_row(d: Mapping[str, Any]) -> XlsxSparseRow:
    vals = {int(k): _decode_value(v) for k, v in d["sparse"].items()}
    return XlsxSparseRow(index=d["index"], values=vals)


def _decode_record(d: Mapping[str, Any]) -> XlsxRecord:
    return XlsxRecord(
        index=d["index"],
        values={k: _decode_value(v) for k, v in d["values"].items()},
    )


def _encode_chart(chart: XlsxChart | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(chart, Mapping):
        return _dict_to_camel(chart)
    series_list = []
    for s in chart.series:
        sd: dict[str, Any] = {"values": s.values}
        if s.name is not None:
            sd["name"] = s.name
        if s.categories is not None:
            sd["categories"] = s.categories
        if s.x_values is not None:
            sd["xValues"] = s.x_values
        if s.bubble_sizes is not None:
            sd["bubbleSizes"] = s.bubble_sizes
        if s.axis != "primary":
            sd["axis"] = s.axis
        if s.type is not None:
            sd["type"] = s.type
        if s.color is not None:
            sd["color"] = s.color
        if s.name_ref is not None:
            sd["nameRef"] = _dict_to_camel(s.name_ref)
        if s.labels is not None:
            sd["labels"] = _dict_to_camel(s.labels)
        if s.trendline is not None:
            sd["trendline"] = _dict_to_camel(s.trendline)
        if s.marker is not None:
            sd["marker"] = _dict_to_camel(s.marker)
        if s.error_bars is not None:
            sd["errorBars"] = [_dict_to_camel(eb) for eb in s.error_bars]
        if s.points is not None:
            sd["points"] = [_dict_to_camel(p) for p in s.points]
        if s.category_cache is not None:
            sd["categoryCache"] = list(s.category_cache)
        if s.value_cache is not None:
            sd["valueCache"] = list(s.value_cache)
        series_list.append(sd)

    out: dict[str, Any] = {
        "kind": "chart",
        "name": chart.name,
        "anchor": chart.anchor if isinstance(chart.anchor, str) else _dict_to_camel(chart.anchor),
        "type": chart.type,
        "series": series_list,
    }
    for py_attr, js_key in (
        ("title", "title"),
        ("legend", "legend"),
        ("x_title", "xTitle"),
        ("y_title", "yTitle"),
        ("grouping", "grouping"),
        ("style_index", "styleIndex"),
        ("hole_size", "holeSize"),
        ("display_blanks", "displayBlanks"),
        ("show_hidden_data", "showHiddenData"),
        ("wireframe", "wireframe"),
    ):
        v = getattr(chart, py_attr)
        if v is not None:
            out[js_key] = v
    for py_attr, js_key in (
        ("title_ref", "titleRef"),
        ("x_title_ref", "xTitleRef"),
        ("y_title_ref", "yTitleRef"),
        ("x_axis", "xAxis"),
        ("y_axis", "yAxis"),
        ("secondary_x_axis", "secondaryXAxis"),
        ("secondary_y_axis", "secondaryYAxis"),
        ("data_table", "dataTable"),
    ):
        v = getattr(chart, py_attr)
        if v is not None:
            out[js_key] = _dict_to_camel(v)
    return out


def _decode_chart(d: Mapping[str, Any]) -> XlsxChart:
    series: list[XlsxSeries] = []
    for s in d.get("series", ()):
        series.append(
            XlsxSeries(
                values=s["values"],
                name=s.get("name"),
                categories=s.get("categories"),
                x_values=s.get("xValues"),
                bubble_sizes=s.get("bubbleSizes"),
                axis=s.get("axis", "primary"),
                type=s.get("type"),
                color=s.get("color"),
                name_ref=_dict_to_snake(s["nameRef"]) if "nameRef" in s else None,
                labels=_dict_to_snake(s["labels"]) if "labels" in s else None,
                trendline=_dict_to_snake(s["trendline"]) if "trendline" in s else None,
                marker=_dict_to_snake(s["marker"]) if "marker" in s else None,
                error_bars=[_dict_to_snake(eb) for eb in s["errorBars"]] if "errorBars" in s else None,
                points=[_dict_to_snake(p) for p in s["points"]] if "points" in s else None,
                category_cache=s.get("categoryCache"),
                value_cache=s.get("valueCache"),
            )
        )
    anc = d.get("anchor", "A1:H15")
    anchor = anc if isinstance(anc, str) else _dict_to_snake(anc)
    return XlsxChart(
        name=d["name"],
        anchor=anchor,
        type=d["type"],
        series=series,
        title=d.get("title"),
        legend=d.get("legend"),
        x_title=d.get("xTitle"),
        y_title=d.get("yTitle"),
        grouping=d.get("grouping"),
        style_index=d.get("styleIndex"),
        title_ref=_dict_to_snake(d["titleRef"]) if "titleRef" in d else None,
        x_title_ref=_dict_to_snake(d["xTitleRef"]) if "xTitleRef" in d else None,
        y_title_ref=_dict_to_snake(d["yTitleRef"]) if "yTitleRef" in d else None,
        x_axis=_dict_to_snake(d["xAxis"]) if "xAxis" in d else None,
        y_axis=_dict_to_snake(d["yAxis"]) if "yAxis" in d else None,
        secondary_x_axis=_dict_to_snake(d["secondaryXAxis"]) if "secondaryXAxis" in d else None,
        secondary_y_axis=_dict_to_snake(d["secondaryYAxis"]) if "secondaryYAxis" in d else None,
        hole_size=d.get("holeSize"),
        display_blanks=d.get("displayBlanks"),
        show_hidden_data=d.get("showHiddenData"),
        data_table=_dict_to_snake(d["dataTable"]) if "dataTable" in d else None,
        wireframe=d.get("wireframe"),
    )


def _encode_rule(r: XlsxRule | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(r, Mapping):
        return _dict_to_camel(r)
    out: dict[str, Any] = {
        "kind": r.kind,
        "name": r.name,
        "range": r.range,
        "type": r.type,
        "formulas": list(r.formulas),
        "allowBlank": r.allow_blank,
    }
    for py_attr, js_key in (
        ("operator", "operator"),
        ("message", "message"),
        ("prompt_title", "promptTitle"),
        ("prompt", "prompt"),
        ("error_title", "errorTitle"),
        ("error_text", "errorText"),
        ("show_prompt", "showPrompt"),
        ("show_error", "showError"),
        ("show_dropdown", "showDropdown"),
        ("error_style", "errorStyle"),
        ("priority", "priority"),
        ("stop_if_true", "stopIfTrue"),
    ):
        v = getattr(r, py_attr)
        if v is not None:
            out[js_key] = v
    if r.style is not None:
        out["style"] = _dict_to_camel(r.style)
    if r.condition is not None:
        out["condition"] = _dict_to_camel(r.condition)
    return out


def _decode_rule(d: Mapping[str, Any]) -> XlsxRule:
    return XlsxRule(
        kind=d["kind"],
        name=d["name"],
        range=d["range"],
        type=d["type"],
        operator=d.get("operator"),
        formulas=tuple(d.get("formulas", ())),
        style=_dict_to_snake(d["style"]) if "style" in d else None,
        allow_blank=bool(d.get("allowBlank", False)),
        message=d.get("message"),
        prompt_title=d.get("promptTitle"),
        prompt=d.get("prompt"),
        error_title=d.get("errorTitle"),
        error_text=d.get("errorText"),
        show_prompt=d.get("showPrompt"),
        show_error=d.get("showError"),
        show_dropdown=d.get("showDropdown"),
        error_style=d.get("errorStyle"),
        priority=d.get("priority"),
        stop_if_true=d.get("stopIfTrue"),
        condition=_dict_to_snake(d["condition"]) if "condition" in d else None,
    )


def _encode_table_column(c: XlsxTableColumn | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(c, Mapping):
        out = _dict_to_camel(c)
        if "totalCached" in out and out["totalCached"] is not None:
            out["totalCached"] = _encode_scalar(out["totalCached"])
        return out
    out = {"name": c.name}
    if c.formula is not None:
        out["formula"] = c.formula
    if c.total_function is not None:
        out["totalFunction"] = c.total_function
    if c.total_label is not None:
        out["totalLabel"] = c.total_label
    if c.filter_button is not None:
        out["filterButton"] = c.filter_button
    if c.total_formula is not None:
        out["totalFormula"] = c.total_formula
    if c.total_cached is not None:
        out["totalCached"] = _encode_scalar(c.total_cached)
    if c.body_style is not None:
        out["bodyStyle"] = _dict_to_camel(c.body_style)
    return out


def _encode_object(
    obj: XlsxObject,
    *,
    inline_binary: bool = False,
) -> tuple[dict[str, Any], bytes | None]:
    if isinstance(obj, XlsxTable):
        out: dict[str, Any] = {
            "kind": "table",
            "name": obj.name,
            "range": obj.range,
            "columns": [_encode_table_column(c) for c in obj.columns],
            "totals": obj.totals,
            "header": obj.header,
            "filter": obj.filter,
            "stripes": obj.stripes,
        }
        if obj.style is not None:
            out["style"] = obj.style
        if obj.first_column is not None:
            out["firstColumn"] = obj.first_column
        if obj.last_column is not None:
            out["lastColumn"] = obj.last_column
        if obj.row_bands is not None:
            out["rowBands"] = obj.row_bands
        if obj.column_bands is not None:
            out["columnBands"] = obj.column_bands
        if obj.filter_settings is not None:
            out["filterSettings"] = _dict_to_camel(obj.filter_settings)
        return (out, None)
    if isinstance(obj, XlsxChart):
        return (_encode_chart(obj), None)
    if isinstance(obj, XlsxRule):
        return (_encode_rule(obj), None)
    if isinstance(obj, XlsxImage):
        kind, payload = _resolve_source(obj.data)
        if kind == "path":
            with open(payload, "rb") as fh:
                raw = fh.read()
        else:
            raw = payload
        out = {
            "kind": "image",
            "name": obj.name,
            "anchor": obj.anchor if isinstance(obj.anchor, str) else _dict_to_camel(obj.anchor),
            "mediaType": obj.media_type,
        }
        if obj.alt is not None:
            out["alt"] = obj.alt
        if obj.title is not None:
            out["title"] = obj.title
        if obj.link is not None:
            out["link"] = _encode_link(obj.link)
        if obj.placement is not None:
            out["placement"] = obj.placement
        if obj.decorative is not None:
            out["decorative"] = obj.decorative
        if obj.fallback_png is not None:
            fb_kind, fb_payload = _resolve_source(obj.fallback_png)
            if fb_kind == "path":
                with open(fb_payload, "rb") as fh:
                    fb_raw = fh.read()
            else:
                fb_raw = fb_payload
            out["fallbackPngBase64"] = base64.b64encode(fb_raw).decode("ascii")
        if inline_binary:
            out["dataBase64"] = base64.b64encode(raw).decode("ascii")
            return (out, None)
        return (out, raw)
    if isinstance(obj, Mapping):
        copy = dict(obj)
        if copy.get("kind") == "textBox":
            if "link" in copy and copy["link"] is not None:
                copy["link"] = _encode_link(copy["link"])
            if "runs" in copy and copy["runs"] is not None:
                copy["runs"] = [_encode_run(r) for r in copy["runs"]]
        return (_dict_to_camel(copy), None)
    raise TypeError(f"unsupported XlsxObject type: {type(obj).__name__}")


def _decode_object(d: Mapping[str, Any]) -> XlsxObject:
    kind = d.get("kind")
    if kind == "table":
        cols = [
            XlsxTableColumn(
                name=c["name"],
                formula=c.get("formula"),
                total_function=c.get("totalFunction"),
                total_label=c.get("totalLabel"),
                filter_button=c.get("filterButton"),
                total_formula=c.get("totalFormula"),
                total_cached=_decode_value(c["totalCached"]) if "totalCached" in c else None,
                body_style=_dict_to_snake(c["bodyStyle"]) if "bodyStyle" in c else None,
            )
            for c in d.get("columns", ())
        ]
        return XlsxTable(
            name=d["name"],
            range=d["range"],
            columns=cols,
            style=d.get("style"),
            totals=bool(d.get("totals", False)),
            header=bool(d.get("header", True)),
            filter=bool(d.get("filter", True)),
            stripes=bool(d.get("stripes", True)),
            first_column=d.get("firstColumn"),
            last_column=d.get("lastColumn"),
            row_bands=d.get("rowBands"),
            column_bands=d.get("columnBands"),
            filter_settings=_dict_to_snake(d["filterSettings"]) if "filterSettings" in d else None,
        )
    if kind == "chart":
        return _decode_chart(d)
    if kind == "image":
        raw = base64.b64decode(d["dataBase64"]) if "dataBase64" in d else b""
        fallback_png = (
            base64.b64decode(d["fallbackPngBase64"])
            if d.get("fallbackPngBase64") is not None
            else None
        )
        anc = d.get("anchor", "A1")
        anchor = anc if isinstance(anc, str) else _dict_to_snake(anc)
        return XlsxImage(
            name=d["name"],
            anchor=anchor,
            data=raw,
            media_type=d["mediaType"],
            alt=d.get("alt"),
            title=d.get("title"),
            link=_decode_link(d["link"]) if "link" in d else None,
            placement=d.get("placement"),
            decorative=d.get("decorative"),
            fallback_png=fallback_png,
        )
    if kind in ("validation", "conditionalFormat"):
        return _decode_rule(d)
    if kind == "textBox":
        out = _dict_to_snake(d)
        if "link" in d:
            out["link"] = _decode_link(d["link"])
        if "runs" in d:
            out["runs"] = [_decode_run(r) for r in d["runs"]]
        return out  # type: ignore[return-value]
    return _dict_to_snake(d)  # type: ignore[return-value]


def _encode_layout(layout: Mapping[str, Any]) -> dict[str, Any]:
    out = _dict_to_camel(layout)
    if "headersImages" in out and isinstance(out["headersImages"], list):
        new_imgs = []
        for hi in out["headersImages"]:
            copy = dict(hi)
            if "data" in copy and isinstance(copy["data"], (bytes, bytearray, memoryview)):
                copy["dataBase64"] = base64.b64encode(bytes(copy["data"])).decode("ascii")
                del copy["data"]
            new_imgs.append(copy)
        out["headersImages"] = new_imgs
    return out


def _decode_layout(d: Mapping[str, Any]) -> XlsxLayout:
    out = _dict_to_snake(d)
    if "headers_images" in out and isinstance(out["headers_images"], list):
        new_imgs = []
        for hi in out["headers_images"]:
            copy = dict(hi)
            if "data_base64" in copy:
                copy["data"] = base64.b64decode(copy.pop("data_base64"))
            new_imgs.append(copy)
        out["headers_images"] = new_imgs
    return out  # type: ignore[return-value]


def _encode_core_props(props: Mapping[str, Any]) -> dict[str, Any]:
    out = _dict_to_camel(props)
    for k in ("created", "modified", "lastPrinted"):
        if k in out and isinstance(out[k], datetime):
            dt = out[k]
            out[k] = dt.isoformat() + ("Z" if dt.tzinfo is None else "")
    return out


def _decode_core_props(d: Mapping[str, Any]) -> XlsxCoreProperties:
    out = _dict_to_snake(d)
    for k in ("created", "modified", "last_printed"):
        if k in out and isinstance(out[k], str):
            raw = out[k]
            if raw.endswith("Z"):
                raw = raw[:-1] + "+00:00"
            try:
                out[k] = datetime.fromisoformat(raw)
            except ValueError:
                pass
    return out  # type: ignore[return-value]


def _encode_custom_prop(v: Any) -> Any:
    if isinstance(v, datetime):
        return {"$t": "propDate", "iso": v.isoformat() + ("Z" if v.tzinfo is None else "")}
    if isinstance(v, XlsxPropertyNumber):
        return {"$t": "propNum", "type": v.type, "value": v.value}
    if isinstance(v, XlsxLinkedProperty):
        out: dict[str, Any] = {"$t": "linkedProp", "linkTarget": v.link_target}
        if v.cached is not None:
            out["cached"] = _encode_custom_prop(v.cached)
        return out
    return v


def _decode_custom_prop(v: Any) -> Any:
    if not isinstance(v, dict):
        return v
    tag = v.get("$t")
    if tag == "propNum":
        return int(v["value"]) if v["type"] == "i4" else float(v["value"])
    if tag == "propDate":
        raw = v["iso"]
        if raw.endswith("Z"):
            raw = raw[:-1] + "+00:00"
        return datetime.fromisoformat(raw)
    if tag == "linkedProp":
        cached = _decode_custom_prop(v["cached"]) if "cached" in v else None
        return XlsxLinkedProperty(link_target=v["linkTarget"], cached=cached)
    return v


def _encode_coercion(coercion: Mapping[str, Any] | None) -> tuple[str | None, bool, bool]:
    if coercion is None:
        return (None, False, False)
    d = _dict_to_camel(coercion)
    round_ints = d.get("largeIntegers") == "round"
    strip_tz = d.get("timezone") == "strip"
    if "formulaCache" in d and d["formulaCache"] is not None:
        d["formulaCache"] = _encode_scalar(
            d["formulaCache"],
            allow_coercing_types=True,
            round_large_ints=round_ints,
            strip_timezone=strip_tz,
        )
    return (json.dumps(d), round_ints, strip_tz)


def _encode_write_options(options: XlsxWriteOptions | None) -> tuple[str | None, bool, bool]:
    if options is None:
        return (None, False, False)
    out: dict[str, Any] = {}
    round_ints = False
    strip_tz = False
    for k, v in options.items():
        if k == "spool_directory" and v is not None:
            out["spoolDirectory"] = os.fspath(v)
        elif k == "properties" and v is not None:
            out["properties"] = _encode_core_props(v)
        elif k == "custom_properties" and v is not None:
            out["customProperties"] = {ck: _encode_custom_prop(cv) for ck, cv in v.items()}
        elif k == "theme" and v is not None:
            out["themeBase64"] = base64.b64encode(bytes(v)).decode("ascii")
        elif k == "coercion" and v is not None:
            cj, round_ints, strip_tz = _encode_coercion(v)
            if cj is not None:
                out["coercion"] = json.loads(cj)
        elif k == "sheet_ranges" and v is not None:
            out["sheetRanges"] = dict(v)
        elif k == "named_styles" and v is not None:
            out["namedStyles"] = {nk: _dict_to_camel(nv) for nk, nv in v.items()}
        else:
            out[_snake_to_camel_key(k)] = _dict_to_camel(v)
    return (json.dumps(out), round_ints, strip_tz)


def _encode_stream_sheet(settings: Mapping[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {"name": settings["name"]}
    if "visibility" in settings:
        out["visibility"] = settings["visibility"]
    if "layout" in settings and settings["layout"] is not None:
        out["layout"] = _encode_layout(settings["layout"])
    if "merges" in settings and settings["merges"] is not None:
        out["merges"] = list(settings["merges"])
    if "columns" in settings and settings["columns"] is not None:
        out["columns"] = [_dict_to_camel(c) for c in settings["columns"]]
    if "styles" in settings and settings["styles"] is not None:
        out["styles"] = {k: _dict_to_camel(v) for k, v in settings["styles"].items()}
    if "rules" in settings and settings["rules"] is not None:
        out["rules"] = [_encode_rule(r) for r in settings["rules"]]
    if "objects" in settings and settings["objects"] is not None:
        out["objects"] = [_encode_object(o, inline_binary=True)[0] for o in settings["objects"]]
    if "formula_groups" in settings and settings["formula_groups"] is not None:
        out["formulaGroups"] = [_dict_to_camel(fg) for fg in settings["formula_groups"]]
    return out


def _encode_sheet_end(end_val: Any) -> str | None:
    if end_val is None:
        return None
    if isinstance(end_val, (list, tuple)):
        return json.dumps({"rules": [_encode_rule(r) for r in end_val]})
    out: dict[str, Any] = {}
    for k, v in end_val.items():
        if v is None:
            continue
        if k == "layout":
            out["layout"] = _encode_layout(v)
        elif k == "rules":
            out["rules"] = [_encode_rule(r) for r in v]
        elif k == "objects":
            out["objects"] = [_encode_object(o, inline_binary=True)[0] for o in v]
        else:
            out[_snake_to_camel_key(k)] = _dict_to_camel(v)
    return json.dumps(out)


def _decode_info(raw_json: str) -> XlsxInfo:
    d = json.loads(raw_json)
    return XlsxInfo(
        tabs=d["tabs"],
        active_tab=d["activeTab"],
        date_system=d["dateSystem"],
        properties=_decode_core_props(d.get("properties", {})),
        extended_properties=_dict_to_snake(d.get("extendedProperties", {})),
        custom_properties={
            k: _decode_custom_prop(v) for k, v in d.get("customProperties", {}).items()
        },
    )


def _bytes_chunks(data: bytes) -> Iterator[bytes]:
    mv = memoryview(data)
    offset = 0
    total = len(data)
    while offset < total:
        end = min(offset + _STREAM_CHUNK_SIZE, total)
        yield bytes(mv[offset:end])
        offset = end


# ---------------------------------------------------------------------------
# Public Handles: XlsxXml, XlsxChartSheet, XlsxSheet, XlsxWorkbook, XlsxScannedSheet


class XlsxXml:
    """Edit an OOXML element with qualified relative paths."""

    def __init__(self, native: Any, target_json: str) -> None:
        self._native = native
        self._target = target_json

    def read(self, path: str) -> str | None:
        return self._native.xml_read(self._target, path)

    def nodes(self, path: str) -> Sequence[str]:
        return self._native.xml_nodes(self._target, path)

    def set(self, path: str, value: str | None) -> None:
        self._native.xml_set(self._target, path, value)

    def append(self, parent: str, xml: str) -> None:
        self._native.xml_append(self._target, parent, xml)

    def replace(self, path: str, xml: str | None) -> None:
        self._native.xml_replace(self._target, path, xml)

    def related(self, id: str) -> XlsxXml:
        return XlsxXml(self._native, self._native.xml_related(self._target, id))

    def attach(self, type: str, media_type: str, data: bytes) -> str:
        return self._native.xml_attach(self._target, type, media_type, bytes(data))


class XlsxChartSheet:
    """A chart sheet tab."""

    def __init__(self, book: XlsxWorkbook, sheet_id: int, name: str) -> None:
        self._book = book
        self._id = sheet_id
        self._name = name

    def _snap(self) -> dict[str, Any]:
        meta = json.loads(self._book._native.get_meta_json())
        tab = next((t for t in meta["tabs"] if t["id"] == self._id and t["kind"] == "chartsheet"), None)
        if tab is None:
            raise XlsxLookupError(
                f"chart sheet id {self._id} was removed",
                code="ERR_XLSX_LOOKUP",
                requested=self._id,
                available=[t["name"] for t in meta["tabs"]],
            )
        self._name = tab["name"]
        return json.loads(self._book._native.get_chart_sheet(tab["name"]))

    @property
    def id(self) -> int:
        return self._id

    @property
    def name(self) -> str:
        return self._snap()["name"]

    @name.setter
    def name(self, value: str) -> None:
        self._book._native.set_chart_sheet_name(self._id, value)
        self._name = value

    @property
    def chart(self) -> XlsxChart:
        return _decode_chart(self._snap()["chart"])

    @chart.setter
    def chart(self, value: XlsxChart) -> None:
        self._book._native.set_chart_sheet_chart(self._id, json.dumps(_encode_chart(value)))

    @property
    def cache(self) -> Sequence[XlsxChartCache]:
        snap = self._snap()
        out: list[XlsxChartCache] = []
        for cc in snap.get("cache", ()):
            entry: dict[str, Any] = {"name": cc["name"]}
            if "categories" in cc:
                entry["categories"] = [_decode_value(x) for x in cc["categories"]]
            if "values" in cc:
                entry["values"] = [_decode_value(x) for x in cc["values"]]
            if "xValues" in cc:
                entry["x_values"] = [_decode_value(x) for x in cc["xValues"]]
            out.append(entry)  # type: ignore[arg-type]
        return out


class XlsxSheet:
    """A live worksheet with A1 addressing."""

    def __init__(self, book: XlsxWorkbook, sheet_id: int) -> None:
        self._book = book
        self._id = sheet_id

    def _meta(self) -> dict[str, Any]:
        return json.loads(self._book._native.sheet_meta(self._id))

    def xml(self, kind: str | None = None, key: str | None = None) -> XlsxXml:
        target = self._book._native.xml_resolve_sheet(self._id, kind, key)
        return XlsxXml(self._book._native, target)

    @property
    def id(self) -> int:
        return self._id

    @property
    def name(self) -> str:
        return self._meta()["name"]

    @name.setter
    def name(self, value: str) -> None:
        self._book._native.sheet_set_name(self._id, value)

    @property
    def visibility(self) -> Literal["visible", "hidden", "veryHidden"]:
        return self._meta()["visibility"]

    @visibility.setter
    def visibility(self, value: Literal["visible", "hidden", "veryHidden"]) -> None:
        self._book._native.sheet_set_visibility(self._id, value)

    @property
    def used_range(self) -> str | None:
        return self._meta()["usedRange"]

    @property
    def declared_range(self) -> str | None:
        return self._meta()["declaredRange"]

    @declared_range.setter
    def declared_range(self, value: str | None) -> None:
        self._book._native.sheet_set_declared_range(self._id, value)

    def master(self, address: XlsxAddress) -> str:
        return self._book._native.sheet_master(self._id, json.dumps(address))

    def get(
        self,
        address: XlsxAddress,
        *,
        projection: XlsxProjection | None = None,
    ) -> XlsxValue:
        proj_json = json.dumps(_dict_to_camel(projection)) if projection is not None else None
        raw = self._book._native.sheet_get(self._id, json.dumps(address), proj_json)
        return _decode_value(json.loads(raw))

    def set(self, address: XlsxAddress, value: XlsxValue) -> None:
        self._book._native.sheet_set(
            self._id,
            json.dumps(address),
            json.dumps(_encode_value(value)),
        )

    def stored_cell(self, address: XlsxAddress) -> XlsxStoredCell | None:
        raw = self._book._native.sheet_stored_cell(self._id, json.dumps(address))
        return None if raw is None else _decode_stored_cell(json.loads(raw))

    def set_stored_cell(self, address: XlsxAddress, cell: XlsxCellWrite | None) -> None:
        payload = None if cell is None else json.dumps(_encode_cell_write(cell))
        self._book._native.sheet_set_stored_cell(self._id, json.dumps(address), payload)

    def cells(self, range: str | None = None) -> XlsxCursor[XlsxStoredCell]:
        raw = self._book._native.sheet_cells(self._id, range)
        items = [_decode_stored_cell(c) for c in json.loads(raw)]
        return XlsxCursor(iter(items))

    def formula_references(self, address: XlsxAddress) -> Sequence[str]:
        return self._book._native.sheet_formula_references(self._id, json.dumps(address))

    def set_formula_group(self, group: XlsxFormulaGroup) -> None:
        self._book._native.sheet_set_formula_group(self._id, json.dumps(_dict_to_camel(group)))

    def rows(
        self,
        *,
        range: str | None = None,
        formulas: Literal["formula", "cached"] | None = None,
        empty_rows: bool | None = None,
        projection: XlsxProjection | None = None,
    ) -> XlsxCursor[XlsxRow]:
        opts: dict[str, Any] = {}
        if formulas is not None:
            opts["formulas"] = formulas
        if empty_rows is not None:
            opts["emptyRows"] = empty_rows
        if range is not None:
            opts["range"] = range
        if projection is not None:
            opts["projection"] = _dict_to_camel(projection)
        raw = self._book._native.sheet_rows(self._id, json.dumps(opts) if opts else None)
        items = [_decode_row(r) for r in json.loads(raw)]
        return XlsxCursor(iter(items))

    def sparse_rows(
        self,
        options: XlsxProjection | None = None,
    ) -> XlsxCursor[XlsxSparseRow]:
        opts = {"projection": _dict_to_camel(options)} if options is not None else None
        raw = self._book._native.sheet_sparse_rows(
            self._id, json.dumps(opts) if opts is not None else None
        )
        items = [_decode_sparse_row(sr) for sr in json.loads(raw)]
        return XlsxCursor(iter(items))

    def matrix(self, options: XlsxProjection | None = None) -> list[list[XlsxValue]]:
        proj_json = json.dumps(_dict_to_camel(options)) if options is not None else None
        raw = self._book._native.sheet_matrix(self._id, proj_json)
        return [[_decode_value(c) for c in row] for row in json.loads(raw)]

    def scalar_matrix(
        self,
        options: XlsxScalarOptions | None = None,
    ) -> list[list[str | int | float | bool | date | datetime | None]]:
        if options is not None and "display_format" in options:
            raise XlsxDataError("scalar_matrix does not accept display_format", code="ERR_XLSX_VALUE")
        proj: dict[str, Any] = dict(options or {})
        proj.update(
            {
                "numbers": "native",
                "dates": "native",
                "rich_text": "text",
                "errors": "null",
                "formulas": "cached",
                "durations": "nativeDate",
            }
        )
        return self.matrix(proj)  # type: ignore[arg-type, return-value]

    def records(self, options: XlsxRecordOptions | None = None) -> XlsxCursor[XlsxRecord]:
        opts_json: str | None = None
        if options is not None:
            d = _dict_to_camel(options, preserve_map_keys=frozenset({"aliases"}))
            if "fallback" in d and d["fallback"] is not None:
                d["fallback"] = _encode_scalar(options["fallback"])
            opts_json = json.dumps(d)
        raw = self._book._native.sheet_records(self._id, opts_json)
        items = [_decode_record(r) for r in json.loads(raw)]
        return XlsxCursor(iter(items))

    def formula_list(
        self,
        range: str | None = None,
        *,
        constants: bool = True,
        temporals: Literal["serial", "display"] = "serial",
    ) -> list[str]:
        return list(
            self._book._native.sheet_formula_list(
                self._id, range, bool(constants), temporals == "display"
            )
        )

    def write_rows(
        self,
        start: XlsxAddress,
        rows: Iterable[XlsxInputRow],
        *,
        coercion: XlsxCoercion | None = None,
    ) -> None:
        cj, round_ints, strip_tz = _encode_coercion(coercion)
        encoded = [
            _encode_input_row(
                r,
                allow_coercing_types=True,
                round_large_ints=round_ints,
                strip_timezone=strip_tz,
            )
            for r in rows
        ]
        self._book._native.sheet_write_rows(self._id, json.dumps(start), json.dumps(encoded), cj)

    def append_rows(
        self,
        rows: Iterable[XlsxInputRow],
        *,
        coercion: XlsxCoercion | None = None,
    ) -> None:
        cj, round_ints, strip_tz = _encode_coercion(coercion)
        encoded = [
            _encode_input_row(
                r,
                allow_coercing_types=True,
                round_large_ints=round_ints,
                strip_timezone=strip_tz,
            )
            for r in rows
        ]
        self._book._native.sheet_append_rows(self._id, json.dumps(encoded), cj)

    def replace_rows(self, rows: Iterable[XlsxInputRow]) -> None:
        encoded = [_encode_input_row(r, allow_coercing_types=True) for r in rows]
        self._book._native.sheet_replace_rows(self._id, json.dumps(encoded))

    def write_records(
        self,
        records: Iterable[Any],
        *,
        start: XlsxAddress | None = None,
        columns: Sequence[XlsxColumn] | None = None,
        keys: Sequence[str] | None = None,
        header: bool = True,
        coercion: XlsxCoercion | None = None,
    ) -> list[str]:
        rec_list = list(records)
        out_rows: list[list[Any]] = []
        out_keys: list[str] = []

        if columns is not None:
            out_keys = [c["key"] for c in columns]
            if header:
                out_rows.append([c.get("header", c["key"]) for c in columns])
            for idx, rec in enumerate(rec_list):
                row_vals = []
                for c in columns:
                    cell_fn = c.get("cell")
                    if callable(cell_fn):
                        row_vals.append(cell_fn(rec, idx))
                    elif isinstance(rec, Mapping):
                        row_vals.append(rec.get(c["key"], None))
                    else:
                        row_vals.append(getattr(rec, c["key"], None))
                out_rows.append(row_vals)
        else:
            raw_keys: list[Any] = []
            seen: set[Any] = set()
            if keys is not None:
                for k in keys:
                    if k not in seen:
                        seen.add(k)
                        raw_keys.append(k)
                        out_keys.append(str(k))
            else:
                for rec in rec_list:
                    if isinstance(rec, Mapping):
                        for k in rec.keys():
                            if k not in seen:
                                seen.add(k)
                                raw_keys.append(k)
                                out_keys.append(str(k))
            if header and out_keys:
                out_rows.append(list(out_keys))
            for rec in rec_list:
                row_vals = []
                for k in raw_keys:
                    if isinstance(rec, Mapping) and k in rec:
                        row_vals.append(rec[k])
                    else:
                        row_vals.append({"skip": True})
                out_rows.append(row_vals)

        if out_rows:
            if start is not None:
                self.write_rows(start, out_rows, coercion=coercion)
            else:
                self.append_rows(out_rows, coercion=coercion)

        if columns is not None:
            start_col = 1
            if isinstance(start, tuple):
                start_col = start[1]
            elif isinstance(start, str):
                m = re.match(r"^\s*([A-Za-z]+)\d+\s*$", start)
                if m:
                    c_idx = 0
                    for ch in m.group(1).upper():
                        c_idx = c_idx * 26 + (ord(ch) - 64)
                    start_col = c_idx
            for i, col in enumerate(columns):
                w = col.get("width")
                if w is not None:
                    self.set_axis("column", start_col + i, start_col + i, {"size": float(w)})

        return out_keys

    def get_style(self, address: str) -> XlsxStyle:
        return _dict_to_snake(
            json.loads(self._book._native.sheet_get_style(self._id, json.dumps(address)))
        )

    def set_style(self, range: str, patch: XlsxStyle) -> None:
        self._book._native.sheet_set_style(self._id, range, json.dumps(_dict_to_camel(patch)))

    def set_style_name(self, range: str, name: str) -> None:
        self._book._native.sheet_set_style_name(self._id, range, name)

    @property
    def merges(self) -> Sequence[str]:
        return self._meta()["merges"]

    def merge(self, range: str, *, covered: str = "reject") -> None:
        self._book._native.sheet_merge(self._id, range, covered)

    def unmerge(self, range: str) -> None:
        self._book._native.sheet_unmerge(self._id, range)

    def axis(self, axis: Literal["row", "column"], index: int) -> XlsxAxisLayout:
        return _dict_to_snake(
            json.loads(self._book._native.sheet_axis(self._id, axis, index))
        )

    def set_axis(
        self,
        axis: Literal["row", "column"],
        first: int,
        last: int,
        patch: XlsxAxisLayout,
    ) -> None:
        self._book._native.sheet_set_axis(
            self._id, axis, first, last, json.dumps(_dict_to_camel(patch))
        )

    @property
    def layout(self) -> XlsxLayout:
        return _decode_layout(self._meta()["layout"])

    def set_layout(self, patch: XlsxLayout) -> None:
        self._book._native.sheet_set_layout(self._id, json.dumps(_encode_layout(patch)))

    def autofit(self, first: int, last: int, max_pixels: int | None = None) -> None:
        self._book._native.sheet_autofit(
            self._id, first, last, None if max_pixels is None else float(max_pixels)
        )

    def get_link(self, address: str) -> XlsxLink | None:
        raw = self._book._native.sheet_get_link(self._id, json.dumps(address))
        return None if raw is None else _decode_link(json.loads(raw))

    def set_link(self, address: str, link: XlsxLink | None) -> None:
        payload = None if link is None else json.dumps(_encode_link(link))
        self._book._native.sheet_set_link(self._id, json.dumps(address), payload)

    def get_note(self, address: str) -> XlsxNote | None:
        raw = self._book._native.sheet_get_note(self._id, json.dumps(address))
        return None if raw is None else _decode_note(json.loads(raw))

    def set_note(self, address: str, note: XlsxNote | None) -> None:
        payload = None if note is None else json.dumps(_encode_note(note))
        self._book._native.sheet_set_note(self._id, json.dumps(address), payload)

    @property
    def objects(self) -> Sequence[XlsxObject]:
        return [_decode_object(o) for o in self._meta()["objects"]]

    def put_object(self, object: XlsxObject) -> None:
        payload, binary = _encode_object(object, inline_binary=False)
        self._book._native.sheet_put_object(self._id, json.dumps(payload), binary)

    def put_image(self, image: XlsxImage, *, source: XlsxSource | None = None) -> None:
        img = (
            XlsxImage(
                name=image.name,
                anchor=image.anchor,
                data=source if source is not None else image.data,
                media_type=image.media_type,
                alt=image.alt,
                title=image.title,
                link=image.link,
                placement=image.placement,
                decorative=image.decorative,
            )
            if source is not None
            else image
        )
        self.put_object(img)

    def remove_object(self, kind: str, name: str) -> None:
        self._book._native.sheet_remove_object(self._id, kind, name)

    def edit_table(self, name: str, axis: str, edit: XlsxTableEdit) -> None:
        out: dict[str, Any] = {}
        if "index" in edit and edit["index"] is not None:
            out["index"] = edit["index"]
        if "append" in edit and edit["append"] is not None:
            out["append"] = edit["append"]
        if "delete_count" in edit and edit["delete_count"] is not None:
            out["deleteCount"] = edit["delete_count"]
        if "rows" in edit and edit["rows"] is not None:
            out["rows"] = [_encode_input_row(r, allow_coercing_types=True) for r in edit["rows"]]
        if "columns" in edit and edit["columns"] is not None:
            out["columns"] = [_encode_table_column(c) for c in edit["columns"]]
        self._book._native.sheet_edit_table(self._id, name, axis, json.dumps(out))

    def splice(
        self,
        axis: Literal["row", "column"],
        first: int,
        delete_count: int,
        insert_count: int,
        *,
        inherit: Literal["before", "after", "none"] = "none",
        references: Literal["update", "literal"] = "update",
    ) -> None:
        self._book._native.sheet_splice(
            self._id, axis, first, delete_count, insert_count, inherit, references
        )

    def splice_cells(
        self,
        start: XlsxAddress,
        delete_count: int,
        values: Sequence[XlsxInputCell],
        *,
        references: Literal["update", "literal"] = "update",
    ) -> None:
        encoded = [_encode_input_cell(c, allow_coercing_types=True) for c in values]
        self._book._native.sheet_splice_cells(
            self._id, json.dumps(start), delete_count, json.dumps(encoded), references
        )

    def copy_range(
        self,
        source: str,
        target: XlsxAddress,
        *,
        formulas: Literal["translate", "literal"] = "translate",
    ) -> None:
        self._book._native.sheet_copy_range(self._id, source, json.dumps(target), formulas)

    def move_range(
        self,
        source: str,
        target: XlsxAddress,
        *,
        formulas: Literal["literal", "translate"] = "literal",
        external_references: Literal["literal", "update"] = "literal",
    ) -> None:
        self._book._native.sheet_move_range(
            self._id, source, json.dumps(target), formulas, external_references
        )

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
        return sheet_to_frame(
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

    def write_frame(
        self,
        frame: Any,
        *,
        columns: Sequence[Any] | None = None,
        header: bool | Sequence[Any] = True,
        index: bool = True,
        index_label: Any = None,
        startrow: int = 0,
        startcol: int = 0,
        na_rep: str = "",
        inf_rep: str = "inf",
        float_format: str | None = None,
        merge_cells: bool | Literal["columns"] = True,
        freeze_panes: tuple[int, int] | None = None,
        autofilter: bool = False,
        date_format: str | None = None,
        datetime_format: str | None = None,
        error_strings: Literal["text", "error"] = "text",
        coercion: XlsxCoercion | None = None,
    ) -> None:
        sheet_write_frame(
            self,
            frame,
            columns=columns,
            header=header,
            index=index,
            index_label=index_label,
            startrow=startrow,
            startcol=startcol,
            na_rep=na_rep,
            inf_rep=inf_rep,
            float_format=float_format,
            merge_cells=merge_cells,
            freeze_panes=freeze_panes,
            autofilter=autofilter,
            date_format=date_format,
            datetime_format=datetime_format,
            error_strings=error_strings,
            coercion=coercion,
        )


class XlsxWorkbook:
    """Editable XLSX workbook."""

    def __init__(self, _native_handle: Any = None) -> None:
        self._native = (
            _native_handle
            if _native_handle is not None
            else _native._NativeXlsxWorkbook()
        )

    def _meta(self) -> dict[str, Any]:
        return json.loads(self._native.get_meta_json())

    def xml(self, part: str | None = None) -> XlsxXml:
        return XlsxXml(self._native, self._native.xml_resolve_book(part))

    @property
    def indexed_colors(self) -> Sequence[str]:
        return tuple(self._meta()["indexedColors"])

    @property
    def custom_number_formats(self) -> Mapping[int, str]:
        return {int(k): v for k, v in self._meta()["customNumberFormats"]}

    @property
    def calculation_chain(self) -> Sequence[XlsxChainEntry]:
        return [
            XlsxChainEntry(
                sheet_id=e["sheetId"],
                address=e["address"],
                new_level=e.get("newLevel"),
                child_chain=e.get("childChain"),
                new_thread=e.get("newThread"),
                array=e.get("array"),
            )
            for e in self._meta()["calculationChain"]
        ]

    @property
    def tabs(self) -> Sequence[XlsxTab]:
        return self._meta()["tabs"]

    @property
    def sheets(self) -> Sequence[XlsxSheet]:
        return [
            XlsxSheet(self, t["id"])
            for t in self._meta()["tabs"]
            if t["kind"] == "worksheet"
        ]

    @property
    def date_system(self) -> Literal["1900", "1904"]:
        return self._meta()["dateSystem"]

    @date_system.setter
    def date_system(self, value: Literal["1900", "1904"]) -> None:
        self._native.set_date_system(value)

    @property
    def active_tab(self) -> str:
        return self._meta()["activeTab"]

    @active_tab.setter
    def active_tab(self, value: str) -> None:
        self._native.set_active_tab(value)

    @property
    def selected_tabs(self) -> Sequence[str]:
        return tuple(self._meta()["selectedTabs"])

    @selected_tabs.setter
    def selected_tabs(self, value: Sequence[str]) -> None:
        self._native.set_selected_tabs(json.dumps(list(value)))

    @property
    def view(self) -> XlsxBookView:
        return _dict_to_snake(self._meta()["view"])

    @view.setter
    def view(self, value: XlsxBookView) -> None:
        self._native.set_view(json.dumps(_dict_to_camel(value)))

    @property
    def properties(self) -> XlsxCoreProperties:
        return _decode_core_props(self._meta()["properties"])

    @properties.setter
    def properties(self, value: XlsxCoreProperties) -> None:
        self._native.set_properties(json.dumps(_encode_core_props(value)))

    @property
    def extended_properties(self) -> XlsxExtendedProperties:
        return _dict_to_snake(self._meta()["extendedProperties"])

    @extended_properties.setter
    def extended_properties(self, value: XlsxExtendedProperties) -> None:
        self._native.set_extended_properties(json.dumps(_dict_to_camel(value)))

    @property
    def custom_properties(
        self,
    ) -> Mapping[str, str | int | float | bool | datetime | XlsxPropertyNumber | XlsxLinkedProperty]:
        return {k: _decode_custom_prop(v) for k, v in self._meta()["customProperties"].items()}

    @custom_properties.setter
    def custom_properties(
        self,
        value: Mapping[
            str, str | int | float | bool | datetime | XlsxPropertyNumber | XlsxLinkedProperty
        ],
    ) -> None:
        self._native.set_custom_properties(
            json.dumps({k: _encode_custom_prop(v) for k, v in value.items()})
        )

    @property
    def protection(self) -> XlsxWorkbookProtection | None:
        raw = self._meta()["protection"]
        return None if raw is None else _dict_to_snake(raw)

    @protection.setter
    def protection(self, value: XlsxWorkbookProtection | None) -> None:
        self._native.set_protection(
            None if value is None else json.dumps(_dict_to_camel(value))
        )

    @property
    def privacy(self) -> bool:
        return bool(self._meta()["privacy"])

    @privacy.setter
    def privacy(self, value: bool) -> None:
        self._native.set_privacy(bool(value))

    @property
    def calculation(self) -> XlsxCalculation:
        return _dict_to_snake(self._meta()["calculation"])

    @calculation.setter
    def calculation(self, value: XlsxCalculation) -> None:
        self._native.set_calculation(json.dumps(_dict_to_camel(value)))

    @property
    def theme(self) -> bytes | None:
        return self._native.get_theme()

    @theme.setter
    def theme(self, value: bytes | None) -> None:
        self._native.set_theme(None if value is None else bytes(value))

    def apply_theme(self, preset: Literal["office2023"]) -> None:
        self._native.apply_theme(preset)

    @property
    def default_style(self) -> XlsxStyle:
        return _dict_to_snake(self._meta()["defaultStyle"])

    @default_style.setter
    def default_style(self, value: XlsxStyle) -> None:
        self._native.set_default_style(json.dumps(_dict_to_camel(value)))

    @property
    def named_styles(self) -> Mapping[str, XlsxStyle]:
        return {k: _dict_to_snake(v) for k, v in self._meta()["namedStyles"].items()}

    @named_styles.setter
    def named_styles(self, value: Mapping[str, XlsxStyle]) -> None:
        self._native.set_named_styles(
            json.dumps({k: _dict_to_camel(v) for k, v in value.items()})
        )

    def sheet(self, key: str | int, *, exact_name: bool = False) -> XlsxSheet:
        sid = self._native.resolve_sheet(json.dumps(key), bool(exact_name))
        return XlsxSheet(self, sid)

    def sheet_by_id(self, id: int) -> XlsxSheet:
        sid = self._native.sheet_by_id(id)
        return XlsxSheet(self, sid)

    def add_sheet(
        self,
        name: str,
        *,
        collision: Literal["error", "number", "appendNumber"] = "error",
    ) -> XlsxSheet:
        sid = self._native.add_sheet(name, collision)
        return XlsxSheet(self, sid)

    def remove_sheet(self, name: str) -> None:
        self._native.remove_sheet(name)

    def move_sheet(self, name: str, index: int) -> None:
        self._native.move_sheet(name, index)

    def copy_sheet(self, source: XlsxSheet, new_name: str) -> XlsxSheet:
        if not isinstance(source, XlsxSheet):
            raise TypeError("source must be an XlsxSheet")
        sid = self._native.copy_sheet_from(source._book._native, source._id, new_name)
        return XlsxSheet(self, sid)

    def add_chart_sheet(self, name: str, chart: XlsxChart) -> XlsxChartSheet:
        sid = self._native.add_chart_sheet(name, json.dumps(_encode_chart(chart)))
        return XlsxChartSheet(self, sid, name)

    def chart_sheet(self, name: str) -> XlsxChartSheet:
        snap = json.loads(self._native.get_chart_sheet(name))
        return XlsxChartSheet(self, snap["id"], snap["name"])

    @property
    def defined_names(self) -> Sequence[XlsxDefinedName]:
        return [_dict_to_snake(d) for d in self._meta()["definedNames"]]

    @property
    def names(self) -> Mapping[str, str]:
        return dict(self._meta()["names"])

    def put_name(self, definition: XlsxDefinedName) -> None:
        self._native.put_name(json.dumps(_dict_to_camel(definition)))

    def delete_name(self, name: str, sheet: str | None = None) -> None:
        self._native.delete_name(name, sheet)

    def define_name(self, name: str, formula: str | None) -> None:
        self._native.define_name(name, formula)

    def names_at(self, sheet: str, address: XlsxAddress) -> Sequence[XlsxDefinedName]:
        raw = self._native.names_at(sheet, json.dumps(address))
        return [_dict_to_snake(d) for d in json.loads(raw)]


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
        self.tab: XlsxTab = tab
        self.date_system: Literal["1900", "1904"] = date_system
        self.declared_range: str | None = declared_range
        self.rows: XlsxCursor[XlsxRow] = XlsxCursor(self._iter_rows())

    def _iter_rows(self) -> Iterator[XlsxRow]:
        while True:
            raw = self._scanner.next_row_batch(_SCAN_BATCH_SIZE)
            batch = json.loads(raw)
            if not batch:
                break
            for item in batch:
                yield _decode_row(item)

    def records(self, options: XlsxRecordOptions | None = None) -> XlsxCursor[XlsxRecord]:
        opts_json: str | None = None
        if options is not None:
            d = _dict_to_camel(options, preserve_map_keys=frozenset({"aliases"}))
            if "fallback" in d and d["fallback"] is not None:
                d["fallback"] = _encode_scalar(options["fallback"])
            opts_json = json.dumps(d)
        raw = self._scanner.collect_records(opts_json)
        items = [_decode_record(r) for r in json.loads(raw)]
        return XlsxCursor(iter(items))

    def merge_ranges(self) -> XlsxCursor[str]:
        merges = self._scanner.take_merge_ranges()
        return XlsxCursor(iter(merges))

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


# ---------------------------------------------------------------------------
# Top-level Functions


def read_xlsx(
    source: XlsxSource,
    *,
    limits: XlsxLimits | None = None,
    opaque: Sequence[str] = (),
    spool: str = "auto",
) -> XlsxWorkbook:
    """Read an editable workbook."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    kind, payload = _resolve_source(source, max_input_bytes=max_in)
    opts: dict[str, Any] = {"spool": spool}
    if lim_dict is not None:
        opts["limits"] = lim_dict
    if opaque:
        opts["opaque"] = list(opaque)
    opts_json = json.dumps(opts)
    handle = (
        _native._xlsx_open_file(payload, opts_json)
        if kind == "path"
        else _native._xlsx_open_bytes(payload, opts_json)
    )
    return XlsxWorkbook(handle)


def write_xlsx(
    book: XlsxWorkbook,
    *,
    options: XlsxWriteOptions | None = None,
) -> bytes:
    """Return an owned XLSX package."""
    if not isinstance(book, XlsxWorkbook):
        raise TypeError("book must be an XlsxWorkbook")
    opts_json, _, _ = _encode_write_options(options)
    return book._native.save_bytes(opts_json)


def write_xlsx_file(
    path: str | PathLike[str],
    book: XlsxWorkbook,
    *,
    options: XlsxWriteOptions | None = None,
) -> None:
    """Publish a complete XLSX at path."""
    if not isinstance(book, XlsxWorkbook):
        raise TypeError("book must be an XlsxWorkbook")
    opts_json, _, _ = _encode_write_options(options)
    book._native.save_file(path, opts_json)


def write_xlsx_stream(
    book: XlsxWorkbook,
    *,
    options: XlsxWriteOptions | None = None,
) -> XlsxCursor[bytes]:
    """Yield ZIP chunks for a workbook snapshot."""
    data = write_xlsx(book, options=options)
    return XlsxCursor(_bytes_chunks(data))


def inspect_xlsx(
    source: XlsxSource,
    *,
    limits: XlsxLimits | None = None,
) -> XlsxInfo:
    """Read tab descriptors without parsing worksheet data."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    kind, payload = _resolve_source(source, max_input_bytes=max_in)
    opts_json = json.dumps({"limits": lim_dict}) if lim_dict is not None else None
    raw = (
        _native._xlsx_inspect_file(payload, opts_json)
        if kind == "path"
        else _native._xlsx_inspect_bytes(payload, opts_json)
    )
    return _decode_info(raw)


def scan_xlsx_shared_strings(
    source: XlsxSource,
    *,
    limits: XlsxLimits | None = None,
) -> XlsxCursor[XlsxSharedStringEntry]:
    """Yield original shared-string entries in file order."""
    lim_dict = _encode_limits(limits)
    max_in = lim_dict.get("maxInputBytes") if lim_dict else None
    kind, payload = _resolve_source(source, max_input_bytes=max_in)
    opts_json = json.dumps({"limits": lim_dict}) if lim_dict is not None else None
    scanner = (
        _native._xlsx_scan_sst_file(payload, opts_json)
        if kind == "path"
        else _native._xlsx_scan_sst_bytes(payload, opts_json)
    )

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

    return XlsxCursor(_gen(), on_close=scanner.close)


def scan_xlsx_rows(
    source: XlsxSource,
    *,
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
    kind, payload = _resolve_source(source, max_input_bytes=max_in)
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
    scanner = (
        _native._xlsx_scan_rows_file(payload, opts_json)
        if kind == "path"
        else _native._xlsx_scan_rows_bytes(payload, opts_json)
    )

    def _gen() -> Iterator[XlsxRow]:
        while True:
            raw = scanner.next_batch(_SCAN_BATCH_SIZE)
            batch = json.loads(raw)
            if not batch:
                break
            for item in batch:
                yield _decode_row(item)

    return XlsxCursor(_gen(), on_close=scanner.close)


def scan_xlsx_sheets(
    source: XlsxSource,
    *,
    options: XlsxScanOptions | None = None,
) -> XlsxCursor[XlsxScannedSheet]:
    """Consume sheet cursors in workbook order."""
    opts: dict[str, Any] = {}
    max_in: int | None = None
    if options is not None:
        for k, v in options.items():
            if k == "limits" and v is not None:
                lim_dict = _encode_limits(v)
                if lim_dict is not None:
                    opts["limits"] = lim_dict
                    max_in = lim_dict.get("maxInputBytes")
            elif v is not None:
                opts[_snake_to_camel_key(k)] = _dict_to_camel(v)
    kind, payload = _resolve_source(source, max_input_bytes=max_in)
    opts_json = json.dumps(opts) if opts else None
    scanner = (
        _native._xlsx_scan_sheets_file(payload, opts_json)
        if kind == "path"
        else _native._xlsx_scan_sheets_bytes(payload, opts_json)
    )

    def _gen() -> Iterator[XlsxScannedSheet]:
        while True:
            meta_raw = scanner.next_sheet()
            if meta_raw is None:
                break
            meta = json.loads(meta_raw)
            yield XlsxScannedSheet(
                scanner,
                meta["tab"],
                meta["dateSystem"],
                meta.get("declaredRange"),
            )

    return XlsxCursor(_gen(), on_close=scanner.close)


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
