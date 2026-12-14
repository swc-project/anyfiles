"""Core XLSX key-case, source, value, cell, row, and record codec helpers."""

from __future__ import annotations

import math
import os
import re
from contextlib import ExitStack, contextmanager
from tempfile import TemporaryDirectory
from datetime import date, datetime, time, timedelta
from decimal import Decimal
from fractions import Fraction
from os import PathLike
from typing import Any, Iterator, Mapping, Sequence

from ._types import (
    XlsxDataError,
    XlsxError,
    XlsxFormula,
    XlsxLimits,
    XlsxLink,
    XlsxNote,
    XlsxNumberToken,
    XlsxRecord,
    XlsxRichText,
    XlsxRow,
    XlsxRun,
    XlsxSource,
    XlsxSparseRow,
    XlsxStoredCell,
    XlsxTemporal,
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
        # Check the size before `bytes()` copies a mutable buffer or a view.
        size = memoryview(source).nbytes
        if size > effective_limit:
            raise XlsxDataError(
                f"input size {size} exceeds max_input_bytes limit of {effective_limit}",
                code="ERR_XLSX_LIMIT",
            )
        return ("bytes", bytes(source))
    if isinstance(source, (str, PathLike)):
        return ("path", os.fspath(source))
    if callable(getattr(source, "read", None)):
        return ("bytes", b"".join(_input_chunks(source, effective_limit)))
    raise TypeError("source must be bytes, str, PathLike, or a readable binary stream")


def _input_chunks(source: Any, limit: int) -> Iterator[bytes]:
    total = 0
    while True:
        chunk = source.read(_STREAM_CHUNK_SIZE)
        if not isinstance(chunk, (bytes, bytearray, memoryview)):
            raise TypeError("source stream must return bytes from read()")
        data = bytes(chunk)
        if not data:
            return
        total += len(data)
        if total > limit:
            raise XlsxDataError(
                f"stream size exceeds max_input_bytes limit of {limit}", code="ERR_XLSX_LIMIT"
            )
        yield data


@contextmanager
def _workbook_source(
    source: XlsxSource, limit: int | None, spool: str = "auto", *, cursor: ExitStack | None = None
) -> Iterator[tuple[str, Any]]:
    if spool not in ("auto", "disk", "memory"):
        raise ValueError("spool must be auto, disk, or memory")
    if spool == "memory" or isinstance(source, (str, PathLike, bytes, bytearray, memoryview)):
        yield _resolve_source(source, max_input_bytes=limit)
        return
    if not callable(getattr(source, "read", None)):
        raise TypeError("source must be bytes, str, PathLike, or a readable binary stream")
    prefix = bytearray()
    with ExitStack() as cleanup:
        file = None
        for chunk in _input_chunks(source, _DEFAULT_MAX_INPUT_BYTES if limit is None else limit):
            if file is None and (spool == "disk" or len(prefix) + len(chunk) > 4 << 20):
                # On Windows, remove the directory only after the scanner releases its ZIP.
                owner = cursor if cursor is not None else cleanup
                directory = owner.enter_context(TemporaryDirectory(prefix="anyfiles-xlsx-"))
                path = os.path.join(directory, "input")
                file = cleanup.enter_context(open(path, "xb"))
                file.write(prefix)
                prefix.clear()
            if file is None:
                prefix.extend(chunk)
            else:
                file.write(chunk)
        if file is None:
            yield "bytes", bytes(prefix)
        else:
            file.close()
            yield "path", path


_LIMIT_KEYS = {
    "maxInputBytes": "max_input_bytes",
    "maxExpandedBytes": "max_expanded_bytes",
    "maxCells": "max_cells",
}


def _checked_limit(name: str, value: Any) -> Any:
    """Check a limit before any input is read, so that no input is buffered
    under a limit that the native code would not accept."""
    if value is None:
        return None
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise TypeError(f"{name} must be a non-negative integer")
    if isinstance(value, float):
        if not math.isfinite(value) or not value.is_integer():
            raise XlsxDataError(f"{name} must be a non-negative integer, not {value}")
        value = int(value)
    if not 0 <= value < 1 << 64:
        raise XlsxDataError(f"{name} must be a non-negative integer, not {value}")
    return value


def _encode_limits(limits: XlsxLimits | Mapping[str, Any] | None) -> dict[str, Any] | None:
    if limits is None:
        return None
    if isinstance(limits, XlsxLimits):
        encoded: dict[str, Any] = {
            "maxInputBytes": limits.max_input_bytes,
            "maxExpandedBytes": limits.max_expanded_bytes,
            "maxCells": limits.max_cells,
        }
    elif isinstance(limits, Mapping):
        encoded = _dict_to_camel(limits)
    else:
        raise TypeError("limits must be an XlsxLimits instance")
    for key, name in _LIMIT_KEYS.items():
        if key in encoded:
            encoded[key] = _checked_limit(name, encoded[key])
    return encoded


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


def _bytes_chunks(data: bytes) -> Iterator[bytes]:
    mv = memoryview(data)
    offset = 0
    total = len(data)
    while offset < total:
        end = min(offset + _STREAM_CHUNK_SIZE, total)
        yield bytes(mv[offset:end])
        offset = end
